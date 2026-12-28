//! Native compaction and opaque-item replay. Ciphertext is never a token estimate.
use super::input_api::contract::Kind;
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    model: String,
    #[serde(default, skip_serializing)]
    service_tier: Option<serde_json::Value>,
    #[serde(default, rename = "serviceTier", skip_serializing)]
    camel_tier: Option<serde_json::Value>,
    #[serde(default, skip_serializing, deserialize_with = "present_speed")]
    speed: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    input: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    previous_response_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    top_p: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    prompt_cache_options: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    prompt_cache_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    client_metadata: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    metadata: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    user: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    instructions: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_output_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    store: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stream: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tools: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_choice: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    parallel_tool_calls: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    include: Option<Vec<String>>,
    #[serde(skip)]
    compact: bool,
}

// Distinguish explicit null (invalid when honored) from an omitted speed.
fn present_speed<'de, D: serde::Deserializer<'de>>(
    de: D,
) -> Result<Option<serde_json::Value>, D::Error> {
    serde_json::Value::deserialize(de).map(Some)
}

pub(super) fn handles(value: &serde_json::Value) -> bool {
    has_opaque_input(&value["input"])
}

fn has_opaque_input(input: &serde_json::Value) -> bool {
    input.as_array().is_some_and(|items| {
        items
            .iter()
            .any(|item| item["type"] == "compaction" || !item["encrypted_content"].is_null())
    })
}

fn valid_function_call(item: &serde_json::Value) -> bool {
    item["call_id"].as_str().is_some_and(|id| !id.is_empty())
        && item["name"].is_string()
        && item["arguments"].as_str().is_some_and(|args| {
            relay::unique_json::parse(args.as_bytes()).is_ok_and(|v| v.is_object())
        })
}

