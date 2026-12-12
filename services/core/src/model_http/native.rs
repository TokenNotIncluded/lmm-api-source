//! Native client envelopes. All money, key authorization and networking stay in
//! the ordinary Core gateway; these headers never select upstream credentials.
use super::{ModelGateway, one_header};
use crate::relay::{ClientProtocol, RelayError};
use axum::{
    Json,
    body::Bytes,
    extract::{ConnectInfo, Path, RawQuery, State, rejection::ExtensionRejection},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde_json::json;
use std::net::SocketAddr;

pub(super) enum NativeOperation {
    Gemini(GeminiOperation),
    Messages(MessagesCompatibility),
}

/// Retain only bounded reason codes. Raw client markers never reach logs or suppliers.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct MessagesCompatibility {
    version_ignored: bool,
}

impl MessagesCompatibility {
    pub(super) fn log(&self, request_id: &str, channel_id: u64) {
        if self.version_ignored {
            eprintln!(
                "core_model_compatibility_warning request_id={request_id} channel_id={channel_id} reason=anthropic_version_ignored action=used_channel_protocol"
            );
        }
    }
}

pub(super) struct GeminiOperation {
    pub(super) model: String,
    pub(super) stream: bool,
}

pub(super) fn key_headers(
    mut headers: HeaderMap,
    client: ClientProtocol,
) -> Result<HeaderMap, RelayError> {
    let name = match client {
        ClientProtocol::Anthropic => "x-api-key",
        ClientProtocol::Gemini => "x-goog-api-key",
        _ => return Err(RelayError::Invalid("invalid native client")),
    };
    let auth = one_header(&headers, header::AUTHORIZATION.as_str())?;
    let key = one_header(&headers, name)?;
    let wrong_name = if name == "x-api-key" {
        "x-goog-api-key"
    } else {
        "x-api-key"
    };
    if headers.contains_key(wrong_name) || headers.contains_key("x-auth-session") {
        return Err(RelayError::Invalid("ambiguous native model credentials"));
    }
    if let (Some(auth), Some(key)) = (auth, key)
        && (client != ClientProtocol::Anthropic
            || !auth.split_once(' ').is_some_and(|(scheme, token)| {
                scheme.eq_ignore_ascii_case("Bearer") && token == key
            }))
    {
        return Err(RelayError::Invalid("ambiguous native model credentials"));
    }
    if auth.is_some_and(|value| {
        value
            .split_once(' ')
            .is_some_and(|(_, token)| token.starts_with("lmm_at_"))
    }) || key.is_some_and(|key| key.starts_with("lmm_at_"))
    {
        return Err(RelayError::Forbidden);
    }
    if let Some(key) = key {
        if key.is_empty() || key.len() > 4096 || !key.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err(RelayError::Unauthorized);
        }
        let mut value = HeaderValue::from_str(&format!("Bearer {key}"))
            .map_err(|_| RelayError::Unauthorized)?;
        value.set_sensitive(true);
        headers.remove(name);
        headers.insert(header::AUTHORIZATION, value);
    }
    Ok(headers)
}

pub(super) fn error_response(client: ClientProtocol, error: RelayError) -> Response {
    let status = StatusCode::from_u16(error.status()).unwrap_or(StatusCode::SERVICE_UNAVAILABLE);
    let value = match client {
        ClientProtocol::Anthropic => {
            json!({"type":"error","error":{"type":match status.as_u16() { 400|413 => "invalid_request_error",401 => "authentication_error",403=>"permission_error",404=>"not_found_error",429=>"rate_limit_error",503=>"overloaded_error",_=>"api_error"},"message":error.to_string()}})
        }
        ClientProtocol::Gemini => {
            json!({"error":{"code":status.as_u16(),"message":error.to_string(),"status":match status.as_u16() {400=>"INVALID_ARGUMENT",401=>"UNAUTHENTICATED",403=>"PERMISSION_DENIED",404=>"NOT_FOUND",413|429=>"RESOURCE_EXHAUSTED",503=>"UNAVAILABLE",504=>"DEADLINE_EXCEEDED",_=>"FAILED_PRECONDITION"}}})
        }
        _ => return super::public_error(error),
    };
    let mut response = (status, Json(value)).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Some(seconds) = error.retry_after_seconds()
        && let Ok(value) = HeaderValue::from_str(&seconds.to_string())
    {
        response.headers_mut().insert(header::RETRY_AFTER, value);
    }
    response
}

