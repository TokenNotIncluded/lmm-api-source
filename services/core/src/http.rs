use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::{Request, State},
    http::{
        HeaderMap, StatusCode,
        header::{CACHE_CONTROL, HeaderValue},
    },
    middleware::Next,
    response::{IntoResponse, Response},
    routing::get,
};
use http_body::{Body as HttpBody, Frame, SizeHint};
use rand::Rng;
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use std::{
    future::Future,
    io,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll},
    time::Duration,
};

/// Bound only incoming body reads. A slow client cannot hold graceful shutdown
/// indefinitely, while accepted handlers and financial finalizers have no
/// blanket response timeout.
pub async fn request_body_deadline(request: Request, next: Next) -> Response {
    let (parts, body) = request.into_parts();
    next.run(Request::from_parts(
        parts,
        Body::new(DeadlineBody::new(body, Duration::from_secs(10))),
    ))
    .await
}

struct DeadlineBody {
    inner: Pin<Box<Body>>,
    deadline: Pin<Box<tokio::time::Sleep>>,
    finished: bool,
}
impl DeadlineBody {
    fn new(body: Body, maximum: Duration) -> Self {
        Self {
            inner: Box::pin(body),
            deadline: Box::pin(tokio::time::sleep(maximum)),
            finished: false,
        }
    }
}
impl HttpBody for DeadlineBody {
    type Data = Bytes;
    type Error = axum::Error;
    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        if self.finished {
            return Poll::Ready(None);
        }
        if self.deadline.as_mut().poll(context).is_ready() {
            self.finished = true;
            return Poll::Ready(Some(Err(axum::Error::new(io::Error::new(
                io::ErrorKind::TimedOut,
                "request body deadline exceeded",
            )))));
        }
        let result = self.inner.as_mut().poll_frame(context);
        if matches!(&result, Poll::Ready(None | Some(Err(_)))) {
            self.finished = true;
        }
        result
    }
    fn is_end_stream(&self) -> bool {
        self.finished || self.inner.is_end_stream()
    }
    fn size_hint(&self) -> SizeHint {
        if self.finished {
            SizeHint::with_exact(0)
        } else {
            self.inner.size_hint()
        }
    }
}

/// Explicit capability facts, not a claim that the main application is migrated.
#[derive(Clone, Copy, Default, Serialize)]
pub struct Capabilities {
    pub identity: bool,
    pub legacy_web_auth: bool,
    pub console: bool,
    pub humangrant: bool,
    pub models: bool,
    pub models_streaming: bool,
    pub events: bool,
    pub payments: bool,
    pub commerce: bool,
    /// Global administration availability; never a per-user moderation state.
    pub abuse_admin: bool,
    /// Actual native user-read router assembled after schema/runtime checks.
    pub admin_users_read: bool,
    /// Native session-backed check-in handlers are assembled for this runtime.
    pub checkins: bool,
    /// The browser router for weekly discounts is mounted.
    pub weekly_discounts: bool,
}

#[derive(Clone, Default)]
pub struct PublicStatus {
    /// Effective host-owned public address; never loaded from stored options.
    pub server_address: Option<String>,
    pub email_verification_enabled: bool,
    pub password_login_enabled: bool,
    pub two_factor_enabled: bool,
    pub passkey_login_enabled: bool,
    pub native_account_bindings: bool,
    pub registration_enabled: bool,
    pub password_register_enabled: bool,
    pub oauth_register_enabled: bool,
    pub oauth_registration_disabled_methods: Vec<String>,
    pub user_agreement_enabled: bool,
    pub privacy_policy_enabled: bool,
    /// Only set after the browser callback, origin and cookie bridge match.
    /// A client ID is public; provider secrets never enter this projection.
    pub google_client_id: Option<String>,
    pub google_browser_callback: Option<String>,
    pub github_client_id: Option<String>,
    pub linuxdo_client_id: Option<String>,
    pub discord_client_id: Option<String>,
    pub telegram_bot_name: Option<String>,
    pub federated_auth: bool,
}

