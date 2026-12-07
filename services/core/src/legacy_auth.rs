//! Existing Web authentication contract backed exclusively by Rust identity.
mod account_appeals;
mod account_lifecycle;
mod account_links;
#[path = "identity_compat.rs"]
mod compatibility;
mod email;
mod external_login;
mod federated;
mod federated_admin;
mod network_policy;
mod oauth2;
mod passkeys;
mod reconcile;
mod sessions;
mod telegram;
use crate::identity::{
    BrowserAuth, BrowserAuthError, BrowserBundle, BrowserLoginOutcome, BrowserRegistration,
    BrowserSessionMetadata, IdentityError, IdentityStore, MfaCompletion, MfaError,
};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{
        ConnectInfo, DefaultBodyLimit, Path, Query, Request, State,
        rejection::{JsonRejection, QueryRejection},
    },
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use rand::TryRng as _;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    net::SocketAddr,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const COOKIE: &str = "new_api_refresh";
#[derive(Clone)]
pub struct LegacyAuthConfig {
    origin: String,
    refresh_key: Arc<[u8]>,
    secure: bool,
    require_legal_acceptance: bool,
    oauth2: Option<crate::identity::grants::LmmIssuer>,
    passkeys: Option<Arc<crate::identity::PasskeyConfig>>,
    turnstile: Option<crate::config::turnstile_config::Turnstile>,
}
impl LegacyAuthConfig {
    /// Use a newly generated private key, independent from old sessions. The
    /// canonical external origin is configured, never inferred from headers.
    pub fn new(origin: &str, refresh_key: &[u8]) -> Result<Self, IdentityError> {
        if !(32..=128).contains(&refresh_key.len()) {
            return Err(IdentityError::Invalid);
        }
        let url = reqwest::Url::parse(origin).map_err(|_| IdentityError::Invalid)?;
        if !matches!(url.scheme(), "https" | "http")
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.path() != "/"
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(IdentityError::Invalid);
        }
        Ok(Self {
            origin: url.origin().ascii_serialization(),
            refresh_key: refresh_key.into(),
            secure: true,
            require_legal_acceptance: true,
            oauth2: None,
            passkeys: None,
            turnstile: None,
        })
    }
    /// Uses the same configured origin and local-transport policy as Web auth.
    pub fn email_reset_site(&self) -> Result<crate::email_delivery::ResetSite, IdentityError> {
        let site = if self.secure {
            crate::email_delivery::ResetSite::https(&self.origin)
        } else {
            crate::email_delivery::ResetSite::local_http(&self.origin)
        };
        site.map_err(|_| IdentityError::Invalid)
    }
    pub fn with_oauth2_issuer(
        mut self,
        issuer: crate::identity::grants::LmmIssuer,
    ) -> Result<Self, IdentityError> {
        if issuer.profile().issuer() != self.origin {
            return Err(IdentityError::Invalid);
        }
        self.oauth2 = Some(issuer);
        Ok(self)
    }
    pub fn with_passkeys(
        mut self,
        config: crate::identity::PasskeyConfig,
    ) -> Result<Self, IdentityError> {
        if config.origin() != self.origin {
            return Err(IdentityError::Invalid);
        }
        self.passkeys = Some(Arc::new(config));
        Ok(self)
    }
    /// Configure server-side challenge verification for browser authentication.
    pub fn with_turnstile(
        mut self,
        turnstile: Option<crate::config::turnstile_config::Turnstile>,
    ) -> Self {
        self.turnstile = turnstile;
        self
    }
    pub fn passkeys_enabled(&self) -> bool {
        self.passkeys.is_some()
    }
    /// Only exact configured Web callbacks enable the built-in browser preset.
    /// The client ID is public; credentials and provider endpoints stay private.
    pub fn google_client_id<'a>(&self, store: &'a IdentityStore) -> Option<&'a str> {
        store.google_browser_client_id(&self.origin)
    }
    pub fn google_browser_callback<'a>(&self, store: &'a IdentityStore) -> Option<&'a str> {
        store.google_browser_callback(&self.origin)
    }
    pub fn external_client_id<'a>(
        &self,
        store: &'a IdentityStore,
        provider: crate::identity::ExternalProvider,
    ) -> Option<&'a str> {
        store.external_browser_client_id(provider, &self.origin)
    }
    /// Explicitly match the operator's published registration policy.
    pub fn with_legal_acceptance_required(mut self, required: bool) -> Self {
        self.require_legal_acceptance = required;
        self
    }
    /// Deliberate local-only exception. Origin checking remains enabled even
    /// though the local browser cannot use a Secure cookie over plain HTTP.
    pub fn with_insecure_local_http(mut self) -> Result<Self, IdentityError> {
        let url = reqwest::Url::parse(&self.origin).map_err(|_| IdentityError::Invalid)?;
        if url.scheme() != "http"
            || !matches!(
                url.host_str(),
                Some("localhost" | "127.0.0.1" | "[::1]" | "api.lmm.local")
            )
        {
            return Err(IdentityError::Invalid);
        }
        self.secure = false;
        Ok(self)
    }
}
#[derive(Clone)]
struct AuthState {
    email: Option<crate::email_http::EmailHttp>,
    browser: BrowserAuth,
    store: IdentityStore,
    config: LegacyAuthConfig,
}
pub fn router(store: IdentityStore, config: LegacyAuthConfig) -> Router {
    build_router(store, config, None)
}
/// Adds configured email flows after the host verifies installation and runtime grants.
pub fn router_with_email(
    store: IdentityStore,
    config: LegacyAuthConfig,
    mail: crate::email_http::EmailHttp,
) -> Router {
    let mail = mail.with_identity_store(store.clone());
    build_router(store, config, Some(mail))
}
fn build_router(
    store: IdentityStore,
    config: LegacyAuthConfig,
    email: Option<crate::email_http::EmailHttp>,
) -> Router {
    let email = email.map(|mail| mail.with_turnstile(config.turnstile.clone()));
    let email_enabled = email.is_some();
    let browser = BrowserAuth::new(store.clone(), &config.refresh_key)
        .expect("validated private refresh key");
    let state = AuthState {
        email,
        browser,
        store,
        config,
    };
    Router::new()
        .merge(if email_enabled {
            email::routes()
        } else {
            Router::new()
        })
        .merge(compatibility::routes())
        .merge(network_policy::routes())
        .merge(sessions::routes())
        .merge(oauth2::routes())
        .merge(external_login::routes())
        .merge(federated::routes())
        .merge(federated_admin::routes())
        .merge(telegram::routes())
        .merge(passkeys::routes())
        .merge(account_lifecycle::routes())
        .merge(account_appeals::routes())
        .merge(account_links::routes())
        .route("/api/user/age-public-key/{id}", get(age_public_key))
        .route("/api/user/register", post(register))
        .route("/api/user/login", post(login))
        .route("/api/user/login/2fa", post(complete_mfa_login))
        .route("/api/user/2fa/status", get(mfa_status))
        .route("/api/user/2fa/setup", post(mfa_setup))
        .route("/api/user/2fa/enable", post(mfa_enable))
        .route("/api/user/2fa/disable", post(mfa_disable))
        .route("/api/user/2fa/backup_codes", post(mfa_regenerate))
        .route("/api/user/auth/refresh", post(refresh))
        .route(reconcile::PATH, post(reconcile::reconcile))
        .route("/api/user/auth/logout", post(logout))
        .route("/api/oauth/google", post(google_start).get(google_callback))
        .route("/api/oauth/google/callback", get(google_callback))
        .route(
            "/api/user/self",
            get(current_user).put(compatibility::profile),
        )
        .layer(DefaultBodyLimit::max(16 * 1024))
        .layer(middleware::from_fn_with_state(state.clone(), security))
        .with_state(state)
}
async fn security(State(state): State<AuthState>, request: Request, next: Next) -> Response {
    let unsafe_method = !matches!(
        *request.method(),
        axum::http::Method::GET | axum::http::Method::HEAD | axum::http::Method::OPTIONS
    );
    let mut response = if (request.uri().path() == "/api/oauth2/authorize"
        || request.uri().path().starts_with("/api/oauth/"))
        && request
            .uri()
            .query()
            .is_some_and(|query| query.len() > 8192)
    {
        failure(
            StatusCode::BAD_REQUEST,
            "AUTH_INVALID_REQUEST",
            "Invalid authorization request",
        )
    } else if unsafe_method && !valid_origin(request.headers(), &state.config.origin) {
        failure(
            StatusCode::FORBIDDEN,
            "AUTH_ORIGIN_FORBIDDEN",
            "Request origin is not allowed",
        )
    } else if request.uri().path() == reconcile::PATH {
        // This endpoint is strictly read-only, including peer-rate accounting.
        // Its handler bounds concurrency in memory; Origin was checked above.
        next.run(request).await
    } else if unsafe_method
        || matches!(
            request.uri().path(),
            "/api/user/account-action-requests/appeal"
                | "/api/oauth/google"
                | "/api/oauth/google/callback"
                | "/api/oauth/github"
                | "/api/oauth/linuxdo"
                | "/api/oauth/discord"
                | "/api/oauth/telegram/login"
                | "/api/oauth2/authorize"
        )
        || request
            .uri()
            .path()
            .starts_with("/api/oauth/telegram/bind/")
    {
        let peer = request
            .extensions()
            .get::<ConnectInfo<SocketAddr>>()
            .map(|peer| peer.0.ip().to_string())
            .unwrap_or_else(|| "unknown-peer".into());
        match state.store.auth_rate_limit("browser_peer", &peer, 60).await {
            Ok(true) => next.run(request).await,
            Ok(false) => {
                let mut response = failure(
                    StatusCode::TOO_MANY_REQUESTS,
                    "AUTH_RATE_LIMITED",
                    "Please retry later",
                );
                response
                    .headers_mut()
                    .insert(header::RETRY_AFTER, HeaderValue::from_static("60"));
                response
            }
            Err(error) => auth_failure(error.into()),
        }
    } else {
        next.run(request).await
    };
    for (name, value) in [
        (header::CACHE_CONTROL, "no-store"),
        (header::PRAGMA, "no-cache"),
        (header::EXPIRES, "0"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
    ] {
        if name != header::REFERRER_POLICY || !response.headers().contains_key(&name) {
            response
                .headers_mut()
                .insert(name, HeaderValue::from_static(value));
        }
    }
    response
}
fn one_header(
    headers: &HeaderMap,
    name: header::HeaderName,
) -> Result<Option<&str>, IdentityError> {
    let mut values = headers.get_all(name).iter();
    let Some(value) = values.next() else {
        return Ok(None);
    };
    if values.next().is_some() {
        return Err(IdentityError::Invalid);
    }
    let value = value.to_str().map_err(|_| IdentityError::Invalid)?.trim();
    if value.is_empty() || value.contains(',') {
        return Err(IdentityError::Invalid);
    }
    Ok(Some(value))
}
fn valid_origin(headers: &HeaderMap, trusted: &str) -> bool {
    let candidate = match one_header(headers, header::ORIGIN) {
        Ok(Some(origin)) => {
            let Ok(url) = reqwest::Url::parse(origin) else {
                return false;
            };
            if url.path() != "/" || url.query().is_some() || url.fragment().is_some() {
                return false;
            }
            url
        }
        Ok(None) => {
            let Ok(Some(referer)) = one_header(headers, header::REFERER) else {
                return false;
            };
            let Ok(url) = reqwest::Url::parse(referer) else {
                return false;
            };
            url
        }
        Err(_) => return false,
    };
    candidate.username().is_empty()
        && candidate.password().is_none()
        && candidate.origin().ascii_serialization() == trusted
}
fn refresh_cookie(headers: &HeaderMap) -> Result<Option<&str>, IdentityError> {
    let mut found = None;
    for raw in headers.get_all(header::COOKIE) {
        let raw = raw.to_str().map_err(|_| IdentityError::Unauthorized)?;
        for part in raw.split(';') {
            if let Some((name, value)) = part.trim().split_once('=')
                && name == COOKIE
            {
                if found.is_some() || value.is_empty() || value.len() > 256 {
                    return Err(IdentityError::Unauthorized);
                }
                found = Some(value);
            }
        }
    }
    Ok(found)
}
fn expected_sid(headers: &HeaderMap) -> Result<Option<&str>, IdentityError> {
    let sid = one_header(headers, header::HeaderName::from_static("x-auth-session"))?;
    if sid.is_some_and(|value| value.len() > 128) {
        return Err(IdentityError::Invalid);
    }
    Ok(sid)
}
fn bearer(headers: &HeaderMap) -> Result<Option<&str>, IdentityError> {
    let Some(raw) = one_header(headers, header::AUTHORIZATION)? else {
        return Ok(None);
    };
    let mut fields = raw.split_whitespace();
    let scheme = fields.next().ok_or(IdentityError::Unauthorized)?;
    let secret = fields.next().ok_or(IdentityError::Unauthorized)?;
    if !scheme.eq_ignore_ascii_case("Bearer") || fields.next().is_some() {
        return Err(IdentityError::Unauthorized);
    }
    Ok(Some(secret))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Login {
    username: String,
    password: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Register {
    username: String,
    password: String,
    #[serde(default)]
    email: String,
    #[serde(default)]
    verification_code: String,
    #[serde(default)]
    #[serde(rename = "aff_code")]
    _retired_aff_code: String,
    #[serde(default)]
    accepted_legal: Option<bool>,
    #[serde(default)]
    turnstile: String,
}
async fn register(
    State(state): State<AuthState>,
    input: Result<Json<Register>, JsonRejection>,
) -> Response {
    let Ok(Json(body)) = input else {
        return auth_failure(IdentityError::Invalid.into());
    };
    if state.config.require_legal_acceptance && body.accepted_legal != Some(true) {
        return failure(
            StatusCode::BAD_REQUEST,
            "AUTH_LEGAL_ACCEPTANCE_REQUIRED",
            "Accept the published legal terms before registering",
        );
    }
    if state.email.is_some() && (!body.email.is_empty() || !body.verification_code.is_empty()) {
        return email::register(&state, body).await;
    }
    if !body.email.trim().is_empty() || !body.verification_code.is_empty() {
        return failure(
            StatusCode::SERVICE_UNAVAILABLE,
            "AUTH_REGISTRATION_FEATURE_UNAVAILABLE",
            "Email and verification registration are not yet enabled",
        );
    }
    if let Err(error) =
        crate::config::turnstile_config::verify(state.config.turnstile.as_ref(), &body.turnstile)
            .await
    {
        return error.response();
    }
    match state
        .browser
        .register(&BrowserRegistration {
            username: &body.username,
            password: &body.password,
            email: &body.email,
        })
        .await
    {
        Ok(()) => success(None),
        Err(error) => auth_failure(error),
    }
}
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct LoginChallenge {
    #[serde(default)]
    turnstile: String,
}
async fn login(
    State(state): State<AuthState>,
    headers: HeaderMap,
    challenge: Result<Query<LoginChallenge>, QueryRejection>,
    peer: Result<ConnectInfo<SocketAddr>, axum::extract::rejection::ExtensionRejection>,
    input: Result<Json<Login>, JsonRejection>,
) -> Response {
    let Ok(Json(body)) = input else {
        return auth_failure(IdentityError::Invalid.into());
    };
    let Ok(Query(challenge)) = challenge else {
        return auth_failure(IdentityError::Invalid.into());
    };
    if let Err(error) = crate::config::turnstile_config::verify(
        state.config.turnstile.as_ref(),
        &challenge.turnstile,
    )
    .await
    {
        return error.response();
    }
    let metadata = BrowserSessionMetadata {
        ip: peer.map(|peer| peer.0.ip().to_string()).unwrap_or_default(),
        user_agent: headers
            .get(header::USER_AGENT)
            .and_then(|h| h.to_str().ok())
            .unwrap_or_default()
            .chars()
            .take(512)
            .collect(),
    };
    let mut random = [0u8; 32];
    if rand::rngs::SysRng.try_fill_bytes(&mut random).is_err() {
        return auth_failure(IdentityError::Storage.into());
    }
    let binding: String = crate::hex_codec::encode(random);
    match state
        .browser
        .login_with_mfa(&body.username, &body.password, &metadata, &binding)
        .await
    {
        Ok(BrowserLoginOutcome::Disabled(grant)) => {
            account_appeals::disabled_response(grant, &state.config, false)
        }
        Ok(BrowserLoginOutcome::Session(bundle)) => bundle_response(bundle, &state.config),
        Ok(BrowserLoginOutcome::Challenge(challenge)) => mfa_flow_cookie(
            success(Some(json!(challenge))),
            Some(&binding),
            &state.config,
        ),
        Err(error) => mfa_failure(error),
    }
}
fn mfa_cookie_name(config: &LegacyAuthConfig) -> &'static str {
    if config.secure {
        "__Host-lmm_mfa_flow"
    } else {
        "lmm_mfa_flow"
    }
}
fn mfa_binding_cookie<'a>(
    headers: &'a HeaderMap,
    config: &LegacyAuthConfig,
) -> Result<&'a str, MfaError> {
    let mut found = None;
    for raw in headers.get_all(header::COOKIE) {
        let raw = raw.to_str().map_err(|_| MfaError::FlowExpired)?;
        for part in raw.split(';') {
            if part.trim() == mfa_cookie_name(config) {
                return Err(MfaError::FlowExpired);
            }
            if let Some((name, value)) = part.trim().split_once('=')
                && name == mfa_cookie_name(config)
            {
                if found.is_some()
                    || value.len() != 64
                    || !value.bytes().all(|b| b.is_ascii_hexdigit())
                {
                    return Err(MfaError::FlowExpired);
                }
                found = Some(value);
            }
        }
    }
    found.ok_or(MfaError::FlowExpired)
}
fn mfa_flow_cookie(
    mut response: Response,
    binding: Option<&str>,
    config: &LegacyAuthConfig,
) -> Response {
    let secure = if config.secure { "Secure; " } else { "" };
    let value = format!(
        "{}={}; Path=/; {secure}HttpOnly; SameSite=Strict; Max-Age={}",
        mfa_cookie_name(config),
        binding.unwrap_or_default(),
        if binding.is_some() { 300 } else { 0 }
    );
    if let Ok(value) = HeaderValue::from_str(&value) {
        response.headers_mut().append(header::SET_COOKIE, value);
    }
    response
}
async fn complete_mfa_login(
    State(state): State<AuthState>,
    headers: HeaderMap,
    input: Result<Json<MfaCompletion>, JsonRejection>,
) -> Response {
    let Ok(Json(body)) = input else {
        return auth_failure(IdentityError::Invalid.into());
    };
    let result = async {
        let binding = mfa_binding_cookie(&headers, &state.config)?;
        state.browser.complete_mfa_login(&body, binding).await
    }
    .await;
    match result {
        Ok(bundle) => mfa_flow_cookie(bundle_response(bundle, &state.config), None, &state.config),
        // A failed older flow must not clear a newer tab's binding cookie.
        // The short-lived binding expires itself; successful completion clears it.
        Err(error) => mfa_failure(error),
    }
}
async fn mfa_status(State(state): State<AuthState>, headers: HeaderMap) -> Response {
    let result = async {
        state
            .browser
            .mfa_status(bearer(&headers)?.ok_or(IdentityError::Unauthorized)?)
            .await
    }
    .await;
    match result {
        Ok(status) => success(Some(json!(status))),
        Err(error) => mfa_failure(error),
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MfaSetupRequest {}
async fn mfa_setup(State(state): State<AuthState>, headers: HeaderMap, body: Bytes) -> Response {
    // The existing Web client sends no body; an explicit JSON object may only
    // be empty. Never silently ignore caller-supplied policy or factor fields.
    if !body.is_empty() && serde_json::from_slice::<MfaSetupRequest>(&body).is_err() {
        return auth_failure(IdentityError::Invalid.into());
    }
    let result = async {
        state
            .browser
            .mfa_setup(bearer(&headers)?.ok_or(IdentityError::Unauthorized)?)
            .await
    }
    .await;
    match result {
        Ok(setup) => success(Some(json!(setup))),
        Err(error) => mfa_failure(error),
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MfaCode {
    code: String,
}
async fn mfa_enable(
    State(state): State<AuthState>,
    headers: HeaderMap,
    input: Result<Json<MfaCode>, JsonRejection>,
) -> Response {
    let Ok(Json(body)) = input else {
        return auth_failure(IdentityError::Invalid.into());
    };
    let result = async {
        state
            .browser
            .mfa_enable(
                bearer(&headers)?.ok_or(IdentityError::Unauthorized)?,
                &body.code,
            )
            .await
    }
    .await;
    match result {
        Ok(bundle) => bundle_response(bundle, &state.config),
        Err(error) => mfa_failure(error),
    }
}
async fn mfa_disable(
    State(state): State<AuthState>,
    headers: HeaderMap,
    input: Result<Json<MfaCode>, JsonRejection>,
) -> Response {
    let Ok(Json(body)) = input else {
        return auth_failure(IdentityError::Invalid.into());
    };
    let result = async {
        state
            .browser
            .mfa_disable(
                bearer(&headers)?.ok_or(IdentityError::Unauthorized)?,
                &body.code,
            )
            .await
    }
    .await;
    match result {
        Ok(bundle) => bundle_response(bundle, &state.config),
        Err(error) => mfa_failure(error),
    }
}
async fn mfa_regenerate(
    State(state): State<AuthState>,
    headers: HeaderMap,
    input: Result<Json<MfaCode>, JsonRejection>,
) -> Response {
    let Ok(Json(body)) = input else {
        return auth_failure(IdentityError::Invalid.into());
    };
    let result = async {
        state
            .browser
            .mfa_regenerate(
                bearer(&headers)?.ok_or(IdentityError::Unauthorized)?,
                &body.code,
            )
            .await
    }
    .await;
    match result {
        Ok(bundle) => bundle_response(bundle, &state.config),
        Err(error) => mfa_failure(error),
    }
}
async fn refresh(State(state): State<AuthState>, headers: HeaderMap) -> Response {
    let result = async {
        let cookie = refresh_cookie(&headers)?.ok_or(IdentityError::Unauthorized)?;
        state.browser.refresh(cookie, expected_sid(&headers)?).await
    }
    .await;
    match result {
        Ok(bundle) => bundle_response(bundle, &state.config),
        Err(error) => {
            let clear = matches!(
                error,
                BrowserAuthError::SessionRevoked
                    | BrowserAuthError::Identity(IdentityError::Unauthorized)
            );
            let response = auth_failure(error);
            if clear {
                set_cookie(response, None, &state.config)
            } else {
                response
            }
        }
    }
}
async fn logout(State(state): State<AuthState>, headers: HeaderMap) -> Response {
    let result = async {
        let expected = expected_sid(&headers)?;
        let access = bearer(&headers)?;
        let cookie = refresh_cookie(&headers);
        let initial = match cookie {
            Ok(cookie) => state.browser.logout(cookie, access, expected).await,
            Err(error) => Err(error.into()),
        };
        match initial {
            Err(BrowserAuthError::Identity(IdentityError::Unauthorized)) => {
                if access.is_some() {
                    match state.browser.logout(None, access, expected).await {
                        Err(BrowserAuthError::Identity(IdentityError::Unauthorized)) => Ok(None),
                        result => result,
                    }
                } else {
                    Ok(None)
                }
            }
            result => result,
        }
    }
    .await;
    match result {
        Ok(revoked_sid) => account_appeals::clear_proof_cookie(
            set_cookie(
                success(revoked_sid.map(|sid| json!({"revoked_sid":sid}))),
                None,
                &state.config,
            ),
            &state.config,
        ),
        Err(error) => auth_failure(error),
    }
}
async fn age_public_key(State(state): State<AuthState>, Path(id): Path<String>) -> Response {
    use crate::identity::AgePublicKeyError;
    let result = match id.parse::<i64>() {
        Ok(user_id) if user_id > 0 => state.store.age_public_key(user_id).await,
        _ => Err(AgePublicKeyError::NotFound),
    };
    match result {
        Ok(public) => success(Some(json!(public))),
        Err(AgePublicKeyError::NotFound) => failure(
            StatusCode::NOT_FOUND,
            "AGE_PUBLIC_KEY_NOT_FOUND",
            "Public key is not available for this user",
        ),
        Err(AgePublicKeyError::Unavailable) => failure(
            StatusCode::SERVICE_UNAVAILABLE,
            "AGE_PUBLIC_KEY_UNAVAILABLE",
            "Public key service is not configured",
        ),
        Err(AgePublicKeyError::Storage) => failure(
            StatusCode::SERVICE_UNAVAILABLE,
            "AGE_PUBLIC_KEY_UNAVAILABLE",
            "Public key service is temporarily unavailable",
        ),
    }
}

async fn current_user(State(state): State<AuthState>, headers: HeaderMap) -> Response {
    let result = async {
        state
            .browser
            .current_user(bearer(&headers)?.ok_or(IdentityError::Unauthorized)?)
            .await
    }
    .await;
    match result {
        Ok(user) => success(Some(user)),
        Err(error) => auth_failure(error),
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GoogleStart {
    accepted_legal: Option<bool>,
}
async fn google_start(
    State(state): State<AuthState>,
    input: Result<Json<GoogleStart>, JsonRejection>,
) -> Response {
    if state.config.google_client_id(&state.store).is_none() {
        return auth_failure(IdentityError::Forbidden.into());
    }
    let Ok(Json(input)) = input else {
        return auth_failure(IdentityError::Invalid.into());
    };
    if state.config.require_legal_acceptance && input.accepted_legal != Some(true) {
        return failure(
            StatusCode::BAD_REQUEST,
            "AUTH_LEGAL_ACCEPTANCE_REQUIRED",
            "Accept the published legal terms before signing in",
        );
    }
    let mut random = [0u8; 32];
    if rand::rngs::SysRng.try_fill_bytes(&mut random).is_err() {
        return auth_failure(IdentityError::Storage.into());
    }
    let binding: String = crate::hex_codec::encode(random);
    match state.browser.begin_google_login(&binding).await {
        Ok(url) => google_flow_cookie(
            success(Some(json!({"authorization_url":url}))),
            Some(&binding),
            &state.config,
        ),
        Err(error) => auth_failure(error),
    }
}
fn google_cookie_name(config: &LegacyAuthConfig) -> &'static str {
    if config.secure {
        "__Host-lmm_web_google_flow"
    } else {
        "lmm_web_google_flow"
    }
}
fn google_binding_cookie<'a>(
    headers: &'a HeaderMap,
    config: &LegacyAuthConfig,
) -> Result<&'a str, IdentityError> {
    let mut found = None;
    for raw in headers.get_all(header::COOKIE) {
        let raw = raw.to_str().map_err(|_| IdentityError::Unauthorized)?;
        for part in raw.split(';') {
            if let Some((name, value)) = part.trim().split_once('=')
                && name == google_cookie_name(config)
            {
                if found.is_some()
                    || value.len() != 64
                    || !value.bytes().all(|b| b.is_ascii_hexdigit())
                {
                    return Err(IdentityError::Unauthorized);
                }
                found = Some(value);
            }
        }
    }
    found.ok_or(IdentityError::Unauthorized)
}
fn google_flow_cookie(
    mut response: Response,
    binding: Option<&str>,
    config: &LegacyAuthConfig,
) -> Response {
    let secure = if config.secure { "Secure; " } else { "" };
    let cookie = format!(
        "{}={}; Path=/; {secure}HttpOnly; SameSite=Lax; Max-Age={}",
        google_cookie_name(config),
        binding.unwrap_or_default(),
        if binding.is_some() { 600 } else { 0 }
    );
    if let Ok(cookie) = HeaderValue::from_str(&cookie) {
        response.headers_mut().append(header::SET_COOKIE, cookie);
    }
    response
}
#[derive(Deserialize)]
struct GoogleCallback {
    state: Option<String>,
    code: Option<String>,
    error: Option<String>,
    iss: Option<String>,
    external_mfa: Option<String>,
}
async fn google_callback(
    State(state): State<AuthState>,
    headers: HeaderMap,
    peer: Result<ConnectInfo<SocketAddr>, axum::extract::rejection::ExtensionRejection>,
    query: Result<Query<GoogleCallback>, QueryRejection>,
) -> Response {
    if let Ok(Query(query)) = &query
        && query.external_mfa.as_deref() == Some("1")
    {
        if query.code.is_some()
            || query.state.is_some()
            || query.error.is_some()
            || query.iss.is_some()
        {
            return auth_failure(IdentityError::Invalid.into());
        }
        return external_login::pending_mfa(&state, &headers).await;
    }
    if let Ok(Query(query)) = &query {
        match account_links::callback_redirect(
            &state,
            crate::identity::AccountLinkProvider::Google,
            query.state.as_deref(),
            query.code.as_deref(),
            query.error.as_deref(),
            query.iss.as_deref(),
        )
        .await
        {
            Ok(Some(response)) => return response,
            Ok(None) => {}
            Err(error) => return auth_failure(error),
        }
    }
    let mfa_binding = match external_login::random_binding() {
        Ok(binding) => binding,
        Err(error) => return auth_failure(error.into()),
    };
    // Existing custom Google installations registered the SPA callback. That
    // page exchanges code/state through this API and consumes the JSON result.
    // API callbacks remain direct browser redirects. Only server configuration
    // chooses the response contract; request headers or query cannot switch it.
    let frontend_callback =
        state.config.google_browser_callback(&state.store) == Some("/oauth/google");
    let result = async {
        if state.config.google_client_id(&state.store).is_none() {
            return Err(IdentityError::Forbidden.into());
        }
        let Query(query) = query.map_err(|_| IdentityError::Invalid)?;
        if query.error.is_some()
            || query.iss.as_deref().is_some_and(|issuer| {
                issuer != crate::identity::AccountLinkProvider::Google.issuer()
            })
        {
            return Err(IdentityError::Unauthorized.into());
        }
        let binding = google_binding_cookie(&headers, &state.config)?;
        let metadata = BrowserSessionMetadata {
            ip: peer.map(|peer| peer.0.ip().to_string()).unwrap_or_default(),
            user_agent: headers
                .get(header::USER_AGENT)
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .chars()
                .take(512)
                .collect(),
        };
        state
            .browser
            .finish_google_login_with_mfa(
                query.state.as_deref().ok_or(IdentityError::Unauthorized)?,
                binding,
                query.code.as_deref().ok_or(IdentityError::Unauthorized)?,
                &metadata,
                &mfa_binding,
            )
            .await
    }
    .await;
    let response = match result {
        Ok(BrowserLoginOutcome::Disabled(grant)) => {
            account_appeals::disabled_response(grant, &state.config, !frontend_callback)
        }
        Ok(BrowserLoginOutcome::Session(bundle)) if frontend_callback => {
            bundle_response(bundle, &state.config)
        }
        Ok(BrowserLoginOutcome::Session(bundle)) => set_cookie(
            Redirect::to("/console").into_response(),
            Some((&bundle.refresh_token, bundle.expires_at)),
            &state.config,
        ),
        Ok(BrowserLoginOutcome::Challenge(challenge)) if frontend_callback => mfa_flow_cookie(
            success(Some(json!(challenge))),
            Some(&mfa_binding),
            &state.config,
        ),
        Ok(BrowserLoginOutcome::Challenge(challenge)) => {
            external_login::direct_mfa_redirect(&challenge, &mfa_binding, &state.config)
        }
        Err(error) => return mfa_failure(error),
    };
    google_flow_cookie(response, None, &state.config)
}
fn success(data: Option<Value>) -> Response {
    let mut body = json!({"success":true,"message":""});
    if let Some(data) = data {
        body["data"] = data
    }
    Json(body).into_response()
}
fn failure(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        Json(json!({"success":false,"message":message,"code":code})),
    )
        .into_response()
}
fn auth_failure(error: BrowserAuthError) -> Response {
    match error {
        BrowserAuthError::SessionMismatch => failure(
            StatusCode::CONFLICT,
            "AUTH_SESSION_MISMATCH",
            "Browser session changed",
        ),
        BrowserAuthError::RefreshRace => failure(
            StatusCode::CONFLICT,
            "AUTH_REFRESH_RACE",
            "Session refresh is already in progress",
        ),
        BrowserAuthError::SessionRevoked => failure(
            StatusCode::UNAUTHORIZED,
            "AUTH_SESSION_REVOKED",
            "Session is no longer active",
        ),
        BrowserAuthError::RecentSignInRequired | BrowserAuthError::LastSignInMethod => {
            auth_failure(IdentityError::Forbidden.into())
        }
        BrowserAuthError::Identity(error) => match error {
            IdentityError::Unauthorized => failure(
                StatusCode::UNAUTHORIZED,
                "AUTH_UNAUTHORIZED",
                "Invalid credentials or expired session",
            ),
            IdentityError::Forbidden => failure(
                StatusCode::FORBIDDEN,
                "AUTH_FORBIDDEN",
                "This operation is not allowed",
            ),
            IdentityError::Invalid => failure(
                StatusCode::BAD_REQUEST,
                "AUTH_INVALID_REQUEST",
                "Invalid request parameters",
            ),
            IdentityError::Conflict => failure(
                StatusCode::CONFLICT,
                "AUTH_CONFLICT",
                "The request conflicts with existing data",
            ),
            IdentityError::Storage => failure(
                StatusCode::SERVICE_UNAVAILABLE,
                "AUTH_UNAVAILABLE",
                "Authentication is temporarily unavailable",
            ),
        },
    }
}
fn mfa_failure(error: MfaError) -> Response {
    match error {
        MfaError::Identity(error) => auth_failure(error.into()),
        MfaError::CodeInvalid => {
            failure(StatusCode::BAD_REQUEST, "MFA_CODE_INVALID", "Invalid code")
        }
        MfaError::FlowExpired => failure(
            StatusCode::BAD_REQUEST,
            "MFA_FLOW_EXPIRED",
            "This login flow has expired or has already been used. Sign in again.",
        ),
        MfaError::Locked(seconds) => {
            let mut response = failure(
                StatusCode::TOO_MANY_REQUESTS,
                "MFA_LOCKED",
                "Too many verification attempts. Please retry later.",
            );
            if let Ok(value) = HeaderValue::from_str(&seconds.max(1).to_string()) {
                response.headers_mut().insert(header::RETRY_AFTER, value);
            }
            response
        }
        MfaError::Unavailable => failure(
            StatusCode::SERVICE_UNAVAILABLE,
            "MFA_UNAVAILABLE",
            "Two-factor authentication is temporarily unavailable. Try again later.",
        ),
    }
}
fn bundle_response(bundle: BrowserBundle, config: &LegacyAuthConfig) -> Response {
    set_cookie(
        success(Some(bundle.data)),
        Some((&bundle.refresh_token, bundle.expires_at)),
        config,
    )
}
fn set_cookie(
    mut response: Response,
    cookie: Option<(&str, i64)>,
    config: &LegacyAuthConfig,
) -> Response {
    let secure = if config.secure { "Secure; " } else { "" };
    // Keep the refresh API scope and Core-owned browser confirmations separate.
    // Neither cookie is sent to Go extension routes or the rest of /api.
    for path in ["/api/user/auth", "/core"] {
        let value = match cookie {
            Some((token, expires)) => {
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or(Duration::ZERO)
                    .as_secs() as i64;
                format!(
                    "{COOKIE}={token}; Path={path}; Max-Age={}; HttpOnly; {secure}SameSite=Strict",
                    (expires - now).max(1)
                )
            }
            None => format!(
                "{COOKIE}=; Path={path}; Expires=Thu, 01 Jan 1970 00:00:01 GMT; Max-Age=0; HttpOnly; {secure}SameSite=Strict"
            ),
        };
        if let Ok(value) = HeaderValue::from_str(&value) {
            response.headers_mut().append(header::SET_COOKIE, value);
        }
    }
    if cookie.is_some() {
        account_appeals::clear_proof_cookie(response, config)
    } else {
        response
    }
}

#[cfg(test)]
mod mfa_http_tests {
    use super::*;

    fn config() -> LegacyAuthConfig {
        LegacyAuthConfig::new("https://app.example", &[42; 32]).unwrap()
    }

    #[test]
    fn refresh_cookie_scopes_rotate_and_clear_together() {
        let config = config();
        for token in [Some("old-refresh"), Some("rotated-refresh"), None] {
            let response = set_cookie(success(None), token.map(|token| (token, i64::MAX)), &config);
            let cookies: Vec<_> = response
                .headers()
                .get_all(header::SET_COOKIE)
                .iter()
                .map(|value| value.to_str().unwrap())
                .filter(|value| value.starts_with("new_api_refresh="))
                .collect();
            assert_eq!(cookies.len(), 2);
            for (value, path) in cookies.iter().zip(["/api/user/auth", "/core"]) {
                assert!(value.starts_with(&format!("new_api_refresh={};", token.unwrap_or(""))));
                assert!(value.contains(&format!("Path={path};")));
                assert!(value.contains("HttpOnly; Secure; SameSite=Strict"));
                assert!(!value.contains("Domain="));
                if token.is_none() {
                    assert!(value.contains("Max-Age=0"));
                }
            }
        }
    }

    #[test]
    fn mfa_binding_requires_one_bounded_hex_cookie() {
        let config = config();
        let name = mfa_cookie_name(&config);
        let valid = "a".repeat(64);
        let mut headers = HeaderMap::new();
        assert_eq!(
            mfa_binding_cookie(&headers, &config),
            Err(MfaError::FlowExpired)
        );
        headers.insert(
            header::COOKIE,
            HeaderValue::from_str(&format!("other=value; {name}={valid}")).unwrap(),
        );
        assert_eq!(mfa_binding_cookie(&headers, &config).unwrap(), valid);
        for invalid in [
            "a".repeat(63),
            "a".repeat(65),
            "g".repeat(64),
            String::new(),
        ] {
            headers.insert(
                header::COOKIE,
                HeaderValue::from_str(&format!("{name}={invalid}")).unwrap(),
            );
            assert_eq!(
                mfa_binding_cookie(&headers, &config),
                Err(MfaError::FlowExpired)
            );
        }
        headers.insert(
            header::COOKIE,
            HeaderValue::from_str(&format!("{name}={valid}; {name}={valid}")).unwrap(),
        );
        assert_eq!(
            mfa_binding_cookie(&headers, &config),
            Err(MfaError::FlowExpired)
        );
        headers.insert(
            header::COOKIE,
            HeaderValue::from_str(&format!("{name}={valid}")).unwrap(),
        );
        headers.append(
            header::COOKIE,
            HeaderValue::from_str(&format!("{name}={valid}")).unwrap(),
        );
        assert_eq!(
            mfa_binding_cookie(&headers, &config),
            Err(MfaError::FlowExpired)
        );
        headers.remove(header::COOKIE);
        headers.insert(
            header::COOKIE,
            HeaderValue::from_str(&format!("{name}={valid}; {name}")).unwrap(),
        );
        assert_eq!(
            mfa_binding_cookie(&headers, &config),
            Err(MfaError::FlowExpired)
        );
    }

    #[test]
    fn mfa_cookie_is_private_and_appended_beside_refresh_cookie() {
        let config = config();
        let mut response = success(None);
        response.headers_mut().append(
            header::SET_COOKIE,
            HeaderValue::from_static("new_api_refresh=retained"),
        );
        let response = mfa_flow_cookie(response, Some(&"b".repeat(64)), &config);
        let values: Vec<_> = response
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .map(|v| v.to_str().unwrap())
            .collect();
        assert_eq!(values.len(), 2);
        assert_eq!(values[0], "new_api_refresh=retained");
        assert!(values[1].starts_with("__Host-lmm_mfa_flow="));
        assert!(values[1].contains("Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age=300"));
        let cleared = mfa_flow_cookie(success(None), None, &config);
        assert_eq!(
            cleared.headers()[header::SET_COOKIE],
            "__Host-lmm_mfa_flow=; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age=0"
        );
        let local = LegacyAuthConfig::new("http://127.0.0.1:8080", &[42; 32])
            .unwrap()
            .with_insecure_local_http()
            .unwrap();
        let cookie = mfa_flow_cookie(success(None), Some(&"b".repeat(64)), &local);
        let value = cookie.headers()[header::SET_COOKIE].to_str().unwrap();
        assert!(value.starts_with("lmm_mfa_flow="));
        assert!(!value.contains("Secure;"));
        let mut headers = HeaderMap::new();
        headers.insert(
            header::COOKIE,
            HeaderValue::from_str(&format!("__Host-lmm_mfa_flow={}", "b".repeat(64))).unwrap(),
        );
        assert_eq!(
            mfa_binding_cookie(&headers, &local),
            Err(MfaError::FlowExpired)
        );
    }

    #[test]
    fn mfa_errors_distinguish_verification_from_session_failure() {
        for error in [MfaError::CodeInvalid, MfaError::FlowExpired] {
            assert_eq!(mfa_failure(error).status(), StatusCode::BAD_REQUEST);
        }
        let locked = mfa_failure(MfaError::Locked(37));
        assert_eq!(locked.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(locked.headers()[header::RETRY_AFTER], "37");
        assert_eq!(
            mfa_failure(MfaError::Unavailable).status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
        assert_eq!(
            mfa_failure(MfaError::Identity(IdentityError::Unauthorized)).status(),
            StatusCode::UNAUTHORIZED
        );
    }

    #[test]
    fn mfa_request_bodies_reject_caller_supplied_authority() {
        assert!(serde_json::from_value::<MfaSetupRequest>(json!({})).is_ok());
        assert!(serde_json::from_value::<MfaSetupRequest>(json!({"enabled":true})).is_err());
        assert!(serde_json::from_value::<MfaCode>(json!({"code":"123456","user_id":1})).is_err());
        assert!(
            serde_json::from_value::<MfaCompletion>(
                json!({"code":"123456","flow_token":"flow","mfa_verified":true})
            )
            .is_err()
        );
    }
}

#[cfg(test)]
mod turnstile_tests {
    use super::*;

    #[tokio::test]
    async fn register_and_login_require_challenge_before_identity_work() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://unused:unused@127.0.0.1:1/unused")
            .unwrap();
        let store = IdentityStore::from_pool(pool).with_registration_enabled(true);
        let config = LegacyAuthConfig::new("https://app.example.test", &[43; 32])
            .unwrap()
            .with_turnstile(Some(crate::config::turnstile_config::tests::verifier()));
        let state = AuthState {
            browser: BrowserAuth::new(store.clone(), &[43; 32]).unwrap(),
            store,
            config,
            email: None,
        };
        let body = serde_json::from_value(
            json!({"username":"test-user","password":"12345678","accepted_legal":true}),
        )
        .unwrap();
        assert_eq!(
            register(State(state.clone()), Ok(Json(body)))
                .await
                .status(),
            StatusCode::FORBIDDEN
        );
        let peer = Ok(ConnectInfo("127.0.0.1:12345".parse().unwrap()));
        let input = Ok(Json(Login {
            username: "test-user".into(),
            password: "12345678".into(),
        }));
        let response = login(
            State(state),
            HeaderMap::new(),
            Ok(Query(LoginChallenge::default())),
            peer,
            input,
        )
        .await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }
}
