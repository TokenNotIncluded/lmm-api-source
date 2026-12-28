//! Rust-owned model HTTP entry. No Go proxy and no simulated money adapter.
//!
//! Numeric-loopback test suppliers and explicitly configured HTTPS providers
//! share bounded transports and the real Core ledger. Text stream checkpoints
//! and image receipts are durable; unknown supplier usage retains its hold.
pub(crate) mod assistant_execution;
pub(crate) mod assistant_gift;
pub mod audio;
mod billing;
mod catalog;
mod channel_health;
pub(crate) mod channel_operations;
pub(crate) mod codewhale;
pub(crate) use channel_operations::BalanceProbeInput;
mod channel_affinity;
mod checkpoints;
mod credential_registry;
mod honeypot;
mod image_api;
pub mod image_execution;
pub mod image_http;
pub mod image_internal;
mod image_provider;
pub(crate) use image_provider::ImageResponseFormat;
mod input_api;
mod legacy_keys;
pub(crate) mod legacy_precharge;
mod legacy_tiered_precharge;
mod native;
mod native_host;
mod native_http;
mod native_models;
pub mod pricing;
mod provider_policy;
mod responses_continuity;
pub use responses_continuity::{ContinuityRecoveryCursor, RecoveryPage};
#[cfg(all(test, unix))]
mod responses_continuity_independent;
#[cfg(all(test, unix))]
mod responses_continuity_review_independent;
#[cfg(all(test, unix))]
mod responses_continuity_review_support;
#[cfg(test)]
mod responses_fault_support;
mod responses_native;
#[cfg(test)]
mod responses_plan_observer;
mod responses_websocket;
#[cfg(all(test, unix))]
mod responses_websocket_tests;
mod retry_guard;
mod routing;
#[cfg(test)]
mod selected_bound_tests;
mod systemone;
#[cfg(test)]
mod text_request_tests;
mod tool_api;
pub mod trusted_delegation;

use crate::{
    billing::{charging::Charging, transactional_ledger::TransactionalLedger},
    identity::{IdentityError, IdentityStore, Principal},
    relay::{self, ClientProtocol, Limits, Relay, RelayError, RequestContext},
};
use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::{ConnectInfo, DefaultBodyLimit, State, rejection::ExtensionRejection},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use rand::Rng as _;
use rand::rngs::SysRng;
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use std::{
    collections::BTreeMap,
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex},
    time::Duration,
};

pub use catalog::{CatalogError, CatalogSurface, CatalogV1};
pub use honeypot::{HoneypotCredential, HoneypotGateway};
pub use provider_policy::{
    DiscoveryMetadata, ExternalModelContext, ProviderPolicy, ResponsesContinuityContract,
};
pub use routing::UpstreamCredential;
pub const SCHEMA: &str = include_str!("../schema/model_gateway.sql");

/// Conservative, server-owned limits. The input ceiling must cover the
/// configured provider/model context, including tool and message framing.
#[derive(Clone, Copy)]
pub struct ChargePolicy {
    pub input_token_ceiling: i64,
    pub lease_seconds: i64,
}

struct Operation {
    route_plan: Option<routing::Pending>,
    secret: String,
    group: String,
    worker: [u8; 32],
    fingerprint: [u8; 32],
    selected: Option<routing::Selected>,
    output_token_ceiling: u32,
    peer: Option<IpAddr>,
    oauth_issuer: Option<crate::identity::grants::LmmIssuer>,
}

struct Bridge {
    pool: PgPool,
    charging: Charging,
    routing: Arc<crate::routing::Router>,
    credentials: credential_registry::CredentialRegistry,
    active: Mutex<BTreeMap<String, Operation>>,
    channel_manager: std::sync::OnceLock<std::sync::Weak<crate::channel_http::ManagedChannels>>,
    health_refresh: tokio::sync::Mutex<()>,
    recovery_cursor: tokio::sync::Mutex<Option<String>>,
    activation_recovery_cursor: tokio::sync::Mutex<Option<String>>,
    #[cfg(test)]
    review_plan_traces: Mutex<Option<Arc<Mutex<Vec<responses_plan_observer::PlanTrace>>>>>,
    policy: ChargePolicy,
    provider_policy: ProviderPolicy,
    legacy_precharge: std::sync::OnceLock<Vec<legacy_precharge::SourceContract>>,
    #[allow(dead_code)]
    total_timeout: Duration,
}

#[derive(Clone)]
pub struct ModelGateway {
    identity: IdentityStore,
    access: Arc<BTreeMap<i64, String>>,
    bridge: Arc<Bridge>,
    relay: Relay,
    retry_guard: Arc<retry_guard::Guard>,
    limits: Limits,
    local_streaming: bool,
    responses_websocket: bool,
    responses_websocket_origins: Arc<Vec<reqwest::Url>>,
    honeypot: Option<HoneypotGateway>,
    legacy_keys: Option<Arc<legacy_keys::Aliases>>,
    catalog_surface: Arc<CatalogSurface>,
    oauth2: Option<crate::identity::grants::LmmIssuer>,
    images: Option<image_execution::ImageService>,
    audio_rules: Arc<Vec<audio::AudioRule>>,
    systemone: native_host::Host,
    native_http: native_host::Host,
    channel_secret_key: Option<Arc<zeroize::Zeroizing<Vec<u8>>>>,
    #[cfg(test)]
    balance_probe_loopback: Option<channel_operations::BalanceProbeLoopback>,
}

impl ModelGateway {
    /// Configure the initial wallet hold in basis points for every model and group.
    pub fn with_wallet_initial_hold(self, bps: u16) -> Result<Self, RelayError> {
        self.bridge
            .charging
            .configure_wallet_initial_hold(bps)
            .map_err(|_| RelayError::Invalid("invalid wallet_initial_hold_bps"))?;
        Ok(self)
    }

