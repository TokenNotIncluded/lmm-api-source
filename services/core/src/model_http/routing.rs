#[path = "routing_session.rs"]
mod session;
use super::Bridge;
use crate::{
    billing::charging::Price,
    relay::{
        ClientProtocol, RelayError, RelayFuture, Request, RequestContext, Route, RouteProvider,
        UpstreamProtocol,
    },
    routing::{
        Attempt, CredentialRef, CreditQuote, CreditRate, PriceQuote, Protocol, ReplayPermission,
        RouteRequest,
    },
};
pub(super) use session::Pending;
use std::{collections::BTreeMap, sync::Arc};

pub(super) fn admission_error(error: crate::request_limits::AdmissionError) -> RelayError {
    match error {
        crate::request_limits::AdmissionError::Limited {
            retry_after_seconds,
        } => RelayError::RateLimited(retry_after_seconds),
        crate::request_limits::AdmissionError::Storage => RelayError::BillingUnavailable,
        crate::request_limits::AdmissionError::Invalid => {
            RelayError::Invalid("invalid request admission")
        }
    }
}

/// Rust-host secret material. Deliberately has no Debug/Serialize implementation.
pub struct UpstreamCredential {
    pub reference: CredentialRef,
    pub secret: String,
}

#[derive(Clone)]
pub(super) struct Selected {
    pub attempt: Arc<Attempt>,
    pub price: Price,
    pub quote: CreditQuote,
    pub route_id: String,
    pub input_token_ceiling: i64,
}

/// One selected route's token quote and the matching persisted ledger price.
pub(super) struct FrozenTokenPricing {
    pub quote: CreditQuote,
    pub price: Price,
}

pub(super) fn freeze_token_pricing(attempt: &Attempt) -> Result<FrozenTokenPricing, RelayError> {
    let quote = attempt
        .quote()
        .with_credit_rate(CreditRate::new(1, 500_000).map_err(|_| RelayError::BillingUnavailable)?);
    let price = credit_price_with_calendar(
        quote.price(),
        attempt.canonical_model(),
        attempt.group(),
        attempt.calendar(),
    )?;
    Ok(FrozenTokenPricing { quote, price })
}

/// Native Responses has inclusive OpenAI token/cache receipts. Other tariff
/// dialects and billable modalities cannot be silently priced as those tokens.
pub(super) fn require_native_responses_price(price: &Price) -> Result<(), RelayError> {
    let token_tariff = price.tiered.as_ref().is_none_or(|stored| {
        matches!(stored.tariff.revision, 1 | 4)
            && stored.input_semantics == crate::routing::InputSemantics::Inclusive
            && stored.cache_creation_mode.is_none()
    });
    if price.upstream_cost_group_ppm.is_some()
        || price.text_request.is_some()
        || price.grounding.is_some()
        || price.image.is_some()
        || price.audio.is_some()
        || price.tool.is_some()
        || !token_tariff
    {
        return Err(RelayError::Unsupported(
            "native Responses require scalar or reviewed OpenAI tiered token pricing",
        ));
    }
    Ok(())
}

/// Cache lifetime controls require the same reviewed price on every Responses path.
pub(super) fn require_cache_tariff(
    requested: bool,
    protocol: Protocol,
    price: &Price,
) -> Result<(), RelayError> {
    if requested
        && (protocol != Protocol::OpenAiResponses
            || !price
                .tiered
                .as_ref()
                .is_some_and(|t| t.tariff.revision == 4))
    {
        return Err(RelayError::Unsupported(
            "cache lifetime controls require a reviewed twelve-hour tariff",
        ));
    }
    Ok(())
}

impl Bridge {
    /// Complete admission before dispatch with the ledger's actual frozen price.
    pub(super) fn freeze_selected_price(
        &self,
        id: &str,
        charge: &crate::billing::charging::Charge,
    ) -> Result<(), RelayError> {
        charge
            .price
            .validate_actor(charge.actor_user_id)
            .map_err(super::billing::error)?;
        let mut active = self
            .active
            .lock()
            .map_err(|_| RelayError::BillingUnavailable)?;
        let selected = active
            .get_mut(id)
            .and_then(|op| op.selected.as_mut())
            .ok_or(RelayError::BillingUnavailable)?;
        if selected.price.base_price() != charge.price.base_price() {
            return Err(RelayError::Conflict);
        }
        selected.quote = selected.quote.with_discount(charge.price.discount());
        selected.price = charge.price.clone();
        Ok(())
    }
}