impl Request {
    pub(super) fn parse(kind: Kind, raw: &[u8]) -> Result<Self, RelayError> {
        let invalid = || RelayError::Invalid("invalid native Responses request");
        let normalized = relay::request_wire::normalize(relay::ClientProtocol::Responses, raw)
            .map_err(|_| invalid())?;
        let mut body = relay::unique_json::parse(&normalized).map_err(|_| invalid())?;
        if matches!(kind, Kind::ResponsesContext | Kind::ResponsesCompact) {
            let fields = body.as_object_mut().ok_or_else(invalid)?;
            // Transport-only diagnostics have no model, routing or billing meaning.
            fields.remove("context");
            relay::Request::take_responses_originator(relay::ClientProtocol::Responses, fields)?;
            if kind == Kind::ResponsesContext {
                relay::Request::normalize_sdk_fields(relay::ClientProtocol::Responses, fields)?;
            } else {
                // Compact has a narrower provider contract. Validate the same
                // bounded metadata as Responses, then omit it entirely rather
                // than forwarding unsupported SDK-only controls upstream.
                if let Some(metadata) = fields.remove("client_metadata").filter(|v| !v.is_null()) {
                    relay::Request::validate_responses_client_metadata(&metadata)?;
                }
            }
        }
        let mut r: Self = serde_json::from_value(body).map_err(|_| invalid())?;
        r.compact = kind == Kind::ResponsesCompact;
        if r.compact
            && (r.temperature.is_some()
                || r.top_p.is_some()
                || r.prompt_cache_options.is_some()
                || r.prompt_cache_key.is_some()
                || r.client_metadata.is_some()
                || r.metadata.is_some()
                || r.user.is_some()
                || r.max_output_tokens.is_some()
                || r.store.is_some()
                || r.stream.is_some()
                || r.tools.is_some()
                || r.tool_choice.is_some()
                || r.parallel_tool_calls.is_some()
                || r.reasoning.is_some()
                || r.text.is_some()
                || r.include.is_some())
        {
            return Err(RelayError::Invalid("unsupported compaction controls"));
        }
        if r.max_output_tokens == Some(0)
            || !(r.previous_response_id.is_some()
                && (r.input.is_null() || r.input.as_array().is_some_and(|a| a.is_empty()))
                || r.input.as_str().is_some_and(|s| !s.is_empty())
                || r.input.as_array().is_some_and(|a| !a.is_empty()))
        {
            return Err(RelayError::Invalid("native Responses input required"));
        }
        if let Some(items) = r.input.as_array() {
            for item in items {
                match item["type"].as_str() {
                    Some("compaction" | "reasoning") => {
                        if !item["encrypted_content"]
                            .as_str()
                            .is_some_and(|s| !s.is_empty())
                        {
                            return Err(RelayError::Invalid(
                                "opaque Responses item requires encrypted_content",
                            ));
                        }
                    }
                    Some("agent_message") => relay::validate_responses_agent_message(item)?,
                    Some("function_call") if valid_function_call(item) => {}
                    Some("function_call_output")
                        if item["call_id"].as_str().is_some_and(|id| !id.is_empty())
                            && item["output"].is_string() => {}
                    Some("function_call" | "function_call_output") => {
                        return Err(RelayError::Invalid("invalid compact function item"));
                    }
                    _ => validate_message(item)?,
                }
            }
        }
        if r.include
            .as_ref()
            .is_some_and(|v| v.iter().any(|s| s != "reasoning.encrypted_content"))
        {
            return Err(RelayError::Unsupported(
                "unsupported native Responses include",
            ));
        }
        // Avoid copying opaque history into a throwaway validation request.
        let input = std::mem::take(&mut r.input);
        let mut validation = serde_json::to_value(&r).map_err(|_| invalid())?;
        r.input = input;
        let controls = validation.as_object_mut().ok_or_else(invalid)?;
        controls.remove("include");
        controls.remove("previous_response_id");
        validation["input"] = "validate native controls".into();
        validation["store"] = false.into();
        validation["stream"] = false.into();
        // The selected route enforces its own upper bound in output_limit.
        relay::Request::parse_deferred_openai(
            relay::ClientProtocol::Responses,
            &serde_json::to_vec(&validation).map_err(|_| RelayError::Invalid("native controls"))?,
            &Limits {
                max_output_tokens: u32::MAX,
                ..Limits::default()
            },
        )?;
        Ok(r)
    }
    pub(super) fn requested_service_speed(
        &self,
    ) -> Result<Option<crate::routing::Speed>, RelayError> {
        relay::Request::requested_service_speed_fields(
            relay::ClientProtocol::Responses,
            self.service_tier.as_ref(),
            self.camel_tier.as_ref(),
            self.speed.as_ref(),
        )
    }
    pub(super) fn opaque(&self) -> bool {
        has_opaque_input(&self.input)
    }
    pub(super) fn prompt_cache_hint(&self) -> Option<relay::PromptCacheHint<'_>> {
        self.prompt_cache_key
            .as_deref()
            .filter(|key| !key.is_empty())
            .map(relay::PromptCacheHint::OpenAiKey)
    }
    pub(super) fn previous(&self) -> Option<&str> {
        self.previous_response_id.as_deref()
    }
    pub(super) fn store(&self) -> Option<bool> {
        self.store
    }
    pub(super) fn cache_lifetime_requested(&self) -> bool {
        self.prompt_cache_options
            .as_ref()
            .is_some_and(|value| !value.is_null())
    }
    pub(super) fn streaming(&self) -> bool {
        self.stream == Some(true)
    }
    pub(super) fn model(&self) -> &str {
        &self.model
    }
    pub(super) fn output_limit(&self, ceiling: u32) -> Result<u32, RelayError> {
        let limit = self.max_output_tokens.unwrap_or(ceiling);
        if limit == 0 || limit > ceiling {
            return Err(RelayError::Limit("native Responses output bound"));
        }
        Ok(limit)
    }
    pub(super) fn wire(&self, model: &str) -> Result<Vec<u8>, RelayError> {
        self.provider_wire(model, false, crate::routing::Speed::Standard)
    }
    pub(super) fn provider_wire(
        &self,
        model: &str,
        continuity: bool,
        selected_speed: crate::routing::Speed,
    ) -> Result<Vec<u8>, RelayError> {
        use crate::routing::Speed;
        let mut v = serde_json::to_value(self)
            .map_err(|_| RelayError::Invalid("native Responses encoding"))?;
        v["model"] = model.into();
        if !self.compact {
            if !continuity {
                v["store"] = false.into();
            }
            v["stream"] = self.streaming().into();
        }
        match selected_speed {
            Speed::Fast => v["service_tier"] = "priority".into(),
            Speed::Ultrafast => v["service_tier"] = "ultrafast".into(),
            Speed::Standard => {}
        }
        serde_json::to_vec(&v).map_err(|_| RelayError::Invalid("native Responses encoding"))
    }
    pub(super) fn response(
        &self,
        raw: &[u8],
    ) -> Result<(serde_json::Value, relay::Usage), RelayError> {
        let invalid = || RelayError::Protocol("invalid native Responses terminal receipt");
        let v = relay::unique_json::parse(raw).map_err(|_| invalid())?;
        let output = v["output"].as_array().ok_or_else(invalid)?;
        if v.get("error").is_some_and(|e| !e.is_null())
            || !v["id"].as_str().is_some_and(|id| !id.is_empty())
        {
            return Err(invalid());
        }
        if self.compact {
            if v["object"] != "response.compaction"
                || !output.iter().any(|item| {
                    item["type"] == "compaction"
                        && item["encrypted_content"]
                            .as_str()
                            .is_some_and(|s| !s.is_empty())
                })
            {
                return Err(invalid());
            }
        } else if v["object"] != "response"
            || !matches!(v["status"].as_str(), Some("completed" | "incomplete"))
        {
            return Err(invalid());
        }
        for item in output {
            match item["type"].as_str() {
                Some("compaction" | "reasoning")
                    if item["encrypted_content"]
                        .as_str()
                        .is_some_and(|s| !s.is_empty()) => {}
                Some("reasoning") if item["summary"].is_array() => (),
                Some("function_call") if valid_function_call(item) => {}
                _ => validate_message(item).map_err(|_| invalid())?,
            }
        }
        let usage =
            relay::native_response_usage(relay::UpstreamProtocol::Responses, &v["usage"], None)?;
        let (Some(input), Some(output)) = (usage.input_tokens, usage.output_tokens) else {
            return Err(invalid());
        };
        if v["usage"]["total_tokens"].as_u64() != input.checked_add(output) {
            return Err(invalid());
        }
        usage.validate()?;
        Ok((v, usage))
    }
}

