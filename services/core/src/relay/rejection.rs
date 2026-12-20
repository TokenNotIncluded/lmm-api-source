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

/// Operator defect evidence only. No diagnostic may change rejection, replay,
/// billing or channel-health decisions, or expose an arbitrary provider string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FieldDiagnostic {
    pub(super) category: &'static str,
    pub(super) field: &'static str,
    pub(super) source: &'static str,
}

fn known_field(path: &str) -> Option<&'static str> {
    // Deliberately report only the first known protocol field, never indexes,
    // arbitrary JSON keys, tool arguments or user-supplied values.
    let root = path
        .trim_start_matches(['\'', '"', '\x60'])
        .split(['.', '[', '\'', '"', '\x60', ' ', ':', ',', ')'])
        .next()?;
    Some(match root {
        "model" => "model",
        "messages" => "messages",
        "input" => "input",
        "contents" => "contents",
        "content" => "content",
        "role" => "role",
        "id" => "id",
        "call_id" => "call_id",
        "tool_call_id" => "tool_call_id",
        "tool_use_id" => "tool_use_id",
        "originator" => "originator",
        "client_metadata" => "client_metadata",
        "metadata" => "metadata",
        "max_tokens" => "max_tokens",
        "max_completion_tokens" => "max_completion_tokens",
        "max_output_tokens" => "max_output_tokens",
        "maxOutputTokens" => "maxOutputTokens",
        "reasoning" => "reasoning",
        "reasoning_effort" => "reasoning_effort",
        "thinking" => "thinking",
        "thinkingConfig" => "thinkingConfig",
        "tools" => "tools",
        "tool_choice" => "tool_choice",
        "toolConfig" => "toolConfig",
        "function_call_output" => "function_call_output",
        "previous_response_id" => "previous_response_id",
        "instructions" => "instructions",
        "system" => "system",
        "temperature" => "temperature",
        "top_p" => "top_p",
        "top_k" => "top_k",
        "stop" => "stop",
        "stop_sequences" => "stop_sequences",
        "generationConfig" => "generationConfig",
        "stream" => "stream",
        "stream_options" => "stream_options",
        "response_format" => "response_format",
        "service_tier" => "service_tier",
        "store" => "store",
        "text" => "text",
        "include" => "include",
        "parallel_tool_calls" => "parallel_tool_calls",
        _ => return None,
    })
}

fn error_category(code: &str) -> Option<&'static str> {
    Some(match code {
        "missing_required_parameter" | "missing_parameter" | "missing_field" => "missing",
        "unknown_parameter" | "unknown_field" | "unrecognized_parameter" => "unknown",
        "unsupported_parameter" | "unsupported_field" | "unsupported_value" => "unsupported",
        "invalid_parameter" | "invalid_type" | "invalid_value" | "INVALID_ARGUMENT" => "invalid",
        "conflicting_parameters" | "duplicate_parameter" => "conflict",
        _ => return None,
    })
}

/// Recognize a small number of common validation messages. Only fixed labels
/// leave the parser; free-form output (even a purported field name) never does.
fn message_field(message: &str) -> Option<(&'static str, &'static str)> {
    let message = message.trim_start();
    // ASCII prefixes only; slicing the original preserves camelCase field names.
    let lower = message.to_ascii_lowercase();
    for (prefix, category) in [
        ("missing required parameter", "missing"),
        ("missing required field", "missing"),
        ("missing parameter", "missing"),
        ("missing field", "missing"),
        ("unknown parameter", "unknown"),
        ("unknown field", "unknown"),
        ("unrecognized parameter", "unknown"),
        ("unsupported parameter", "unsupported"),
        ("unsupported field", "unsupported"),
        ("invalid type for", "invalid"),
        ("invalid value for", "invalid"),
        ("invalid parameter", "invalid"),
        ("invalid field", "invalid"),
        ("duplicate parameter", "conflict"),
        ("conflicting parameter", "conflict"),
    ] {
        if lower.starts_with(prefix) {
            let rest = message[prefix.len()..].trim_start_matches([' ', ':', '=']);
            return known_field(rest).map(|field| (category, field));
        }
    }
    let first = message
        .trim_start_matches(['\'', '"', '\x60'])
        .split([' ', '\'', '"', '\x60', ':'])
        .next()?;
    let rest = message
        .trim_start_matches(['\'', '"', '\x60'])
        .get(first.len()..)?
        .trim_start_matches([' ', '\'', '"', '\x60', ':']);
    if rest.to_ascii_lowercase().starts_with("is required") {
        return known_field(first).map(|field| ("missing", field));
    }
    None
}