fn messages_headers(
    mut headers: HeaderMap,
    query: Option<&str>,
) -> Result<(HeaderMap, MessagesCompatibility), RelayError> {
    // SDK transport flags do not select credentials or enable body features.
    if query
        .unwrap_or_default()
        .split('&')
        .any(|part| !matches!(part, "" | "beta=true" | "beta=false"))
    {
        return Err(RelayError::Unsupported(
            "unsupported Anthropic query parameter",
        ));
    }
    let warnings = MessagesCompatibility {
        version_ignored: one_header(&headers, "anthropic-version")?
            .is_some_and(|version| version != "2023-06-01"),
    };
    // SDKs advertise capabilities even on requests that do not use them.
    // The validated body enables supported features; supplier-specific beta
    // headers are selected by the channel settings.
    for header in headers.get_all("anthropic-beta").iter() {
        header
            .to_str()
            .map_err(|_| RelayError::Invalid("invalid anthropic-beta header"))?;
    }
    headers.remove("anthropic-version");
    headers.remove("anthropic-beta");
    Ok((key_headers(headers, ClientProtocol::Anthropic)?, warnings))
}

pub(super) async fn messages(
    State(gateway): State<ModelGateway>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
    peer: Result<ConnectInfo<SocketAddr>, ExtensionRejection>,
    body: Bytes,
) -> Response {
    let client = ClientProtocol::Anthropic;
    let (headers, warnings) = match messages_headers(headers, query.as_deref()) {
        Ok(headers) => headers,
        Err(error) => return error_response(client, error),
    };
    super::dispatch(
        gateway,
        headers,
        body,
        client,
        peer.ok().map(|p| p.0.ip()),
        Some(NativeOperation::Messages(warnings)),
    )
    .await
}