pub(super) fn credential_map(
    values: Vec<UpstreamCredential>,
) -> Result<BTreeMap<(u64, u64), String>, RelayError> {
    let mut result = BTreeMap::new();
    for value in values {
        if value.reference.id == 0
            || value.reference.revision == 0
            || value.secret.is_empty()
            || value.secret.len() > 4096
            || result
                .insert((value.reference.id, value.reference.revision), value.secret)
                .is_some()
        {
            return Err(RelayError::Invalid(
                "invalid upstream credential references",
            ));
        }
    }
    Ok(result)
}

/// Convert only prices that charging can represent EXACTLY. 1 USD is 500000
/// credits, hence one micro-USD is half a credit. Never round each token rate.
pub(super) fn credit_price(
    quote: PriceQuote,
    model: &str,
    group: &str,
) -> Result<Price, RelayError> {
    credit_price_with_calendar(quote, model, group, None)
}

pub(super) fn credit_price_with_calendar(
    quote: PriceQuote,
    model: &str,
    group: &str,
    calendar: Option<&crate::routing::FrozenCalendar>,
) -> Result<Price, RelayError> {
    if quote.billing_mode() == crate::routing::BillingMode::OfficialFlat {
        return Err(RelayError::Invalid(
            "official token price requires a selected upstream",
        ));
    }
    let rates = quote.rates();
    if let Some(tariff) = quote.tiered() {
        let (group_multiplier_ppm, speed_multiplier_ppm) = quote.multipliers_ppm();
        let price = Price {
            rounding: None,
            tool: None,
            text_request: None,
            audio: None,
            grounding: None,

            user_trust: None,
            image: None,
            upstream_cost_group_ppm: None,
            tiered: Some(crate::routing::PersistedTieredTariff {
                calendar: calendar.cloned(),
                tariff: tariff.tariff(),
                input_semantics: crate::routing::InputSemantics::Inclusive,
                group_multiplier_ppm,
                speed_multiplier_ppm,
                credits_per_usd: 500_000,
                missing_cache_creation_is_zero: false,
                cache_creation_mode: tariff.cache_creation_mode(),
            }),
            version: format!("routing-{}-rule-{}", quote.version(), quote.rule_id()),
            model: model.to_owned(),
            group: group.to_owned(),
            input_per_million: 0,
            cached_per_million: 0,
            output_per_million: 0,
        };
        price.validate().map_err(super::billing::error)?;
        return Ok(price);
    }
    if quote.billing_mode() == crate::routing::BillingMode::UpstreamCost {
        let (group_ppm, _) = quote.multipliers_ppm();
        let price = Price {
            rounding: None,
            tool: None,
            text_request: None,
            audio: None,
            grounding: None,

            user_trust: None,
            image: None,
            upstream_cost_group_ppm: Some(group_ppm),
            tiered: None,
            version: format!("routing-{}-rule-{}", quote.version(), quote.rule_id()),
            model: model.to_owned(),
            group: group.to_owned(),
            input_per_million: 0,
            cached_per_million: 0,
            output_per_million: 0,
        };
        price.validate().map_err(super::billing::error)?;
        return Ok(price);
    }
    if let Some(tariff) = crate::billing::text_request_price::TextRequestPrice::from_quote(quote) {
        let price = Price {
            rounding: None,
            text_request: Some(tariff),
            tool: None,
            audio: None,
            grounding: None,
            user_trust: None,
            image: None,
            upstream_cost_group_ppm: None,
            tiered: None,
            version: format!("routing-{}-rule-{}", quote.version(), quote.rule_id()),
            model: model.to_owned(),
            group: group.to_owned(),
            input_per_million: 0,
            cached_per_million: 0,
            output_per_million: 0,
        };
        price.validate().map_err(super::billing::error)?;
        return Ok(price);
    }
    if rates.request != 0 || rates.cache_write != 0 {
        return Err(RelayError::Unsupported(
            "price dimensions require a compatible charging contract",
        ));
    }
    let (group_ppm, speed_ppm) = quote.multipliers_ppm();
    let convert = |rate: u64| -> Result<i64, RelayError> {
        let numerator = u128::from(rate)
            .checked_mul(u128::from(group_ppm))
            .and_then(|v| v.checked_mul(u128::from(speed_ppm)))
            .ok_or(RelayError::BillingUnavailable)?;
        const DENOMINATOR: u128 = 2_000_000_000_000;
        if numerator % DENOMINATOR != 0 {
            return Err(RelayError::Unsupported(
                "price cannot be represented exactly in integer credits",
            ));
        }
        i64::try_from(numerator / DENOMINATOR).map_err(|_| RelayError::BillingUnavailable)
    };
    let price = Price {
        rounding: quote.rounding(),
        tool: None,
        text_request: None,
        audio: None,
        grounding: None,

        user_trust: None,
        image: None,
        upstream_cost_group_ppm: None,
        tiered: None,
        version: format!("routing-{}-rule-{}", quote.version(), quote.rule_id()),
        model: model.to_owned(),
        group: group.to_owned(),
        input_per_million: convert(rates.input)?,
        cached_per_million: convert(rates.cache_read)?,
        output_per_million: convert(rates.output)?,
    };
    price.validate().map_err(super::billing::error)?;
    Ok(price)
}