    /// The site may absorb the cost of a single failed text attempt. This
    /// policy never grants permission to dispatch another request.
    pub(crate) fn with_wallet_error_waivers(self, statuses: Vec<u16>) -> Result<Self, RelayError> {
        self.bridge
            .charging
            .configure_wallet_error_waivers(statuses)
            .map_err(|_| RelayError::Invalid("invalid wallet_error_waiver_statuses"))?;
        Ok(self)
    }

    pub(crate) fn model_charging(&self) -> Charging {
        self.bridge.charging.clone()
    }

    pub(crate) fn with_legacy_precharge(
        self,
        contracts: Vec<legacy_precharge::SourceContract>,
    ) -> Result<Self, RelayError> {
        let mut seen = std::collections::BTreeSet::new();
        for contract in &contracts {
            contract.validate()?;
            if !seen.insert((
                contract.upstream_id,
                &contract.upstream_model,
                &contract.model,
                contract
                    .source_tariff
                    .as_ref()
                    .and_then(|origin| origin["group"].as_str()),
            )) {
                return Err(RelayError::Invalid(
                    "duplicate legacy precharge source contract",
                ));
            }
        }
        self.bridge
            .legacy_precharge
            .set(contracts)
            .map_err(|_| RelayError::Conflict)?;
        Ok(self)
    }

    /// Host-only equality check for isolated moderation credential loading.
    /// Returns no credential material and never stops at the first match.
    pub(crate) fn contains_credential(&self, secret: &str) -> bool {
        self.bridge.credentials.contains_secret(secret)
            | self
                .images
                .as_ref()
                .is_some_and(|images| images.contains_credential(secret))
    }

    /// All credentials, group grants and routing snapshots are supplied by the
    /// Rust host. No client field can choose a URL, upstream key, payer or price.
    /// The real charging and ledger adapters share this exact PostgreSQL pool.
    pub fn new(
        pool: PgPool,
        routing: Arc<crate::routing::Router>,
        credentials: Vec<UpstreamCredential>,
        key_groups: BTreeMap<i64, String>,
        limits: Limits,
        policy: ChargePolicy,
    ) -> Result<Self, RelayError> {
        Self::new_with_provider_policy(
            pool,
            routing,
            credentials,
            key_groups,
            limits,
            policy,
            ProviderPolicy::default(),
        )
    }

    /// The host freezes reviewed context bounds before sharing the gateway.
    pub fn new_with_provider_policy(
        pool: PgPool,
        routing: Arc<crate::routing::Router>,
        credentials: Vec<UpstreamCredential>,
        key_groups: BTreeMap<i64, String>,
        limits: Limits,
        policy: ChargePolicy,
        provider_policy: ProviderPolicy,
    ) -> Result<Self, RelayError> {
        limits.validate()?;
        let longest_request = limits
            .generation_target_timeout_limit
            .unwrap_or(limits.total_timeout);
        if policy.input_token_ceiling <= 0
            || policy.input_token_ceiling > 16_000_000
            || !(1..=3600).contains(&policy.lease_seconds)
            || limits.connect_retries != 0
            || longest_request + limits.hook_timeout * 2 + Duration::from_secs(2)
                >= Duration::from_secs(policy.lease_seconds as u64)
            || key_groups
                .iter()
                .any(|(id, group)| *id <= 0 || group.is_empty())
        {
            return Err(RelayError::Invalid("unsafe model gateway policy"));
        }
        let credentials = routing::credential_map(credentials)?;
        for group in key_groups.values() {
            routing
                .catalog(group)
                .map_err(|_| RelayError::RouteUnavailable)?;
        }
        let catalog_surface = Arc::new(CatalogSurface::from_gateway_with_provider_policy(
            routing.clone(),
            &credentials,
            &limits,
            &provider_policy,
            policy.input_token_ceiling,
        ));
        let bridge = Arc::new(Bridge {
            pool: pool.clone(),
            charging: Charging::new(pool.clone(), Arc::new(TransactionalLedger)),
            routing,
            credentials: credential_registry::CredentialRegistry::new(credentials),
            active: Mutex::new(BTreeMap::new()),
            channel_manager: std::sync::OnceLock::new(),
            health_refresh: tokio::sync::Mutex::new(()),
            recovery_cursor: tokio::sync::Mutex::new(None),
            activation_recovery_cursor: tokio::sync::Mutex::new(None),
            #[cfg(test)]
            review_plan_traces: Mutex::new(None),
            policy,
            provider_policy,
            legacy_precharge: std::sync::OnceLock::new(),
            total_timeout: limits.total_timeout,
        });
        let relay = Relay::new(bridge.clone(), bridge.clone(), limits.clone())?;
        Ok(Self {
            identity: IdentityStore::from_pool(pool).with_dashboard_routing(bridge.routing.clone()),
            access: Arc::new(key_groups),
            bridge,
            relay,
            retry_guard: Arc::default(),
            systemone: native_host::Host::new(limits.max_in_flight.min(2)),
            native_http: native_host::Host::new(limits.max_in_flight.min(4)),
            limits,
            local_streaming: false,
            responses_websocket: false,
            responses_websocket_origins: Arc::new(Vec::new()),
            honeypot: None,
            legacy_keys: None,
            catalog_surface,
            oauth2: None,
            images: None,
            audio_rules: Arc::new(Vec::new()),
            channel_secret_key: None,
            #[cfg(test)]
            balance_probe_loopback: None,
        })
    }

    pub fn with_audio_rules(mut self, rules: Vec<audio::AudioRule>) -> Result<Self, RelayError> {
        audio::http::validate_rules(&rules)?;
        self.audio_rules = Arc::new(rules);
        Ok(self)
    }

    pub(crate) fn with_image_service(mut self, images: image_execution::ImageService) -> Self {
        self.images = Some(images);
        self
    }
    pub fn image_service(&self) -> Option<&image_execution::ImageService> {
        self.images.as_ref()
    }

    /// Explicit host opt-in for the numeric-loopback synthetic provider mode.
    /// This does not enable external suppliers or certify their token bounds.
    pub fn with_local_streaming(mut self) -> Self {
        self.local_streaming = true;
        self
    }

