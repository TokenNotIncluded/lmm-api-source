//! Host-created Web pricing projection. Never OAuth authority, routing input,
//! a supplier health probe, or a replacement for a request's frozen quote.
use super::ModelGateway;
use crate::billing::{
    image_price, text_request_price,
    tool_price::{PersistedToolPrice, ToolKind},
};
use crate::routing::{BillingMode, PriceQuote, PriceSnapshot, Protocol, Speed};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Serialize;
use serde_json::Number;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Clone, Copy, Debug)]
pub enum PricingError {
    Unavailable,
}
#[derive(Clone, Serialize)]
pub struct PricingModel {
    pub id: String,
    pub model: String,
    // Only the public spelling is serialized. The relay authorizes text aliases
    // against their canonical route, but image variants by their exact name.
    #[serde(skip)]
    alias_for: Option<String>,
    pub upstream_model: String,
    pub metadata: super::catalog::ModelMetadata,
    pub group: String,
    pub apis: Vec<&'static str>,
    pub billing_status: &'static str,
    /// Text-route restriction; independently available image APIs may coexist.
    pub unavailable_reason: Option<UnavailableReason>,
    pub token_price: Option<TokenPrice>,
    pub upstream_cost_price: Option<UpstreamCostPrice>,
    pub image_variants: Vec<ImageVariant>,
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UnavailableReason {
    UpstreamBudgetContractRequired,
    RoutingUnavailable,
}
/// A calculation rule, never a promise that the supplier can enforce a budget.
/// The final upstream total already includes its token, cache and tool charges.
#[derive(Clone, Serialize)]
pub struct UpstreamCostPrice {
    pub currency: &'static str,
    pub cost_source: &'static str,
    pub credits_per_usd: i64,
    pub rounding: &'static str,
    pub rate_basis: &'static str,
    pub multiplier: ExactFraction,
}
#[derive(Clone, Serialize)]
pub struct TokenPrice {
    pub currency: &'static str,
    pub unit: &'static str,
    pub rate_basis: &'static str,
    pub group_multiplier: Number,
    pub input: Option<Number>,
    pub output: Option<Number>,
    pub cache_read: Option<Number>,
    pub cache_write: Option<Number>,
    pub request: Option<Number>,
    pub final_cost_depends_on_usage: bool,
    /// Effective USD per million tokens for a single unconditional band.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub constant_token_rates: Option<ConstantTokenRates>,
    /// Preserve the exact revision-4 schedule, including the separate 12h meter.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_write_12h_tiers: Option<Vec<CacheWrite12hTier>>,
}
#[derive(Clone, Serialize)]
pub struct ConstantTokenRates {
    pub input: ExactFraction,
    pub output: ExactFraction,
    pub cache_read: Option<ExactFraction>,
    pub cache_write: Option<ExactFraction>,
    #[serde(skip)]
    cache_write_depends_on_lifetime: bool,
}
#[derive(Clone, Serialize)]
pub struct CacheWrite12hTier {
    pub up_to_input_tokens: Option<String>,
    pub input: ExactFraction,
    pub output: ExactFraction,
    pub cache_read: ExactFraction,
    pub cache_write: ExactFraction,
    pub cache_write_12h: ExactFraction,
}
/// Decimal strings avoid integer precision loss in browser JSON parsers.
#[derive(Clone, Serialize, PartialEq, Eq)]
pub struct ExactFraction {
    pub numerator: String,
    pub denominator: String,
}
#[derive(Clone, Serialize, PartialEq, Eq)]
pub struct ImageVariant {
    pub rate_basis: &'static str,
    pub endpoint: image_price::ImageEndpoint,
    pub size: String,
    pub quality: String,
    pub max_n: u32,
    pub count_basis: image_price::ImageCountBasis,
    pub usd_micros_per_image: Option<ExactFraction>,
    pub credits_per_image: Option<ExactFraction>,
    pub reservation_credits_for_one: i64,
    pub reservation_scope: &'static str,
    pub rounding: &'static str,
    pub pricing_version: u64,
}
#[derive(Clone)]
pub struct PricingSurface {
    router: Arc<crate::routing::Router>,
    routing_version: u64,
    pricing_version: u64,
    image_pricing_version: Option<u64>,
    models: Vec<PricingModel>,
}
#[derive(Clone, Serialize)]
pub struct PricingProjection {
    pub routing_version: u64,
    pub pricing_version: u64,
    pub image_pricing_version: Option<u64>,
    pub groups: Vec<String>,
    pub models: Vec<PricingModel>,
}
impl PricingSurface {
    pub fn from_gateway(gateway: &ModelGateway) -> Result<Self, PricingError> {
        let router = gateway.bridge.routing.clone();
        let doc = router
            .catalog_document()
            .map_err(|_| PricingError::Unavailable)?;
        let routing_version = doc.routing.version;
        let pricing_version = doc.pricing.version;
        let prices = PriceSnapshot::compile(doc.pricing).map_err(|_| PricingError::Unavailable)?;
        let upstreams: BTreeMap<_, _> = doc.routing.upstreams.iter().map(|u| (u.id, u)).collect();
        let enabled: BTreeSet<_> = doc
            .routing
            .groups
            .iter()
            .filter(|g| g.enabled)
            .map(|g| g.name.as_str())
            .collect();
        let mut aliases: BTreeMap<(&str, &str), Vec<&str>> = BTreeMap::new();
        for alias in &doc.routing.aliases {
            aliases
                .entry((&alias.group, &alias.model))
                .or_default()
                .push(&alias.alias);
        }
        let mut models = Vec::new();
        let as_of = chrono::Utc::now().timestamp();
        for route in doc.routing.routes.iter().filter(|r| {
            r.enabled && enabled.contains(r.group.as_str()) && r.speeds.contains(&Speed::Standard)
        }) {
            let (quote, calendar) = prices
                .quote_at(&route.model, &route.group, Speed::Standard, as_of)
                .map_err(|_| PricingError::Unavailable)?
                .ok_or(PricingError::Unavailable)?;
            let mut apis = BTreeSet::new();
            let mut upstream_budget_contract_required = false;
            for target in route
                .targets
                .iter()
                .filter(|t| t.enabled && t.weight > 0 && t.speeds.contains(&Speed::Standard))
            {
                let Some(upstream) = upstreams.get(&target.upstream_id).filter(|u| u.enabled)
                else {
                    continue;
                };
                let Ok(quote) = quote.for_target(upstream.protocol, target.payload) else {
                    continue;
                };
                let raw_model = target.raw_http_model(
                    upstream.protocol,
                    upstream.protocol,
                    doc.routing.global_model_policy.as_ref(),
                    doc.routing.channel_overrides.get(&upstream.id),
                );
                if !target.allows_client(upstream.protocol)
                    || (!target.payload.adapts(upstream.protocol, upstream.protocol)
                        && raw_model.is_none())
                {
                    continue;
                }
                if quote.tiered().is_some_and(|tariff| tariff.revision() == 4)
                    && !matches!(
                        upstream.protocol,
                        Protocol::OpenAiChat | Protocol::OpenAiResponses
                    )
                {
                    continue;
                }
                let local = crate::relay::honeypot_network::literal_ip(
                    &reqwest::Url::parse(upstream.endpoint.as_str())
                        .map_err(|_| PricingError::Unavailable)?,
                )
                .is_some_and(|ip| ip.is_loopback());
                if quote.billing_mode() == BillingMode::UpstreamCost && !local {
                    upstream_budget_contract_required = true;
                }
                let Some(secret) = gateway
                    .bridge
                    .credentials
                    .get(&(upstream.credential.id, upstream.credential.revision))
                else {
                    continue;
                };
                if u128::from(target.timeout_ms) < gateway.bridge.total_timeout.as_millis()
                    || secret.is_empty()
                {
                    continue;
                }
                if gateway
                    .bridge
                    .provider_policy
                    .validate_binding_at(
                        doc.routing.version,
                        upstream.id,
                        &target.upstream_model,
                        upstream.protocol,
                        upstream.endpoint.as_str(),
                        if matches!(
                            upstream.protocol,
                            Protocol::DeepSeekSearch | Protocol::DeepSeekFetch
                        ) {
                            0
                        } else {
                            gateway.bridge.policy.input_token_ceiling
                        },
                        if upstream.protocol.input_only()
                            || matches!(
                                upstream.protocol,
                                Protocol::DeepSeekSearch | Protocol::DeepSeekFetch
                            )
                        {
                            0
                        } else {
                            1
                        },
                    )
                    .is_err()
                {
                    continue;
                }
                if quote.billing_mode() == BillingMode::UpstreamCost
                    && (!local || target.upstream_model != route.model)
                {
                    continue;
                }
                let header = match upstream.protocol {
                    Protocol::Gemini => secret.clone(),
                    _ => format!("Bearer {secret}"),
                };
                if reqwest::header::HeaderValue::from_str(&header).is_err() {
                    continue;
                }
                if (upstream.protocol == Protocol::SystemOne || upstream.protocol.input_only())
                    && !quote.is_input_only_scalar()
                {
                    continue;
                }
                if let Some(kind) = ToolKind::from_protocol(upstream.protocol) {
                    if !PersistedToolPrice::supports_quote(kind, quote)
                        || super::tool_api::endpoint(upstream.endpoint.as_str(), kind).is_err()
                    {
                        continue;
                    }
                } else if super::routing::credit_price_with_calendar(
                    quote,
                    &route.model,
                    &route.group,
                    calendar.as_ref(),
                )
                .is_err()
                {
                    // Unsupported mixed request/token tariffs cannot invoke
                    // either the text relay or a native tool contract.
                    continue;
                }
                let api = match upstream.protocol {
                    Protocol::OpenAiChat => "openai-completions",
                    Protocol::OpenAiResponses => "openai-responses",
                    Protocol::AnthropicMessages => "anthropic-messages",
                    Protocol::Gemini => "google-generative-ai",
                    Protocol::SystemOne => "system-one",
                    Protocol::OpenAiEmbeddings => "openai-embeddings",
                    Protocol::JinaRerank => "jina-rerank",
                    Protocol::DeepSeekSearch => "deepseek-search",
                    Protocol::DeepSeekFetch => "deepseek-fetch",
                };
                apis.insert((api, raw_model));
            }
            let metadata = super::catalog::model_metadata(
                route,
                &upstreams,
                Some(&gateway.bridge.provider_policy),
                routing_version,
            )
            .map_err(|_| PricingError::Unavailable)?;
            let names = aliases.get(&(route.group.as_str(), route.model.as_str()));
            for name in
                std::iter::once(route.model.as_str()).chain(names.into_iter().flatten().copied())
            {
                let apis = apis_for_name(&apis, name);
                let tool = apis
                    .iter()
                    .any(|api| matches!(*api, "deepseek-search" | "deepseek-fetch"));
                let (token_price, upstream_cost_price) = if quote.billing_mode()
                    == BillingMode::UpstreamCost
                {
                    (None, Some(upstream_cost_price(quote)))
                } else if tool || text_request_price::TextRequestPrice::from_quote(quote).is_some()
                {
                    (Some(request_price(quote)?), None)
                } else {
                    (Some(token_price(quote, calendar.is_some())?), None)
                };
                let status = if apis.is_empty() {
                    "unavailable"
                } else if quote.billing_mode() == BillingMode::UpstreamCost
                    || (quote.billing_mode() == BillingMode::TieredDecimal
                        && !token_price
                            .as_ref()
                            .and_then(|price| price.constant_token_rates.as_ref())
                            .is_some_and(|rates| !rates.cache_write_depends_on_lifetime))
                {
                    "usage_dependent"
                } else {
                    "configured"
                };
                let unavailable_reason =
                    (status == "unavailable").then_some(if upstream_budget_contract_required {
                        UnavailableReason::UpstreamBudgetContractRequired
                    } else {
                        UnavailableReason::RoutingUnavailable
                    });
                models.push(PricingModel {
                    id: model_id(&route.group, name),
                    model: name.into(),
                    alias_for: (name != route.model).then(|| route.model.clone()),
                    upstream_model: name.into(),
                    metadata: metadata.clone(),
                    group: route.group.clone(),
                    apis,
                    billing_status: status,
                    unavailable_reason,
                    token_price,
                    upstream_cost_price,
                    image_variants: Vec::new(),
                });
            }
        }
        let image_pricing_version = if let Some(images) = gateway.image_service() {
            let (version, variants) = images.pricing_projection()?;
            for (group, model, variant) in variants {
                if !enabled.contains(group.as_str()) {
                    continue;
                }
                if let Some(existing) = models
                    .iter_mut()
                    .find(|m| m.group == group && m.model == model)
                {
                    add_image(existing, variant);
                } else {
                    let mut entry = PricingModel {
                        id: model_id(&group, &model),
                        upstream_model: model.clone(),
                        alias_for: None,
                        metadata: super::catalog::ModelMetadata::unknown(),
                        model,
                        group,
                        apis: Vec::new(),
                        billing_status: "configured",
                        unavailable_reason: None,
                        token_price: None,
                        upstream_cost_price: None,
                        image_variants: Vec::new(),
                    };
                    add_image(&mut entry, variant);
                    models.push(entry);
                }
            }
            Some(version)
        } else {
            None
        };
        if models.len() > 4096 {
            return Err(PricingError::Unavailable);
        }
        models.sort_by(|a, b| (&a.group, &a.model).cmp(&(&b.group, &b.model)));
        let result = Self {
            router,
            routing_version,
            pricing_version,
            image_pricing_version,
            models,
        };
        result.check_version()?;
        Ok(result)
    }
    pub(crate) fn check_version(&self) -> Result<(), PricingError> {
        let v = self
            .router
            .version()
            .map_err(|_| PricingError::Unavailable)?;
        if v.routing != self.routing_version || v.pricing != self.pricing_version {
            Err(PricingError::Unavailable)
        } else {
            Ok(())
        }
    }
    /// Filtering facts must be derived by the server's current read transaction.
    pub(crate) fn project(
        &self,
        groups: Option<&[String]>,
        models: Option<&[String]>,
    ) -> Result<PricingProjection, PricingError> {
        self.check_version()?;
        let selected: Vec<_> = self
            .models
            .iter()
            .filter(|m| {
                groups.is_none_or(|g| g.contains(&m.group))
                    && models.is_none_or(|names| names.contains(&m.model))
            })
            .cloned()
            .collect();
        self.finish_projection(selected)
    }
    /// None means that no authorized group is currently enabled. A model
    /// selector matches the visible name, never an alternate source of access.
    pub(crate) fn project_key(
        &self,
        groups: &[String],
        limits: Option<&[String]>,
        requested: Option<&str>,
    ) -> Result<Option<PricingProjection>, PricingError> {
        self.check_version()?;
        let allowed: BTreeSet<_> = self
            .router
            .enabled_groups(groups.to_vec())
            .map_err(|_| PricingError::Unavailable)?
            .into_iter()
            .collect();
        if allowed.is_empty() {
            return Ok(None);
        }
        let limits = limits.map(|names| names.iter().collect::<BTreeSet<_>>());
        let permitted = |name: &String| limits.as_ref().is_none_or(|set| set.contains(name));
        let selected = self
            .models
            .iter()
            .filter(|m| allowed.contains(&m.group) && requested.is_none_or(|name| name == m.model))
            .filter_map(|m| {
                let text = m.unavailable_reason.is_none()
                    && (m.token_price.is_some() || m.upstream_cost_price.is_some())
                    && permitted(m.alias_for.as_ref().unwrap_or(&m.model));
                let image = !m.image_variants.is_empty() && permitted(&m.model);
                if !text && !image {
                    return None;
                }
                let mut row = m.clone();
                if !text {
                    row.token_price = None;
                    row.upstream_cost_price = None;
                    row.billing_status = "configured";
                }
                if !image {
                    row.image_variants.clear();
                }
                Some(row)
            })
            .collect();
        self.finish_projection(selected).map(Some)
    }
    fn finish_projection(
        &self,
        selected: Vec<PricingModel>,
    ) -> Result<PricingProjection, PricingError> {
        let result = PricingProjection {
            routing_version: self.routing_version,
            pricing_version: self.pricing_version,
            image_pricing_version: self.image_pricing_version,
            groups: selected
                .iter()
                .map(|m| m.group.clone())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
            models: selected,
        };
        if serde_json::to_vec(&result)
            .map_err(|_| PricingError::Unavailable)?
            .len()
            > 2 * 1024 * 1024
        {
            return Err(PricingError::Unavailable);
        }
        self.check_version()?;
        Ok(result)
    }
}
// Raw bodies keep the requested wire model. Native tool endpoints choose a fixed model.
fn apis_for_name(apis: &BTreeSet<(&'static str, Option<&str>)>, name: &str) -> Vec<&'static str> {
    apis.iter()
        .filter_map(|&(api, raw_model)| {
            let fixed_tool = matches!(api, "deepseek-search" | "deepseek-fetch");
            (raw_model.is_none_or(|model| model == name) && (!fixed_tool || name == api))
                .then_some(api)
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn add_image(model: &mut PricingModel, variant: ImageVariant) {
    if model.billing_status == "unavailable" {
        model.billing_status = "configured";
    }
    let api = match variant.endpoint {
        image_price::ImageEndpoint::Generations => "openai-images-generations",
        image_price::ImageEndpoint::Edits => "openai-images-edits",
    };
    if !model.apis.contains(&api) {
        model.apis.push(api)
    }
    if !model.image_variants.contains(&variant) {
        model.image_variants.push(variant)
    }
}
fn model_id(group: &str, model: &str) -> String {
    format!(
        "lmm:{}:{}",
        URL_SAFE_NO_PAD.encode(group.as_bytes()),
        URL_SAFE_NO_PAD.encode(model.as_bytes())
    )
}
fn decimal(value: u128, scale: u32) -> Result<Number, PricingError> {
    let divisor = 10_u128.pow(scale);
    let whole = value / divisor;
    let tail = value % divisor;
    let text = if tail == 0 {
        whole.to_string()
    } else {
        format!(
            "{whole}.{}",
            format!("{tail:0width$}", width = scale as usize).trim_end_matches('0')
        )
    };
    text.parse().map_err(|_| PricingError::Unavailable)
}
fn token_price(quote: PriceQuote, calendar: bool) -> Result<TokenPrice, PricingError> {
    let (g, s) = quote.multipliers_ppm();
    let known = quote.billing_mode() == BillingMode::Tokens && quote.tiered().is_none();
    let rate = |v: u64| {
        if known {
            decimal(u128::from(v) * u128::from(g) * u128::from(s), 18).map(Some)
        } else {
            Ok(None)
        }
    };
    let r = quote.rates();
    Ok(TokenPrice {
        currency: "USD",
        unit: "million_tokens",
        rate_basis: "base_group_rate",
        group_multiplier: decimal(u128::from(g), 6)?,
        input: rate(r.input)?,
        output: rate(r.output)?,
        cache_read: rate(r.cache_read)?,
        cache_write: None,
        request: None,
        final_cost_depends_on_usage: true,
        constant_token_rates: constant_token_rates(quote, calendar)?,
        cache_write_12h_tiers: cache_write_12h_tiers(quote)?,
    })
}

fn request_price(quote: PriceQuote) -> Result<TokenPrice, PricingError> {
    let (group, speed) = quote.multipliers_ppm();
    Ok(TokenPrice {
        currency: "USD",
        unit: "successful_requests",
        rate_basis: "base_group_rate",
        group_multiplier: decimal(u128::from(group), 6)?,
        input: None,
        output: None,
        cache_read: None,
        cache_write: None,
        request: Some(decimal(
            u128::from(quote.rates().request) * u128::from(group) * u128::from(speed),
            18,
        )?),
        final_cost_depends_on_usage: true,
        constant_token_rates: None,
        cache_write_12h_tiers: None,
    })
}

fn scaled_rate(
    value: crate::routing::DecimalRate,
    (group, speed): (u32, u32),
) -> Result<ExactFraction, PricingError> {
    use num_bigint::BigUint;
    use num_rational::Ratio;
    if value.denominator == 0 {
        return Err(PricingError::Unavailable);
    }
    let fraction = Ratio::new(
        BigUint::from(value.numerator) * BigUint::from(group) * BigUint::from(speed),
        BigUint::from(value.denominator) * BigUint::from(1_000_000_000_000_u64),
    );
    Ok(ExactFraction {
        numerator: fraction.numer().to_string(),
        denominator: fraction.denom().to_string(),
    })
}

fn constant_token_rates(
    quote: PriceQuote,
    calendar: bool,
) -> Result<Option<ConstantTokenRates>, PricingError> {
    let Some(compiled) = quote.tariff_template_for_display().filter(|_| !calendar) else {
        return Ok(None);
    };
    let tariff = compiled.tariff();
    let [tier] = tariff.tiers.as_slice() else {
        return Ok(None);
    };
    if tier.up_to_input_tokens.is_some() {
        return Ok(None);
    }
    let rates = tier.rates;
    // A single cache-write headline must hold for every measured lifetime.
    let same_write = |other: crate::routing::DecimalRate| {
        u128::from(other.numerator) * u128::from(rates.cache_write.denominator)
            == u128::from(rates.cache_write.numerator) * u128::from(other.denominator)
    };
    // Revision 2 charges the one-hour Anthropic subset at zero when that rate is omitted.
    let one_hour_differs = match rates.cache_write_1h {
        Some(other) => !same_write(other),
        None => tariff.revision == 2 && rates.cache_write.numerator != 0,
    };
    let multipliers = quote.multipliers_ppm();
    let cache_write_depends_on_lifetime = multipliers.0 != 0
        && (one_hour_differs
            || rates
                .cache_write_12h
                .is_some_and(|other| !same_write(other)));
    let scale = |rate| scaled_rate(rate, multipliers);
    Ok(Some(ConstantTokenRates {
        input: scale(rates.input)?,
        output: scale(rates.output)?,
        cache_read: tariff
            .uses_cache_read
            .then(|| scale(rates.cache_read))
            .transpose()?,
        cache_write: (tariff.uses_cache_write && !cache_write_depends_on_lifetime)
            .then(|| scale(rates.cache_write))
            .transpose()?,
        cache_write_depends_on_lifetime,
    }))
}

fn cache_write_12h_tiers(
    quote: PriceQuote,
) -> Result<Option<Vec<CacheWrite12hTier>>, PricingError> {
    let Some(tariff) = quote.tiered().filter(|tariff| tariff.revision() == 4) else {
        return Ok(None);
    };
    let rate = |value| scaled_rate(value, quote.multipliers_ppm());
    tariff
        .tariff()
        .tiers
        .into_iter()
        .map(|tier| {
            Ok(CacheWrite12hTier {
                up_to_input_tokens: tier.up_to_input_tokens.map(|bound| bound.to_string()),
                input: rate(tier.rates.input)?,
                output: rate(tier.rates.output)?,
                cache_read: rate(tier.rates.cache_read)?,
                cache_write: rate(tier.rates.cache_write)?,
                cache_write_12h: rate(
                    tier.rates
                        .cache_write_12h
                        .ok_or(PricingError::Unavailable)?,
                )?,
            })
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

fn upstream_cost_price(quote: PriceQuote) -> UpstreamCostPrice {
    UpstreamCostPrice {
        currency: "USD",
        cost_source: "usage.cost",
        credits_per_usd: crate::billing::CREDITS_PER_USD,
        rounding: "ceil_total_credits",
        rate_basis: "base_group_rate",
        multiplier: ExactFraction {
            numerator: quote.multipliers_ppm().0.to_string(),
            denominator: "1000000".into(),
        },
    }
}

pub(crate) fn image_variant(
    rule: &image_price::ImagePriceRule,
    quote: &image_price::ImageQuote,
) -> Result<ImageVariant, PricingError> {
    if matches!(
        &rule.count_basis,
        image_price::ImageCountBasis::NativeTokens(_)
            | image_price::ImageCountBasis::LegacyTokenRatio(_)
    ) {
        return Ok(ImageVariant {
            rate_basis: "base_group_rate",
            endpoint: rule.endpoint,
            size: rule.size.clone(),
            quality: rule.quality.clone(),
            max_n: rule.max_n,
            count_basis: rule.count_basis.clone(),
            usd_micros_per_image: None,
            credits_per_image: None,
            reservation_credits_for_one: quote.reservation_credits().into(),
            reservation_scope: "per_operation",
            rounding: "half_up_total_credits_positive_minimum",
            pricing_version: quote.revision(),
        });
    }
    let n = u128::from(rule.usd_micros_per_image.numerator)
        .checked_mul(u128::from(rule.group_multiplier.numerator))
        .ok_or(PricingError::Unavailable)?;
    let d = u128::from(rule.usd_micros_per_image.denominator)
        .checked_mul(u128::from(rule.group_multiplier.denominator))
        .ok_or(PricingError::Unavailable)?;
    let credits_n = n
        .checked_mul(crate::billing::CREDITS_PER_USD as u128)
        .ok_or(PricingError::Unavailable)?;
    let credits_d = d.checked_mul(1_000_000).ok_or(PricingError::Unavailable)?;
    Ok(ImageVariant {
        rate_basis: "base_group_rate",
        endpoint: rule.endpoint,
        size: rule.size.clone(),
        quality: rule.quality.clone(),
        max_n: rule.max_n,
        count_basis: rule.count_basis.clone(),
        usd_micros_per_image: Some(ExactFraction {
            numerator: n.to_string(),
            denominator: d.to_string(),
        }),
        credits_per_image: Some(ExactFraction {
            numerator: credits_n.to_string(),
            denominator: credits_d.to_string(),
        }),
        reservation_credits_for_one: quote.reservation_credits().into(),
        reservation_scope: "per_image",
        rounding: "ceil_total_credits",
        pricing_version: quote.revision(),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::routing::*;
    use std::time::Duration;
    pub(crate) fn gateway(pool: sqlx::PgPool) -> ModelGateway {
        let mut upstreams = Vec::new();
        let mut routes = Vec::new();
        let mut rules = Vec::new();
        for (index, (name, protocol)) in [
            ("model", Protocol::OpenAiChat),
            ("responses", Protocol::OpenAiResponses),
            ("claude", Protocol::AnthropicMessages),
            ("gemini", Protocol::Gemini),
            ("jev", Protocol::SystemOne),
        ]
        .into_iter()
        .enumerate()
        {
            let id = index as u64 + 1;
            upstreams.push(UpstreamConfig {
                id,
                endpoint: Endpoint::local_loopback("http://127.0.0.1:9/v1".into()).unwrap(),
                protocol,
                credential: CredentialRef { id: 1, revision: 1 },
                enabled: true,
            });
            routes.push(ModelRoute {
                id,
                model: name.into(),
                group: "allowed".into(),
                enabled: true,
                speeds: vec![Speed::Standard],
                targets: vec![RouteTarget {
                    id,
                    upstream_id: id,
                    upstream_model: format!("provider-{name}"),
                    enabled: true,
                    priority: 0,
                    weight: 1,
                    speeds: vec![Speed::Standard],
                    client_protocols: None,
                    payload: PayloadPolicy::Adapt,
                    timeout_ms: 5000,
                }],
                failover: FailoverPolicy::default(),
            });
            rules.push(PriceRule {
                rounding: None,
                billing_mode: BillingMode::Tokens,
                tiered: None,
                id,
                model: name.into(),
                group: "allowed".into(),
                speed: Speed::Standard,
                rates: TokenRates {
                    input: 2_000_000,
                    output: if protocol == Protocol::SystemOne {
                        0
                    } else {
                        4_000_000
                    },
                    cache_read: 0,
                    cache_write: 0,
                    request: 0,
                },
                group_multiplier_ppm: 1_250_000,
                speed_multiplier_ppm: 1_000_000,
            });
        }
        let mut private = routes[0].clone();
        private.id = 99;
        private.group = "private".into();
        private.targets[0].id = 99;
        routes.push(private);
        let mut rate = rules[0].clone();
        rate.id = 99;
        rate.group = "private".into();
        rate.group_multiplier_ppm = 2_000_000;
        rules.push(rate);
        let routing = RoutingConfig {
            channel_overrides: Default::default(),
            global_model_policy: None,
            channel_affinity: None,
            routing_reliability: None,
            version: 9,
            groups: vec![
                ModelGroup {
                    name: "allowed".into(),
                    enabled: true,
                },
                ModelGroup {
                    name: "private".into(),
                    enabled: true,
                },
            ],
            upstreams,
            routes,
            aliases: vec![ModelAlias {
                alias: "friendly".into(),
                model: "model".into(),
                group: "allowed".into(),
            }],
        };
        let router = Arc::new(
            Router::new(
                routing,
                Arc::new(PriceSnapshot::compile(PriceConfig { version: 11, rules }).unwrap()),
            )
            .unwrap(),
        );
        let limits = crate::relay::Limits {
            total_timeout: Duration::from_secs(1),
            hook_timeout: Duration::from_millis(100),
            ..Default::default()
        };
        ModelGateway::new(
            pool,
            router,
            vec![super::super::UpstreamCredential {
                reference: CredentialRef { id: 1, revision: 1 },
                secret: "synthetic-pricing-private-provider-credential".into(),
            }],
            BTreeMap::new(),
            limits,
            super::super::ChargePolicy {
                input_token_ceiling: 65536,
                lease_seconds: 10,
            },
        )
        .unwrap()
    }
    pub(crate) fn upstream_cost_gateway(pool: sqlx::PgPool, external: bool) -> ModelGateway {
        let initial = gateway(pool.clone());
        let mut doc = initial.bridge.routing.catalog_document().unwrap();
        let source_route = doc.routing.routes[0].clone();
        let source_price = doc.pricing.rules[0].clone();
        doc.routing.upstreams.truncate(1);
        if external {
            doc.routing.upstreams[0].endpoint =
                Endpoint::try_from("https://private-cost-provider.invalid/v1".to_owned()).unwrap();
        }
        doc.routing.routes.clear();
        doc.pricing.rules.clear();
        let names = [
            "nvidia/switchyard",
            "openrouter/auto-beta",
            "openrouter/fusion",
            "typesafe/jev-router",
        ];
        for (index, name) in names.into_iter().chain(["openrouter/fusion"]).enumerate() {
            let id = index as u64 + 1;
            let group = if index == 4 { "private" } else { "allowed" };
            let mut route = source_route.clone();
            route.id = id;
            route.model = name.into();
            route.group = group.into();
            route.targets[0].id = id;
            route.targets[0].upstream_model = name.into();
            doc.routing.routes.push(route);
            let mut price = source_price.clone();
            price.id = id;
            price.model = name.into();
            price.group = group.into();
            price.billing_mode = BillingMode::UpstreamCost;
            price.rates = TokenRates {
                input: 0,
                output: 0,
                cache_read: 0,
                cache_write: 0,
                request: 0,
            };
            price.group_multiplier_ppm = if group == "private" {
                2_000_000
            } else {
                1_250_000
            };
            doc.pricing.rules.push(price);
        }
        doc.routing.aliases = vec![ModelAlias {
            alias: "friendly-router".into(),
            model: "openrouter/fusion".into(),
            group: "allowed".into(),
        }];
        let contexts = if external {
            names
                .into_iter()
                .map(|name| super::super::ExternalModelContext {
                    metadata: None,
                    responses_compaction: false,
                    responses_continuity: None,
                    pre_acceptance_rejection_statuses: Vec::new(),
                    grounding: None,

                    upstream_id: 1,
                    upstream_model: name.into(),
                    protocol: Protocol::OpenAiChat,
                    endpoint: doc.routing.upstreams[0].endpoint.as_str().into(),
                    max_input_tokens: 65536,
                    max_output_tokens: 1000,
                    enforces_output_token_limit: None,
                    contract_revision: "synthetic-context-without-supplier-budget".into(),
                    missing_cached_tokens_is_zero: true,
                    reservation: Default::default(),
                    missing_cache_creation_tokens_is_zero: false,
                })
                .collect()
        } else {
            Vec::new()
        };
        let policy = super::super::ProviderPolicy::new(contexts, 65536).unwrap();
        let router = Arc::new(
            Router::new(
                doc.routing,
                Arc::new(PriceSnapshot::compile(doc.pricing).unwrap()),
            )
            .unwrap(),
        );
        ModelGateway::new_with_provider_policy(
            pool,
            router,
            vec![super::super::UpstreamCredential {
                reference: CredentialRef { id: 1, revision: 1 },
                secret: "synthetic-upstream-cost-private-credential".into(),
            }],
            BTreeMap::new(),
            initial.limits.clone(),
            initial.bridge.policy,
            policy,
        )
        .unwrap()
    }
    #[tokio::test]
    async fn pricing_raw_http_matches_wire_name_protocol_and_parameter_policy() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://unused:unused@127.0.0.1:9/unused")
            .unwrap();
        let gateway = gateway(pool);
        let router = &gateway.bridge.routing;
        for (enabled, wire_name, patch_body, allow_chat, canonical_ok, alias_ok) in [
            (true, "model", false, true, true, false),
            (true, "friendly", false, true, false, true),
            (false, "model", false, true, false, false),
            (true, "model", true, true, false, false),
            (true, "model", false, false, false, false),
        ] {
            let previous = router.version().unwrap();
            let mut document = router.catalog_document().unwrap();
            document.routing.version += 1;
            document.routing.global_model_policy = Some(model_policy::GlobalModelPolicy {
                pass_through_request_enabled: enabled,
                honor_request_service_tier: false,
                thinking_model_blacklist: vec![],
                chat_completions_to_responses_policy: Default::default(),
                ping_interval_enabled: false,
                ping_interval_seconds: 10,
            });
            let overrides = document.routing.channel_overrides.entry(1).or_default();
            overrides
                .headers
                .insert("user-agent".into(), "test-client".into());
            overrides.parameters.clear();
            if patch_body {
                overrides.parameters.insert("temperature".into(), 1.into());
            }
            for route in document
                .routing
                .routes
                .iter_mut()
                .filter(|r| r.group == "allowed")
            {
                let target = &mut route.targets[0];
                target.payload = PayloadPolicy::Passthrough;
                if route.model == "model" {
                    target.upstream_model = wire_name.into();
                    target.client_protocols = Some(vec![if allow_chat {
                        Protocol::OpenAiChat
                    } else {
                        Protocol::OpenAiResponses
                    }]);
                } else {
                    target.upstream_model = route.model.clone();
                }
            }
            router
                .publish(
                    previous,
                    document.routing,
                    Arc::new(PriceSnapshot::compile(document.pricing).unwrap()),
                )
                .unwrap();
            let surface = PricingSurface::from_gateway(&gateway).unwrap();
            let view = surface.project(None, None).unwrap();
            let groups = ["allowed".to_owned()];
            let canonical = ["model".to_owned()];
            let alias = ["friendly".to_owned()];
            let prices = surface
                .project_key(&groups, Some(&canonical), None)
                .unwrap()
                .unwrap();
            assert_eq!(
                prices.models.iter().any(|m| m.model == "model"),
                canonical_ok
            );
            assert_eq!(
                prices.models.iter().any(|m| m.model == "friendly"),
                alias_ok
            );
            assert!(
                surface
                    .project_key(&groups, Some(&alias), Some("friendly"))
                    .unwrap()
                    .unwrap()
                    .models
                    .is_empty()
            );
            assert!(
                surface
                    .project_key(&["missing".into()], None, None)
                    .unwrap()
                    .is_none()
            );
            for (name, label, expected) in [
                ("model", "openai-completions", canonical_ok),
                ("friendly", "openai-completions", alias_ok),
                ("responses", "openai-responses", enabled),
                ("claude", "anthropic-messages", enabled),
                ("gemini", "google-generative-ai", enabled),
                ("jev", "system-one", false),
            ] {
                let row = view
                    .models
                    .iter()
                    .find(|m| m.group == "allowed" && m.model == name)
                    .unwrap();
                assert_eq!(row.apis.contains(&label), expected, "{name}");
                assert_eq!(row.billing_status == "configured", expected, "{name}");
            }
        }
    }

    #[tokio::test]
    async fn pricing_upstream_cost_descriptor_keeps_external_budget_gate_and_exact_group_basis() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://unused:unused@127.0.0.1:9/unused")
            .unwrap();
        for external in [false, true] {
            let gateway = upstream_cost_gateway(pool.clone(), external);
            let surface = PricingSurface::from_gateway(&gateway).unwrap();
            let public = surface.project(None, None).unwrap();
            let wire = serde_json::to_value(&public).unwrap();
            assert_eq!(public.models.len(), 6);
            for model in &public.models {
                assert!(model.token_price.is_none());
                let price = model.upstream_cost_price.as_ref().unwrap();
                assert_eq!(price.currency, "USD");
                assert_eq!(price.cost_source, "usage.cost");
                assert_eq!(price.credits_per_usd, 500_000);
                assert_eq!(price.rounding, "ceil_total_credits");
                assert_eq!(price.rate_basis, "base_group_rate");
                assert_eq!(price.multiplier.denominator, "1000000");
                assert_eq!(
                    price.multiplier.numerator,
                    if model.group == "private" {
                        "2000000"
                    } else {
                        "1250000"
                    }
                );
                if external {
                    assert_eq!(model.billing_status, "unavailable");
                    assert_eq!(
                        model.unavailable_reason,
                        Some(UnavailableReason::UpstreamBudgetContractRequired)
                    );
                    assert!(model.apis.is_empty());
                } else {
                    assert_eq!(model.billing_status, "usage_dependent");
                    assert!(model.unavailable_reason.is_none());
                    assert_eq!(model.apis, ["openai-completions"]);
                }
            }
            let encoded = wire.to_string();
            for private in [
                "private-credential",
                "127.0.0.1",
                "private-cost-provider",
                "synthetic-context",
            ] {
                assert!(!encoded.contains(private));
            }
            let allowed = surface.project(Some(&["allowed".into()]), None).unwrap();
            assert_eq!(allowed.models.len(), 5);
            assert!(allowed.models.iter().all(|m| m.group == "allowed"));
            let alias = surface
                .project(Some(&["allowed".into()]), Some(&["friendly-router".into()]))
                .unwrap();
            assert_eq!(alias.models.len(), 1);
            assert_eq!(alias.models[0].model, "friendly-router");
            assert_eq!(
                serde_json::to_value(&alias.models[0].upstream_cost_price).unwrap(),
                wire["models"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|m| m["model"] == "openrouter/fusion" && m["group"] == "allowed")
                    .unwrap()["upstream_cost_price"]
            );
        }
    }
    #[tokio::test]
    async fn pricing_safe_projection_retains_effective_group_rates_and_native_protocols() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://unused:unused@127.0.0.1:9/unused")
            .unwrap();
        let gateway = gateway(pool);
        let surface = PricingSurface::from_gateway(&gateway).unwrap();
        let public = surface.project(None, None).unwrap();
        let wire = serde_json::to_value(&public).unwrap();
        let allowed = public
            .models
            .iter()
            .find(|m| m.model == "model" && m.group == "allowed")
            .unwrap();
        assert_eq!(
            allowed
                .token_price
                .as_ref()
                .unwrap()
                .input
                .as_ref()
                .unwrap()
                .to_string(),
            "2.5"
        );
        let private = public
            .models
            .iter()
            .find(|m| m.model == "model" && m.group == "private")
            .unwrap();
        assert_eq!(
            private
                .token_price
                .as_ref()
                .unwrap()
                .input
                .as_ref()
                .unwrap()
                .to_string(),
            "4"
        );
        assert!(
            public
                .models
                .iter()
                .any(|m| m.apis.contains(&"anthropic-messages"))
        );
        assert!(
            public
                .models
                .iter()
                .any(|m| m.apis.contains(&"google-generative-ai"))
        );
        assert_eq!(
            public
                .models
                .iter()
                .find(|m| m.model == "jev")
                .unwrap()
                .apis,
            ["system-one"]
        );
        assert!(
            wire.to_string()
                .find("synthetic-pricing-private-provider-credential")
                .is_none()
        );
        assert!(!wire.to_string().contains("127.0.0.1"));
        assert!(!wire.to_string().contains("provider-model"));
        let own = surface
            .project(Some(&["allowed".into()]), Some(&["friendly".into()]))
            .unwrap();
        assert_eq!(own.models.len(), 1);
        assert_eq!(own.models[0].model, "friendly");
        assert!(surface.project(Some(&[]), None).unwrap().models.is_empty());
    }
    #[tokio::test]
    async fn pricing_single_unconditional_tier_uses_the_standard_group_quote() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://unused:unused@127.0.0.1:9/unused")
            .unwrap();
        let initial = gateway(pool.clone());
        let mut doc = initial.bridge.routing.catalog_document().unwrap();
        let rule = doc.pricing.rules.iter_mut().find(|r| r.id == 1).unwrap();
        let rate = |numerator, denominator| DecimalRate {
            numerator,
            denominator,
        };
        rule.billing_mode = BillingMode::TieredDecimal;
        rule.group_multiplier_ppm = 1_250_000;
        rule.speed_multiplier_ppm = 1_000_000;
        rule.rates = TokenRates {
            input: 0,
            output: 0,
            cache_read: 0,
            cache_write: 0,
            request: 0,
        };
        rule.tiered = Some(TieredTariff {
            revision: 1,
            source_digest: "23".repeat(32),
            uses_cache_read: true,
            uses_cache_write: false,
            uses_cache_write_1h: false,
            uses_cache_write_12h: false,
            calendar: None,
            tiers: vec![TokenTier {
                up_to_input_tokens: None,
                rates: TieredRates {
                    input: rate(1, 2_500_000),
                    output: rate(6, 5),
                    cache_read: rate(0, 1),
                    cache_write: rate(0, 1),
                    cache_write_1h: None,
                    cache_write_12h: None,
                },
            }],
        });
        let prices = PriceSnapshot::compile(doc.pricing).unwrap();
        let quote = prices.quote("model", "allowed", Speed::Standard).unwrap();
        assert!(constant_token_rates(quote, true).unwrap().is_none());
        let gateway = ModelGateway::new(
            pool,
            Arc::new(Router::new(doc.routing, Arc::new(prices)).unwrap()),
            vec![super::super::UpstreamCredential {
                reference: CredentialRef { id: 1, revision: 1 },
                secret: "synthetic-tiered-pricing-credential".into(),
            }],
            BTreeMap::new(),
            initial.limits.clone(),
            initial.bridge.policy,
        )
        .unwrap();
        let surface = PricingSurface::from_gateway(&gateway).unwrap();
        for id in ["model", "friendly"] {
            let public = surface
                .project(Some(&["allowed".into()]), Some(&[id.into()]))
                .unwrap();
            assert_eq!(public.models.len(), 1);
            assert_eq!(public.models[0].billing_status, "configured");
            let price = public.models[0].token_price.as_ref().unwrap();
            let fixed = serde_json::to_value(price.constant_token_rates.as_ref().unwrap()).unwrap();
            assert_eq!(
                fixed,
                serde_json::json!({
                    "input":{"numerator":"1","denominator":"2000000"},
                    "output":{"numerator":"3","denominator":"2"},
                    "cache_read":{"numerator":"0","denominator":"1"}, "cache_write":null
                })
            );
        }
    }

    #[tokio::test]
    async fn pricing_tiered_decimal_projection_never_displays_placeholder_zero_as_free() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://unused:unused@127.0.0.1:9/unused")
            .unwrap();
        let initial = gateway(pool.clone());
        let mut doc = initial.bridge.routing.catalog_document().unwrap();
        let rate = |numerator, denominator| DecimalRate {
            numerator,
            denominator,
        };
        // Same actual validated tariff as tests/tiered_token_billing.rs.
        let rule = doc.pricing.rules.iter_mut().find(|r| r.id == 1).unwrap();
        rule.billing_mode = BillingMode::TieredDecimal;
        rule.rates = TokenRates {
            input: 0,
            output: 0,
            cache_read: 0,
            cache_write: 0,
            request: 0,
        };
        rule.tiered = Some(TieredTariff {
            calendar: None,
            revision: 1,
            source_digest: "23".repeat(32),
            uses_cache_read: true,
            uses_cache_write: false,
            uses_cache_write_1h: false,
            uses_cache_write_12h: false,
            tiers: vec![
                TokenTier {
                    up_to_input_tokens: Some(9),
                    rates: TieredRates {
                        input: rate(5, 4),
                        output: rate(10, 1),
                        cache_read: rate(1, 8),
                        cache_write: rate(0, 1),
                        cache_write_1h: None,
                        cache_write_12h: None,
                    },
                },
                TokenTier {
                    up_to_input_tokens: None,
                    rates: TieredRates {
                        input: rate(5, 2),
                        output: rate(15, 1),
                        cache_read: rate(1, 4),
                        cache_write: rate(0, 1),
                        cache_write_1h: None,
                        cache_write_12h: None,
                    },
                },
            ],
        });
        let router = Arc::new(
            Router::new(
                doc.routing,
                Arc::new(PriceSnapshot::compile(doc.pricing).unwrap()),
            )
            .unwrap(),
        );
        let gateway = ModelGateway::new(
            pool,
            router,
            vec![super::super::UpstreamCredential {
                reference: CredentialRef { id: 1, revision: 1 },
                secret: "synthetic-tiered-pricing-credential".into(),
            }],
            BTreeMap::new(),
            initial.limits.clone(),
            initial.bridge.policy,
        )
        .unwrap();
        let public = PricingSurface::from_gateway(&gateway)
            .unwrap()
            .project(None, None)
            .unwrap();
        for model in public
            .models
            .iter()
            .filter(|m| m.group == "allowed" && matches!(m.model.as_str(), "model" | "friendly"))
        {
            assert_eq!(model.billing_status, "usage_dependent");
            assert_eq!(model.apis, ["openai-completions"]);
            let price = model.token_price.as_ref().unwrap();
            assert!(price.input.is_none());
            assert!(price.output.is_none());
            assert!(price.cache_read.is_none());
            assert!(price.cache_write.is_none());
            assert!(price.request.is_none());
            assert!(price.final_cost_depends_on_usage);
        }
        assert_eq!(
            public
                .models
                .iter()
                .filter(|m| {
                    m.group == "allowed" && matches!(m.model.as_str(), "model" | "friendly")
                })
                .count(),
            2
        );
    }
    #[tokio::test]
    async fn pricing_systemone_scalar_decimal_is_visible_but_not_a_free_placeholder() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://unused:unused@127.0.0.1:9/unused")
            .unwrap();
        let initial = gateway(pool.clone());
        let mut doc = initial.bridge.routing.catalog_document().unwrap();
        let rule = doc
            .pricing
            .rules
            .iter_mut()
            .find(|r| r.model == "jev")
            .unwrap();
        rule.billing_mode = BillingMode::TieredDecimal;
        rule.group_multiplier_ppm = 1_000_000;
        rule.speed_multiplier_ppm = 1_000_000;
        rule.rates = TokenRates {
            input: 0,
            output: 0,
            cache_read: 0,
            cache_write: 0,
            request: 0,
        };
        rule.tiered = Some(serde_json::from_value(serde_json::json!({
            "revision":1,"source_digest":"af0d4b7d188d58f20f9eb13cef18353659ca208151824014795189b70dc0afd7",
            "uses_cache_read":false,"uses_cache_write":false,
            "tiers":[{"rates":{"input":{"numerator":21,"denominator":500},"output":{"numerator":0,"denominator":1},"cache_read":{"numerator":0,"denominator":1},"cache_write":{"numerator":0,"denominator":1}}}]
        })).unwrap());
        for accepted in [true, false] {
            let mut prices = doc.pricing.clone();
            if !accepted {
                prices
                    .rules
                    .iter_mut()
                    .find(|r| r.model == "jev")
                    .unwrap()
                    .tiered
                    .as_mut()
                    .unwrap()
                    .tiers[0]
                    .rates
                    .output
                    .numerator = 1;
            }
            let router = Arc::new(
                Router::new(
                    doc.routing.clone(),
                    Arc::new(PriceSnapshot::compile(prices).unwrap()),
                )
                .unwrap(),
            );
            let gateway = ModelGateway::new(
                pool.clone(),
                router,
                vec![super::super::UpstreamCredential {
                    reference: CredentialRef { id: 1, revision: 1 },
                    secret: "synthetic-decimal-projection".into(),
                }],
                BTreeMap::new(),
                initial.limits.clone(),
                initial.bridge.policy,
            )
            .unwrap();
            let projection = PricingSurface::from_gateway(&gateway)
                .unwrap()
                .project(None, None)
                .unwrap();
            let jev = projection.models.iter().find(|m| m.model == "jev").unwrap();
            if accepted {
                assert_eq!(jev.billing_status, "configured");
                assert_eq!(jev.apis, ["system-one"]);
                let fixed = jev
                    .token_price
                    .as_ref()
                    .and_then(|price| price.constant_token_rates.as_ref())
                    .expect("the single unconditional System One input price is known");
                assert_eq!(fixed.input.numerator, "21");
                assert_eq!(fixed.input.denominator, "500");
                assert_eq!(fixed.output.numerator, "0");
                assert!(fixed.cache_read.is_none());
                assert!(fixed.cache_write.is_none());
            } else {
                assert_eq!(jev.billing_status, "unavailable");
                assert!(jev.apis.is_empty());
            }
            let rates = jev.token_price.as_ref().unwrap();
            assert!(
                rates.input.is_none()
                    && rates.output.is_none()
                    && rates.cache_read.is_none()
                    && rates.cache_write.is_none()
                    && rates.request.is_none()
            );
        }
    }
    #[tokio::test]
    async fn pricing_external_context_and_release_freshness_are_real_boundaries() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://unused:unused@127.0.0.1:9/unused")
            .unwrap();
        let initial = gateway(pool.clone());
        let mut doc = initial.bridge.routing.catalog_document().unwrap();
        for upstream in &mut doc.routing.upstreams {
            upstream.endpoint =
                Endpoint::try_from("https://private-provider.invalid/v1".to_owned()).unwrap();
        }
        let router = Arc::new(
            Router::new(
                doc.routing.clone(),
                Arc::new(PriceSnapshot::compile(doc.pricing.clone()).unwrap()),
            )
            .unwrap(),
        );
        let credentials = || {
            vec![super::super::UpstreamCredential {
                reference: CredentialRef { id: 1, revision: 1 },
                secret: "synthetic-private-price-credential".into(),
            }]
        };
        let without = ModelGateway::new(
            pool.clone(),
            router.clone(),
            credentials(),
            BTreeMap::new(),
            initial.limits.clone(),
            initial.bridge.policy,
        )
        .unwrap();
        assert!(
            PricingSurface::from_gateway(&without)
                .unwrap()
                .project(None, None)
                .unwrap()
                .models
                .iter()
                .all(|m| m.billing_status == "unavailable" && m.apis.is_empty())
        );
        let contexts = doc
            .routing
            .upstreams
            .iter()
            .map(|upstream| {
                let target = doc
                    .routing
                    .routes
                    .iter()
                    .flat_map(|r| r.targets.iter())
                    .find(|t| t.upstream_id == upstream.id)
                    .unwrap();
                super::super::ExternalModelContext {
                    metadata: None,
                    responses_compaction: false,
                    responses_continuity: None,
                    pre_acceptance_rejection_statuses: Vec::new(),
                    grounding: None,

                    reservation: Default::default(),
                    missing_cache_creation_tokens_is_zero: false,
                    upstream_id: upstream.id,
                    upstream_model: target.upstream_model.clone(),
                    protocol: upstream.protocol,
                    endpoint: upstream.endpoint.as_str().into(),
                    max_input_tokens: 65536,
                    max_output_tokens: 1000,
                    enforces_output_token_limit: None,
                    contract_revision: "synthetic-only".into(),
                    missing_cached_tokens_is_zero: true,
                }
            })
            .collect();
        let policy = super::super::ProviderPolicy::new(contexts, 65536).unwrap();
        let configured = ModelGateway::new_with_provider_policy(
            pool,
            router.clone(),
            credentials(),
            BTreeMap::new(),
            initial.limits.clone(),
            initial.bridge.policy,
            policy,
        )
        .unwrap();
        let surface = PricingSurface::from_gateway(&configured).unwrap();
        let projected = surface.project(None, None).unwrap();
        assert!(
            projected
                .models
                .iter()
                .all(|m| m.billing_status == "configured")
        );
        let wire = serde_json::to_string(&projected).unwrap();
        assert!(!wire.contains("private-provider"));
        assert!(!wire.contains("private-price-credential"));
        doc.routing.version += 1;
        doc.pricing.version += 1;
        router
            .publish(
                crate::routing::ReleaseVersion {
                    routing: 9,
                    pricing: 11,
                },
                doc.routing,
                Arc::new(PriceSnapshot::compile(doc.pricing).unwrap()),
            )
            .unwrap();
        assert!(surface.project(None, None).is_err());
    }

    #[tokio::test]
    async fn pricing_image_surface_uses_actual_unique_provider_tariffs() {
        use super::super::image_execution::{ImageService, ProviderSpec};
        use image_price::*;
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://unused:unused@127.0.0.1:9/unused")
            .unwrap();
        let gateway = gateway(pool.clone());
        let rule = ImagePriceRule {
            upstream_id: 11,
            vendor: "private-vendor".into(),
            billing_group: "allowed".into(),
            upstream_model: "private-paint-provider".into(),
            semantic_model: "dall-e-2".into(),
            endpoint: ImageEndpoint::Generations,
            size: "256x256".into(),
            quality: "standard".into(),
            usd_micros_per_image: ExactRatio {
                numerator: 3,
                denominator: 2,
            },
            group_multiplier: ExactRatio {
                numerator: 5,
                denominator: 4,
            },
            max_n: 4,
            count_basis: ImageCountBasis::Requested,
            max_budget: crate::billing::Credits::try_from(100).unwrap(),
            source_revision: "private-tariff".into(),
        };
        let mut edit = rule.clone();
        edit.endpoint = ImageEndpoint::Edits;
        let provider = ProviderSpec {
            upstream_id: 11,
            vendor: rule.vendor.clone(),
            upstream_model: rule.upstream_model.clone(),
            base_url: "http://127.0.0.1:9/v1".into(),
            secret: "synthetic-image-price-credential".into(),
            local_http: true,
            response_format: Default::default(),
        };
        let images = ImageService::new(
            pool.clone(),
            gateway.bridge.charging.clone(),
            ImagePriceConfig {
                revision: 23,
                rules: vec![rule.clone(), edit],
            },
            vec![provider],
            &gateway.limits,
        )
        .unwrap();
        let gateway = gateway.with_image_service(images);
        let surface = PricingSurface::from_gateway(&gateway).unwrap();
        let view = surface.project(Some(&["allowed".into()]), None).unwrap();
        let image = view.models.iter().find(|m| m.model == "dall-e-2").unwrap();
        assert!(image.token_price.is_none());
        assert_eq!(image.image_variants.len(), 2);
        assert!(image.apis.contains(&"openai-images-edits"));
        assert!(image.apis.contains(&"openai-images-generations"));
        assert_eq!(view.image_pricing_version, Some(23));
        let wire = serde_json::to_string(image).unwrap();
        assert!(!wire.contains("private-paint"));
        assert!(!wire.contains("private-vendor"));
        assert!(!wire.contains("synthetic-image-price"));

        // An independently available image API does not authorize the text
        // router or erase the reason its supplier billing is still blocked.
        let gateway = upstream_cost_gateway(pool.clone(), true);
        let mut shared_rule = rule;
        shared_rule.semantic_model = "openrouter/fusion".into();
        let provider = ProviderSpec {
            upstream_id: shared_rule.upstream_id,
            vendor: shared_rule.vendor.clone(),
            upstream_model: shared_rule.upstream_model.clone(),
            base_url: "http://127.0.0.1:9/v1".into(),
            secret: "synthetic-mixed-price-credential".into(),
            local_http: true,
            response_format: Default::default(),
        };
        let images = ImageService::new(
            pool,
            gateway.bridge.charging.clone(),
            ImagePriceConfig {
                revision: 24,
                rules: vec![shared_rule],
            },
            vec![provider],
            &gateway.limits,
        )
        .unwrap();
        let gateway = gateway.with_image_service(images);
        let mixed = PricingSurface::from_gateway(&gateway)
            .unwrap()
            .project(
                Some(&["allowed".into()]),
                Some(&["openrouter/fusion".into()]),
            )
            .unwrap();
        assert_eq!(mixed.models.len(), 1);
        let row = &mixed.models[0];
        assert_eq!(row.billing_status, "configured");
        assert_eq!(
            row.unavailable_reason,
            Some(UnavailableReason::UpstreamBudgetContractRequired)
        );
        assert_eq!(row.apis, ["openai-images-generations"]);
        assert_eq!(row.image_variants.len(), 1);
        assert!(row.token_price.is_none());
        assert!(row.upstream_cost_price.is_some());
    }

    #[test]
    fn pricing_image_rational_is_effective_not_a_token_price() {
        use image_price::*;
        let rule = ImagePriceRule {
            upstream_id: 1,
            vendor: "private-vendor".into(),
            billing_group: "allowed".into(),
            upstream_model: "provider-private".into(),
            semantic_model: "dall-e-2".into(),
            endpoint: ImageEndpoint::Generations,
            size: "256x256".into(),
            quality: "standard".into(),
            usd_micros_per_image: ExactRatio {
                numerator: 3,
                denominator: 2,
            },
            group_multiplier: ExactRatio {
                numerator: 5,
                denominator: 4,
            },
            max_n: 4,
            count_basis: ImageCountBasis::Requested,
            max_budget: crate::billing::Credits::try_from(100).unwrap(),
            source_revision: "private-tariff".into(),
        };
        let config = ImagePriceConfig {
            revision: 23,
            rules: vec![rule.clone()],
        };
        let quote = config
            .quote(&ImageQuoteRequest {
                upstream_id: 1,
                vendor: rule.vendor.clone(),
                billing_group: rule.billing_group.clone(),
                upstream_model: rule.upstream_model.clone(),
                semantic_model: rule.semantic_model.clone(),
                endpoint: rule.endpoint,
                size: rule.size.clone(),
                quality: rule.quality.clone(),
                n: 1,
            })
            .unwrap();
        let projected = image_variant(&rule, &quote).unwrap();
        assert_eq!(projected.reservation_credits_for_one, 1);
        assert_eq!(
            projected.usd_micros_per_image.as_ref().unwrap().numerator,
            "15"
        );
        assert_eq!(
            projected.usd_micros_per_image.as_ref().unwrap().denominator,
            "8"
        );
        let wire = serde_json::to_string(&projected).unwrap();
        assert!(!wire.contains("private"));
        assert_eq!(projected.pricing_version, 23);
    }
}

impl PricingProjection {
    pub(crate) fn effective_group_basis(&mut self) {
        for row in &mut self.models {
            if let Some(token) = &mut row.token_price {
                token.rate_basis = "effective_group_rate";
            }
            if let Some(upstream) = &mut row.upstream_cost_price {
                upstream.rate_basis = "effective_group_rate";
            }
            for image in &mut row.image_variants {
                image.rate_basis = "effective_group_rate";
            }
        }
    }
}

#[cfg(test)]
mod cache_write_12h_projection_tests {
    use super::*;
    use crate::routing::*;

    #[test]
    fn revision_two_public_write_rate_agrees_with_frozen_anthropic_lifetimes() {
        let rate = |numerator, denominator| serde_json::json!({ "numerator": numerator, "denominator": denominator });
        for (generic, hour, group, expected_write) in [
            (2, None, 1_000_000, None),
            (0, None, 1_000_000, Some(0)),
            (2, Some(2), 1_000_000, Some(2)),
            (2, Some(1), 1_000_000, None),
            (2, None, 0, Some(0)),
        ] {
            let config = serde_json::from_value(serde_json::json!({
                "version":1, "rules":[{"id":1, "model":"m","group":"default","speed":"standard",
                "billing_mode":"tiered_decimal", "group_multiplier_ppm":group,"speed_multiplier_ppm":1000000,
                "rates":{"input":0,"output":0,"cache_read":0,"cache_write":0,"request":0},
                "tiered":{"revision":2,"source_digest":"ab".repeat(32),"uses_cache_read":true,"uses_cache_write":true,
                    "uses_cache_write_1h":hour.is_some(),"tiers":[{"rates":{
                        "input":rate(1,2000000),"output":rate(3,2),"cache_read":rate(0,1),
                        "cache_write":rate(generic,1),"cache_write_1h":hour.map(|r|rate(r,1))
                    }}]}}]
            })).unwrap();
            let prices = PriceSnapshot::compile(config).unwrap();
            let quote = prices.quote("m", "default", Speed::Standard).unwrap();
            let tariff = quote.tiered().unwrap();
            let charge = |one_hour| {
                tariff
                    .charge(
                        TieredUsage {
                            input: 1_000_000,
                            created: 1_000_000,
                            created_1h: Some(one_hour),
                            ..Default::default()
                        },
                        InputSemantics::AnthropicText,
                        group,
                        1_000_000,
                        500_000,
                    )
                    .unwrap()
            };
            assert_eq!(charge(0) == charge(1_000_000), expected_write.is_some());
            let rates = token_price(quote, false)
                .unwrap()
                .constant_token_rates
                .unwrap();
            assert_eq!(
                !rates.cache_write_depends_on_lifetime,
                expected_write.is_some()
            );
            assert_eq!(
                rates.cache_write.map(|v| v.numerator),
                expected_write.map(|n| n.to_string())
            );
            let (input, output) = if group == 0 {
                (("0", "1"), ("0", "1"))
            } else {
                (("1", "2000000"), ("3", "2"))
            };
            assert_eq!(
                (
                    rates.input.numerator.as_str(),
                    rates.input.denominator.as_str()
                ),
                input
            );
            assert_eq!(
                (
                    rates.output.numerator.as_str(),
                    rates.output.denominator.as_str()
                ),
                output
            );
            assert_eq!(rates.cache_read.unwrap().numerator, "0");
        }
    }

    #[test]
    fn cache_write_12h_projection_keeps_tiers_and_exact_effective_rates() {
        let rate = |numerator, denominator| DecimalRate {
            numerator,
            denominator,
        };
        let prices = PriceSnapshot::compile(PriceConfig {
            version: 7,
            rules: vec![PriceRule {
                rounding: None,
                id: 1,
                model: "cache-model".into(),
                group: "default".into(),
                speed: Speed::Standard,
                billing_mode: BillingMode::TieredDecimal,
                rates: TokenRates {
                    input: 0,
                    output: 0,
                    cache_read: 0,
                    cache_write: 0,
                    request: 0,
                },
                group_multiplier_ppm: 1_250_000,
                speed_multiplier_ppm: 2_000_000,
                tiered: Some(TieredTariff {
                    calendar: None,
                    revision: 4,
                    source_digest: "ab".repeat(32),
                    uses_cache_read: true,
                    uses_cache_write: true,
                    uses_cache_write_1h: false,
                    uses_cache_write_12h: true,
                    tiers: [Some(272_000), None]
                        .into_iter()
                        .enumerate()
                        .map(|(index, bound)| {
                            let scale = index as u64 + 1;
                            TokenTier {
                                up_to_input_tokens: bound,
                                rates: TieredRates {
                                    input: rate(scale, 1),
                                    output: rate(5 * scale, 1),
                                    cache_read: rate(0, 1),
                                    cache_write: rate(5 * scale, 4),
                                    cache_write_1h: None,
                                    cache_write_12h: Some(rate(5 * scale, 2)),
                                },
                            }
                        })
                        .collect(),
                }),
            }],
        })
        .unwrap();
        let projected = token_price(
            prices
                .quote("cache-model", "default", Speed::Standard)
                .unwrap(),
            false,
        )
        .unwrap();
        assert!(projected.input.is_none());
        assert!(projected.output.is_none());
        let tiers = projected.cache_write_12h_tiers.unwrap();
        assert!(projected.constant_token_rates.is_none());
        assert_eq!(tiers.len(), 2);
        assert_eq!(tiers[0].up_to_input_tokens.as_deref(), Some("272000"));
        assert!(tiers[1].up_to_input_tokens.is_none());
        assert_eq!(tiers[0].cache_write.numerator, "25");
        assert_eq!(tiers[0].cache_write.denominator, "8");
        assert_eq!(tiers[0].cache_write_12h.numerator, "25");
        assert_eq!(tiers[0].cache_write_12h.denominator, "4");
        assert_eq!(tiers[1].cache_write_12h.numerator, "25");
        assert_eq!(tiers[1].cache_write_12h.denominator, "2");
        assert_eq!(tiers[0].cache_read.numerator, "0");
        assert_eq!(tiers[0].cache_read.denominator, "1");
    }
}
