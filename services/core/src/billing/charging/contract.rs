//! Durable, internal-only admission evidence. This is not an accepted usage receipt.
use super::{Charge, Error, ReservationBasis, Usage};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[path = "channel_identity.rs"]
pub(super) mod channel_identity;
#[path = "legacy_decimal.rs"]
pub(crate) mod legacy_decimal;
#[path = "legacy_expression.rs"]
pub(crate) mod legacy_expression;
pub(crate) use legacy_expression::LegacyTieredEstimate;

pub(crate) const EVENT_ID: &str = "reservation-contract:v1";
pub(crate) const ADMISSION_EVENT_ID: &str = "reservation-admission:v1";

/// A separate immutable admission record makes missing proof distinguishable
/// from an old request that never had a prepared contract. Both records are
/// inserted in the reserve transaction; neither is provider usage authority.
#[derive(PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AdmissionMarker {
    kind: String,
    version: u32,
    prepared_sha256: String,
    admission_spec_sha256: String,
    frozen_price_sha256: String,
}

// @context-fold begin reservation-contract-types
/// Non-secret diagnostic facts captured alongside the admitted credential reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CredentialSelection {
    pub is_multi_key: bool,
    pub multi_key_index: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReservationBinding {
    pub route_id: String,
    pub target_id: u64,
    pub upstream_id: u64,
    pub protocol: String,
    pub model_snapshot: String,
    pub generation_url: String,
    pub credential_ref: crate::routing::CredentialRef,
    /// Absent on historical contracts; omission preserves their original digest.
    /// D's strict reader rejects Some: this is backward reading, not binary rollback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential_selection: Option<CredentialSelection>,
    pub payload_policy_sha256: String,
    pub provider_contract_revision: String,
    pub projection_revision: String,
    pub quote_version: u64,
}