    pub(crate) fn with_responses_websocket_origins(
        mut self,
        origins: Vec<String>,
    ) -> Result<Self, RelayError> {
        if origins.len() > 16 {
            return Err(RelayError::Invalid("too many WebSocket origins"));
        }
        let origins = origins
            .iter()
            .map(|raw| responses_websocket::parse_origin(raw))
            .collect::<Result<Vec<_>, _>>()?;
        self.responses_websocket_origins = Arc::new(origins);
        Ok(self)
    }

    pub(crate) fn with_responses_websocket(mut self) -> Self {
        self.responses_websocket = true;
        self
    }

    /// Enable Core-owned moderation policy. This cannot supply or modify the
    /// ordinary provider router, charging adapter or upstream credentials.
    pub fn with_honeypot(mut self, honeypot: HoneypotGateway) -> Self {
        self.honeypot = Some(honeypot);
        self
    }

    /// Load owner-installed wire aliases and their separately pinned credential
    /// mapping receipt. This does not approve or perform a credential migration.
    ///
    /// # Errors
    /// Rejects mismatched source material, duplicate aliases or invalid mappings.
    /// Call `verify_legacy_key_aliases` before constructing its HTTP router.
    pub fn with_legacy_key_aliases(
        mut self,
        manifest: &[u8],
        credential_receipt: &[u8],
    ) -> Result<Self, RelayError> {
        if self.legacy_keys.is_some() {
            return Err(RelayError::Invalid(
                "duplicate legacy key alias configuration",
            ));
        }
        self.legacy_keys = Some(Arc::new(legacy_keys::Aliases::parse(
            manifest,
            credential_receipt,
        )?));
        Ok(self)
    }

    /// Verify immutable alias bindings against the actual target, using only a
    /// read-only transaction. Unconfigured gateways acquire no connection.
    ///
    /// # Errors
    /// Missing rows, conflicts, target mismatches and database failures prevent
    /// readiness. Revocation and current authority remain checked per request.
    pub async fn verify_legacy_key_aliases(&mut self) -> Result<(), RelayError> {
        if let Some(aliases) = &mut self.legacy_keys {
            Arc::make_mut(aliases).verify(&self.bridge.pool).await?;
        }
        Ok(())
    }

    pub fn streaming_enabled(&self) -> bool {
        self.local_streaming
    }

    /// Share the same published router with the authenticated dashboard catalog.
    /// This exposes configuration, never upstream credential material.
    pub fn dashboard_routing(&self) -> Arc<crate::routing::Router> {
        self.bridge.routing.clone()
    }

    /// Rebuild the OAuth metadata view after an authenticated durable publication.
    pub(crate) fn refresh_catalog(&self) -> Result<(), catalog::CatalogError> {
        let credentials = self
            .bridge
            .credentials
            .snapshot()
            .map_err(|_| CatalogError::Unavailable)?;
        self.catalog_surface.refresh(
            &credentials,
            &self.limits,
            &self.bridge.provider_policy,
            self.bridge.policy.input_token_ceiling,
        )
    }

    /// The installer loads a dedicated private 32-byte key. Neither HTTP nor
    /// channel records can supply or replace this encryption authority.
    pub fn with_channel_secret_key(mut self, key: &[u8]) -> Result<Self, RelayError> {
        if key.len() != 32 {
            return Err(RelayError::Invalid("invalid channel secret key"));
        }
        self.channel_secret_key = Some(Arc::new(zeroize::Zeroizing::new(key.to_vec())));
        Ok(self)
    }

    pub(crate) fn channel_secret_key(&self) -> Option<&[u8]> {
        self.channel_secret_key.as_deref().map(|key| key.as_slice())
    }

    pub(crate) fn channel_key_preview(
        &self,
        reference: crate::routing::CredentialRef,
    ) -> Option<String> {
        self.bridge
            .credentials
            .preview(&(reference.id, reference.revision))
    }

    /// The read-only OAuth issuer receives this server-created opaque surface.
    /// A disabled or stale surface returns unavailable without changing traffic.
    pub fn oauth_catalog_surface(&self) -> Arc<CatalogSurface> {
        self.catalog_surface.clone()
    }

    /// Host-supplied issuer bound to this same actual model gateway. It does
    /// not make a general OAuth token a native credential or funding authority.
    pub fn with_oauth2_issuer(mut self, issuer: crate::identity::grants::LmmIssuer) -> Self {
        self.oauth2 = Some(issuer);
        self
    }
    async fn authorize_request(
        &self,
        actor: &ModelIdentity,
        secret: &str,
        model: &str,
        group: &str,
        peer: Option<IpAddr>,
    ) -> Result<(), IdentityError> {
        if let ModelIdentity::OAuth(original) = actor {
            let issuer = self.oauth2.as_ref().ok_or(IdentityError::Unauthorized)?;
            let mut tx = self.bridge.pool.begin().await?;
            let current = issuer
                .authorize_model_in_transaction(&mut tx, secret, Some(model), Some(group))
                .await?;
            if current.grant_id() != original.grant_id()
                || current.access_id() != original.access_id()
                || current.user_id() != original.user_id()
            {
                return Err(IdentityError::Unauthorized);
            }
            tx.commit().await?;
            Ok(())
        } else {
            self.identity
                .authorize_model_request(secret, model, peer, group)
                .await
                .map(|_| ())
        }
    }
    async fn unavailable_model_error(
        &self,
        principal: &ModelIdentity,
        secret: &str,
        peer: Option<IpAddr>,
        model: &str,
        groups: &[String],
    ) -> RelayError {
        let names = match self.bridge.routing.scoped_model_names(model, groups) {
            Ok(names) if names.is_empty() => return RelayError::RouteUnavailable,
            Ok(names) => names,
            Err(error) => return model_route_error(error),
        };
        let mut permitted_name = false;
        for name in names {
            if let Some(canonical) = name.canonical.as_deref() {
                match self
                    .authorize_request(principal, secret, canonical, name.group, peer)
                    .await
                {
                    Ok(()) => return RelayError::RouteUnavailable,
                    Err(IdentityError::Forbidden) if canonical == name.requested => continue,
                    Err(IdentityError::Forbidden) => (),
                    Err(error) => return identity_error(error),
                }
            }
            // Apply the same check to an absent spelling and an alias of an inaccessible model.
            match self
                .authorize_request(principal, secret, name.requested, name.group, peer)
                .await
            {
                Ok(()) => permitted_name = true,
                Err(IdentityError::Forbidden) => (),
                Err(error) => return identity_error(error),
            }
        }
        if permitted_name {
            RelayError::ModelNotFound
        } else {
            RelayError::Forbidden
        }
    }