fn validate_message(item: &serde_json::Value) -> Result<(), RelayError> {
    let invalid =
        || RelayError::Unsupported("compact context supports text, opaque and function items only");
    if item["type"].as_str().is_some_and(|s| s != "message")
        || !matches!(
            item["role"].as_str(),
            Some("user" | "assistant" | "system" | "developer")
        )
    {
        return Err(invalid());
    }
    match &item["content"] {
        serde_json::Value::String(_) => Ok(()),
        serde_json::Value::Array(parts)
            if parts.iter().all(|part| {
                matches!(part["type"].as_str(), Some("input_text" | "output_text"))
                    && part["text"].is_string()
                    && part.as_object().is_some_and(|o| {
                        o.keys()
                            .all(|k| matches!(k.as_str(), "type" | "text" | "annotations"))
                    })
            }) =>
        {
            Ok(())
        }
        _ => Err(invalid()),
    }
}

pub(super) type Sender = tokio::sync::mpsc::Sender<Result<Bytes, RelayError>>;
fn encode_event(event: &serde_json::Value) -> Result<Bytes, RelayError> {
    let name = event["type"]
        .as_str()
        .ok_or(RelayError::Protocol("missing native SSE event type"))?;
    if !name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"._".contains(&b))
    {
        return Err(RelayError::Protocol("invalid native SSE event type"));
    }
    Ok(Bytes::from(format!("event: {name}\ndata: {event}\n\n")))
}
pub(super) async fn send_packet(
    sender: &Sender,
    packet: Bytes,
    limits: &Limits,
) -> Result<(), RelayError> {
    tokio::time::timeout(limits.write_timeout, sender.send(Ok(packet)))
        .await
        .map_err(|_| RelayError::Cancelled)?
        .map_err(|_| RelayError::Cancelled)
}