/// Resolve the selected wire and reject downstream usage partitions the supplier cannot report.
pub(super) fn text_upstream_protocol(
    client: Protocol,
    wire: Protocol,
) -> Result<UpstreamProtocol, RelayError> {
    let upstream = UpstreamProtocol::GENERATION_CHANNELS
        .into_iter()
        .find_map(|(protocol, upstream)| (protocol == wire).then_some(upstream))
        .ok_or(RelayError::Unsupported(
            "System One requires its native endpoint",
        ))?;
    if client == Protocol::AnthropicMessages && upstream == UpstreamProtocol::Gemini {
        return Err(RelayError::Unsupported(
            "Gemini usageMetadata does not report cache creation for Anthropic input_tokens",
        ));
    }
    Ok(upstream)
}

pub(super) fn require_text_target_tariff(
    payload: crate::routing::PayloadPolicy,
    protocol: Protocol,
    revision: Option<u32>,
) -> Result<(), RelayError> {
    if payload == crate::routing::PayloadPolicy::LegacyOpenRouterChatUsageV1
        && (protocol != Protocol::OpenAiChat || revision != Some(3))
    {
        return Err(RelayError::Unsupported(
            "legacy OpenRouter usage requires decimal revision3",
        ));
    }
    if revision == Some(4) && !matches!(protocol, Protocol::OpenAiChat | Protocol::OpenAiResponses)
    {
        return Err(RelayError::Unsupported(
            "twelve-hour cache pricing requires an OpenAI protocol route",
        ));
    }
    Ok(())
}

/// Keep provider base prefixes and encode model identifiers as one segment.
/// Only Gemini's streaming switch can add a query, always server-derived.
pub(super) fn operation_endpoint(
    base: &str,
    protocol: UpstreamProtocol,
    model: &str,
    stream: bool,
) -> Result<reqwest::Url, RelayError> {
    let endpoint = crate::relay::honeypot_network::validate_base_url(base, true)?;
    protocol.generation_url(endpoint, model, stream)
}

impl Bridge {
    /// An omitted Responses output limit is not an explicit 4096-token cap.
    /// Resolve it from the first eligible native Responses target's reviewed
    /// contract before admission freezes the reservation and encodes the wire.
    /// Explicit limits remain unchanged; fallback targets must still honor the
    /// same frozen bound through route_for_attempt.
    pub(super) fn resolve_responses_output_default(
        &self,
        request: &mut Request,
        plans: &[crate::routing::RoutePlan],
        installation_max: u32,
    ) -> Result<(), RelayError> {
        if request.client != ClientProtocol::Responses
            || request.explicit_max_output_tokens.is_some()
        {
            return Ok(());
        }
        let previous = request.max_output_tokens;
        for plan in plans {
            for attempt in plan.attempts_iter().filter(Attempt::is_available) {
                let bound = if attempt.protocol() == Protocol::OpenAiResponses {
                    match self
                        .provider_policy
                        .output_bound(&attempt, installation_max)
                    {
                        Ok(bound) => bound,
                        Err(RelayError::RouteUnavailable) => continue,
                        Err(error) => return Err(error),
                    }
                } else {
                    previous
                };
                request.max_output_tokens = bound;
                match self.route_for_attempt(Arc::new(attempt), request) {
                    Ok(_) => return Ok(()),
                    Err(RelayError::RouteUnavailable) => request.max_output_tokens = previous,
                    Err(error) => {
                        request.max_output_tokens = previous;
                        return Err(error);
                    }
                }
            }
        }
        Err(RelayError::RouteUnavailable)
    }