    async fn authorize_model_plans(
        &self,
        principal: &ModelIdentity,
        secret: &str,
        peer: Option<IpAddr>,
        model: &str,
        groups: &[String],
        plans: Vec<crate::routing::RoutePlan>,
    ) -> Result<Vec<crate::routing::RoutePlan>, RelayError> {
        let cross_group = if plans.len() > 1 && principal.key_id().is_some() {
            match self.identity.api_key_cross_group_retry(secret).await {
                Ok(allowed) => allowed,
                Err(error) => return Err(identity_error(error)),
            }
        } else {
            false
        };
        let mut authorized = Vec::new();
        for plan in plans {
            if authorized
                .first()
                .is_some_and(|first: &crate::routing::RoutePlan| {
                    first.canonical_model() != plan.canonical_model()
                })
            {
                continue;
            }
            match self
                .authorize_request(
                    principal,
                    secret,
                    plan.canonical_model(),
                    plan.group(),
                    peer,
                )
                .await
            {
                Ok(()) => authorized.push(plan),
                Err(IdentityError::Forbidden) => continue,
                Err(error) => return Err(identity_error(error)),
            }
            if !cross_group {
                break;
            }
        }
        if authorized.is_empty() {
            return Err(self
                .unavailable_model_error(principal, secret, peer, model, groups)
                .await);
        }
        Ok(authorized)
    }

    pub fn router(&self) -> Router {
        let responses = post(responses);
        let responses = if self.responses_websocket {
            responses.get(responses_websocket::upgrade)
        } else {
            responses
        };
        let router = Router::new()
            .route("/v1/models", get(models))
            .route("/v1/chat/completions", post(chat))
            .route(
                "/api/oauth2/openai/v1/chat/completions",
                post(codewhale::chat),
            )
            .route("/v1/responses", responses)
            .route("/v1/messages", post(native::messages))
            .route("/v1beta/models", get(native_models::gemini_list))
            .route(
                "/v1beta/models/{*action}",
                post(native::gemini).get(native_models::gemini_get),
            )
            .layer(DefaultBodyLimit::max(self.limits.request_bytes))
            .with_state(self.clone());
        let router = router.merge(systemone::router(self.clone()));
        let router = router.merge(input_api::router(self.clone()));
        let router = router.merge(tool_api::router(self.clone()));
        let router = if self.images.is_some() {
            router.merge(image_api::router(self.clone()))
        } else {
            router
        };
        let router = if self.legacy_keys.is_some() {
            router.layer(axum::middleware::from_fn_with_state(
                self.clone(),
                legacy_keys::normalize,
            ))
        } else {
            router
        };
        if self.responses_websocket {
            // Outer layer: normalize browser credentials before legacy aliases.
            router.layer(axum::middleware::from_fn(responses_websocket::credentials))
        } else {
            router
        }
    }

    /// Keep API-key compatibility reads under the same verified legacy wire
    /// aliases as model requests. Native keys work when no aliases are loaded.
    pub fn key_read_router(&self, pool: PgPool) -> Router {
        let prices = crate::pricing_http::PricingHttp::from_gateway(pool.clone(), self);
        let router = crate::native_key_read::router_with_prices(pool, prices);
        if self.legacy_keys.is_some() {
            router.layer(axum::middleware::from_fn_with_state(
                self.clone(),
                legacy_keys::normalize,
            ))
        } else {
            router
        }
    }

    pub async fn drain(&self, grace: Duration) -> relay::DrainReport {
        let (normal, marked, images, systemone, native) = tokio::join!(
            self.relay.drain(grace),
            async {
                if let Some(honeypot) = &self.honeypot {
                    honeypot.drain(grace).await
                } else {
                    relay::DrainReport {
                        cancelled: 0,
                        remaining: 0,
                    }
                }
            },
            async {
                if let Some(images) = &self.images {
                    images.drain(grace).await
                } else {
                    0
                }
            },
            self.systemone.drain(grace),
            self.native_http.drain(grace),
        );
        relay::DrainReport {
            cancelled: normal.cancelled.saturating_add(marked.cancelled),
            remaining: normal
                .remaining
                .saturating_add(marked.remaining)
                .saturating_add(images)
                .saturating_add(systemone)
                .saturating_add(native),
        }
    }

    /// Trusted host recovery only; never an HTTP/client/Go action. Expired
    /// dispatches keep their holds pending authoritative provider evidence.
    // @mark model.recovery role=host
    pub async fn recover_expired(&self, limit: i64) -> Result<usize, RelayError> {
        let recovered = self
            .bridge
            .charging
            .recover_expired(limit)
            .await
            .map_err(billing::error)?;
        if let Some(images) = &self.images {
            images
                .recover_receipts(limit)
                .await
                .map_err(|_| RelayError::BillingUnavailable)?;
        }
        self.bridge
            .charging
            .reconcile_audio_receipts(limit)
            .await
            .map_err(billing::error)?;
        Ok(recovered.len())
    }

    /// Trusted host-only recovery. A process restart can settle a previously
    /// completed local stream from its durable terminal observation, through
    /// the original charging CAS and immutable payer/price. Partial streams
    /// remain frozen. Call recover_expired first; never expose this as an API.
    pub async fn reconcile_completed_streams(&self, limit: i32) -> Result<usize, RelayError> {
        self.bridge.reconcile_completed_streams(limit).await
    }