/// After HTTP 200 has been committed, send a protocol error instead of
/// silently dropping it on a full queue or aborting the HTTP transport.
pub(super) async fn send_stream_error(
    sender: &Sender,
    error: &RelayError,
    write_timeout: Duration,
) {
    let event = serde_json::json!({
        "type": "error",
        "code": error.code(),
        "message": error.to_string(),
        "param": null
    });
    if let Ok(packet) = encode_event(&event) {
        let _ = tokio::time::timeout(write_timeout, sender.send(Ok(packet))).await;
    }
}

fn native_event_progress(name: &str, event: &serde_json::Value) -> bool {
    (name.ends_with(".delta")
        && event["delta"]
            .as_str()
            .is_some_and(|delta| !delta.is_empty()))
        || matches!(
            name,
            "response.output_item.done" | "response.completed" | "response.incomplete"
        )
}

#[cfg(test)]
mod stream_progress_tests {
    use super::*;

    #[test]
    fn native_metadata_and_empty_delta_are_not_progress() {
        for name in [
            "response.created",
            "response.in_progress",
            "response.output_text.delta",
        ] {
            assert!(!native_event_progress(
                name,
                &serde_json::json!({"delta": ""})
            ));
        }
        assert!(native_event_progress(
            "response.reasoning_summary_text.delta",
            &serde_json::json!({"delta": "x"})
        ));
        assert!(native_event_progress(
            "response.function_call_arguments.delta",
            &serde_json::json!({"delta": "{}"})
        ));
    }

    #[tokio::test]
    async fn native_error_is_delivered_when_a_full_queue_drains() {
        let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
        sender
            .send(Ok(Bytes::from_static(b"queued")))
            .await
            .unwrap();
        let task = tokio::spawn(async move {
            send_stream_error(
                &sender,
                &RelayError::Timeout(relay::Phase::Read),
                Duration::from_secs(2),
            )
            .await;
        });
        tokio::task::yield_now().await;
        assert_eq!(
            receiver.recv().await.unwrap().unwrap(),
            Bytes::from_static(b"queued")
        );
        let error = receiver.recv().await.unwrap().unwrap();
        let wire = std::str::from_utf8(&error).unwrap();
        assert!(wire.starts_with("event: error\n"));
        assert!(wire.contains("relay_timeout"));
        task.await.unwrap();
        assert!(receiver.recv().await.is_none());
    }
}

pub(super) struct StreamSource<'a> {
    pub credential: &'a str,
    pub client_handle: Option<&'a str>,
    pub speed: crate::routing::Speed,
}