    pub(super) fn route_for_attempt(
        &self,
        attempt: Arc<Attempt>,
        request: &Request,
    ) -> Result<(Selected, Route), RelayError> {
        let protocol = client_protocol(request.client);
        if !attempt.is_available() {
            return Err(RelayError::RouteUnavailable);
        }
        self.provider_policy
            .require_output_limit_support(&attempt)?;
        // Capture the server's current, fixed ledger conversion once. The
        // persisted legacy Price is still required until A03 accepts the
        // complete quote; unsupported dimensions must keep failing closed.
        let FrozenTokenPricing { quote, mut price } = freeze_token_pricing(&attempt)?;
        if request.google_search {
            if request.client != ClientProtocol::Gemini || attempt.protocol() != Protocol::Gemini {
                return Err(RelayError::Unsupported(
                    "Google Search requires native Gemini",
                ));
            }
            price.grounding = Some(self.provider_policy.grounding_price(&attempt)?);
            price.validate().map_err(super::billing::error)?;
        }
        require_cache_tariff(
            request.prompt_cache_options.is_some(),
            attempt.protocol(),
            &price,
        )?;
        require_text_target_tariff(
            attempt.payload_policy(),
            attempt.protocol(),
            price.tiered.as_ref().map(|t| t.tariff.revision),
        )?;
        if let Some(tariff) = &mut price.tiered {
            tariff.input_semantics = if attempt.payload_policy()
                == crate::routing::PayloadPolicy::LegacyOpenRouterChatUsageV1
                || attempt.protocol() == Protocol::AnthropicMessages
            {
                crate::routing::InputSemantics::AnthropicText
            } else {
                crate::routing::InputSemantics::Inclusive
            };
            if tariff
                .tariff
                .compile()
                .map_err(|_| RelayError::BillingUnavailable)?
                .requires_cache_creation()
            {
                tariff.missing_cache_creation_is_zero = self
                    .provider_policy
                    .missing_cache_creation_is_zero(&attempt);
            }
        }
        let model_policy = attempt.model_policy.as_deref();
        let passthrough = attempt.raw_http_model(protocol) == Some(request.model.as_str());
        if (!passthrough
            && !attempt
                .payload_policy()
                .adapts(protocol, attempt.protocol()))
            || u128::from(attempt.timeout_ms()) < self.total_timeout.as_millis()
        {
            return Err(RelayError::RouteUnavailable);
        }
        let upstream = text_upstream_protocol(
            protocol,
            attempt.payload_policy().wire_protocol(
                protocol,
                attempt.protocol(),
                model_policy,
                attempt.upstream_id(),
                &request.model,
            ),
        )?;
        let reference = attempt.credential_ref();
        let secret = self
            .credentials
            .get(&(reference.id, reference.revision))
            .ok_or(RelayError::RouteUnavailable)?;
        let input_token_ceiling = self.provider_policy.reservation_input_bound(
            &attempt,
            self.policy.input_token_ceiling,
            request.max_output_tokens,
        )?;
        self.provider_policy
            .validate_billing_mode(&attempt, price.upstream_cost_group_ppm.is_some())?;
        if price.upstream_cost_group_ppm.is_some() && attempt.upstream_model() != price.model {
            return Err(RelayError::Unsupported(
                "upstream-cost router cannot be mapped to another model",
            ));
        }
        let endpoint = operation_endpoint(
            attempt.endpoint(),
            upstream,
            attempt.upstream_model(),
            request.stream,
        )?;
        let route_id = attempt.route_key();
        let availability = attempt.clone();
        let mut route = Route::new(
            route_id.clone(),
            upstream,
            endpoint.as_str(),
            attempt.upstream_model().to_owned(),
            &secret,
            attempt.quote().version(),
        )?
        .with_count_plan(self.provider_policy.count_plan(&attempt)?)
        .with_rejection_contract(self.provider_policy.rejection_statuses(&attempt)?)
        .with_payload_policy(attempt.payload_policy())
        .with_cache_creation_mode(price.tiered.as_ref().and_then(|t| t.cache_creation_mode))
        .with_availability_guard(Arc::new(move || availability.is_available()));
        route.overrides = attempt.overrides.clone();
        route.model_attempt = Some(attempt.clone());
        if passthrough {
            request.passthrough_body(&route)?;
        }
        if !matches!(
            route.count_plan,
            crate::relay::input_count::CountPlan::ContextMax
        ) && route
            .overrides
            .as_ref()
            .is_some_and(|o| !o.parameters.is_empty())
        {
            return Err(RelayError::RouteUnavailable);
        }
        Ok((
            Selected {
                attempt,
                price,
                quote,
                route_id,
                input_token_ceiling,
            },
            route,
        ))
    }
}