    /// Host-only fallback after the normal recovery pass; never a request API.
    pub async fn waive_expired_wallet_holds(&self, limit: i64) -> Result<usize, RelayError> {
        self.bridge
            .charging
            .waive_expired_wallet_holds(limit)
            .await
            .map_err(billing::error)
    }

    async fn authenticate(
        &self,
        headers: &HeaderMap,
    ) -> Result<(ModelIdentity, String, Vec<String>), RelayError> {
        let raw =
            one_header(headers, header::AUTHORIZATION.as_str())?.ok_or(RelayError::Unauthorized)?;
        let (scheme, secret) = raw.split_once(' ').ok_or(RelayError::Unauthorized)?;
        if !scheme.eq_ignore_ascii_case("Bearer") {
            return Err(RelayError::Unauthorized);
        }
        if secret.starts_with("lmm_at_") {
            if ["x-api-key", "x-goog-api-key", "x-auth-session"]
                .iter()
                .any(|name| headers.contains_key(*name))
            {
                return Err(RelayError::Invalid("ambiguous credential headers"));
            }
            let issuer = self.oauth2.as_ref().ok_or(RelayError::Unauthorized)?;
            let mut tx = self
                .bridge
                .pool
                .begin()
                .await
                .map_err(|_| RelayError::BillingUnavailable)?;
            let source = issuer
                .authorize_model_in_transaction(&mut tx, secret, None, None)
                .await
                .map_err(identity_error)?;
            let mut groups = source.groups().map_err(identity_error)?;
            if let Some(selector) = one_header(headers, "x-lmm-group")? {
                let selected = crate::identity::grants::decode_group_selector(selector)
                    .map_err(identity_error)?;
                if !groups.contains(&selected) {
                    return Err(RelayError::Forbidden);
                }
                groups = vec![selected];
            }
            tx.commit()
                .await
                .map_err(|_| RelayError::BillingUnavailable)?;
            self.bridge.refresh_route_health().await?;
            return Ok((ModelIdentity::OAuth(source), secret.to_owned(), groups));
        }
        let (principal, groups) = self
            .identity
            .api_key_routes(secret, &self.access)
            .await
            .map_err(identity_error)?;
        if groups.is_empty() {
            return Err(RelayError::Forbidden);
        }
        self.bridge.refresh_route_health().await?;
        Ok((ModelIdentity::Native(principal), secret.to_owned(), groups))
    }
}

fn model_route_error(error: crate::routing::RoutingError) -> RelayError {
    use crate::routing::RoutingError;
    match error {
        RoutingError::InvalidRequest | RoutingError::ConflictingSpeed => {
            RelayError::Invalid("invalid model identifier or speed")
        }
        _ => RelayError::RouteUnavailable,
    }
}

fn session_affinity(
    headers: &HeaderMap,
    principal: &ModelIdentity,
    cache: Option<relay::PromptCacheHint<'_>>,
) -> Result<Option<[u8; 32]>, RelayError> {
    let (domain, value): (&[u8], &[u8]) =
        if let Some(session) = one_header(headers, "x-lmm-session-id")? {
            if session.is_empty()
                || session.len() > 256
                || !session.bytes().all(|byte| byte.is_ascii_graphic())
            {
                return Err(RelayError::Invalid("invalid model session identifier"));
            }
            // Keep the existing explicit-session routing assignment byte-for-byte.
            (b"lmm-model-session-scope-v1\0", session.as_bytes())
        } else {
            use relay::PromptCacheHint::*;
            match cache {
                Some(OpenAiKey(key)) if !key.is_empty() => {
                    (b"lmm-openai-cache-route-v1\0", key.as_bytes())
                }
                Some(AnthropicUser(user)) => (b"lmm-anthropic-cache-user-v1\0", user.as_bytes()),
                Some(AnthropicPrefix(prefix)) => {
                    let bytes = prefix.as_bytes();
                    (
                        b"lmm-anthropic-cache-prefix-v1\0",
                        &bytes[..bytes.len().min(4096)],
                    )
                }
                _ => return Ok(None),
            }
        };
    let mut digest = Sha256::new();
    digest.update(domain);
    digest.update(principal.user_id().to_be_bytes());
    if let Some(key) = principal.key_id() {
        digest.update(key.to_be_bytes());
    } else {
        digest.update(b"oauth\0");
        digest.update(
            principal
                .oauth_source()
                .ok_or(RelayError::Forbidden)?
                .grant_id()
                .as_bytes(),
        );
    }
    digest.update([0]);
    digest.update(value);
    Ok(Some(digest.finalize().into()))
}

enum ModelIdentity {
    Native(Principal),
    OAuth(crate::identity::grants::OAuthSource),
}
impl ModelIdentity {
    fn user_id(&self) -> i64 {
        match self {
            Self::Native(p) => p.user_id,
            Self::OAuth(p) => p.user_id(),
        }
    }
    fn key_id(&self) -> Option<i64> {
        match self {
            Self::Native(p) => Some(p.credential_id),
            Self::OAuth(_) => None,
        }
    }
    fn oauth_source(&self) -> Option<&crate::identity::grants::OAuthSource> {
        match self {
            Self::Native(_) => None,
            Self::OAuth(p) => Some(p),
        }
    }
}
fn identity_error(error: IdentityError) -> RelayError {
    match error {
        IdentityError::Unauthorized | IdentityError::Invalid => RelayError::Unauthorized,
        IdentityError::Forbidden => RelayError::Forbidden,
        _ => RelayError::BillingUnavailable,
    }
}
fn oauth_header(headers: &HeaderMap) -> bool {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.split_once(' '))
        .is_some_and(|(scheme, token)| {
            scheme.eq_ignore_ascii_case("Bearer") && token.starts_with("lmm_at_")
        })
}
fn one_header<'a>(headers: &'a HeaderMap, name: &str) -> Result<Option<&'a str>, RelayError> {
    if headers.get_all(name).iter().count() > 1 {
        return Err(RelayError::Invalid("duplicate header"));
    }
    headers
        .get(name)
        .map(|v| {
            v.to_str()
                .map_err(|_| RelayError::Invalid("invalid header"))
        })
        .transpose()
}