#[derive(Clone)]
struct Readiness {
    pool: PgPool,
    capabilities: Capabilities,
    rpc_running: Option<Arc<AtomicBool>>,
    models_healthy: Option<Arc<AtomicBool>>,
    public_status: PublicStatus,
}

/// Called only after the complete installed schema and every enabled component
/// have been checked. Database loss makes readiness fail, without calling Go.
pub fn configured_router(pool: PgPool, capabilities: Capabilities) -> Router {
    configured_router_with_rpc(pool, capabilities, None, PublicStatus::default())
}

pub fn configured_router_with_rpc(
    pool: PgPool,
    capabilities: Capabilities,
    rpc_running: Option<Arc<AtomicBool>>,
    public_status: PublicStatus,
) -> Router {
    configured_router_with_runtime_status(pool, capabilities, rpc_running, None, public_status)
}

pub fn configured_router_with_runtime_status(
    pool: PgPool,
    capabilities: Capabilities,
    rpc_running: Option<Arc<AtomicBool>>,
    models_healthy: Option<Arc<AtomicBool>>,
    public_status: PublicStatus,
) -> Router {
    let usage = if capabilities.identity {
        crate::usage::router(crate::usage::UsageStore::new(pool.clone()))
    } else {
        Router::new()
    };
    let history = if capabilities.identity {
        crate::history_http::router(crate::history_read::HistoryStore::new(pool.clone()))
    } else {
        Router::new()
    };
    #[cfg(test)]
    let checkins = if capabilities.checkins {
        crate::checkins_http::router(pool.clone())
    } else {
        Router::new()
    };
    #[cfg(not(test))]
    let checkins = Router::new();
    Router::new()
        .route("/health/live", get(live))
        .route("/health/ready", get(ready))
        .route("/health/model-ready", get(model_ready))
        .route("/api/status", get(public_status_response))
        .fallback(configured_fallback)
        .with_state(Readiness {
            pool,
            capabilities,
            rpc_running,
            models_healthy,
            public_status,
        })
        .merge(usage)
        .merge(history)
        .merge(checkins)
}

fn request_id(headers: &HeaderMap) -> String {
    let incoming = headers
        .get("x-request-id")
        .or_else(|| headers.get("x-oneapi-request-id"))
        .and_then(|value| value.to_str().ok())
        .filter(|value| {
            !value.is_empty()
                && value.len() <= 128
                && value.bytes().all(|byte| byte.is_ascii_graphic())
        });
    if let Some(value) = incoming {
        return value.to_owned();
    }
    let mut random = rand::rng();
    format!("{:016x}{:016x}", random.next_u64(), random.next_u64())
}