pub(super) fn client_protocol(client: ClientProtocol) -> Protocol {
    match client {
        ClientProtocol::Chat => Protocol::OpenAiChat,
        ClientProtocol::Responses => Protocol::OpenAiResponses,
        ClientProtocol::Anthropic => Protocol::AnthropicMessages,
        ClientProtocol::Gemini => Protocol::Gemini,
    }
}

impl RouteProvider for Bridge {
    fn select<'a>(
        &'a self,
        context: &'a RequestContext,
        request: &'a Request,
    ) -> RelayFuture<'a, Route> {
        Box::pin(async move { self.select_with_fallbacks(context, request) })
    }
    fn dispatching<'a>(
        &'a self,
        context: &'a RequestContext,
        route: &'a Route,
        body: &'a [u8],
    ) -> RelayFuture<'a, ()> {
        Box::pin(self.record_selected_dispatch(context, route, body))
    }
    fn health_failure<'a>(
        &'a self,
        route: &'a Route,
        reason: &'static str,
        status: Option<u16>,
        elapsed_ms: u64,
        retry_at: Option<std::time::SystemTime>,
    ) -> RelayFuture<'a, ()> {
        Box::pin(self.disable_observed(route, reason, status, elapsed_ms, retry_at))
    }

    fn failed<'a>(
        &'a self,
        context: &'a RequestContext,
        request: &'a Request,
        route: &'a Route,
        failure: crate::relay::AttemptFailure,
    ) -> RelayFuture<'a, Option<Route>> {
        Box::pin(self.retry_selected_route(context, request, route, failure))
    }
}