impl ReservationBinding {
    /// Freeze native identity from the selected attempt; keep caller-specific wire semantics explicit.
    pub(crate) fn for_attempt(
        attempt: &crate::routing::Attempt,
        protocol: String,
        model_snapshot: String,
        generation_url: String,
        provider_contract_revision: String,
        projection_revision: String,
        quote_version: u64,
    ) -> Result<Self, Error> {
        let (is_multi_key, multi_key_index) = attempt.credential_selection();
        Ok(Self {
            route_id: attempt.route_key(),
            target_id: attempt.target_id(),
            upstream_id: attempt.upstream_id(),
            protocol,
            model_snapshot,
            generation_url,
            credential_ref: attempt.credential_ref(),
            credential_selection: Some(CredentialSelection {
                is_multi_key,
                multi_key_index,
            }),
            payload_policy_sha256: typed_digest(&attempt.payload_policy())?,
            provider_contract_revision,
            projection_revision,
            quote_version,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReservationBounds {
    pub model_input_max: u64,
    pub input: u64,
    pub requested_output: u64,
    pub output: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReservationSemantics {
    pub input: String,
    pub output: String,
    pub missing_cached_tokens_is_zero: bool,
    pub missing_cache_creation_tokens_is_zero: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CounterEvidence {
    pub api: String,
    pub input_tokens: u64,
    pub request_sha256: String,
    pub response_sha256: String,
}

/// Alternative dispatch bindings authorized before the one sales quote is
/// frozen. Their metering semantics match the primary contract and their
/// bounds never increase its reservation. No fallback may rewrite that quote.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReservationFallback {
    pub binding: ReservationBinding,
    pub wire_sha256: String,
    pub bounds: ReservationBounds,
    pub semantics: ReservationSemantics,
}

/// Source-bound authorization, independent of the provider's token capacity.
/// The digests bind the reviewed source configuration and the exact estimator
/// inputs/result, including the selected group and actor's source factor.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "policy", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum LegacyPrechargeAuthorization {
    Cc52OrdinaryWalletV1 {
        source_contract_sha256: String,
        estimate_sha256: String,
        estimated_hold: i64,
        operator_max_billable: i64,
        #[serde(default, skip_serializing_if = "is_false")]
        derive_native_reservation: bool,
        estimate: LegacyOrdinaryEstimate,
    },
    Cc52TieredWalletV1 {
        source_contract_sha256: String,
        estimate_sha256: String,
        estimated_hold: i64,
        operator_max_billable: i64,
        #[serde(default, skip_serializing_if = "is_false")]
        derive_native_reservation: bool,
        estimate: LegacyTieredEstimate,
    },
}

/// Exact estimator inputs captured by the trusted route preparer. The Core
/// recomputes the hold and validates the captured price terms when reserving.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LegacyOrdinaryEstimate {
    pub options: super::legacy_precharge::SourceOptions,
    pub prompt_tokens: u32,
    pub explicit_max_tokens: Option<u32>,
    pub input_rate: u64,
    pub group_ppm: u32,
    pub model_ratio_bits: u64,
    pub group_ratio_bits: u64,
    pub source_free_model: bool,
    pub trust: Option<crate::billing::trust_pricing::FrozenTrustPrice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_tariff: Option<serde_json::Value>,
}

impl LegacyOrdinaryEstimate {
    pub(crate) fn hold(&self) -> Result<i64, Error> {
        if let Some(origin) = &self.source_tariff {
            let (model, group) = legacy_decimal::ratios(origin)?;
            if self.model_ratio_bits != model.to_bits()
                || self.group_ratio_bits != group.to_bits()
                || (self.source_free_model && model != 0.0 && group != 0.0)
            {
                return Err(Error::Invalid);
            }
        } else if self.input_rate > (1_u64 << 53)
            || self.model_ratio_bits != (self.input_rate as f64 / 2_000_000.0).to_bits()
            || self.group_ratio_bits != (f64::from(self.group_ppm) / 1_000_000.0).to_bits()
            || (self.source_free_model && self.input_rate != 0 && self.group_ppm != 0)
        {
            return Err(Error::Invalid);
        }
        let mut group = f64::from_bits(self.group_ratio_bits);
        if let Some(trust) = &self.trust {
            trust.validate().map_err(|_| Error::Invalid)?;
            let discount = trust.discount();
            group *= discount.numerator() as f64 / discount.denominator() as f64;
        }
        super::legacy_precharge::ordinary_text(
            self.options,
            self.prompt_tokens,
            self.explicit_max_tokens,
            self.model_ratio_bits,
            group.to_bits(),
            self.source_free_model,
        )
        .map(|estimate| i64::from(estimate.hold))
        .map_err(|_| Error::Invalid)
    }

    fn verify_price(&self, price: &super::Price) -> Result<(), Error> {
        if let Some(origin) = &self.source_tariff {
            return legacy_decimal::verify_price(origin, price, self.group_ppm);
        }
        let numerator = u128::from(self.input_rate) * u128::from(self.group_ppm);
        if price.rounding != Some(crate::routing::TokenRounding::LegacyGoRatioV1)
            || price.audio.is_some()
            || price.text_request.is_some()
            || price.tool.is_some()
            || price.grounding.is_some()
            || price.image.is_some()
            || price.tiered.is_some()
            || price.upstream_cost_group_ppm.is_some()
            || numerator % 2_000_000 != 0
            || numerator / 2_000_000 != price.input_per_million as u128
        {
            return Err(Error::Conflict);
        }
        Ok(())
    }
}

pub(crate) fn verify_legacy_trust(
    expected: Option<&crate::billing::trust_pricing::FrozenTrustPrice>,
    actual: Option<&crate::billing::trust_pricing::FrozenTrustPrice>,
) -> Result<(), Error> {
    // Evaluation time and its digest change between preparation and admit.
    // All authority, policy, basis, discount and decay fields must match.
    fn authority_fields(
        value: &crate::billing::trust_pricing::FrozenTrustPrice,
    ) -> Result<serde_json::Value, Error> {
        let mut value = serde_json::to_value(value).map_err(|_| Error::Invalid)?;
        let object = value.as_object_mut().ok_or(Error::Invalid)?;
        object.remove("evaluated_at");
        object.remove("evidence_digest");
        Ok(value)
    }
    match (expected, actual) {
        (None, None) => Ok(()),
        (Some(expected), Some(actual))
            if authority_fields(expected)? == authority_fields(actual)? =>
        {
            Ok(())
        }
        _ => Err(Error::Conflict),
    }
}
fn is_false(value: &bool) -> bool {
    !*value
}

impl LegacyPrechargeAuthorization {
    fn validate(&self) -> Result<(), Error> {
        let (source, digest, estimated_hold, max, hold) = match self {
            Self::Cc52OrdinaryWalletV1 {
                source_contract_sha256,
                estimate_sha256,
                estimated_hold,
                operator_max_billable,
                estimate,
                ..
            } => (
                source_contract_sha256,
                estimate_sha256,
                *estimated_hold,
                *operator_max_billable,
                (typed_digest(estimate)?, estimate.hold()?),
            ),
            Self::Cc52TieredWalletV1 {
                source_contract_sha256,
                estimate_sha256,
                estimated_hold,
                operator_max_billable,
                estimate,
                ..
            } => (
                source_contract_sha256,
                estimate_sha256,
                *estimated_hold,
                *operator_max_billable,
                (typed_digest(estimate)?, estimate.hold()?),
            ),
        };
        if !is_digest(source)
            || *digest != hold.0
            || estimated_hold != hold.1
            || estimated_hold < 0
            || estimated_hold > max
        {
            return Err(Error::Invalid);
        }
        Ok(())
    }
    pub(crate) fn estimated_hold(&self) -> i64 {
        match self {
            Self::Cc52OrdinaryWalletV1 { estimated_hold, .. }
            | Self::Cc52TieredWalletV1 { estimated_hold, .. } => *estimated_hold,
        }
    }
    pub(crate) fn max_billable(&self) -> i64 {
        match self {
            Self::Cc52OrdinaryWalletV1 {
                operator_max_billable,
                ..
            }
            | Self::Cc52TieredWalletV1 {
                operator_max_billable,
                ..
            } => *operator_max_billable,
        }
    }
    pub(crate) fn derives_native_reservation(&self) -> bool {
        match self {
            Self::Cc52OrdinaryWalletV1 {
                derive_native_reservation,
                ..
            }
            | Self::Cc52TieredWalletV1 {
                derive_native_reservation,
                ..
            } => *derive_native_reservation,
        }
    }
    fn verify_native_cap(
        &self,
        price: &super::Price,
        bounds: &ReservationBounds,
    ) -> Result<(), Error> {
        if self.derives_native_reservation()
            && self.max_billable()
                != price.reservation_ceiling(ReservationBasis::Tokens {
                    input: bounds.input,
                    output: bounds.output,
                })?
        {
            return Err(Error::Conflict);
        }
        Ok(())
    }
    pub(crate) fn verify_price(&self, price: &super::Price) -> Result<(), Error> {
        match self {
            Self::Cc52OrdinaryWalletV1 { estimate, .. } => estimate.verify_price(price),
            Self::Cc52TieredWalletV1 { estimate, .. } => estimate.verify_price(price),
        }
    }
    pub(crate) fn verify_trust(
        &self,
        actual: Option<&crate::billing::trust_pricing::FrozenTrustPrice>,
    ) -> Result<(), Error> {
        let expected = match self {
            Self::Cc52OrdinaryWalletV1 { estimate, .. } => estimate.trust.as_ref(),
            Self::Cc52TieredWalletV1 { estimate, .. } => estimate.trust.as_ref(),
        };
        verify_legacy_trust(expected, actual)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PreparedFields {
    kind: String,
    version: u32,
    mode: String,
    request_fingerprint: String,
    binding: ReservationBinding,
    wire_sha256: String,
    counter: Option<CounterEvidence>,
    bounds: ReservationBounds,
    semantics: ReservationSemantics,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    fallbacks: Vec<ReservationFallback>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    legacy_precharge: Option<LegacyPrechargeAuthorization>,
}

/// Only the gateway's preparation step constructs this type; public charging APIs do not accept it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct PreparedReservation {
    fields: PreparedFields,
    prepared_sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReservationContract {
    fields: PreparedFields,
    prepared_sha256: String,
    admission_spec_sha256: String,
    frozen_price_sha256: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ContractWire {
    kind: String,
    version: u32,
    mode: String,
    request_fingerprint: String,
    binding: ReservationBinding,
    wire_sha256: String,
    counter: Option<CounterEvidence>,
    bounds: ReservationBounds,
    semantics: ReservationSemantics,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    fallbacks: Vec<ReservationFallback>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    legacy_precharge: Option<LegacyPrechargeAuthorization>,
    prepared_sha256: String,
    admission_spec_sha256: String,
    frozen_price_sha256: String,
}

impl ReservationContract {
    // @context-fold begin contract-flat-json
    fn to_value(&self) -> Result<serde_json::Value, Error> {
        let mut value = serde_json::to_value(&self.fields).map_err(|_| Error::Invalid)?;
        value["prepared_sha256"] = self.prepared_sha256.clone().into();
        value["admission_spec_sha256"] = self.admission_spec_sha256.clone().into();
        value["frozen_price_sha256"] = self.frozen_price_sha256.clone().into();
        Ok(value)
    }

    fn from_value(value: serde_json::Value) -> Result<Self, Error> {
        if !value
            .as_object()
            .is_some_and(|object| object.contains_key("counter"))
        {
            return Err(Error::Invalid);
        }
        let wire: ContractWire = serde_json::from_value(value).map_err(|_| Error::Invalid)?;
        Ok(Self {
            fields: PreparedFields {
                kind: wire.kind,
                version: wire.version,
                mode: wire.mode,
                request_fingerprint: wire.request_fingerprint,
                binding: wire.binding,
                wire_sha256: wire.wire_sha256,
                counter: wire.counter,
                bounds: wire.bounds,
                semantics: wire.semantics,
                fallbacks: wire.fallbacks,
                legacy_precharge: wire.legacy_precharge,
            },
            prepared_sha256: wire.prepared_sha256,
            admission_spec_sha256: wire.admission_spec_sha256,
            frozen_price_sha256: wire.frozen_price_sha256,
        })
    }

    fn admission_marker(&self) -> AdmissionMarker {
        AdmissionMarker {
            kind: "model_reservation_admission".into(),
            version: 1,
            prepared_sha256: self.prepared_sha256.clone(),
            admission_spec_sha256: self.admission_spec_sha256.clone(),
            frozen_price_sha256: self.frozen_price_sha256.clone(),
        }
    }
    // @context-fold end contract-flat-json
}

pub(crate) use crate::hex_codec::encode as hex_digest;

pub(crate) fn digest(value: &[u8]) -> String {
    crate::hex_codec::encode(Sha256::digest(value))
}

pub(crate) fn typed_digest(value: &impl Serialize) -> Result<String, Error> {
    Ok(digest(
        &serde_json::to_vec(value).map_err(|_| Error::Invalid)?,
    ))
}

fn is_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}
// @context-fold end reservation-contract-types

impl PreparedReservation {
    pub(crate) fn with_legacy_precharge(
        mut self,
        authorization: LegacyPrechargeAuthorization,
    ) -> Result<Self, Error> {
        self.fields.legacy_precharge = Some(authorization);
        self.prepared_sha256 = typed_digest(&self.fields)?;
        self.validate()?;
        Ok(self)
    }
    pub(crate) fn legacy_precharge(&self) -> Option<&LegacyPrechargeAuthorization> {
        self.fields.legacy_precharge.as_ref()
    }

    pub(crate) fn with_fallbacks(
        mut self,
        fallbacks: Vec<ReservationFallback>,
    ) -> Result<Self, Error> {
        self.fields.fallbacks = fallbacks;
        self.prepared_sha256 = typed_digest(&self.fields)?;
        self.validate()?;
        Ok(self)
    }
    // @context-fold begin prepared-reservation-construction
    pub(crate) fn context_max(
        request_fingerprint: String,
        binding: ReservationBinding,
        wire_sha256: String,
        bounds: ReservationBounds,
        semantics: ReservationSemantics,
    ) -> Result<Self, Error> {
        Self::new(
            "context_max",
            request_fingerprint,
            binding,
            wire_sha256,
            None,
            bounds,
            semantics,
        )
    }

    pub(crate) fn exact(
        request_fingerprint: String,
        binding: ReservationBinding,
        wire_sha256: String,
        counter: CounterEvidence,
        bounds: ReservationBounds,
        semantics: ReservationSemantics,
    ) -> Result<Self, Error> {
        Self::new(
            "openai_responses_exact_v1",
            request_fingerprint,
            binding,
            wire_sha256,
            Some(counter),
            bounds,
            semantics,
        )
    }

    /// The existing native System One contract prices input only. Its reported
    /// output count is unpriced metadata, not a requested generative token cap.
    pub(crate) fn systemone_input_only(
        request_fingerprint: String,
        binding: ReservationBinding,
        wire_sha256: String,
        input_max: u64,
        mut semantics: ReservationSemantics,
    ) -> Result<Self, Error> {
        semantics.output = "unpriced_systemone_metadata".into();
        Self::new(
            "systemone_native_v1",
            request_fingerprint,
            binding,
            wire_sha256,
            None,
            ReservationBounds {
                model_input_max: input_max,
                input: input_max,
                requested_output: 0,
                output: u64::from(u32::MAX),
            },
            semantics,
        )
    }

    /// Embeddings and token-priced reranking consume input without generated tokens.
    pub(crate) fn input_only(
        request_fingerprint: String,
        binding: ReservationBinding,
        wire_sha256: String,
        input_max: u64,
        mut semantics: ReservationSemantics,
    ) -> Result<Self, Error> {
        semantics.output = "no_output_tokens".into();
        Self::new(
            "input_only_native_v1",
            request_fingerprint,
            binding,
            wire_sha256,
            None,
            ReservationBounds {
                model_input_max: input_max,
                input: input_max,
                requested_output: 0,
                output: 0,
            },
            semantics,
        )
    }

    pub(crate) fn audio_chat(
        request_fingerprint: String,
        binding: ReservationBinding,
        wire_sha256: String,
        bounds: crate::billing::audio::AudioUsage,
    ) -> Result<Self, Error> {
        let input = bounds
            .text_input
            .checked_add(bounds.audio_input)
            .ok_or(Error::Invalid)?;
        let output = bounds
            .text_output
            .checked_add(bounds.audio_output)
            .ok_or(Error::Invalid)?;
        Self::new(
            "audio_chat_v1",
            request_fingerprint,
            binding,
            wire_sha256,
            None,
            ReservationBounds {
                model_input_max: input,
                input,
                requested_output: output,
                output,
            },
            ReservationSemantics {
                input: "inclusive".into(),
                output: "audio_modalities".into(),
                missing_cached_tokens_is_zero: false,
                missing_cache_creation_tokens_is_zero: false,
            },
        )
    }

    pub(crate) fn native_tool(
        request_fingerprint: String,
        binding: ReservationBinding,
        wire_sha256: String,
        mut semantics: ReservationSemantics,
    ) -> Result<Self, Error> {
        semantics.output = "no_output_tokens".into();
        Self::new(
            "native_tool_v1",
            request_fingerprint,
            binding,
            wire_sha256,
            None,
            ReservationBounds {
                model_input_max: 0,
                input: 0,
                requested_output: 0,
                output: 0,
            },
            semantics,
        )
    }

    fn new(
        mode: &str,
        request_fingerprint: String,
        binding: ReservationBinding,
        wire_sha256: String,
        counter: Option<CounterEvidence>,
        bounds: ReservationBounds,
        semantics: ReservationSemantics,
    ) -> Result<Self, Error> {
        let fields = PreparedFields {
            kind: "model_reservation_contract".into(),
            version: 1,
            mode: mode.into(),
            request_fingerprint,
            binding,
            wire_sha256,
            counter,
            bounds,
            semantics,
            fallbacks: Vec::new(),
            legacy_precharge: None,
        };
        let proof = Self {
            prepared_sha256: typed_digest(&fields)?,
            fields,
        };
        proof.validate()?;
        Ok(proof)
    }

    fn validate(&self) -> Result<(), Error> {
        let f = &self.fields;
        let binding = &f.binding;
        let bounds = &f.bounds;
        let native = f.mode == "systemone_native_v1";
        let input_only = f.mode == "input_only_native_v1";
        let tool = f.mode == "native_tool_v1";
        let audio = f.mode == "audio_chat_v1";
        if let Some(legacy) = &f.legacy_precharge {
            legacy.validate()?;
            // Context bounds are charge authorization only in this mode.
            // Exact supplier counting and a different fallback wire need
            // separate preparation, not reuse of this estimate.
            if f.mode != "context_max" || !f.fallbacks.is_empty() {
                return Err(Error::Invalid);
            }
        }
        if f.fallbacks.len() > 10 || (!f.fallbacks.is_empty() && f.mode != "context_max") {
            return Err(Error::Invalid);
        }
        let mut routes = std::collections::HashSet::from([binding.route_id.as_str()]);
        for fallback in &f.fallbacks {
            if !routes.insert(fallback.binding.route_id.as_str())
                || fallback.binding.protocol != binding.protocol
                || fallback.binding.quote_version != binding.quote_version
                || fallback.semantics != f.semantics
                || fallback.bounds.input > bounds.input
                || fallback.bounds.output != bounds.output
            {
                return Err(Error::Invalid);
            }
            Self::context_max(
                f.request_fingerprint.clone(),
                fallback.binding.clone(),
                fallback.wire_sha256.clone(),
                fallback.bounds.clone(),
                fallback.semantics.clone(),
            )?;
        }
        let valid_mode = match (f.mode.as_str(), &f.counter) {
            ("audio_chat_v1", None) => {
                binding.protocol == "audio_chat" && bounds.input == bounds.model_input_max
            }
            ("context_max", None) => {
                bounds.input == bounds.model_input_max
                    && matches!(
                        binding.protocol.as_str(),
                        "chat" | "responses" | "anthropic" | "gemini"
                    )
            }
            ("openai_responses_exact_v1", Some(counter)) => {
                binding.protocol == "responses"
                    && counter.api == "responses.input_tokens"
                    && counter.input_tokens == bounds.input
                    && is_digest(&counter.request_sha256)
                    && is_digest(&counter.response_sha256)
            }
            ("systemone_native_v1", None) => {
                binding.protocol == "systemone"
                    && bounds.input == bounds.model_input_max
                    && bounds.requested_output == 0
                    && bounds.output == u64::from(u32::MAX)
            }
            ("input_only_native_v1", None) => {
                matches!(binding.protocol.as_str(), "embeddings" | "rerank")
                    && bounds.input == bounds.model_input_max
                    && bounds.requested_output == 0
                    && bounds.output == 0
                    && f.semantics.input == "inclusive"
            }
            ("native_tool_v1", None) => {
                matches!(
                    binding.protocol.as_str(),
                    "deepseek_search" | "deepseek_fetch"
                ) && bounds.model_input_max == 0
                    && bounds.input == 0
                    && bounds.requested_output == 0
                    && bounds.output == 0
                    && f.semantics.input == "inclusive"
            }
            _ => false,
        };
        if f.kind != "model_reservation_contract"
            || f.version != 1
            || !valid_mode
            || !is_digest(&f.request_fingerprint)
            || !is_digest(&f.wire_sha256)
            || !is_digest(&binding.payload_policy_sha256)
            || binding.route_id.is_empty()
            || binding.target_id == 0
            || binding.target_id > i64::MAX as u64
            || binding.upstream_id == 0
            || binding.upstream_id > i64::MAX as u64
            || binding.credential_ref.id == 0
            || binding.credential_ref.revision == 0
            || binding
                .credential_selection
                .is_some_and(|selection| !selection.is_multi_key && selection.multi_key_index != 0)
            || binding.quote_version == 0
            || !matches!(
                binding.protocol.as_str(),
                "chat"
                    | "responses"
                    | "anthropic"
                    | "gemini"
                    | "systemone"
                    | "embeddings"
                    | "rerank"
                    | "deepseek_search"
                    | "deepseek_fetch"
                    | "audio_chat"
            )
            || binding.model_snapshot.is_empty()
            || binding.generation_url.is_empty()
            || binding.provider_contract_revision.is_empty()
            || binding.projection_revision.is_empty()
            || (!tool && bounds.model_input_max == 0)
            || bounds.model_input_max > u32::MAX as u64
            || bounds.input > bounds.model_input_max
            || (!input_only && !tool && !audio && bounds.output == 0)
            || bounds.output > u32::MAX as u64
            || (!native && bounds.output != bounds.requested_output)
            || !matches!(f.semantics.input.as_str(), "inclusive" | "exclusive")
            || f.semantics.output
                != if audio {
                    "audio_modalities"
                } else if native {
                    "unpriced_systemone_metadata"
                } else if input_only || tool {
                    "no_output_tokens"
                } else {
                    "includes_reasoning"
                }
            || self.prepared_sha256 != typed_digest(f)?
        {
            return Err(Error::Invalid);
        }
        Ok(())
    }

    pub(crate) fn verify_basis(&self, basis: ReservationBasis) -> Result<(), Error> {
        self.validate()?;
        let priced_output = if self.fields.mode == "systemone_native_v1" {
            0
        } else {
            self.fields.bounds.output
        };
        match basis {
            ReservationBasis::Audio if self.fields.mode == "audio_chat_v1" => Ok(()),
            ReservationBasis::Tool if self.fields.mode == "native_tool_v1" => Ok(()),
            ReservationBasis::Tokens { input, output }
                if !matches!(
                    self.fields.mode.as_str(),
                    "native_tool_v1" | "audio_chat_v1"
                ) && input == self.fields.bounds.input
                    && output == priced_output =>
            {
                Ok(())
            }
            ReservationBasis::UpstreamCost { .. }
                if !matches!(
                    self.fields.mode.as_str(),
                    "native_tool_v1" | "audio_chat_v1"
                ) =>
            {
                Ok(())
            }
            _ => Err(Error::Conflict),
        }
    }

    pub(crate) fn digest(&self) -> &str {
        &self.prepared_sha256
    }

    pub(crate) fn verify_request(
        &self,
        request: &super::Request,
        basis: ReservationBasis,
    ) -> Result<(), Error> {
        self.verify_basis(basis)?;
        self.validate_native_price(&request.price)?;
        let reserve = if let Some(legacy) = self.legacy_precharge() {
            legacy.verify_price(&request.price)?;
            request.price.reservation_ceiling(basis)?
        } else {
            request.price.reservation_ceiling(basis)?
        };
        if self.fields.request_fingerprint != crate::hex_codec::encode(request.fingerprint)
            || request.reserve != reserve
        {
            return Err(Error::Conflict);
        }
        Ok(())
    }

    pub(crate) fn freeze(&self, charge: &Charge, spec: &str) -> Result<ReservationContract, Error> {
        self.validate()?;
        self.validate_native_price(&charge.price)?;
        if let Some(legacy) = self.legacy_precharge() {
            legacy.verify_price(&charge.price)?;
            legacy.verify_trust(charge.price.user_trust.as_ref())?;
            legacy.verify_native_cap(&charge.price, &self.fields.bounds)?;
            if charge.source == super::Source::Wallet
                && (charge.reserved < legacy.estimated_hold()
                    || charge.reserved > legacy.max_billable())
            {
                return Err(Error::Conflict);
            }
        }
        if !is_digest(spec) {
            return Err(Error::Conflict);
        }
        Ok(ReservationContract {
            fields: self.fields.clone(),
            prepared_sha256: self.prepared_sha256.clone(),
            admission_spec_sha256: spec.into(),
            frozen_price_sha256: typed_digest(&charge.price)?,
        })
    }

    fn validate_native_price(&self, price: &super::Price) -> Result<(), Error> {
        if let Some(audio) = &price.audio {
            price.validate()?;
            if audio.usage_format == crate::billing::audio::AudioUsageFormat::OpenAiChatV2
                && !matches!(
                    self.fields.binding.projection_revision.as_str(),
                    "audio-chat-raw-v2-no-other-modalities"
                        | "audio-chat-stream-raw-v2-no-other-modalities"
                )
            {
                return Err(Error::Invalid);
            }

            if self.fields.mode != "audio_chat_v1"
                || self.fields.binding.provider_contract_revision
                    != audio.provider_contract_revision
                || self.fields.bounds.input
                    != audio
                        .bounds
                        .text_input
                        .checked_add(audio.bounds.audio_input)
                        .ok_or(Error::Invalid)?
                || self.fields.bounds.output
                    != audio
                        .bounds
                        .text_output
                        .checked_add(audio.bounds.audio_output)
                        .ok_or(Error::Invalid)?
            {
                return Err(Error::Invalid);
            }
            return Ok(());
        }
        if self.fields.mode == "audio_chat_v1" {
            return Err(Error::Invalid);
        }
        if price.text_request.is_some()
            && (!matches!(
                self.fields.mode.as_str(),
                "context_max" | "openai_responses_exact_v1"
            ) || !matches!(
                self.fields.binding.protocol.as_str(),
                "chat" | "responses" | "anthropic" | "gemini"
            ))
        {
            return Err(Error::Invalid);
        }
        if let Some(grounding) = &price.grounding {
            price.validate()?;
            if self.fields.mode != "context_max"
                || self.fields.binding.protocol != "gemini"
                || grounding.provider_contract_revision
                    != self.fields.binding.provider_contract_revision
            {
                return Err(Error::Invalid);
            }
        }
        if self.fields.mode == "native_tool_v1" {
            price.validate()?;
            let tariff = price.tool.as_ref().ok_or(Error::Invalid)?;
            if tariff.kind.protocol_name() != self.fields.binding.protocol
                || tariff.provider_contract_revision
                    != self.fields.binding.provider_contract_revision
            {
                return Err(Error::Invalid);
            }
            return Ok(());
        }
        if price.tool.is_some() {
            return Err(Error::Invalid);
        }
        if !matches!(
            self.fields.mode.as_str(),
            "systemone_native_v1" | "input_only_native_v1"
        ) {
            return Ok(());
        }
        price.validate()?;
        let scalar = price.tiered.as_ref().is_none_or(|stored| {
            let tariff = &stored.tariff;
            tariff.revision == 1
                && !tariff.uses_cache_read
                && !tariff.uses_cache_write
                && !tariff.uses_cache_write_1h
                && !tariff.uses_cache_write_12h
                && tariff.tiers.len() == 1
                && tariff.tiers[0].up_to_input_tokens.is_none()
                && tariff.tiers[0].rates.output.numerator == 0
                && tariff.tiers[0].rates.cache_read.numerator == 0
                && tariff.tiers[0].rates.cache_write.numerator == 0
        });
        if price.image.is_some()
            || price.upstream_cost_group_ppm.is_some()
            || price.output_per_million != 0
            || price.cached_per_million != 0
            || !scalar
        {
            return Err(Error::Invalid);
        }
        Ok(())
    }
    // @context-fold end prepared-reservation-construction
}

impl ReservationContract {
    pub(crate) fn prepared_digest(&self) -> &str {
        &self.prepared_sha256
    }
    pub(crate) fn legacy_precharge(&self) -> Option<&LegacyPrechargeAuthorization> {
        self.fields.legacy_precharge.as_ref()
    }
    // @context-fold begin frozen-contract-validation
    pub(crate) fn validate(&self, charge: &Charge) -> Result<(), Error> {
        let proof = PreparedReservation {
            fields: self.fields.clone(),
            prepared_sha256: self.prepared_sha256.clone(),
        };
        proof.validate()?;
        if proof.freeze(charge, &self.admission_spec_sha256)? != *self {
            return Err(Error::Invalid);
        }
        Ok(())
    }

    pub(crate) fn check_usage(&self, charge: &Charge, usage: Usage) -> Result<(), Error> {
        self.check_usage_detailed(charge, usage)
            .map_err(|(_, error)| error)
    }

    pub(crate) fn check_usage_detailed(
        &self,
        charge: &Charge,
        usage: Usage,
    ) -> Result<(), (&'static str, Error)> {
        self.validate(charge)
            .map_err(|error| ("frozen_contract_invalid", error))?;
        let bounds = &self.fields.bounds;
        if !usage.valid() {
            return Err(("projected_usage_invalid", Error::Invalid));
        }
        for (matches, reason) in [
            (
                charge.price.audio.is_some() == usage.audio.is_some(),
                "audio_dimension_mismatch",
            ),
            (
                charge.price.tool.is_some() == usage.tool.is_some(),
                "tool_dimension_mismatch",
            ),
            (
                charge.price.grounding.is_some() == usage.grounding.is_some(),
                "grounding_dimension_mismatch",
            ),
            (
                charge.price.text_request.is_some() == usage.text_request.is_some(),
                "request_fee_dimension_mismatch",
            ),
        ] {
            if !matches {
                return Err((reason, Error::Invalid));
            }
        }
        if usage.tool.is_some_and(|tool| {
            charge
                .price
                .tool
                .as_ref()
                .is_none_or(|price| tool.kind != price.kind)
        }) {
            return Err(("tool_kind_mismatch", Error::Invalid));
        }
        if usage.input as u64 > bounds.input {
            return Err(("projected_input_above_bound", Error::Invalid));
        }
        if usage.output as u64 > bounds.output {
            return Err(("projected_output_above_bound", Error::Invalid));
        }
        Ok(())
    }

    pub(crate) fn bounds(&self) -> (u64, u64) {
        (self.fields.bounds.input, self.fields.bounds.output)
    }

    pub(crate) fn audio_stream_model(&self) -> &str {
        &self.fields.binding.model_snapshot
    }

    pub(crate) fn audio_stream(&self) -> bool {
        self.fields.mode == "audio_chat_v1"
            && matches!(
                self.fields.binding.projection_revision.as_str(),
                "audio-chat-stream-raw-v1" | "audio-chat-stream-raw-v2-no-other-modalities"
            )
    }

    pub(crate) fn semantics(&self) -> &ReservationSemantics {
        &self.fields.semantics
    }

    pub(crate) fn permits_dispatch(&self, route_id: &str, wire_sha256: &str) -> bool {
        (self.fields.binding.route_id == route_id && self.fields.wire_sha256 == wire_sha256)
            || self.fields.fallbacks.iter().any(|fallback| {
                fallback.binding.route_id == route_id && fallback.wire_sha256 == wire_sha256
            })
    }

    pub(crate) fn contains_route(&self, route_id: &str) -> bool {
        self.fields.binding.route_id == route_id
            || self
                .fields
                .fallbacks
                .iter()
                .any(|fallback| fallback.binding.route_id == route_id)
    }
    // @context-fold end frozen-contract-validation
}

/// Shared pricing for charging, gateway confirmation and immutable receipt
/// readers. General Native and subscription prices retain their existing cost.
pub(crate) fn terminal_cost(
    price: &super::Price,
    source: super::Source,
    proof: Option<&ReservationContract>,
    usage: Usage,
    observed: Option<&crate::relay::Usage>,
) -> Result<i64, Error> {
    let Some(proof) = proof else {
        return price.cost(usage);
    };
    let Some(LegacyPrechargeAuthorization::Cc52TieredWalletV1 { estimate, .. }) =
        proof.legacy_precharge()
    else {
        return price.cost(usage);
    };
    if source != super::Source::Wallet {
        return price.cost(usage);
    }
    if typed_digest(price)? != proof.frozen_price_sha256 {
        return Err(Error::Conflict);
    }
    estimate.verify_price(price)?;
    verify_legacy_trust(estimate.trust.as_ref(), price.user_trust.as_ref())?;
    let amount = match observed {
        Some(observed) => estimate.terminal_cost(price, usage, observed)?,
        None if usage == Usage::default() => 0, // Known no-acceptance release.
        None => return Err(Error::Conflict),
    };
    if amount
        > proof
            .legacy_precharge()
            .ok_or(Error::Invalid)?
            .max_billable()
    {
        return Err(Error::Invalid);
    }
    Ok(amount)
}

// @context-fold begin reservation-contract-storage
/// Read-only attribution from the original admission receipts. This does not
/// mint a contract or consult the currently installed routing configuration.
pub(crate) fn read_attribution(
    value: Option<serde_json::Value>,
    marker: Option<serde_json::Value>,
    price: &super::Price,
    fingerprint: &[u8],
    spec: &[u8],
) -> Result<Option<ReservationContract>, Error> {
    let (value, marker) = match (value, marker) {
        (None, None) => return Ok(None),
        (Some(value), Some(marker)) => (value, marker),
        _ => return Err(Error::Invalid),
    };
    let contract = ReservationContract::from_value(value)?;
    let proof = PreparedReservation {
        fields: contract.fields.clone(),
        prepared_sha256: contract.prepared_sha256.clone(),
    };
    proof.validate()?;
    proof.validate_native_price(price)?;
    if let Some(legacy) = proof.legacy_precharge() {
        legacy.verify_native_cap(price, &proof.fields.bounds)?;
    }
    let marker: AdmissionMarker = serde_json::from_value(marker).map_err(|_| Error::Invalid)?;
    if marker != contract.admission_marker()
        || contract.fields.request_fingerprint != hex_digest(fingerprint)
        || contract.admission_spec_sha256 != hex_digest(spec)
        || contract.frozen_price_sha256 != typed_digest(price)?
    {
        return Err(Error::Conflict);
    }
    Ok(Some(contract))
}

impl ReservationContract {
    // Validated native SystemOne admissions bind exactly one prepared wire.
    pub(crate) fn systemone_binding(&self) -> Option<&ReservationBinding> {
        (self.fields.mode == "systemone_native_v1"
            && self.fields.binding.protocol == "systemone"
            && self.fields.fallbacks.is_empty())
            .then_some(&self.fields.binding)
    }

    pub(crate) fn channel_ids(&self) -> impl Iterator<Item = u64> + '_ {
        std::iter::once(self.fields.binding.upstream_id)
            .chain(self.fields.fallbacks.iter().map(|f| f.binding.upstream_id))
    }

    /// Both the route and dispatched wire body must match the frozen candidate.
    pub(crate) fn dispatched_binding(
        &self,
        route_id: &str,
        wire_sha256: &str,
    ) -> Option<&ReservationBinding> {
        if self.fields.binding.route_id == route_id && self.fields.wire_sha256 == wire_sha256 {
            return Some(&self.fields.binding);
        }
        self.fields
            .fallbacks
            .iter()
            .find(|f| f.binding.route_id == route_id && f.wire_sha256 == wire_sha256)
            .map(|f| &f.binding)
    }

    pub(crate) fn dispatched_channel(&self, route_id: &str, wire_sha256: &str) -> Option<u64> {
        self.dispatched_binding(route_id, wire_sha256)
            .map(|binding| binding.upstream_id)
    }
}

pub(crate) async fn load(
    tx: &mut sqlx::PgConnection,
    charge: &Charge,
) -> Result<Option<ReservationContract>, Error> {
    type Row = (
        Option<serde_json::Value>,
        Option<serde_json::Value>,
        Vec<u8>,
        Vec<u8>,
    );
    let (value, marker, fingerprint, spec): Row = sqlx::query_as(
        "SELECT e.detail,a.detail,r.fingerprint,r.spec_digest \
         FROM core_charging.requests r \
         LEFT JOIN core_charging.usage_events e ON e.request_id=r.id AND e.event_id=$2 \
         LEFT JOIN core_charging.usage_events a ON a.request_id=r.id AND a.event_id=$3 \
         WHERE r.id=$1",
    )
    .bind(&charge.id)
    .bind(EVENT_ID)
    .bind(ADMISSION_EVENT_ID)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Error::NotFound)?;
    let (value, marker) = match (value, marker) {
        (None, None) => return Ok(None),
        (Some(value), Some(marker)) => (value, marker),
        _ => return Err(Error::Invalid),
    };
    let contract = ReservationContract::from_value(value)?;
    let marker: AdmissionMarker = serde_json::from_value(marker).map_err(|_| Error::Invalid)?;
    contract.validate(charge)?;
    if marker != contract.admission_marker()
        || contract.fields.request_fingerprint != hex_digest(&fingerprint)
        || contract.admission_spec_sha256 != hex_digest(&spec)
    {
        return Err(Error::Conflict);
    }
    Ok(Some(contract))
}

pub(crate) async fn insert(
    tx: &mut sqlx::PgConnection,
    charge: &Charge,
    spec: &str,
    proof: &PreparedReservation,
) -> Result<(), Error> {
    let contract = proof.freeze(charge, spec)?;
    let marker = serde_json::to_value(contract.admission_marker()).map_err(|_| Error::Invalid)?;
    let value = contract.to_value()?;
    sqlx::query(
        "INSERT INTO core_charging.usage_events(request_id,event_id,detail) \
         VALUES ($1,$2,$3),($1,$4,$5)",
    )
    .bind(&charge.id)
    .bind(EVENT_ID)
    .bind(value)
    .bind(ADMISSION_EVENT_ID)
    .bind(marker)
    .execute(&mut *tx)
    .await?;
    Ok(())
}
// @context-fold end reservation-contract-storage

// @context-fold begin prepared-contract-unit-tests
#[cfg(test)]
mod tests {
    use super::*;

    fn prepared() -> PreparedReservation {
        PreparedReservation::context_max(
            "01".repeat(32),
            ReservationBinding {
                route_id: "synthetic-route".into(),
                target_id: 1,
                upstream_id: 2,
                protocol: "responses".into(),
                model_snapshot: "synthetic-model".into(),
                generation_url: "https://synthetic.invalid/v1/responses".into(),
                credential_ref: crate::routing::CredentialRef { id: 3, revision: 4 },
                credential_selection: None,
                payload_policy_sha256: "02".repeat(32),
                provider_contract_revision: "synthetic-v1".into(),
                projection_revision: "context_max_v1".into(),
                quote_version: 1,
            },
            "03".repeat(32),
            ReservationBounds {
                model_input_max: 100,
                input: 100,
                requested_output: 8,
                output: 8,
            },
            ReservationSemantics {
                input: "inclusive".into(),
                output: "includes_reasoning".into(),
                missing_cached_tokens_is_zero: true,
                missing_cache_creation_tokens_is_zero: false,
            },
        )
        .unwrap()
    }

    /// A test-only copy of D's binding shape, taken from commit 15bc9d98.
    /// This checks the source-level serde boundary, not execution by a D binary.
    #[derive(Debug, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct FrozenDBinding {
        route_id: String,
        target_id: u64,
        upstream_id: u64,
        protocol: String,
        model_snapshot: String,
        generation_url: String,
        credential_ref: crate::routing::CredentialRef,
        payload_policy_sha256: String,
        provider_contract_revision: String,
        projection_revision: String,
        quote_version: u64,
    }

    #[test]
    fn key_snapshot_fixed_golden_preserves_old_bytes_and_exposes_d_reader_boundary() {
        let golden: serde_json::Value = serde_json::from_str(include_str!(
            "../../../tests/fixtures/key_snapshot_contract_v1_golden.json"
        ))
        .unwrap();
        assert_eq!(golden["provenance"]["executed_by_real_d_binary"], false);
        let legacy = prepared();
        for (name, selection) in [
            ("legacy", None),
            (
                "selected",
                Some(CredentialSelection {
                    is_multi_key: true,
                    multi_key_index: 1,
                }),
            ),
        ] {
            let case = &golden[name];
            let expected_bytes = case["prepared_bytes"].as_str().unwrap().as_bytes();
            let expected_digest = case["prepared_sha256"].as_str().unwrap();
            let mut proof = legacy.clone();
            proof.fields.binding.credential_selection = selection;
            assert_eq!(serde_json::to_vec(&proof.fields).unwrap(), expected_bytes);
            assert_eq!(digest(expected_bytes), expected_digest);
            proof.prepared_sha256 = expected_digest.to_owned();
            proof.validate().unwrap();

            let contract_bytes = case["contract_bytes"].as_str().unwrap().as_bytes();
            let wire: serde_json::Value = serde_json::from_slice(contract_bytes).unwrap();
            let restored = ReservationContract::from_value(wire.clone()).unwrap();
            assert_eq!(restored.fields, proof.fields);
            assert_eq!(restored.prepared_sha256, expected_digest);
            assert_eq!(
                serde_json::to_vec(&restored.to_value().unwrap()).unwrap(),
                contract_bytes
            );

            let d_binding = serde_json::from_value::<FrozenDBinding>(wire["binding"].clone());
            if selection.is_none() {
                assert_eq!(legacy.digest(), expected_digest);
                assert_eq!(
                    serde_json::to_value(d_binding.unwrap()).unwrap(),
                    wire["binding"]
                );
            } else {
                assert!(
                    d_binding
                        .unwrap_err()
                        .to_string()
                        .contains("unknown field `credential_selection`"),
                    "D rejects a new binding even though the database schema did not change"
                );
                let mut stripped = proof.clone();
                stripped.fields.binding.credential_selection = None;
                assert!(
                    stripped.validate().is_err(),
                    "removing the field for D changes the accepted digest"
                );
                let mut wrong_credential = proof;
                wrong_credential.fields.binding.credential_ref.revision += 1;
                assert!(
                    wrong_credential.validate().is_err(),
                    "the chosen key revision and diagnostic ordinal remain bound together"
                );
            }
        }
    }

    #[test]
    fn key_snapshot_preserves_old_wire_and_binds_new_metadata_to_digest() {
        let legacy = prepared();
        let mut wire = serde_json::to_value(&legacy.fields).unwrap();
        assert!(wire["binding"].get("credential_selection").is_none());
        wire["prepared_sha256"] = legacy.digest().into();
        wire["admission_spec_sha256"] = "04".repeat(32).into();
        wire["frozen_price_sha256"] = "05".repeat(32).into();
        let old = ReservationContract::from_value(wire.clone()).unwrap();
        assert_eq!(old.fields.binding.credential_selection, None);
        assert_eq!(old.to_value().unwrap(), wire);

        let mut current = legacy.clone();
        current.fields.binding.credential_selection = Some(CredentialSelection {
            is_multi_key: true,
            multi_key_index: 1,
        });
        assert!(current.validate().is_err());
        current.prepared_sha256 = typed_digest(&current.fields).unwrap();
        current.validate().unwrap();
        assert_ne!(current.digest(), legacy.digest());

        current
            .fields
            .binding
            .credential_selection
            .as_mut()
            .unwrap()
            .multi_key_index = 0;
        assert!(
            current.validate().is_err(),
            "ordinal is part of the accepted contract"
        );
        current.prepared_sha256 = typed_digest(&current.fields).unwrap();
        current.validate().unwrap();

        current.fields.binding.credential_selection = Some(CredentialSelection {
            is_multi_key: false,
            multi_key_index: 1,
        });
        current.prepared_sha256 = typed_digest(&current.fields).unwrap();
        assert!(
            current.validate().is_err(),
            "a single key cannot have a nonzero ordinal"
        );
    }

    #[test]
    fn legacy_amounts_bind_to_prepared_receipt_without_changing_native_wire() {
        let native = prepared();
        let mut wire = serde_json::to_value(&native.fields).unwrap();
        assert!(wire.get("legacy_precharge").is_none());
        wire["prepared_sha256"] = native.digest().into();
        wire["admission_spec_sha256"] = "04".repeat(32).into();
        wire["frozen_price_sha256"] = "05".repeat(32).into();
        let old = ReservationContract::from_value(wire.clone()).unwrap();
        assert_eq!(old.to_value().unwrap(), wire);

        let estimate = LegacyOrdinaryEstimate {
            options: super::super::legacy_precharge::SourceOptions {
                preconsumed_tokens: 5000,
                count_token: true,
                get_media_token: true,
                get_media_token_not_stream: false,
            },
            prompt_tokens: 10,
            explicit_max_tokens: None,
            input_rate: 160_000,
            group_ppm: 1_000_000,
            model_ratio_bits: 0.08_f64.to_bits(),
            group_ratio_bits: 1.0_f64.to_bits(),
            source_free_model: false,
            trust: None,
            source_tariff: None,
        };
        let mut legacy = native.clone();
        legacy.fields.legacy_precharge = Some(LegacyPrechargeAuthorization::Cc52OrdinaryWalletV1 {
            source_contract_sha256: "06".repeat(32),
            estimate_sha256: typed_digest(&estimate).unwrap(),
            estimate,
            estimated_hold: 400,
            operator_max_billable: 210_944,
            derive_native_reservation: false,
        });
        let old_wire =
            serde_json::to_value(legacy.fields.legacy_precharge.as_ref().unwrap()).unwrap();
        assert!(old_wire.get("derive_native_reservation").is_none());
        let decoded: LegacyPrechargeAuthorization =
            serde_json::from_value(old_wire.clone()).unwrap();
        assert!(!decoded.derives_native_reservation());
        assert_eq!(serde_json::to_value(decoded).unwrap(), old_wire);
        assert!(legacy.validate().is_err()); // original native digest cannot authorize the new policy
        legacy.prepared_sha256 = typed_digest(&legacy.fields).unwrap();
        legacy.validate().unwrap();
        let mut frozen = old;
        frozen.fields = legacy.fields.clone();
        frozen.prepared_sha256 = legacy.prepared_sha256.clone();
        assert_eq!(
            ReservationContract::from_value(frozen.to_value().unwrap()).unwrap(),
            frozen
        );

        let Some(LegacyPrechargeAuthorization::Cc52OrdinaryWalletV1 { estimated_hold, .. }) =
            &mut legacy.fields.legacy_precharge
        else {
            unreachable!()
        };
        *estimated_hold = 210_945;
        legacy.prepared_sha256 = typed_digest(&legacy.fields).unwrap();
        assert!(legacy.validate().is_err());
    }

    #[test]
    fn legacy_trust_requires_actor_policy_basis_discount_and_decay() {
        let value = serde_json::json!({
            "user_id": 2, "policy_revision": 1, "basis_revision": 2,
            "effective_level": 2, "level_source": "automatic",
            "discount": {"numerator": 9, "denominator": 10},
            "evaluated_at": 100, "next_decay_at": 200,
            "evidence_digest": vec![1_u8; 32],
        });
        let expected: crate::billing::trust_pricing::FrozenTrustPrice =
            serde_json::from_value(value.clone()).unwrap();
        for key in [
            "user_id",
            "policy_revision",
            "basis_revision",
            "next_decay_at",
        ] {
            let mut changed = value.clone();
            changed[key] = (changed[key].as_i64().unwrap() + 1).into();
            let actual = serde_json::from_value(changed).unwrap();
            assert_eq!(
                verify_legacy_trust(Some(&expected), Some(&actual)),
                Err(Error::Conflict)
            );
        }
        let mut changed = value.clone();
        changed["discount"] = serde_json::json!({"numerator": 4, "denominator": 5});
        let actual = serde_json::from_value(changed).unwrap();
        assert_eq!(
            verify_legacy_trust(Some(&expected), Some(&actual)),
            Err(Error::Conflict)
        );
        let mut changed = value;
        changed["evaluated_at"] = 101.into();
        changed["evidence_digest"] = serde_json::json!(vec![2_u8; 32]);
        let actual = serde_json::from_value(changed).unwrap();
        assert_eq!(verify_legacy_trust(Some(&expected), Some(&actual)), Ok(()));
        assert_eq!(
            verify_legacy_trust(None, Some(&expected)),
            Err(Error::Conflict)
        );
        assert_eq!(
            verify_legacy_trust(Some(&expected), None),
            Err(Error::Conflict)
        );
    }

    #[test]
    fn prepared_contract_digest_binds_wire_route_and_credential_revision() {
        let original = prepared();
        for variant in 0..3 {
            let mut fields = original.fields.clone();
            match variant {
                0 => fields.wire_sha256 = "04".repeat(32),
                1 => fields.binding.route_id = "other-route".into(),
                _ => fields.binding.credential_ref.revision += 1,
            }
            let changed = PreparedReservation::context_max(
                fields.request_fingerprint,
                fields.binding,
                fields.wire_sha256,
                fields.bounds,
                fields.semantics,
            )
            .unwrap();
            assert_ne!(changed.digest(), original.digest());
        }
        assert!(
            original
                .verify_basis(ReservationBasis::Tokens {
                    input: 99,
                    output: 8
                })
                .is_err()
        );
        assert!(
            original
                .verify_basis(ReservationBasis::Tokens {
                    input: 100,
                    output: 8
                })
                .is_ok()
        );
    }

    #[test]
    fn prepared_contract_requires_explicit_null_and_rejects_changed_digest() {
        let proof = prepared();
        let mut value = serde_json::to_value(&proof.fields).unwrap();
        value["prepared_sha256"] = proof.prepared_sha256.clone().into();
        value["admission_spec_sha256"] = "04".repeat(32).into();
        value["frozen_price_sha256"] = "05".repeat(32).into();
        assert!(ReservationContract::from_value(value.clone()).is_ok());
        value.as_object_mut().unwrap().remove("counter");
        assert!(ReservationContract::from_value(value).is_err());
        let mut corrupted = proof;
        corrupted.fields.bounds.output += 1;
        assert!(corrupted.validate().is_err());
    }

    #[test]
    fn input_only_contract_requires_zero_output_and_its_own_protocol() {
        for protocol in ["embeddings", "rerank"] {
            let source = prepared();
            let mut binding = source.fields.binding.clone();
            binding.protocol = protocol.into();
            let native = PreparedReservation::input_only(
                source.fields.request_fingerprint,
                binding,
                source.fields.wire_sha256,
                100,
                source.fields.semantics,
            )
            .unwrap();
            assert!(
                native
                    .verify_basis(ReservationBasis::Tokens {
                        input: 100,
                        output: 0
                    })
                    .is_ok()
            );
            assert!(
                native
                    .verify_basis(ReservationBasis::Tokens {
                        input: 100,
                        output: 1
                    })
                    .is_err()
            );
            assert_eq!(native.fields.bounds.output, 0);
            assert_eq!(native.fields.semantics.output, "no_output_tokens");
            let mut changed = native.fields.clone();
            changed.binding.protocol = "chat".into();
            assert!(
                PreparedReservation::input_only(
                    changed.request_fingerprint,
                    changed.binding,
                    changed.wire_sha256,
                    100,
                    changed.semantics,
                )
                .is_err()
            );
        }
    }

    #[test]
    fn prepared_contract_systemone_preserves_input_only_pricing() {
        let source = prepared();
        let mut binding = source.fields.binding.clone();
        binding.protocol = "systemone".into();
        let native = PreparedReservation::systemone_input_only(
            source.fields.request_fingerprint,
            binding,
            source.fields.wire_sha256,
            100,
            source.fields.semantics,
        )
        .unwrap();
        let basis = ReservationBasis::Tokens {
            input: 100,
            output: 0,
        };
        let mut request = super::super::Request {
            id: "native-input-only".into(),
            fingerprint: [1; 32],
            price: super::super::Price {
                rounding: None,
                tool: None,
                text_request: None,
                audio: None,
                grounding: None,

                user_trust: None,
                image: None,
                upstream_cost_group_ppm: None,
                tiered: None,
                version: "v1".into(),
                model: "jev-native".into(),
                group: "allowed".into(),
                input_per_million: 1_000_000,
                cached_per_million: 0,
                output_per_million: 0,
            },
            reserve: 100,
            lease_seconds: 60,
            maximum_seconds: 60,
        };
        assert!(native.verify_request(&request, basis).is_ok());
        assert_eq!(native.fields.bounds.requested_output, 0);
        assert_eq!(native.fields.bounds.output, u64::from(u32::MAX));
        assert_eq!(
            native.fields.semantics.output,
            "unpriced_systemone_metadata"
        );
        assert!(
            native
                .verify_basis(ReservationBasis::Tokens {
                    input: 100,
                    output: 1
                })
                .is_err()
        );
        // A native receipt can contain many output tokens; allowing this mode
        // with even a positive fractional output price would under-reserve.
        request.price.output_per_million = 1;
        assert!(native.verify_request(&request, basis).is_err());
    }
}
// @context-fold end prepared-contract-unit-tests