async fn public_status_response(State(state): State<Readiness>, headers: HeaderMap) -> Response {
    #[cfg(test)]
    let checkin_enabled = if state.capabilities.checkins {
        match crate::checkins::CheckinStore::new(state.pool.clone())
            .enabled()
            .await
        {
            Ok(enabled) => enabled,
            Err(_) => return public_configuration_unavailable(),
        }
    } else {
        false
    };
    let status = state.public_status;
    let defaults = crate::identity::registration_policy::RegistrationSettings {
        enabled: status.registration_enabled,
        email: status.password_register_enabled,
        oauth: status.oauth_register_enabled,
        disabled_methods: status.oauth_registration_disabled_methods,
    };
    let registration_settings = if state.capabilities.identity || state.capabilities.console {
        let Ok(mut connection) = state.pool.acquire().await else {
            return public_configuration_unavailable();
        };
        match crate::identity::registration_policy::RegistrationSettings::effective(
            &mut connection,
            defaults,
            status.email_verification_enabled,
        )
        .await
        {
            Ok(settings) => settings,
            Err(_) => return public_configuration_unavailable(),
        }
    } else {
        defaults
    };
    let registration = registration_settings.oauth_policy();
    let google_client_id = status
        .google_client_id
        .as_deref()
        .filter(|id| !id.trim().is_empty())
        .unwrap_or("");
    let google_enabled = !google_client_id.is_empty();
    let mut data = json!({
            "system_name":"LMM API","version":env!("CARGO_PKG_VERSION"),
            "currency_unit":"credit",
            "credits_per_usd":crate::billing::CREDITS_PER_USD,
            "credits_per_usd_exact":crate::billing::CREDITS_PER_USD.to_string(),
            "quota_per_unit":crate::billing::CREDITS_PER_USD,
            "legacy_pricing_units_per_usd":crate::billing::CREDITS_PER_USD,
            "credit_unit_schema_version":2,
            "quota_unit":"LEDGER_QUOTA",
            "ledger_quota_per_usd":crate::billing::CREDITS_PER_USD,
            "ledger_quota_per_usd_exact":crate::billing::CREDITS_PER_USD.to_string(),
            "public_credit_unit":"CREDIT",
            "public_credits_per_usd":crate::billing::CREDITS_PER_USD,
            "public_credits_per_usd_exact":crate::billing::CREDITS_PER_USD.to_string(),
            "legacy_credit_unit":"LEDGER_QUOTA",
            "server_address":status.server_address,
            "password_login_enabled":status.password_login_enabled,
            "register_enabled":registration_settings.enabled,
            "password_register_enabled":registration_settings.password_allowed(),
            "oauth_registration_disabled_methods":registration_settings.disabled_methods,
            "user_agreement_enabled":status.user_agreement_enabled,
            "privacy_policy_enabled":status.privacy_policy_enabled,
            "google_oauth":google_enabled,"google_client_id":google_client_id,
            "google_browser_callback":status.google_browser_callback,
            "external_oauth_browser":true,
            "oauth_register_enabled": (
                (google_enabled && registration.allows("google"))
                || (status.github_client_id.is_some() && registration.allows("github"))
                || (status.linuxdo_client_id.is_some() && registration.allows("linuxdo"))
                || (status.discord_client_id.is_some() && registration.allows("discord"))
            ),
            "github_oauth":status.github_client_id.is_some(),"github_client_id":status.github_client_id,
            "discord_oauth":status.discord_client_id.is_some(),"discord_client_id":status.discord_client_id,
            "oidc_enabled":false,"linuxdo_oauth":status.linuxdo_client_id.is_some(),"linuxdo_client_id":status.linuxdo_client_id,
            "telegram_oauth":status.telegram_bot_name.is_some(),"telegram_bot_name":status.telegram_bot_name,
            "telegram_register_enabled":false,

    });
    #[cfg(test)]
    {
        data["checkin_enabled"] = json!(checkin_enabled);
    }
    let turnstile_site_key = state
        .capabilities
        .legacy_web_auth
        .then(crate::config::turnstile_config::public_site_key)
        .flatten();
    let extra = json!({
            "wechat_login":false,"passkey_login":status.passkey_login_enabled,"email_verification":status.email_verification_enabled,
            "native_account_bindings":status.native_account_bindings,
            "turnstile_check":turnstile_site_key.is_some(),"turnstile_site_key":turnstile_site_key.unwrap_or_default(),"two_factor_enabled":status.two_factor_enabled,"payments_enabled":false,
            "payments_test_rpc_enabled":state.capabilities.payments,
            "commerce_rpc_enabled":state.capabilities.commerce,
            "assistant":{"enabled":false},"custom_oauth_providers":[],
            "backend_capabilities":{"bounty_notifications":false,"bounty_challenge_cancel":false,
                "bounty_public_read":false,"self_oauth_unbind":false,"responses_websocket":false,
                "weekly_discounts":state.capabilities.weekly_discounts},
            "admin_users_protocol":crate::identity::admin_users::PROTOCOL,
            "capabilities":{"admin_users_read":state.capabilities.admin_users_read},
            "configured_components":state.capabilities,
            "capability_scope":"configured_components_only",
            "models_local_synthetic":state.capabilities.models,
            "models_streaming":state.capabilities.models_streaming,
            "external_model_providers_enabled":false
    });
    let Value::Object(extra) = extra else {
        unreachable!("status fields are a JSON object");
    };
    data.as_object_mut()
        .expect("status data is a JSON object")
        .extend(extra);
    if status.federated_auth {
        let providers =
            match crate::identity::federated::public_catalog(&state.pool, registration).await {
                Ok(Value::Array(providers)) => providers,
                _ => return public_configuration_unavailable(),
            };
        data["native_federated_auth"] = json!(true);
        data["federated_oauth_providers"] = json!(providers);
        data["custom_oauth_providers"] = json!(
            providers
                .iter()
                .filter(|provider| provider["kind"] == "custom_oauth")
                .collect::<Vec<_>>()
        );
        if let Some(oidc) = providers.iter().find(|provider| provider["kind"] == "oidc") {
            data["oidc_enabled"] = json!(true);
            data["oidc_client_id"] = oidc["client_id"].clone();
            data["oidc_authorization_endpoint"] = oidc["authorization_endpoint"].clone();
            data["oidc_display_name"] = oidc["name"].clone();
        }
        if let Some(wechat) = providers
            .iter()
            .find(|provider| provider["kind"] == "wechat")
        {
            data["wechat_login"] = json!(true);
            data["wechat_qrcode"] = wechat["qr_code_url"].clone();
        }
        if providers
            .iter()
            .any(|provider| provider["registration_enabled"] == true)
        {
            data["oauth_register_enabled"] = json!(true);
        }
    }
    if state.capabilities.console {
        let options: Result<Vec<(String, String)>, _> = sqlx::query_as(
            "SELECT key,value FROM core_console.options WHERE key='USDExchangeRate'",
        )
        .fetch_all(&state.pool)
        .await;
        let options = match options {
            Ok(options) => options,
            Err(_) => return public_configuration_unavailable(),
        };
        if let Some((_, raw)) = options.iter().find(|(key, _)| key == "USDExchangeRate") {
            let Some(rate) = crate::options_http::display_exchange_rate(raw) else {
                return public_configuration_unavailable();
            };
            data["usd_exchange_rate"] = json!(rate);
            data["cny_per_usd"] = json!(raw);
        }
    }
    let mut response = Json(json!({"success":true,"message":"","data":data})).into_response();
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    // Public product identity. Keep the JSON `version` field for older clients;
    // this header gives new clients a stable, branded version signal without
    // exposing any upstream implementation name.
    response.headers_mut().insert(
        "x-lmm-api-version",
        HeaderValue::from_static(env!("CARGO_PKG_VERSION")),
    );
    if let Ok(value) = request_id(&headers).parse() {
        response.headers_mut().insert("x-request-id", value);
    }
    // Source commits, artifact digests, schema fingerprints and route
    // identities are private cutover evidence. Never expose them on this
    // public product-status endpoint, even when a release was built with the
    // corresponding environment variables. The operator preflight binds those
    // values from the candidate manifest and runtime readback instead.
    response
}