fn public_error(error: RelayError) -> Response {
    let status = StatusCode::from_u16(error.status()).unwrap_or(StatusCode::SERVICE_UNAVAILABLE);
    let mut response = (status, Json(error.json())).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Some(seconds) = error.retry_after_seconds()
        && let Ok(value) = HeaderValue::from_str(&seconds.to_string())
    {
        response.headers_mut().insert(header::RETRY_AFTER, value);
    }
    if status == StatusCode::UNAUTHORIZED {
        response
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
    }
    response
}

fn with_request_id(mut response: Response, id: &str) -> Response {
    response.headers_mut().insert(
        "x-request-id",
        HeaderValue::from_str(id).expect("hex request id"),
    );
    response
}

async fn models(
    State(gateway): State<ModelGateway>,
    headers: HeaderMap,
    axum::extract::RawQuery(query): axum::extract::RawQuery,
    peer: Result<ConnectInfo<SocketAddr>, ExtensionRejection>,
) -> Response {
    if headers.contains_key("anthropic-version")
        || (headers.contains_key("x-api-key") && !headers.contains_key(header::AUTHORIZATION))
    {
        return native_models::anthropic(gateway, headers, query, peer.ok().map(|p| p.0.ip()))
            .await;
    }
    // Some OpenAI-compatible discovery clients send the same key in both
    // headers. Only an explicit version selects Anthropic for these clients.
    let headers = if headers.contains_key("x-api-key") {
        match native::key_headers(headers, ClientProtocol::Anthropic) {
            Ok(headers) => headers,
            Err(error) => return public_error(error),
        }
    } else {
        headers
    };
    if let Some(honeypot) = &gateway.honeypot
        && !oauth_header(&headers)
    {
        match honeypot
            .models(&headers, peer.as_ref().ok().map(|p| p.0.ip()))
            .await
        {
            Ok(Some(response)) => return response,
            Ok(None) => (),
            Err(error) => return public_error(error),
        }
    }
    let (principal, secret, groups) = match gateway.authenticate(&headers).await {
        Ok(v) => v,
        Err(e) => return public_error(e),
    };
    let peer = peer.ok().map(|peer| peer.0.ip());
    let mut available = BTreeMap::new();
    for group in &groups {
        let models = match gateway.bridge.routing.catalog(group) {
            Ok(models) => models,
            Err(_) => return public_error(RelayError::RouteUnavailable),
        };
        if let ModelIdentity::Native(_) = &principal {
            let limits = match gateway
                .identity
                .catalog_model_limits(&secret, peer, group)
                .await
            {
                Ok(limits) => limits,
                Err(IdentityError::Forbidden) => continue,
                Err(error) => return public_error(identity_error(error)),
            };
            let permitted = |model: &str| limits.as_ref().is_none_or(|names| names.contains(model));
            for model in models {
                if permitted(&model.canonical_model) {
                    available.insert(model.name, ());
                }
            }
            if let Some(images) = &gateway.images {
                for model in images.catalog(group) {
                    if permitted(&model) {
                        available.insert(model, ());
                    }
                }
            }
            continue;
        }
        // OAuth grants have their own per-model scope and identity checks.
        for model in models {
            match gateway
                .authorize_request(&principal, &secret, &model.canonical_model, group, peer)
                .await
            {
                Ok(_) => {
                    available.insert(model.name, ());
                }
                Err(IdentityError::Forbidden) => (),
                Err(error) => return public_error(identity_error(error)),
            }
        }
    }
    let data: Vec<_> = available
        .into_keys()
        .map(|name| {
            json!({
                "id":name,"object":"model","created":0,"owned_by":"lmm",
            })
        })
        .collect();
    let mut response = Json(json!({"object":"list","data":data})).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}
async fn chat(
    State(gateway): State<ModelGateway>,
    headers: HeaderMap,
    peer: Result<ConnectInfo<SocketAddr>, ExtensionRejection>,
    body: Bytes,
) -> Response {
    if audio::http::handles(&gateway, &body) {
        return audio::http::handle(gateway, headers, body, peer.ok().map(|p| p.0.ip())).await;
    }
    dispatch(
        gateway,
        headers,
        body,
        ClientProtocol::Chat,
        peer.ok().map(|p| p.0.ip()),
        None,
    )
    .await
}
async fn responses(
    State(gateway): State<ModelGateway>,
    headers: HeaderMap,
    peer: Result<ConnectInfo<SocketAddr>, ExtensionRejection>,
    body: Bytes,
) -> Response {
    if audio::http::handles(&gateway, &body) {
        return public_error(RelayError::Unsupported(
            "audio Responses contract is not configured",
        ));
    }
    if responses_continuity::uses_native(&gateway, &headers, &body).await {
        return input_api::responses_context(gateway, headers, body, peer.ok().map(|p| p.0.ip()))
            .await;
    }
    dispatch(
        gateway,
        headers,
        body,
        ClientProtocol::Responses,
        peer.ok().map(|p| p.0.ip()),
        None,
    )
    .await
}

fn request_id(key_id: i64, headers: &HeaderMap) -> Result<String, RelayError> {
    let mut digest = Sha256::new();
    digest.update(b"lmm-model-request-v1\0");
    digest.update(key_id.to_be_bytes());
    if let Some(key) = one_header(headers, "idempotency-key")? {
        if key.is_empty() || key.len() > 128 || !key.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(RelayError::Invalid("invalid idempotency key"));
        }
        digest.update(key.as_bytes());
    } else {
        let mut random = [0; 32];
        rand::rand_core::UnwrapErr(SysRng).fill_bytes(&mut random);
        digest.update(random);
    }
    Ok(crate::hex_codec::encode(digest.finalize()))
}