pub(super) fn field_diagnostic(bytes: &[u8]) -> FieldDiagnostic {
    let unknown = FieldDiagnostic {
        category: "other",
        field: "unknown",
        source: "none",
    };
    let Ok(body) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return unknown;
    };
    let Some(error) = body.get("error").and_then(serde_json::Value::as_object) else {
        return unknown;
    };
    let category = ["code", "type", "status"]
        .into_iter()
        .filter_map(|key| error.get(key).and_then(serde_json::Value::as_str))
        .find_map(error_category);
    let message = error
        .get("message")
        .and_then(serde_json::Value::as_str)
        .and_then(message_field);
    let category = category
        .or(message.map(|(kind, _)| kind))
        .unwrap_or("other");
    let structured = error
        .get("param")
        .and_then(serde_json::Value::as_str)
        .and_then(known_field)
        .or_else(|| {
            error
                .get("details")?
                .as_array()?
                .iter()
                .take(8)
                .filter_map(|detail| detail.get("fieldViolations")?.as_array())
                .flat_map(|violations| violations.iter().take(8))
                .filter_map(|violation| violation.get("field")?.as_str())
                .find_map(known_field)
        });
    if let Some(field) = structured {
        return FieldDiagnostic {
            category,
            field,
            source: "structured",
        };
    }
    if let Some((_, field)) = message {
        return FieldDiagnostic {
            category,
            field,
            source: "message",
        };
    }
    FieldDiagnostic {
        category,
        ..unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_field_diagnostics_allow_only_fixed_protocol_labels() {
        let cases = [
            (
                r#"{"error":{"code":"missing_required_parameter","param":"originator","message":"private"}}"#,
                "missing",
                "originator",
                "structured",
            ),
            (
                r#"{"error":{"message":"Unknown field 'client_metadata' with private details"}}"#,
                "unknown",
                "client_metadata",
                "message",
            ),
            (
                r#"{"error":{"message":"Invalid type for 'input[0].content': secret"}}"#,
                "invalid",
                "input",
                "message",
            ),
            (
                r#"{"error":{"message":"messages.0.content is required"}}"#,
                "missing",
                "messages",
                "message",
            ),
            (
                r#"{"error":{"status":"INVALID_ARGUMENT","details":[{"fieldViolations":[{"field":"generationConfig.maxOutputTokens","description":"secret"}]}]}}"#,
                "invalid",
                "generationConfig",
                "structured",
            ),
            (
                r#"{"error":{"type":"secret","param":"sk-secret","message":"Unknown field sk-secret"}}"#,
                "other",
                "unknown",
                "none",
            ),
            (
                r#"{"error":{"code":"missing_required_parameter","param":"private","message":"private"}}"#,
                "missing",
                "unknown",
                "none",
            ),
            (
                r#"{"error":{"param":"messages[private].content","message":"private"}}"#,
                "other",
                "messages",
                "structured",
            ),
            (
                r#"{"not_error":{"param":"model"}}"#,
                "other",
                "unknown",
                "none",
            ),
            ("not json", "other", "unknown", "none"),
        ];
        for (payload, category, field, source) in cases {
            assert_eq!(
                field_diagnostic(payload.as_bytes()),
                FieldDiagnostic {
                    category,
                    field,
                    source
                }
            );
        }
    }

    #[test]
    fn diagnostic_metadata_never_authorizes_replay() {
        let payload = br#"{"error":{"code":"missing_required_parameter","param":"model","message":"missing","usage":{"input_tokens":1}}}"#;
        assert_eq!(field_diagnostic(payload).field, "model");
        assert_eq!(rejection_kind(UpstreamProtocol::Responses, payload), None);
    }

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