fn public_configuration_unavailable() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        [(CACHE_CONTROL, HeaderValue::from_static("no-store"))],
        Json(json!({"success":false,"code":"PUBLIC_CONFIGURATION_UNAVAILABLE"})),
    )
        .into_response()
}

async fn live() -> Json<Value> {
    Json(json!({"status": "alive", "service": "lmm-core"}))
}

async fn readiness(
    state: Readiness,
    require_models: bool,
) -> (StatusCode, [(String, String); 1], Json<Value>) {
    let database = tokio::time::timeout(
        Duration::from_millis(400),
        sqlx::query("SELECT 1").execute(&state.pool),
    )
    .await
    .is_ok_and(|result| result.is_ok());
    #[cfg(test)]
    let checkin_policy = if state.capabilities.checkins {
        tokio::time::timeout(
            Duration::from_millis(400),
            crate::checkins::CheckinStore::new(state.pool.clone()).enabled(),
        )
        .await
        .ok()
        .and_then(Result::ok)
    } else {
        Some(false)
    };
    #[cfg(not(test))]
    let checkin_policy = Some(false);
    let mut capabilities = state.capabilities;
    let rpc_healthy = state
        .rpc_running
        .as_ref()
        .is_none_or(|running| running.load(Ordering::Acquire));
    capabilities.events &= rpc_healthy;
    capabilities.payments &= rpc_healthy;
    capabilities.commerce &= rpc_healthy;
    let models_healthy = state
        .models_healthy
        .as_ref()
        .is_none_or(|healthy| healthy.load(Ordering::Acquire));
    capabilities.models &= models_healthy;
    capabilities.models_streaming &= models_healthy;
    let ready = database
        && checkin_policy.is_some()
        && rpc_healthy
        && models_healthy
        && capabilities.identity
        && (!require_models || capabilities.models);
    (
        if ready {
            StatusCode::OK
        } else {
            StatusCode::SERVICE_UNAVAILABLE
        },
        [("cache-control".into(), "no-store".into())],
        Json({
            let result = json!({"status":if ready {"ready"}else{"unavailable"},"service":"lmm-core",
            "database":database,"capabilities":capabilities,
            "readiness_scope":"configured_components","upstream_health_checked":false});
            #[cfg(test)]
            let result = {
                let mut result = result;
                result["checkin_enabled"] = json!(checkin_policy.unwrap_or(false));
                result
            };
            result
        }),
    )
}