fn oauth_request_id(
    source: &crate::identity::grants::OAuthSource,
    headers: &HeaderMap,
) -> Result<String, RelayError> {
    let mut hash = Sha256::new();
    hash.update(b"lmm-model-oauth-request-v1\0");
    hash.update(source.client_id().as_bytes());
    hash.update([0]);
    hash.update(source.grant_id().as_bytes());
    if let Some(key) = one_header(headers, "idempotency-key")? {
        if key.is_empty() || key.len() > 128 || !key.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(RelayError::Invalid("invalid idempotency key"));
        }
        hash.update(key.as_bytes());
    } else {
        let mut random = [0; 32];
        rand::rand_core::UnwrapErr(SysRng).fill_bytes(&mut random);
        hash.update(random);
    }
    Ok(crate::hex_codec::encode(hash.finalize()))
}

async fn dispatch(
    gateway: ModelGateway,
    headers: HeaderMap,
    body: Bytes,
    client: ClientProtocol,
    peer: Option<IpAddr>,
    native_operation: Option<native::NativeOperation>,
) -> Response {
    if let Some(honeypot) = &gateway.honeypot
        && !oauth_header(&headers)
    {
        match honeypot.dispatch(&headers, &body, client, peer).await {
            Ok(Some(response)) => return response,
            Ok(None) => (),
            Err(error) => return native::error_response(client, error),
        }
    }
    let (principal, secret, groups) = match gateway.authenticate(&headers).await {
        Ok(v) => v,
        Err(e) => return native::error_response(client, e),
    };
    dispatch_authorized(
        gateway,
        headers,
        body,
        (principal, secret, groups),
        DispatchRequest {
            client,
            peer,
            native_operation,
            required_release: None,
        },
    )
    .await
}

struct DispatchRequest {
    client: ClientProtocol,
    peer: Option<IpAddr>,
    native_operation: Option<native::NativeOperation>,
    required_release: Option<crate::routing::ReleaseVersion>,
}

