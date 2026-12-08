//! Only a complete, reviewed provider error can authorize another dispatch.
use super::UpstreamProtocol;
use serde::Deserialize;
use serde_json::value::RawValue;

#[derive(Default, Deserialize)]
enum EnvelopeKind {
    #[default]
    #[serde(skip)]
    Absent,
    #[serde(rename = "error")]
    AnthropicError,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope<'a> {
    #[serde(borrow)]
    error: &'a RawValue,
    #[serde(rename = "request_id")]
    _request_id: Option<String>,
    #[serde(default, rename = "type")]
    kind: EnvelopeKind,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ErrorDetail {
    #[serde(rename = "message")]
    _message: String,
    #[serde(rename = "type")]
    kind: Option<String>,
    #[serde(rename = "param")]
    _param: Option<String>,
    #[serde(rename = "status")]
    _status: Option<String>,
    #[serde(default)]
    code: serde_json::Value,
    details: Option<ErrorDetails>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ErrorDetails {
    error_code: String,
}

pub(super) fn rejection_kind(protocol: UpstreamProtocol, bytes: &[u8]) -> Option<&'static str> {
    if !bytes.trim_ascii_start().starts_with(b"{") {
        return None;
    }
    let Ok(envelope) = serde_json::from_slice::<Envelope>(bytes) else {
        return None;
    };
    if matches!(envelope.kind, EnvelopeKind::AnthropicError)
        && protocol != UpstreamProtocol::Anthropic
    {
        return None;
    }
    let detail = envelope.error.get();
    if !detail.starts_with('{') {
        return None;
    }
    let Ok(error) = serde_json::from_str::<ErrorDetail>(detail) else {
        return None;
    };
    // OpenAI-compatible errors carry string codes and Gemini can send a number.
    // Objects and arrays may contain usage, output, or tool receipts.
    if !matches!(
        error.code,
        serde_json::Value::Null | serde_json::Value::Number(_) | serde_json::Value::String(_)
    ) || (error.details.is_some() && protocol != UpstreamProtocol::Anthropic)
    {
        return None;
    }
    // Only fixed labels may leave the bounded parser. Provider messages and
    // arbitrary error codes can contain credentials or request content.
    Some(
        match error
            .details
            .as_ref()
            .map(|details| details.error_code.as_str())
        {
            Some("enforced_spend_limit_reached") => "spend_limit",
            Some("ramp_limit_exceeded") => "ramp_limit",
            _ if error.kind.as_deref() == Some("rate_limit_error") => "rate_limit",
            _ => "other",
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pure_provider_errors_remain_eligible_for_configured_failover() {
        for (protocol, payload) in [
            (
                UpstreamProtocol::Chat,
                r#"{"error":{"message":"busy","type":"rate_limit_error","param":null,"code":"rate_limit_exceeded"}}"#,
            ),
            (
                UpstreamProtocol::Responses,
                r#"{"error":{"message":"busy"},"request_id":"req-1"}"#,
            ),
            (
                UpstreamProtocol::Anthropic,
                r#"{"type":"error","error":{"type":"overloaded_error","message":"busy"}}"#,
            ),
            (
                UpstreamProtocol::Gemini,
                r#"{"error":{"code":503,"status":"UNAVAILABLE","message":"busy"}}"#,
            ),
        ] {
            assert!(
                rejection_kind(protocol, payload.as_bytes()).is_some(),
                "{payload}"
            );
        }
    }

    #[test]
    fn anthropic_error_details_are_bounded_metadata() {
        for (code, kind) in [
            ("enforced_spend_limit_reached", "spend_limit"),
            ("ramp_limit_exceeded", "ramp_limit"),
            ("future_code", "rate_limit"),
        ] {
            let payload = format!(
                r#"{{"type":"error","error":{{"type":"rate_limit_error","message":"private","details":{{"error_code":"{code}"}}}}}}"#
            );
            assert_eq!(
                rejection_kind(UpstreamProtocol::Anthropic, payload.as_bytes()),
                Some(kind)
            );
            assert_eq!(
                rejection_kind(UpstreamProtocol::Chat, payload.as_bytes()),
                None
            );
        }
        for details in [
            r#"{"error_code":"rate_limit","usage":{"input_tokens":1}}"#,
            r#"{"error_code":{"output":"partial"}}"#,
            r#"{"error_code":"rate_limit","error_code":"other"}"#,
            r#"{"tool_calls":[]}"#,
            r#"[]"#,
        ] {
            let payload = format!(
                r#"{{"type":"error","error":{{"message":"private","details":{details}}}}}"#
            );
            assert_eq!(
                rejection_kind(UpstreamProtocol::Anthropic, payload.as_bytes()),
                None,
                "{payload}"
            );
        }
    }

    #[test]
    fn provider_text_never_becomes_a_diagnostic_label() {
        assert_eq!(
            rejection_kind(
                UpstreamProtocol::Anthropic,
                br#"{"type":"error","error":{"message":"secret-key","type":"rate_limit_error"}}"#
            ),
            Some("rate_limit")
        );
        assert_eq!(
            rejection_kind(
                UpstreamProtocol::Anthropic,
                br#"{"error":{"message":"secret-key","type":"secret-prompt","details":{"error_code":"secret-token"}}}"#
            ),
            Some("other")
        );
    }

    #[test]
    fn ambiguous_errors_never_authorize_redispatch() {
        for payload in [
            r#"{"error":{"message":"failed","usage":{"input_tokens":4}}}"#,
            r#"{"error":{"message":"failed","metadata":{"tool_calls":[{}]}}}"#,
            r#"{"error":{"message":"failed","code":{"output":"partial"}}}"#,
            r#"{"error":{"message":"failed"},"request_id":{"usage":1}}"#,
            r#"{"error":{"message":"first","tool_calls":[{}]},"error":{"message":"busy"}}"#,
            r#"{"error":{"message":"failed","code":{"output":"partial"},"code":null}}"#,
            r#"{"type":"error","error":{"message":"busy"}}"#,
            r#"{"error":["busy",null,null,null,null]}"#,
            r#"[{"message":"busy"},null]"#,
        ] {
            assert!(
                rejection_kind(UpstreamProtocol::Chat, payload.as_bytes()).is_none(),
                "{payload}"
            );
        }
    }
}