async fn ready(State(state): State<Readiness>) -> (StatusCode, [(String, String); 1], Json<Value>) {
    readiness(state, false).await
}

async fn model_ready(
    State(state): State<Readiness>,
) -> (StatusCode, [(String, String); 1], Json<Value>) {
    readiness(state, true).await
}

pub fn router() -> Router {
    Router::new()
        .route("/health/live", get(live))
        .route("/health/ready", get(unavailable))
        .fallback(unavailable)
}

async fn configured_fallback(
    State(state): State<Readiness>,
) -> (StatusCode, [(String, String); 1], Json<Value>) {
    if !state.capabilities.identity || !state.capabilities.models {
        return unavailable().await;
    }
    (
        StatusCode::NOT_FOUND,
        [("cache-control".into(), "no-store".into())],
        Json(json!({"error": {"code": "route_not_found", "message": "API endpoint not found."}})),
    )
}

async fn unavailable() -> (StatusCode, [(String, String); 1], Json<Value>) {
    // No environment variable can turn an incomplete ledger into a ready core.
    // Never forward an uncharged request, silently call Go, or fake a balance.
    (
        StatusCode::SERVICE_UNAVAILABLE,
        [("cache-control".into(), "no-store".into())],
        Json(
            json!({"error": {"code": "core_migration_incomplete", "message": "Core billing, identity and forwarding are not enabled. Keep production on the existing Go service."}}),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    #[tokio::test]
    async fn configured_gateway_separates_unknown_endpoints_from_incomplete_core() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://unused@127.0.0.1:1/unused")
            .unwrap();
        let enabled = Capabilities {
            identity: true,
            models: true,
            ..Capabilities::default()
        };
        for (capabilities, status, code) in [
            (enabled, StatusCode::NOT_FOUND, "route_not_found"),
            (
                Capabilities::default(),
                StatusCode::SERVICE_UNAVAILABLE,
                "core_migration_incomplete",
            ),
        ] {
            let response = configured_router(pool.clone(), capabilities)
                .oneshot(
                    Request::builder()
                        .uri("/api/pricing")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), status);
            assert_eq!(response.headers()["cache-control"], "no-store");
            let body = axum::body::to_bytes(response.into_body(), 4096)
                .await
                .unwrap();
            let data: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(data["error"]["code"], code);
        }
    }

    #[tokio::test]
    async fn public_status_declares_authoritative_credit_units() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://unused@127.0.0.1:1/unused")
            .unwrap();
        let response = configured_router(pool, Capabilities::default())
            .oneshot(
                Request::builder()
                    .uri("/api/status")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), 65_536)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        let data = &body["data"];
        assert_eq!(data["currency_unit"], "credit");
        assert_eq!(data["credit_unit_schema_version"], 2);
        assert_eq!(data["quota_unit"], "LEDGER_QUOTA");
        assert_eq!(data["legacy_credit_unit"], "LEDGER_QUOTA");
        assert_eq!(data["public_credit_unit"], "CREDIT");
        for key in [
            "credits_per_usd",
            "quota_per_unit",
            "legacy_pricing_units_per_usd",
            "ledger_quota_per_usd",
            "public_credits_per_usd",
        ] {
            assert_eq!(data[key], 500_000, "{key}");
        }
        for key in [
            "credits_per_usd_exact",
            "ledger_quota_per_usd_exact",
            "public_credits_per_usd_exact",
        ] {
            assert_eq!(data[key], "500000", "{key}");
        }
        // Missing operator exchange-rate configuration must not invent a CNY rate.
        assert!(data.get("cny_per_usd").is_none());
        assert!(data.get("usd_exchange_rate").is_none());
    }

    #[tokio::test]
    async fn public_status_reports_weekly_discount_browser_capability() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://unused@127.0.0.1:1/unused")
            .unwrap();
        for weekly_discounts in [false, true] {
            let capabilities = Capabilities {
                weekly_discounts,
                ..Capabilities::default()
            };
            let response = configured_router(pool.clone(), capabilities)
                .oneshot(
                    Request::builder()
                        .uri("/api/status")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let bytes = axum::body::to_bytes(response.into_body(), 65_536)
                .await
                .unwrap();
            let body: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(
                body["data"]["backend_capabilities"]["weekly_discounts"],
                weekly_discounts
            );
        }
    }

    #[tokio::test]
    async fn process_health_does_not_advertise_billing_readiness() {
        for (path, status) in [
            ("/health/live", StatusCode::OK),
            ("/health/ready", StatusCode::SERVICE_UNAVAILABLE),
            ("/v1/chat/completions", StatusCode::SERVICE_UNAVAILABLE),
            ("/api/user/self", StatusCode::SERVICE_UNAVAILABLE),
        ] {
            let response = router()
                .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), status, "{path}");
        }
    }

    #[tokio::test]
    async fn checkins_unwired_status_uses_no_lazy_database_and_exposes_no_handler() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .acquire_timeout(Duration::from_millis(10))
            .connect_lazy("postgresql://127.0.0.1:1/unwired_checkins")
            .unwrap();
        let app = configured_router(pool, Capabilities::default());
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/status")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), 65_536)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["data"]["checkin_enabled"], false);
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/user/checkin")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    async fn model_calls_fail_before_any_upstream_or_extension_work() {
        let response = router()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/responses")
                    .header("authorization", "Bearer a-test-key")
                    .body(Body::from(r#"{"model":"test","stream":true}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(response.headers()["cache-control"], "no-store");
    }

    #[tokio::test]
    async fn configured_readiness_fails_when_database_is_unavailable() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgresql://synthetic:synthetic@127.0.0.1:1/synthetic")
            .unwrap();
        let app = configured_router(
            pool,
            Capabilities {
                identity: true,
                ..Capabilities::default()
            },
        );
        for path in ["/health/ready", "/health/model-ready"] {
            let response = app
                .clone()
                .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
            assert_eq!(response.headers()["cache-control"], "no-store");
        }
    }

    #[tokio::test]
    async fn google_public_status_is_positive_only_for_the_browser_projection() {
        // Status is a pure projection; this pool is lazy and never connected.
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://unused@127.0.0.1:1/unused")
            .unwrap();
        for (client_id, registration, enabled) in [
            (None, true, false),
            (Some(" "), true, false),
            (Some("public-client.apps.googleusercontent.com"), true, true),
            (
                Some("public-client.apps.googleusercontent.com"),
                false,
                true,
            ),
        ] {
            let router = configured_router_with_rpc(
                pool.clone(),
                Capabilities::default(),
                None,
                PublicStatus {
                    google_client_id: client_id.map(str::to_owned),
                    github_client_id: Some("public-github-client".to_owned()),
                    registration_enabled: registration,
                    password_register_enabled: registration,
                    oauth_register_enabled: registration,
                    oauth_registration_disabled_methods: vec!["github".to_owned()],
                    ..PublicStatus::default()
                },
            );
            let response = router
                .oneshot(
                    Request::builder()
                        .uri("/api/status")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(response.headers()["cache-control"], "no-store");
            assert_eq!(
                response.headers()["x-lmm-api-version"],
                env!("CARGO_PKG_VERSION")
            );
            assert_eq!(response.headers()["x-request-id"].len(), 32);
            for header in [
                "x-release-commit",
                "x-core-artifact-sha256",
                "x-extensions-artifact-sha256",
                "x-schema-fingerprint",
                "x-route-identity",
            ] {
                assert!(
                    response.headers().get(header).is_none(),
                    "public status leaked {header}"
                );
            }
            let bytes = axum::body::to_bytes(response.into_body(), 65536)
                .await
                .unwrap();
            let body: Value = serde_json::from_slice(&bytes).unwrap();
            let data = &body["data"];
            assert_eq!(data["google_oauth"], enabled);
            assert_eq!(data["github_oauth"], true);
            assert_eq!(data["register_enabled"], registration);
            assert_eq!(data["oauth_register_enabled"], enabled && registration);
            assert_eq!(
                data["oauth_registration_disabled_methods"],
                json!(["github"])
            );
            assert_eq!(
                data["google_client_id"],
                if enabled { client_id.unwrap() } else { "" }
            );
            assert!(data.get("google_client_secret").is_none());
            assert!(data.get("google_client_secret_file").is_none());
            assert_eq!(data["custom_oauth_providers"], json!([]));
        }
    }

    #[tokio::test]
    async fn public_status_preserves_a_valid_edge_request_id() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://unused@127.0.0.1:1/unused")
            .unwrap();
        let app = configured_router(pool, Capabilities::default());
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/status")
                    .header("x-oneapi-request-id", "edge-request-123")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.headers()["x-request-id"], "edge-request-123");
    }

    #[tokio::test]
    async fn input_body_deadline_rejects_stalls_but_does_not_timeout_handlers() {
        let stalled = Body::from_stream(tokio_stream::pending::<Result<Bytes, io::Error>>());
        let body = Body::new(DeadlineBody::new(stalled, Duration::from_millis(10)));
        assert!(axum::body::to_bytes(body, 128).await.is_err());
        let router = Router::new()
            .route(
                "/",
                axum::routing::post(|body: Bytes| async move {
                    tokio::time::sleep(Duration::from_millis(40)).await;
                    (StatusCode::OK, body)
                }),
            )
            .layer(axum::middleware::from_fn(
                |request: Request<Body>, next: Next| async move {
                    let (parts, body) = request.into_parts();
                    next.run(Request::from_parts(
                        parts,
                        Body::new(DeadlineBody::new(body, Duration::from_millis(10))),
                    ))
                    .await
                },
            ));
        let response = router
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/")
                    .body(Body::from("complete"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            axum::body::to_bytes(response.into_body(), 128)
                .await
                .unwrap(),
            "complete"
        );
    }
}
