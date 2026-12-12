//! Native public ingress policy. Forwarding headers are never identity.
use axum::{
    Json, Router,
    extract::{ConnectInfo, Request, State},
    http::StatusCode,
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
use maxminddb::{Reader, path};

use crate::edge_access::Action;
use serde::Deserialize;
use serde_json::json;
use sqlx::PgPool;
use std::{
    net::{IpAddr, SocketAddr},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

mod diagnostics;

#[derive(Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TypedConfig {
    pub geoip_database: Option<PathBuf>,
    #[serde(default)]
    pub ssmcp_edition: bool,
}

#[derive(Clone)]
pub struct NetworkAccess {
    policy_pool: Option<PgPool>,
    geoip: Option<Arc<Reader<Vec<u8>>>>,
    ssmcp_edition: bool,
}

impl NetworkAccess {
    /// Identity-only installations still establish the authenticated request IP.
    pub fn new(
        policy_pool: Option<PgPool>,
        config: TypedConfig,
    ) -> Result<Self, crate::edge_access::SetupError> {
        let geoip = config
            .geoip_database
            .map(|file| {
                if !file.is_absolute() {
                    return Err(crate::edge_access::SetupError);
                }
                let reader =
                    Reader::open_readfile(file).map_err(|_| crate::edge_access::SetupError)?;
                if !matches!(
                    reader.metadata().database_type.as_str(),
                    "GeoIP2-Country" | "GeoLite2-Country" | "GeoIP2-City" | "GeoLite2-City"
                ) {
                    return Err(crate::edge_access::SetupError);
                }
                Ok(Arc::new(reader))
            })
            .transpose()?;
        Ok(Self {
            policy_pool,
            geoip,
            ssmcp_edition: config.ssmcp_edition,
        })
    }

    /// Attach before EdgeAccess::protect so edge proof verification runs first.
    pub fn protect(self, routes: Router) -> Router {
        routes.layer(middleware::from_fn_with_state(self, enforce))
    }

    fn country(
        &self,
        trusted_country: Option<&str>,
        peer: IpAddr,
    ) -> Result<Option<String>, crate::edge_access::SetupError> {
        if let Some(reader) = &self.geoip {
            let result = reader
                .lookup(peer)
                .map_err(|_| crate::edge_access::SetupError)?;
            let value: Option<&str> = result
                .decode_path(&path!["country", "iso_code"])
                .map_err(|_| crate::edge_access::SetupError)?;
            return value
                .map(|code| {
                    if code.len() != 2 || !code.bytes().all(|b| b.is_ascii_alphabetic()) {
                        return Err(crate::edge_access::SetupError);
                    }
                    Ok(code.to_ascii_uppercase())
                })
                .transpose();
        }
        Ok(trusted_country.map(str::to_owned))
    }

    async fn decision(
        &self,
        peer: Option<IpAddr>,
        trusted_country: Option<&str>,
    ) -> Result<Action, crate::edge_access::SetupError> {
        let Some(pool) = &self.policy_pool else {
            return Ok(Action::Direct);
        };
        let source = tokio::time::timeout(
            Duration::from_secs(2),
            sqlx::query_scalar::<_, String>(
                "SELECT value FROM core_console.options WHERE key='IPAccessRoutingRules'",
            )
            .fetch_optional(pool),
        )
        .await
        .map_err(|_| crate::edge_access::SetupError)?
        .map_err(|_| crate::edge_access::SetupError)?;
        // An unset rule is the existing standalone default; never install a restriction implicitly.
        let Some(source) = source.filter(|source| !source.trim().is_empty()) else {
            return Ok(Action::Direct);
        };
        let peer = peer.ok_or(crate::edge_access::SetupError)?;
        let country = self.country(trusted_country, peer)?;
        match crate::edge_access::evaluate_policy(&source, peer, country.as_deref())? {
            Action::SsmcpOnly if !self.ssmcp_edition => Ok(Action::Direct),
            action => Ok(action),
        }
    }
}

async fn enforce(State(state): State<NetworkAccess>, request: Request, next: Next) -> Response {
    let peer = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|peer| match peer.0.ip() {
            IpAddr::V6(ip) => ip.to_ipv4_mapped().map_or(IpAddr::V6(ip), IpAddr::V4),
            ip => ip,
        });
    // Availability probes must remain usable when an operator intentionally rejects a region.
    if !matches!(
        request.uri().path(),
        "/health/live" | "/health/ready" | "/health/model-ready"
    ) {
        let trusted_country = request
            .extensions()
            .get::<crate::edge_access::TrustedCountry>()
            .and_then(|country| country.0.clone());
        match state.decision(peer, trusted_country.as_deref()).await {
            Ok(action) if edition_probe(&request) => {
                let edition = if action == Action::SsmcpOnly {
                    "ssmcp"
                } else {
                    "full"
                };
                if action != Action::Reject {
                    return (
                        [
                            ("cache-control", "private, no-store"),
                            ("x-lmm-site-edition", edition),
                        ],
                        Json(json!({
                            "success":true,
                            "data":{"edition":edition,"ssmcp_available":state.ssmcp_edition}
                        })),
                    )
                        .into_response();
                }
                return network_rejected(&request);
            }
            Ok(action) if full_edition_probe(&request) => {
                return match action {
                    Action::Direct => StatusCode::NO_CONTENT.into_response(),
                    Action::SsmcpOnly => {
                        let mut response = edition_feature_unavailable(&request);
                        response.headers_mut().insert(
                            "x-lmm-site-edition",
                            axum::http::HeaderValue::from_static("ssmcp"),
                        );
                        response
                    }
                    Action::Reject => network_rejected(&request),
                };
            }
            Ok(Action::Direct) => (),
            Ok(Action::SsmcpOnly) if relay_edition_path(&request) => (),
            Ok(Action::SsmcpOnly) => {
                return edition_feature_unavailable(&request);
            }
            Ok(Action::Reject) => {
                return network_rejected(&request);
            }
            Err(_) => {
                return rejected(
                    &request,
                    StatusCode::SERVICE_UNAVAILABLE,
                    "POLICY_UNAVAILABLE",
                    "Network access policy could not be evaluated.",
                );
            }
        }
    }
    crate::identity::scope_request_ip(peer, next.run(request)).await
}

