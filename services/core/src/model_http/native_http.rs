//! Bounded transport and admission shared by native model APIs.
#[cfg(test)]
#[path = "native_api_test_support.rs"]
pub(super) mod test_support;

use super::*;
use crate::relay::provider_network::ProviderConnection;

pub(super) fn sse_response(body: Body) -> Response {
    (
        [
            ("content-type", "text/event-stream"),
            ("cache-control", "no-store"),
            ("x-accel-buffering", "no"),
        ],
        body,
    )
        .into_response()
}

pub(super) struct Caller {
    pub(super) principal: ModelIdentity,
    pub(super) secret: String,
    pub(super) groups: Vec<String>,
    pub(super) peer: Option<IpAddr>,
}

pub(super) async fn authenticate(
    gateway: &ModelGateway,
    headers: &HeaderMap,
    peer: Option<IpAddr>,
) -> Result<Caller, RelayError> {
    // Existing OAuth scopes cover the generation APIs, not these new operations.
    if oauth_header(headers) {
        return Err(RelayError::Forbidden);
    }
    if ["x-api-key", "x-goog-api-key", "x-auth-session"]
        .iter()
        .any(|name| headers.contains_key(*name))
    {
        return Err(RelayError::Invalid("ambiguous model credentials"));
    }
    if let Some(honeypot) = &gateway.honeypot
        && honeypot.models(headers, peer).await?.is_some()
    {
        return Err(RelayError::Unsupported(
            "native API moderation policy is not configured",
        ));
    }
    let (principal, secret, groups) = gateway.authenticate(headers).await?;
    if principal.key_id().is_none() {
        return Err(RelayError::Forbidden);
    }
    Ok(Caller {
        principal,
        secret,
        groups,
        peer,
    })
}

/// Keep credentials alive only while the detached financial worker owns this call.
pub(super) struct Active {
    pub(super) bridge: Arc<Bridge>,
    pub(super) id: String,
}
impl Drop for Active {
    fn drop(&mut self) {
        if let Ok(mut active) = self.bridge.active.lock() {
            active.remove(&self.id);
        }
    }
}

pub(super) fn cooldown_deadline(
    connection: &ProviderConnection,
    response: &reqwest::Response,
) -> Option<std::time::SystemTime> {
    if response.status().as_u16() == 429 && connection.matches_peer(response.remote_addr()) {
        return crate::relay::cooldown::deadline(response.headers(), std::time::SystemTime::now());
    }
    None
}

impl ModelGateway {
    pub(super) async fn note_native_cooldown(
        &self,
        attempt: &crate::routing::Attempt,
        deadline: Option<std::time::SystemTime>,
    ) {
        if let Some(until) = deadline
            && !matches!(
                tokio::time::timeout(
                    self.limits.hook_timeout,
                    self.bridge.observe_cooldown(attempt, until),
                )
                .await,
                Ok(Ok(()))
            )
        {
            eprintln!("channel health observation unavailable");
        }
    }
}

/// The caller classifies the HTTP status using its supplier's billing contract.
pub(super) async fn read_response_bytes(
    connection: &ProviderConnection,
    response: reqwest::Response,
    limits: &Limits,
) -> Result<Vec<u8>, RelayError> {
    read_body(connection, response, limits, true).await
}

/// Some native tool providers document a complete HTTP error as zero usage;
/// that evidence need not use their successful JSON response representation.
pub(super) async fn read_error_response_bytes(
    connection: &ProviderConnection,
    response: reqwest::Response,
    limits: &Limits,
) -> Result<Vec<u8>, RelayError> {
    read_body(connection, response, limits, false).await
}

async fn read_body(
    connection: &ProviderConnection,
    response: reqwest::Response,
    limits: &Limits,
    require_json: bool,
) -> Result<Vec<u8>, RelayError> {
    if !connection.matches_peer(response.remote_addr())
        || response.headers().contains_key(header::CONTENT_ENCODING)
        || (require_json && !relay::has_media_type(response.headers(), "application/json"))
    {
        return Err(RelayError::SettlementPending);
    }
    read_bounded_body(response, limits, limits.output_bytes).await
}

// Images have a separate response cap. The transport restrictions apply to all native bodies.
pub(super) async fn read_bounded_body(
    mut response: reqwest::Response,
    limits: &Limits,
    output_cap: usize,
) -> Result<Vec<u8>, RelayError> {
    let cap = limits.upstream_bytes.min(output_cap);
    if response.content_length().is_some_and(|n| n > cap as u64) {
        return Err(RelayError::SettlementPending);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = tokio::time::timeout(limits.read_timeout, response.chunk())
        .await
        .map_err(|_| RelayError::SettlementPending)?
        .map_err(|_| RelayError::SettlementPending)?
    {
        if chunk.len() > limits.transport_chunk_bytes
            || bytes.len().checked_add(chunk.len()).is_none_or(|n| n > cap)
        {
            return Err(RelayError::SettlementPending);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}