pub(super) async fn read_stream(
    gateway: &ModelGateway,
    id: &str,
    connection: &crate::relay::provider_network::ProviderConnection,
    mut response: reqwest::Response,
    sender: &Sender,
    source: StreamSource<'_>,
) -> Result<(Vec<u8>, Bytes, u64), RelayError> {
    let StreamSource {
        credential,
        client_handle,
        speed,
    } = source;
    if !connection.matches_peer(response.remote_addr())
        || response.headers().contains_key(header::CONTENT_ENCODING)
        || !relay::has_media_type(response.headers(), "text/event-stream")
    {
        return Err(RelayError::SettlementPending);
    }
    let mut parser = relay::AssistantSseParser::new(gateway.limits.event_bytes);
    let mut terminal = None;
    let mut response_id: Option<String> = None;
    let mut bytes = 0usize;
    let mut sequence = 1u64;
    let mut progress = relay::StreamProgress::new(gateway.limits.read_timeout);
    while let Some(chunk) = tokio::time::timeout(
        gateway.limits.read_timeout.min(progress.remaining()?),
        response.chunk(),
    )
    .await
    .map_err(|_| RelayError::Timeout(relay::Phase::Read))?
    .map_err(|_| RelayError::SettlementPending)?
    {
        bytes = bytes
            .checked_add(chunk.len())
            .ok_or(RelayError::Limit("native SSE bytes"))?;
        if bytes
            > gateway
                .limits
                .upstream_bytes
                .min(gateway.limits.output_bytes)
            || chunk.len() > gateway.limits.transport_chunk_bytes
        {
            return Err(RelayError::Limit("native SSE bytes"));
        }
        for byte in chunk {
            if terminal.is_some() && !matches!(byte, b'\r' | b'\n') {
                return Err(RelayError::Protocol(
                    "unexpected bytes after native SSE terminal",
                ));
            }
            if let Some(frame) = parser.feed(byte)? {
                if frame.data.contains(credential) {
                    return Err(RelayError::SettlementPending);
                }
                let mut event = relay::unique_json::parse(frame.data.as_bytes())
                    .map_err(|_| RelayError::Protocol("invalid native SSE JSON"))?;
                let name = event["type"]
                    .as_str()
                    .ok_or(RelayError::Protocol("missing native SSE type"))?;
                // SSE's generic message envelope delegates the event name to the
                // typed JSON object. The native allowlist and terminal/tool/usage
                // validation below remain authoritative; explicit named envelopes
                // must agree with the JSON type.
                if frame
                    .event
                    .as_deref()
                    .is_some_and(|e| e != "message" && e != name)
                {
                    return Err(RelayError::Protocol("native SSE event mismatch"));
                }
                progress.remaining()?;
                if native_event_progress(name, &event) {
                    progress.observe();
                }
                if let Some(id) = event.get("response").and_then(|v| v["id"].as_str()) {
                    if response_id.as_ref().is_some_and(|old| old != id) {
                        return Err(RelayError::Protocol("native SSE response identity changed"));
                    }
                    response_id = Some(id.to_owned());
                }
                if event
                    .get("response_id")
                    .and_then(|v| v.as_str())
                    .is_some_and(|id| response_id.as_ref().is_some_and(|old| old != id))
                {
                    return Err(RelayError::Protocol(
                        "native SSE response identity mismatch",
                    ));
                }
                relay::warn_openai_reported_tier(speed, event["response"].get("service_tier"));
                if matches!(name, "response.completed" | "response.incomplete") {
                    if event["response"]["status"]
                        != if name == "response.completed" {
                            "completed"
                        } else {
                            "incomplete"
                        }
                    {
                        return Err(RelayError::Protocol("native terminal mismatch"));
                    }
                    let raw = serde_json::to_vec(&event["response"])
                        .map_err(|_| RelayError::SettlementPending)?;
                    if let Some(handle) = client_handle {
                        super::responses_continuity::rewrite_event(&mut event, handle);
                    }
                    terminal = Some((raw, encode_event(&event)?, sequence));
                    continue;
                }
                if matches!(
                    name,
                    "keepalive"
                        | "keep_alive"
                        | "heartbeat"
                        | "ping"
                        | "response.keepalive"
                        | "response.ping"
                        | "response.queued"
                        | "response.metadata"
                ) {
                    continue;
                }
                if !matches!(
                    name,
                    "response.created"
                        | "response.in_progress"
                        | "response.output_item.added"
                        | "response.output_item.done"
                        | "response.content_part.added"
                        | "response.content_part.done"
                        | "response.output_text.delta"
                        | "response.output_text.done"
                        | "response.function_call_arguments.delta"
                        | "response.function_call_arguments.done"
                        | "response.reasoning_summary_part.added"
                        | "response.reasoning_summary_part.done"
                        | "response.reasoning_summary_text.delta"
                        | "response.reasoning_summary_text.done"
                ) {
                    return Err(RelayError::Unsupported("unsupported native SSE output"));
                }
                if let Some(item) = event.get("item")
                    && !matches!(
                        item["type"].as_str(),
                        Some("message" | "function_call" | "reasoning")
                    )
                {
                    return Err(RelayError::Protocol("unpriced native SSE item"));
                }
                if let Some(part) = event.get("part")
                    && !matches!(part["type"].as_str(), Some("output_text" | "summary_text"))
                {
                    return Err(RelayError::Protocol("unpriced native SSE part"));
                }
                if let Some(handle) = client_handle {
                    super::responses_continuity::rewrite_event(&mut event, handle);
                }
                let packet = encode_event(&event)?;
                gateway
                    .bridge
                    .persist_output(
                        &relay::Reservation { id: id.into() },
                        &relay::OutputCheckpoint {
                            sequence,
                            packet_sha256: Sha256::digest(&packet).into(),
                            packet_bytes: packet.len(),
                            usage: relay::Usage::default(),
                            terminal_observed: false,
                        },
                    )
                    .await?;
                sequence = sequence
                    .checked_add(1)
                    .ok_or(RelayError::Limit("native SSE sequence"))?;
                send_packet(sender, packet, &gateway.limits).await?;
            }
        }
    }
    parser.finish()?;
    terminal.ok_or(RelayError::Truncated)
}