#[cfg(test)]
impl crate::routing::PriceQuote {
    pub(crate) fn freeze_for_price_test(
        self,
        model: &str,
        group: &str,
    ) -> Result<Price, RelayError> {
        credit_price(self, model, group)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::routing::{
        MULTIPLIER_ONE, PriceConfig, PriceRule, PriceSnapshot, Speed, TokenRates,
    };

    #[test]
    fn provider_paths_preserve_prefix_and_never_take_client_queries() {
        for (protocol, tail) in [
            (UpstreamProtocol::Chat, "chat/completions"),
            (UpstreamProtocol::Responses, "responses"),
            (UpstreamProtocol::Anthropic, "messages"),
            (UpstreamProtocol::Gemini, "models/synthetic:generateContent"),
        ] {
            let endpoint = operation_endpoint(
                "https://api.example/prefix/v1/",
                protocol,
                "synthetic",
                false,
            )
            .unwrap();
            assert_eq!(
                endpoint.as_str(),
                format!("https://api.example/prefix/v1/{tail}")
            );
        }
        let stream = operation_endpoint(
            "https://api.example/v1beta",
            UpstreamProtocol::Gemini,
            "a/b?key=x",
            true,
        )
        .unwrap();
        assert_eq!(
            stream.path(),
            "/v1beta/models/a%2Fb%3Fkey=x:streamGenerateContent"
        );
        assert_eq!(stream.query(), Some("alt=sse"));
        assert!(
            operation_endpoint(
                "https://api.example/v1?key=x",
                UpstreamProtocol::Chat,
                "model",
                false
            )
            .is_err()
        );
        assert!(
            operation_endpoint(
                "https://10.0.0.1/v1",
                UpstreamProtocol::Chat,
                "model",
                false
            )
            .is_err()
        );
    }

    fn quote(input: u64, cache_write: u64, request: u64, multiplier: u32) -> PriceQuote {
        PriceSnapshot::compile(PriceConfig {
            version: 3,
            rules: vec![PriceRule {
                rounding: None,
                billing_mode: crate::routing::BillingMode::Tokens,
                tiered: None,
                id: 1,
                model: "test".into(),
                group: "default".into(),
                speed: Speed::Standard,
                rates: TokenRates {
                    input,
                    output: 4_000_000,
                    cache_read: 500_000,
                    cache_write,
                    request,
                },
                group_multiplier_ppm: multiplier,
                speed_multiplier_ppm: MULTIPLIER_ONE,
            }],
        })
        .unwrap()
        .quote("test", "default", Speed::Standard)
        .unwrap()
    }

    #[test]
    fn cache_lifetime_requires_reviewed_tariff_without_rejecting_plain_controls() {
        let price =
            credit_price(quote(2_000_000, 0, 0, MULTIPLIER_ONE), "test", "default").unwrap();
        assert!(require_cache_tariff(false, Protocol::OpenAiResponses, &price).is_ok());
        let error = require_cache_tariff(true, Protocol::OpenAiResponses, &price).unwrap_err();
        assert!(matches!(error, RelayError::Unsupported(_)));
        assert_eq!(error.status(), 400);
    }

    #[test]
    fn exact_integer_credits_and_multipliers_only() {
        let price =
            credit_price(quote(2_000_000, 0, 0, MULTIPLIER_ONE), "test", "default").unwrap();
        assert_eq!(
            (
                price.input_per_million,
                price.cached_per_million,
                price.output_per_million
            ),
            (1_000_000, 250_000, 2_000_000)
        );
        assert!(credit_price(quote(1, 0, 0, MULTIPLIER_ONE), "test", "default").is_err());
        assert!(credit_price(quote(2_000_000, 1, 0, MULTIPLIER_ONE), "test", "default").is_err());
        assert!(credit_price(quote(2_000_000, 0, 1, MULTIPLIER_ONE), "test", "default").is_err());
        assert!(credit_price(quote(2, 0, 0, 1), "test", "default").is_err());
        assert_eq!(
            credit_price(
                quote(2_000_000, 0, 0, MULTIPLIER_ONE * 2),
                "test",
                "default"
            )
            .unwrap()
            .input_per_million,
            2_000_000
        );
    }

    #[test]
    fn a07_exact_quote_matches_the_current_ledger_for_supported_prices() {
        for multiplier in [MULTIPLIER_ONE, MULTIPLIER_ONE * 2, MULTIPLIER_ONE * 3] {
            let price = quote(2_000_000, 0, 0, multiplier);
            let legacy = credit_price(price, "test", "default").unwrap();
            let frozen = price.with_credit_rate(CreditRate::new(1, 500_000).unwrap());
            for input in 0..=12_u64 {
                for cached in 0..=input {
                    for output in 0..=5_u64 {
                        let exact = frozen
                            .charge(
                                crate::routing::Usage::from_totals(input, output, cached, 0)
                                    .unwrap(),
                            )
                            .unwrap();
                        let amount = legacy
                            .cost(crate::billing::charging::Usage {
                                tool: None,
                                text_request: None,
                                audio: None,
                                grounding: None,

                                cache_creation: None,
                                image: None,
                                upstream_cost_atto_usd: None,
                                input: input as i64,
                                cached: cached as i64,
                                output: output as i64,
                            })
                            .unwrap();
                        assert_eq!(exact.0, amount as u64);
                        assert!(exact.0 <= frozen.reservation_ceiling(12, 5).unwrap().0);
                    }
                }
            }
        }
    }
}