async fn dispatch_authorized(
    gateway: ModelGateway,
    headers: HeaderMap,
    body: Bytes,
    (principal, secret, groups): (ModelIdentity, String, Vec<String>),
    DispatchRequest {
        client,
        peer,
        native_operation,
        required_release,
    }: DispatchRequest,
) -> Response {
    if audio::http::handles(&gateway, &body) {
        return native::error_response(
            client,
            RelayError::Unsupported("audio requires its reviewed non-streaming Chat entry"),
        );
    }
    let id = match if let Some(key) = principal.key_id() {
        request_id(key, &headers)
    } else {
        let source = principal.oauth_source().expect("verified OAuth variant");
        oauth_request_id(source, &headers)
    } {
        Ok(v) => v,
        Err(e) => return native::error_response(client, e),
    };
    let parsed = if let Some(native::NativeOperation::Gemini(operation)) = &native_operation {
        relay::native_gemini::parse(&operation.model, operation.stream, &body, &gateway.limits).map(
            |mut request| {
                request.client = ClientProtocol::Gemini;
                request
            },
        )
    } else {
        relay::Request::parse_deferred_openai(client, &body, &gateway.limits)
    };
    let mut request = match parsed {
        Ok(v) => v,
        Err(e) => {
            e.note_rejected_input(client, &id);
            return with_request_id(native::error_response(client, e), &id);
        }
    };
    if request.ignored_client_context {
        eprintln!(
            "core_request_warning request_id={id} protocol={client:?} code=ignored_client_field field=context"
        );
    }
    if request.ignored_gemini_body_model {
        eprintln!(
            "core_request_warning request_id={id} protocol={client:?} code=ignored_redundant_field field=model"
        );
    }
    let affinity = match session_affinity(&headers, &principal, request.prompt_cache_hint()) {
        Ok(value) => value,
        Err(error) => return native::error_response(client, error),
    };
    let snapshot = match gateway.bridge.routing.snapshot() {
        Ok(snapshot) => snapshot,
        Err(error) => return native::error_response(client, model_route_error(error)),
    };
    let body_speed = match request.apply_service_tier_policy(snapshot.honor_request_service_tier())
    {
        Ok(speed) => speed,
        Err(error) => return native::error_response(client, error),
    };
    let plans = match snapshot.http_model_groups(
        &request.model,
        &groups,
        routing::client_protocol(client),
        affinity,
        body_speed,
    ) {
        Ok(plans) => plans,
        Err(error) => return native::error_response(client, model_route_error(error)),
    };
    if required_release.is_some_and(|version| plans.iter().any(|plan| plan.version() != version)) {
        return native::error_response(client, RelayError::RouteUnavailable);
    }
    let mut authorized = match gateway
        .authorize_model_plans(&principal, &secret, peer, &request.model, &groups, plans)
        .await
    {
        Ok(authorized) => authorized,
        Err(error) => return native::error_response(client, error),
    };
    if authorized.iter().any(|plan| {
        gateway
            .audio_rules
            .iter()
            .any(|rule| rule.price.model == plan.canonical_model())
    }) {
        return native::error_response(
            client,
            RelayError::Unsupported("audio model cannot use text billing"),
        );
    }
    if let Some(policy) = authorized[0].global_policy() {
        request.has_sse_policy = true;
        request.sse_ping = policy.config.ping_interval_enabled.then(|| {
            std::time::Duration::from_secs(u64::from(policy.config.ping_interval_seconds))
        });
        if policy.config.pass_through_request_enabled
            && let Err(error) = request.set_http_passthrough_body(body.clone())
        {
            return native::error_response(client, error);
        }
    }
    let path = match client {
        ClientProtocol::Chat => "/v1/chat/completions".to_owned(),
        ClientProtocol::Responses => "/v1/responses".to_owned(),
        ClientProtocol::Anthropic => "/v1/messages".to_owned(),
        ClientProtocol::Gemini => format!(
            "/v1beta/models/{}:{}",
            request.model,
            if request.stream {
                "streamGenerateContent"
            } else {
                "generateContent"
            }
        ),
    };
    if let Err(error) = channel_affinity::prepare(
        &gateway.bridge,
        &mut authorized,
        &principal,
        &headers,
        &path,
        &body,
        Some(&request),
    )
    .await
    {
        return native::error_response(client, error);
    }
    if let Err(error) = gateway.bridge.resolve_responses_output_default(
        &mut request,
        &authorized,
        gateway.limits.max_output_tokens,
    ) {
        return native::error_response(client, error);
    }
    let initial = &authorized[0];
    let group = initial.group().to_owned();
    if request.stream && !gateway.local_streaming {
        return native::error_response(
            client,
            RelayError::Unsupported("streaming requires durable output checkpoints"),
        );
    }
    let fail = |error| with_request_id(native::error_response(client, error), &id);
    match gateway.bridge.charging.resolve(&id).await {
        Ok(Some(_)) => return fail(RelayError::Conflict),
        Ok(None) => (),
        Err(e) => return fail(billing::error(e)),
    }
    let context = RequestContext {
        request_id: id.clone(),
        actor_user_id: principal.user_id(),
        key_id: principal.key_id(),
        oauth_source: principal.oauth_source().cloned(),
    };
    let mut hash = Sha256::new();
    hash.update(b"lmm-model-fingerprint-v1\0");
    hash.update(principal.user_id().to_be_bytes());
    if let Some(key) = principal.key_id() {
        hash.update(key.to_be_bytes());
    } else {
        hash.update(b"oauth-grant\0");
        hash.update(
            principal
                .oauth_source()
                .expect("verified OAuth variant")
                .grant_id()
                .as_bytes(),
        );
    }
    if let Some(affinity) = affinity {
        hash.update(b"affinity\0");
        hash.update(affinity);
    }
    hash.update(group.as_bytes());
    hash.update([client as u8]);
    if let Some(native::NativeOperation::Gemini(operation)) = &native_operation {
        hash.update(b"native-gemini-operation\0");
        hash.update(operation.model.as_bytes());
        hash.update([0, u8::from(operation.stream)]);
    }
    hash.update(&body);
    let fingerprint: [u8; 32] = hash.finalize().into();
    let retry_key = retry_guard::Key::single(&authorized, fingerprint);
    if let Some(key) = retry_key
        && let Some(seconds) = gateway
            .retry_guard
            .remaining(key, std::time::Instant::now())
    {
        // No admission, reservation or provider call for a locally throttled copy.
        let mut response = fail(RelayError::Busy);
        response
            .headers_mut()
            .insert(header::RETRY_AFTER, HeaderValue::from(seconds));
        return response;
    }
    if let Err(error) =
        crate::request_limits::admit(&gateway.bridge.pool, principal.user_id(), &group, &id).await
    {
        return fail(routing::admission_error(error));
    }
    let mut worker = [0; 32];
    rand::rand_core::UnwrapErr(SysRng).fill_bytes(&mut worker);
    {
        let Ok(mut active) = gateway.bridge.active.lock() else {
            return fail(RelayError::BillingUnavailable);
        };
        if active.contains_key(&id) {
            return fail(RelayError::Conflict);
        }
        if active.len() >= gateway.limits.max_in_flight {
            return fail(RelayError::Busy);
        }
        active.insert(
            id.clone(),
            Operation {
                route_plan: Some(routing::Pending::Planned(authorized)),
                secret,
                group,
                worker,
                fingerprint,
                oauth_issuer: if principal.oauth_source().is_some() {
                    gateway.oauth2.clone()
                } else {
                    None
                },
                selected: None,
                output_token_ceiling: request.max_output_tokens,
                peer,
            },
        );
    }
    let session = match gateway.relay.start(request, context) {
        Ok(v) => v,
        Err(e) => {
            if let Ok(mut active) = gateway.bridge.active.lock() {
                active.remove(&id);
            }
            return fail(e);
        }
    };
    let relay::Session {
        head,
        body,
        completion,
        cancel: _,
    } = session;
    let bridge = gateway.bridge.clone();
    let complete_id = id.clone();
    // Finalization is owned by the relay worker and survives body drop. Keeping
    // this receiver also bounds and removes process-local credential material.
    tokio::spawn(async move {
        let completion = completion.await;
        let channel = bridge
            .active
            .lock()
            .ok()
            .and_then(|mut active| active.remove(&complete_id))
            .and_then(|operation| operation.selected)
            .map(|selected| selected.attempt.upstream_id());
        if let Some(native::NativeOperation::Messages(warnings)) = native_operation
            && let Some(channel_id) = channel
        {
            warnings.log(&complete_id, channel_id);
        }
        if let Ok(completion) = completion {
            crate::history_read::performance::record(&bridge.pool, client, &completion).await;
        }
    });
    let result = head.await;
    if let Some(key) = retry_key {
        gateway.retry_guard.observe(
            key,
            std::time::Instant::now(),
            matches!(&result, Ok(Err(RelayError::UpstreamUnavailable(_)))),
        );
    }
    with_request_id(
        match result {
            Ok(Ok(head)) => {
                let mut response = Body::from_stream(body).into_response();
                *response.status_mut() =
                    StatusCode::from_u16(head.status).unwrap_or(StatusCode::BAD_GATEWAY);
                response.headers_mut().insert(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static(head.content_type),
                );
                response
                    .headers_mut()
                    .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
                response
                    .headers_mut()
                    .insert("x-accel-buffering", HeaderValue::from_static("no"));
                response.headers_mut().insert(
                    "x-request-id",
                    HeaderValue::from_str(&id).expect("hex request id"),
                );
                response
            }
            Ok(Err(e)) => native::error_response(client, e),
            Err(_) => native::error_response(client, RelayError::BillingUnavailable),
        },
        &id,
    )
}

#[cfg(all(test, unix))]
mod compact_independent;

#[cfg(all(test, unix))]
pub(crate) async fn seed_continuity_upgrade_charges(installer: &PgPool, control: &PgPool) {
    responses_continuity::tests::seed_predecessor_charges(installer, control).await;
}
#[cfg(all(test, unix))]
pub(crate) async fn verify_continuity_upgrade_fixture(
    pool: PgPool,
    url: &str,
    request: crate::core_schema::UpgradeRequest,
) {
    responses_continuity_independent::responses_continuity_independent_upgrade_68_to69(
        pool, url, request,
    )
    .await;
}