#[cfg(test)]
#[path = "responses_native_tests.rs"]
mod tests;

#[cfg(test)]
mod originator_tests {
    use super::*;

    #[test]
    fn compact_admits_only_neutral_sdk_diagnostics_without_changing_controls() {
        let raw = br#"{"model":"real","model":"real","originator":"codex_cli_rs","context":{"local":"fixture"},"sdk_optional":null,"client_metadata":{"originator":"codex_exec","turn_id":"fixture-turn","future_diagnostic":"debug"},"input":[{"type":"reasoning","encrypted_content":"fixture-ciphertext"}]}"#;
        let request = Request::parse(Kind::ResponsesCompact, raw).unwrap();
        let payload: serde_json::Value =
            serde_json::from_slice(&request.wire("upstream").unwrap()).unwrap();
        for field in ["originator", "context", "client_metadata", "sdk_optional"] {
            assert!(payload.get(field).is_none(), "{field}");
        }
        assert_eq!(payload["model"], "upstream");
        assert_eq!(
            payload["input"][0]["encrypted_content"],
            "fixture-ciphertext"
        );

        for (name, value) in [
            ("originator", serde_json::json!({"not":"diagnostic"})),
            ("client_metadata", serde_json::json!({"turn_id":7})),
            ("max_output_tokens", serde_json::json!(32)),
            ("stream", serde_json::json!(true)),
            ("tools", serde_json::json!([])),
            ("prompt_cache_options", serde_json::json!({"ttl":"12h"})),
            ("conversation", serde_json::json!("foreign")),
        ] {
            let mut body = serde_json::json!({"model":"real","input":"hello"});
            body[name] = value;
            assert!(
                Request::parse(Kind::ResponsesCompact, &serde_json::to_vec(&body).unwrap())
                    .is_err(),
                "{name}"
            );
        }
    }

    #[test]
    fn opaque_responses_originator_is_not_sent_to_the_provider() {
        let raw = br#"{"model":"real","model":"real","originator":"codex_cli_rs","context":{"local":"fixture"},"sdk_optional":null,"client_metadata":{"originator":"codex_exec","turn_id":"fixture-turn","new_diagnostic":"debug"},"input":[{"type":"reasoning","encrypted_content":"fixture-ciphertext"}]}"#;
        let request = Request::parse(Kind::ResponsesContext, raw).unwrap();
        assert!(request.opaque());
        let payload: serde_json::Value =
            serde_json::from_slice(&request.wire("upstream").unwrap()).unwrap();
        assert!(payload.get("originator").is_none());
        assert!(payload.get("context").is_none());
        assert!(payload.get("sdk_optional").is_none());
        assert_eq!(
            payload["client_metadata"],
            serde_json::json!({"turn_id":"fixture-turn"})
        );
        assert_eq!(payload["model"], "upstream");
        assert_eq!(
            payload["input"][0]["encrypted_content"],
            "fixture-ciphertext"
        );

        let extended = br#"{"model":"real","originator":"codex_cli_rs","unrelated":"omit me","input":[{"type":"reasoning","encrypted_content":"fixture-ciphertext"}]}"#;
        let parsed = Request::parse(Kind::ResponsesContext, extended).unwrap();
        let payload: serde_json::Value =
            serde_json::from_slice(&parsed.wire("upstream").unwrap()).unwrap();
        assert!(payload.get("unrelated").is_none());
        assert_eq!(
            payload["input"][0]["encrypted_content"],
            "fixture-ciphertext"
        );
    }
}