fn gemini_operation(action: &str, query: Option<&str>) -> Result<GeminiOperation, RelayError> {
    let (endpoint, model) = zconv::api::GenerationEndpoint::parse_gemini_segment(action, query)
        .map_err(|error| match error {
            zconv::Error::Unsupported { .. } => {
                RelayError::Unsupported("unsupported Gemini model operation")
            }
            _ => RelayError::Invalid("invalid Gemini model operation or query"),
        })?;
    if model.len() > 256 {
        return Err(RelayError::Invalid(
            "invalid Gemini model operation or query",
        ));
    }
    Ok(GeminiOperation {
        model: model.to_owned(),
        stream: endpoint.is_streaming(),
    })
}
pub(super) async fn gemini(
    State(gateway): State<ModelGateway>,
    Path(action): Path<String>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
    peer: Result<ConnectInfo<SocketAddr>, ExtensionRejection>,
    body: Bytes,
) -> Response {
    let client = ClientProtocol::Gemini;
    let operation = match gemini_operation(&action, query.as_deref()) {
        Ok(v) => v,
        Err(error) => return error_response(client, error),
    };
    let headers = match key_headers(headers, client) {
        Ok(v) => v,
        Err(error) => return error_response(client, error),
    };
    super::dispatch(
        gateway,
        headers,
        body,
        client,
        peer.ok().map(|p| p.0.ip()),
        Some(NativeOperation::Gemini(operation)),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn upstream_rate_limit_preserves_protocol_and_retry_after() {
        for client in [
            ClientProtocol::Chat,
            ClientProtocol::Responses,
            ClientProtocol::Anthropic,
            ClientProtocol::Gemini,
        ] {
            let until = std::time::SystemTime::now() + std::time::Duration::from_secs(120);
            let response = error_response(client, RelayError::UpstreamRateLimited(Some(until)));
            assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
            let retry = response.headers()[header::RETRY_AFTER]
                .to_str()
                .unwrap()
                .parse::<u64>()
                .unwrap();
            assert!((1..=120).contains(&retry));
            let body = axum::body::to_bytes(response.into_body(), 16_384)
                .await
                .unwrap();
            let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
            match client {
                ClientProtocol::Anthropic => {
                    assert_eq!(body["error"]["type"], "rate_limit_error");
                }
                ClientProtocol::Gemini => {
                    assert_eq!(body["error"]["status"], "RESOURCE_EXHAUSTED");
                }
                _ => assert_eq!(body["error"]["code"], "upstream_error"),
            }
        }
    }

    #[tokio::test]
    async fn upstream_unavailable_preserves_protocol_and_bounded_deadline() {
        for client in [
            ClientProtocol::Chat,
            ClientProtocol::Responses,
            ClientProtocol::Anthropic,
            ClientProtocol::Gemini,
        ] {
            let until = std::time::SystemTime::now() + std::time::Duration::from_secs(120);
            let response = error_response(client, RelayError::UpstreamUnavailable(Some(until)));
            assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
            let seconds: u64 = response.headers()[header::RETRY_AFTER]
                .to_str()
                .unwrap()
                .parse()
                .unwrap();
            assert!((1..=120).contains(&seconds));
            let bytes = axum::body::to_bytes(response.into_body(), 16384)
                .await
                .unwrap();
            let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            match client {
                ClientProtocol::Anthropic => assert_eq!(body["error"]["type"], "overloaded_error"),
                ClientProtocol::Gemini => assert_eq!(body["error"]["status"], "UNAVAILABLE"),
                _ => assert_eq!(body["error"]["code"], "upstream_error"),
            }
            let plain = error_response(client, RelayError::UpstreamUnavailable(None));
            assert!(!plain.headers().contains_key(header::RETRY_AFTER));
        }
    }

    #[test]
    fn upstream_rate_limit_does_not_invent_retry_after_or_change_other_statuses() {
        for deadline in [
            None,
            Some(std::time::SystemTime::now() - std::time::Duration::from_secs(1)),
        ] {
            let response = error_response(
                ClientProtocol::Anthropic,
                RelayError::UpstreamRateLimited(deadline),
            );
            assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
            assert!(!response.headers().contains_key(header::RETRY_AFTER));
        }
        let response = error_response(ClientProtocol::Anthropic, RelayError::RateLimited(37));
        assert_eq!(response.headers()[header::RETRY_AFTER], "37");
        assert_eq!(RelayError::UpstreamStatus(429).status(), 429);
        assert_eq!(RelayError::UpstreamStatus(503).status(), 502);
        assert_eq!(RelayError::MappedUpstreamStatus(503).status(), 503);
    }

    #[test]
    fn native_core_key_headers_are_unique_and_never_accept_oauth_or_session_aliases() {
        for client in [ClientProtocol::Anthropic, ClientProtocol::Gemini] {
            let name = if client == ClientProtocol::Anthropic {
                "x-api-key"
            } else {
                "x-goog-api-key"
            };
            let mut headers = HeaderMap::new();
            headers.insert(name, HeaderValue::from_static("synthetic-key"));
            let mapped = key_headers(headers.clone(), client).unwrap();
            assert_eq!(mapped[header::AUTHORIZATION], "Bearer synthetic-key");
            assert!(!mapped.contains_key(name));
            headers.append(name, HeaderValue::from_static("second"));
            assert!(key_headers(headers, client).is_err());
            let mut headers = mapped;
            headers.insert(name, HeaderValue::from_static("synthetic-key"));
            if client == ClientProtocol::Anthropic {
                let combined = key_headers(headers.clone(), client).unwrap();
                assert_eq!(combined[header::AUTHORIZATION], "Bearer synthetic-key");
                assert!(combined[header::AUTHORIZATION].is_sensitive());
                assert!(!combined.contains_key(name));
            } else {
                assert!(key_headers(headers.clone(), client).is_err());
            }
            headers.insert(name, HeaderValue::from_static("different-key"));
            assert!(key_headers(headers, client).is_err());
            let mut headers = HeaderMap::new();
            headers.insert(name, HeaderValue::from_static("lmm_at_synthetic"));
            assert!(key_headers(headers.clone(), client).is_err());
            headers.insert(
                header::AUTHORIZATION,
                HeaderValue::from_static("Bearer lmm_at_synthetic"),
            );
            assert!(key_headers(headers, client).is_err());
        }
    }
    #[test]
    fn messages_consumes_sdk_markers_and_classifies_only_protocol_differences() {
        let mut headers = HeaderMap::new();
        headers.insert("anthropic-version", HeaderValue::from_static("2023-06-01"));
        headers.insert("x-api-key", HeaderValue::from_static("synthetic-key"));
        headers.insert(
            "anthropic-beta",
            HeaderValue::from_static("claude-code-20250219"),
        );
        for query in [None, Some(""), Some("beta=true"), Some("beta=false")] {
            let (admitted, warnings) = messages_headers(headers.clone(), query).unwrap();
            assert_eq!(warnings, MessagesCompatibility::default());
            assert!(!admitted.contains_key("anthropic-beta"));
            assert!(!admitted.contains_key("anthropic-version"));
            assert_eq!(admitted[header::AUTHORIZATION], "Bearer synthetic-key");
        }
        for beta in [
            "claude-code-20250219",
            "claude-code-20250219, future-feature",
            "future-feature",
        ] {
            let mut tagged = headers.clone();
            tagged.append("anthropic-beta", HeaderValue::from_static(beta));
            tagged.insert("anthropic-version", HeaderValue::from_static("2099-01-01"));
            let (admitted, warnings) = messages_headers(tagged, Some("beta=true")).unwrap();
            assert!(!admitted.contains_key("anthropic-beta"));
            assert_eq!(
                warnings,
                MessagesCompatibility {
                    version_ignored: true
                }
            );
        }
        assert!(messages_headers(headers.clone(), Some("beta=true&api_key=synthetic")).is_err());
        headers.append("anthropic-version", HeaderValue::from_static("2099-01-01"));
        assert!(messages_headers(headers, None).is_err());
    }

    #[test]
    fn gemini_path_binds_model_stream_and_rejects_url_credentials_and_unknown_operations() {
        let operation =
            gemini_operation("model-version:streamGenerateContent", Some("alt=sse")).unwrap();
        assert_eq!(operation.model, "model-version");
        assert!(operation.stream);
        for (path, query) in [
            ("model:generateContent", Some("key=synthetic")),
            ("model:streamGenerateContent", Some("alt=sse&key=synthetic")),
            ("model:generateContent", Some("alt=sse")),
            ("model:countTokens", None),
            (":generateContent", None),
        ] {
            assert!(gemini_operation(path, query).is_err());
        }
    }
}