fn network_rejected(request: &Request) -> Response {
    rejected(
        request,
        StatusCode::FORBIDDEN,
        "IP_ACCESS_ROUTE_REJECTED",
        "Access from this network or region is not allowed.",
    )
}

fn edition_probe(request: &Request) -> bool {
    public_read(request) && request.uri().path() == "/api/site/edition"
}

fn full_edition_probe(request: &Request) -> bool {
    public_read(request) && request.uri().path() == "/api/site/edition/full-access"
}

fn public_read(request: &Request) -> bool {
    matches!(
        *request.method(),
        axum::http::Method::GET | axum::http::Method::HEAD
    )
}

fn edition_feature_unavailable(request: &Request) -> Response {
    rejected(
        request,
        StatusCode::FORBIDDEN,
        "WEB_EDITION_FEATURE_UNAVAILABLE",
        "This feature is unavailable in the SSMCP edition.",
    )
}

fn relay_edition_path(request: &Request) -> bool {
    let path = request.uri().path();
    if path == "/api/user/self" {
        return public_read(request);
    }
    matches!(
        path,
        "/api/status"
            | "/api/ssmcp/traffic"
            | "/api/user-agreement"
            | "/api/privacy-policy"
            | "/api/verify"
            | "/api/verify/email"
            | "/api/identity/email/verification/request"
            | "/api/identity/email/password-reset/request"
            | "/api/user/login"
            | "/api/user/login/2fa"
            | "/api/user/register"
            | "/api/user/reset"
            | "/api/user/auth/refresh"
            | "/api/user/auth/logout"
            | "/api/user/auth/reconcile"
            | "/api/user/passkey/login/begin"
            | "/api/user/passkey/login/finish"
            | "/mcp"
            | "/mcp/"
            | "/.well-known/oauth-protected-resource/mcp"
            | "/api/oauth2/authorize"
            | "/api/oauth2/token"
            | "/api/oauth2/revoke"
            | "/api/oauth2/userinfo"
            | "/api/oauth2/jwks"
            | "/.well-known/openid-configuration"
            | "/.well-known/oauth-authorization-server"
            | "/api/user/auth/oauth2/continue"
            | "/api/user/auth/oauth2/consent"
    ) || path.starts_with("/api/oauth/")
        || path.starts_with("/tunnel/")
        || (request.method() == axum::http::Method::DELETE
            && path
                .strip_prefix("/api/user/sessions/")
                .is_some_and(|sid| !sid.is_empty() && !sid.contains('/')))
}

fn rejected(
    request: &Request,
    status: StatusCode,
    code: &'static str,
    message: &'static str,
) -> Response {
    diagnostics::report(request.uri().path(), status, code);
    (
        status,
        [
            ("cache-control", "no-store"),
            ("x-lmm-access-policy", "denied"),
            ("x-content-type-options", "nosniff"),
        ],
        Json(json!({"success":false,"code":code,"message":message,
            "error":{"type":"access_policy_error","code":code,"message":message}})),
    )
        .into_response()
}

#[cfg(test)]
mod tests;
