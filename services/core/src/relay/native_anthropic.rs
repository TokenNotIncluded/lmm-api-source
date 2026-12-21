//! Bounded Anthropic Messages client adapter. Cache breakpoints retain native boundaries; hosted tools fail closed.
use super::request::{BodyTier, InputBlock, Message, Request, Role};
use super::unique_json;
#[cfg(test)]
use super::{BlockKind, Event, FinishReason, Usage};
use super::{ClientProtocol, Limits, RelayError, UpstreamProtocol};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

fn keys(v: &Value, scope: &'static str, allowed: &[&str]) -> Result<(), RelayError> {
    let m = v
        .as_object()
        .ok_or(RelayError::Invalid("expected object"))?;
    if let Some(field) = m.keys().find(|k| !allowed.contains(&k.as_str())) {
        // Return field locations, never field values or arbitrary unbounded text.
        let location = if !field.is_empty()
            && field.len() <= 64
            && field
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            format!("{scope}.{field}")
        } else {
            scope.to_owned()
        };
        return Err(RelayError::UnsupportedField(location));
    }
    Ok(())
}
const PER_TURN_CONTROL_BETA: &str = "per-turn-control-2026-07-01";

fn validate_output_config(config: &Value, per_turn: bool) -> Result<(), RelayError> {
    let fields: &[&str] = if per_turn {
        &["effort"]
    } else {
        &["effort", "format"]
    };
    keys(config, "output_config", fields)?;
    if let Some(format) = config.get("format") {
        keys(format, "output_config.format", &["type", "schema"])?;
        if format["type"] != "json_schema" || !format["schema"].is_object() {
            return Err(RelayError::Invalid("invalid Anthropic output format"));
        }
        if config.get("effort").is_none() {
            return Ok(());
        }
    }
    let invalid = || RelayError::Invalid("invalid Anthropic output effort");
    let value = config["effort"].as_str().ok_or_else(invalid)?;
    let wire =
        serde_json::to_vec(&json!({"output_config":{"effort":value}})).map_err(|_| invalid())?;
    let mut tokens = [zconv::json::Token::EMPTY; 16];
    let controls = zconv::json::parse(&wire, &mut tokens, zconv::json::Limits::default())
        .map_err(|_| invalid())?;
    zconv::protocol::anthropic::messages_effort(controls.root())
        .map_err(|_| invalid())?
        .ok_or_else(invalid)?;
    Ok(())
}

fn string(v: &Value) -> Result<String, RelayError> {
    v.as_str()
        .map(str::to_owned)
        .ok_or(RelayError::Invalid("expected string"))
}
fn ident(v: &Value) -> Result<String, RelayError> {
    let s = string(v)?;
    if s.is_empty()
        || s.len() > 128
        || !s
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    {
        return Err(RelayError::Invalid("invalid tool identity"));
    }
    Ok(s)
}
fn blocks(v: &Value, role: Role, limits: &Limits) -> Result<Vec<InputBlock>, RelayError> {
    if let Some(s) = v.as_str() {
        return Ok(vec![InputBlock::Text(s.into())]);
    }
    let parts = v
        .as_array()
        .ok_or(RelayError::Invalid("invalid message content"))?;
    let mut out = Vec::new();
    for p in parts {
        out.push(match p["type"].as_str() {
            Some("text") => {
                keys(p, "content[]", &["type", "text"])?;
                InputBlock::Text(string(&p["text"])?)
            }
            Some("image") if role == Role::User => {
                InputBlock::Image(super::ImageInput::anthropic(p)?)
            }
            Some("thinking") if role == Role::Assistant => {
                keys(p, "content[]", &["type", "thinking", "signature"])?;
                let s = string(&p["signature"])?;
                if s.is_empty() {
                    return Err(RelayError::Invalid("empty thinking signature"));
                }
                InputBlock::Thinking {
                    text: string(&p["thinking"])?,
                    signature: Some((UpstreamProtocol::Anthropic, s)),
                }
            }
            Some("tool_use") if role == Role::Assistant => {
                keys(p, "content[]", &["type", "id", "name", "input"])?;
                if !p["input"].is_object() {
                    return Err(RelayError::Invalid("tool input must be object"));
                }
                let arguments = p["input"].to_string();
                if arguments.len() > limits.tool_argument_bytes {
                    return Err(RelayError::Limit("tool arguments"));
                }
                InputBlock::ToolCall {
                    id: ident(&p["id"])?,
                    name: ident(&p["name"])?,
                    arguments,
                    signature: None,
                }
            }
            Some("tool_result") if role == Role::User => {
                keys(
                    p,
                    "content[]",
                    &["type", "tool_use_id", "content", "is_error"],
                )?;
                if p.get("is_error").is_some_and(|value| !value.is_boolean()) {
                    return Err(RelayError::Invalid(
                        "invalid Anthropic tool result error flag",
                    ));
                }
                let content = if p["content"].is_string() {
                    string(&p["content"])?
                } else {
                    // System-role validation admits only text here. Multiple
                    // parts retain their boundaries in the native history.
                    let parts = blocks(&p["content"], Role::System, limits)?;
                    match parts.as_slice() {
                        [InputBlock::Text(text)] => text.clone(),
                        _ => p["content"].to_string(),
                    }
                };
                InputBlock::ToolResult {
                    id: ident(&p["tool_use_id"])?,
                    content,
                }
            }
            _ => {
                return Err(RelayError::Unsupported(
                    "unsupported Anthropic content[].type",
                ));
            }
        });
        if out.len() > limits.max_blocks {
            return Err(RelayError::Limit("input blocks"));
        }
    }
    if out.is_empty() {
        return Err(RelayError::Invalid("empty content"));
    }
    Ok(out)
}
// Only protocol control locations are inspected. A cache_control property in a
// tool's input/schema is user data, never a cache directive.
fn take_cache_control(value: &mut Value) -> Result<bool, RelayError> {
    let Some(object) = value.as_object_mut() else {
        return Ok(false);
    };
    let Some(control) = object.remove("cache_control") else {
        return Ok(false);
    };
    keys(&control, "cache_control", &["type", "ttl"])?;
    if control["type"] != "ephemeral"
        || control
            .get("ttl")
            .is_some_and(|ttl| !matches!(ttl.as_str(), Some("5m" | "1h")))
    {
        return Err(RelayError::Invalid("invalid Anthropic cache_control"));
    }
    Ok(true)
}

fn take_block_cache_controls(value: &mut Value) -> Result<bool, RelayError> {
    let Some(blocks) = value.as_array_mut() else {
        return Ok(false);
    };
    let mut found = false;
    for block in blocks {
        if block.get("cache_control").is_some()
            && !matches!(
                block["type"].as_str(),
                Some("text" | "image" | "tool_use" | "tool_result")
            )
        {
            return Err(RelayError::Unsupported(
                "cache_control on this Anthropic block is unsupported",
            ));
        }
        found |= take_cache_control(block)?;
        if block["type"] == "tool_result"
            && let Some(content) = block.get_mut("content")
        {
            found |= take_block_cache_controls(content)?;
        }
    }
    Ok(found)
}

/// Remove controls for the existing semantic validator, retaining the original
/// native prompt only when necessary. Replay happens only after full validation.
fn cached_prompt(value: &mut Value) -> Result<Option<Map<String, Value>>, RelayError> {
    let original = ["cache_control", "system", "messages", "tools"]
        .into_iter()
        .filter_map(|key| value.get(key).map(|v| (key.to_owned(), v.clone())))
        .collect();
    let mut found = take_cache_control(value)?;
    if let Some(system) = value.get_mut("system") {
        found |= take_block_cache_controls(system)?;
    }
    if let Some(messages) = value.get_mut("messages").and_then(Value::as_array_mut) {
        for message in messages {
            if let Some(content) = message.get_mut("content") {
                found |= take_block_cache_controls(content)?;
            }
        }
    }
    if let Some(tools) = value.get_mut("tools").and_then(Value::as_array_mut) {
        for tool in tools {
            if tool.get("type").is_some() {
                return Err(RelayError::Unsupported(
                    "Anthropic tools[].type requires unsupported native execution and result semantics",
                ));
            }
            found |= take_cache_control(tool)?;
        }
    }
    Ok(found.then_some(original))
}

pub(crate) fn parse(body: &[u8], limits: &Limits) -> Result<Request, RelayError> {
    limits.validate()?;
    if body.len() > limits.request_bytes {
        return Err(RelayError::Limit("request body"));
    }
    let normalized = super::request_wire::normalize(ClientProtocol::Anthropic, body)
        .map_err(|_| RelayError::Invalid("invalid or ambiguous JSON"))?;
    let body = normalized.as_ref();
    let mut v =
        unique_json::parse(body).map_err(|_| RelayError::Invalid("invalid or ambiguous JSON"))?;
    let tier = BodyTier::take(
        v.as_object_mut()
            .ok_or(RelayError::Invalid("expected object"))?,
    );
    // Optional SDK fields may be serialized as null. Never strip required inputs,
    // rate-bearing cache controls or properties from the user's schema/tool data.
    if let Some(fields) = v.as_object_mut() {
        for key in [
            "system",
            "stream",
            "temperature",
            "top_p",
            "top_k",
            "tools",
            "tool_choice",
            "stop_sequences",
            "metadata",
            "thinking",
            "context_management",
            "output_config",
            "container",
            "mcp_servers",
        ] {
            if fields.get(key).is_some_and(Value::is_null) {
                fields.remove(key);
            }
        }
        if fields
            .get("mcp_servers")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty)
        {
            fields.remove("mcp_servers");
        }
        if let Some(tools) = fields.get_mut("tools").and_then(Value::as_array_mut) {
            for tool in tools {
                if let Some(tool) = tool.as_object_mut() {
                    // An explicit custom tool and an untagged client tool are identical.
                    if tool.get("type").is_some_and(|t| t == "custom") {
                        tool.remove("type");
                    }
                    for key in [
                        "description",
                        "strict",
                        "eager_input_streaming",
                        "defer_loading",
                    ] {
                        if tool.get(key).is_some_and(Value::is_null) {
                            tool.remove(key);
                        }
                    }
                }
            }
        }
    }
    let cached_prompt = cached_prompt(&mut v)?;
    keys(
        &v,
        "request",
        &[
            "model",
            "messages",
            "system",
            "max_tokens",
            "stream",
            "temperature",
            "top_p",
            "tools",
            "tool_choice",
            "stop_sequences",
            "metadata",
            "thinking",
            "context_management",
            "output_config",
        ],
    )?;
    if let Some(config) = v.get("output_config") {
        validate_output_config(config, false)?;
    }
    if let Some(metadata) = v.get("metadata") {
        keys(metadata, "metadata", &["user_id"])?;
        if metadata
            .get("user_id")
            .is_some_and(|value| !value.is_null() && !value.is_string())
        {
            return Err(RelayError::Invalid("invalid Anthropic metadata user_id"));
        }
    }
    if let Some(s) = v.get("stop_sequences") {
        let sequences = s
            .as_array()
            .ok_or(RelayError::Invalid("invalid stop sequences"))?;
        if sequences.is_empty()
            || sequences.len() > 4
            || sequences
                .iter()
                .any(|s| s.as_str().is_none_or(|s| s.is_empty() || s.len() > 1024))
        {
            return Err(RelayError::Invalid("invalid stop sequences"));
        }
    }
    let mut canonical = json!({"model":v["model"],"max_tokens":v["max_tokens"],"messages":[{"role":"user","content":"validation"}]});
    if let Some(sequences) = v.get("stop_sequences") {
        canonical["stop"] = sequences.clone();
    }
    for k in ["stream", "temperature", "top_p"] {
        if let Some(x) = v.get(k) {
            canonical[k] = x.clone();
        }
    }
    if v["max_tokens"].as_u64().is_none() {
        return Err(RelayError::Invalid("max_tokens is required"));
    }
    if v.get("temperature")
        .is_some_and(|x| x.as_f64().is_none_or(|x| x > 1.0))
    {
        return Err(RelayError::Invalid("invalid Anthropic temperature"));
    }
    let mut requires_native_tools = false;
    if let Some(tools) = v.get("tools") {
        let mut dst = Vec::new();
        for t in tools
            .as_array()
            .ok_or(RelayError::Invalid("invalid tools"))?
        {
            keys(
                t,
                "tools[]",
                &[
                    "name",
                    "description",
                    "input_schema",
                    "eager_input_streaming",
                    "defer_loading",
                    "strict",
                ],
            )?;
            for field in ["eager_input_streaming", "defer_loading", "strict"] {
                if let Some(value) = t.get(field) {
                    if !value.is_boolean() {
                        return Err(RelayError::Invalid("invalid Anthropic tool control"));
                    }
                    requires_native_tools = true;
                }
            }
            if !t["input_schema"].is_object() {
                return Err(RelayError::Invalid("tool schema must be object"));
            }
            let mut f = json!({"name":t["name"],"parameters":t["input_schema"]});
            if let Some(d) = t.get("description") {
                f["description"] = d.clone();
            }
            dst.push(json!({"type":"function","function":f}));
        }
        canonical["tools"] = json!(dst);
    }
    if let Some(t) = v.get("tool_choice") {
        keys(
            t,
            "tool_choice",
            &["type", "name", "disable_parallel_tool_use"],
        )?;
        canonical["tool_choice"] = match t["type"].as_str() {
            Some("auto") => json!("auto"),
            Some("none") => json!("none"),
            Some("any") => json!("required"),
            Some("tool") => json!({"type":"function","function":{"name":t["name"]}}),
            _ => return Err(RelayError::Unsupported("invalid tool choice")),
        };
        if t["type"] != "tool" && t.get("name").is_some() {
            return Err(RelayError::Invalid("unexpected tool name"));
        }
        if let Some(p) = t.get("disable_parallel_tool_use") {
            canonical["parallel_tool_calls"] = json!(
                !p.as_bool()
                    .ok_or(RelayError::Invalid("invalid tool parallelism"))?
            );
        }
    }
    let mut request = Request::parse(
        ClientProtocol::Chat,
        &serde_json::to_vec(&canonical).map_err(|_| RelayError::Invalid("request encoding"))?,
        limits,
    )?;
    // The canonical parser above is only an internal representation bridge.
    // Keep the real source protocol for native controls and conversion routing.
    request.client = ClientProtocol::Anthropic;
    request.set_body_tier(tier);
    if let Some(captured) = super::schema_order::anthropic_schemas(body) {
        request.assign_ordered_schemas(&captured);
    }
    let mut messages = Vec::new();
    if let Some(s) = v
        .get("system")
        .filter(|value| !value.as_array().is_some_and(Vec::is_empty))
    {
        messages.push(Message {
            responses_input_id: None,
            role: Role::System,
            content: blocks(s, Role::System, limits)?,
        });
    }
    let mut requires_native_history = false;
    let mut count = 0usize;
    let mut has_per_turn_effort = false;
    let mut previous_role = None;
    for m in v["messages"]
        .as_array()
        .ok_or(RelayError::Invalid("messages required"))?
    {
        let role_name = m["role"].as_str();
        let message_fields: &[&str] = if role_name == Some("system") {
            &["role", "content", "output_config"]
        } else {
            &["role", "content"]
        };
        keys(m, "messages[]", message_fields)?;
        let role = match role_name {
            Some("user") => Role::User,
            Some("assistant") => Role::Assistant,
            Some("system") if matches!(previous_role, Some(Role::User | Role::System)) => {
                requires_native_history = true;
                Role::System
            }
            _ => return Err(RelayError::Invalid("invalid message role")),
        };
        let per_turn = m.get("output_config");
        if let Some(config) = per_turn {
            validate_output_config(config, true)?;
            has_per_turn_effort = true;
        }
        let content = if per_turn.is_some() && m["content"].as_array().is_some_and(Vec::is_empty) {
            Vec::new()
        } else {
            blocks(&m["content"], role, limits)?
        };
        if role == Role::User
            && let Some(blocks) = m["content"].as_array()
        {
            for result in blocks.iter().filter(|block| block["type"] == "tool_result") {
                let parts = result["content"].as_array().map_or(1, Vec::len);
                // One part is counted by the ToolResult record below.
                count += parts.saturating_sub(1);
                requires_native_history |= parts > 1 || result["is_error"] == true;
            }
        }
        previous_role = Some(role);
        messages.push(Message {
            responses_input_id: None,
            role,
            content,
        });
    }
    if messages.is_empty()
        || messages.iter().all(|m| m.role == Role::System)
        || messages.len() > 1024
    {
        return Err(RelayError::Invalid("invalid message count"));
    }
    let (mut calls, mut results) = (BTreeSet::new(), BTreeSet::new());
    for m in &messages {
        for b in &m.content {
            count += 1;
            match b {
                InputBlock::ToolCall { id, .. } => {
                    if !calls.insert(id) {
                        return Err(RelayError::Invalid("duplicate call ID"));
                    }
                }
                InputBlock::ToolResult { id, .. } if !calls.contains(id) || !results.insert(id) => {
                    return Err(RelayError::Invalid("orphan or duplicate tool result"));
                }
                _ => {}
            }
        }
    }
    if count > limits.max_blocks {
        return Err(RelayError::Limit("input blocks"));
    }
    request.messages = messages;
    request.anthropic_cached_prompt = cached_prompt;
    if requires_native_history {
        request.anthropic_ordered_messages = v.get_mut("messages").map(Value::take);
    }
    request.anthropic_metadata = v.get_mut("metadata").map(Value::take);
    if requires_native_tools {
        request.anthropic_native_tools = v.get_mut("tools").map(Value::take);
    }
    for name in ["thinking", "context_management"] {
        if let Some(value) = v.get_mut(name) {
            request.anthropic_controls.insert(name.into(), value.take());
        }
    }
    let control_betas = if request.anthropic_controls.is_empty() {
        None
    } else {
        let payload = serde_json::to_vec(&request.anthropic_controls)
            .map_err(|_| RelayError::Invalid("invalid Anthropic controls"))?;
        let mut tokens = [zconv::json::Token::EMPTY; 64];
        let controls = zconv::json::parse(&payload, &mut tokens, zconv::json::Limits::default())
            .map_err(|_| RelayError::Invalid("invalid Anthropic controls"))?;
        zconv::protocol::anthropic::messages_control_betas(
            controls.root(),
            u64::from(request.max_output_tokens),
        )
        .map_err(|_| RelayError::Invalid("invalid Anthropic thinking or context management"))?
    };
    // Output schemas can exceed the small thinking-control token budget.
    // They are validated separately and require no beta header.
    if let Some(config) = v.get_mut("output_config") {
        if let Some(format) = config.get("format") {
            request.anthropic_output_schema = super::schema_order::nested_response_schema(body)
                .and_then(|raw| {
                    super::schema_order::ordered_json_matching(&raw, &format["schema"])
                });
        }
        request
            .anthropic_controls
            .insert("output_config".into(), config.take());
    }
    let betas = [
        control_betas,
        has_per_turn_effort.then_some(PER_TURN_CONTROL_BETA),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    if !betas.is_empty() {
        request.anthropic_control_betas = Some(betas.join(","));
    }
    Ok(request)
}

#[cfg(test)]
struct Block {
    kind: BlockKind,
    text: String,
    signature: String,
    ended: bool,
}
#[cfg(test)]
pub(crate) struct NativeEncoder {
    model: String,
    id: String,
    stream: bool,
    started: bool,
    done: bool,
    terminal_sent: bool,
    stop_sequence: Option<String>,
    wire_started: bool,
    pending: Vec<Vec<u8>>,
    blocks: Vec<Block>,
    usage: Usage,
    finish: Option<FinishReason>,
    bytes: usize,
    wire_bytes: usize,
    limits: Limits,
}
#[cfg(test)]
impl NativeEncoder {
    pub fn new(model: &str, request_id: &str, stream: bool, limits: &Limits) -> Self {
        Self {
            model: model.into(),
            id: format!("msg_{request_id}"),
            stream,
            started: false,
            done: false,
            terminal_sent: false,
            stop_sequence: None,
            wire_started: false,
            pending: Vec::new(),
            blocks: Vec::new(),
            usage: Usage::default(),
            finish: None,
            bytes: 0,
            wire_bytes: 0,
            limits: limits.clone(),
        }
    }
    fn account(&mut self, n: usize) -> Result<(), RelayError> {
        self.bytes = self
            .bytes
            .checked_add(n)
            .ok_or(RelayError::Limit("output bytes"))?;
        if self.bytes > self.limits.output_bytes {
            return Err(RelayError::Limit("output bytes"));
        }
        Ok(())
    }
    fn packet(&mut self, kind: &str, mut value: Value) -> Result<Vec<u8>, RelayError> {
        value["type"] = json!(kind);
        let data = serde_json::to_vec(&value).map_err(|_| RelayError::Protocol("encoding"))?;
        if data.len() > self.limits.event_bytes {
            return Err(RelayError::Limit("encoded event"));
        }
        let p = format!(
            "event: {kind}\ndata: {}\n\n",
            String::from_utf8(data).map_err(|_| RelayError::Protocol("encoding"))?
        )
        .into_bytes();
        self.wire_bytes = self
            .wire_bytes
            .checked_add(p.len())
            .ok_or(RelayError::Limit("encoded output"))?;
        if self.wire_bytes > self.limits.output_bytes {
            return Err(RelayError::Limit("encoded output"));
        }
        Ok(p)
    }
    fn native_usage(&self) -> Result<Value, RelayError> {
        self.usage.validate()?;
        if self.usage.cache_creation_mode
            == Some(crate::routing::CacheCreationMode::GenericRemainderV1)
        {
            let input = self
                .usage
                .uncached_input_tokens
                .ok_or(RelayError::Protocol("missing uncached input usage"))?;
            let output = self
                .usage
                .output_tokens
                .ok_or(RelayError::Protocol("missing output usage"))?;
            let mut value = json!({"input_tokens":input,"output_tokens":output});
            if let Some(read) = self.usage.cached_input_tokens {
                value["cache_read_input_tokens"] = json!(read);
            }
            if let Some(write) = self.usage.cache_creation_input_tokens {
                value["cache_creation_input_tokens"] = json!(write);
            }
            if let Some(details) = self.usage.cache_creation_details {
                value["cache_creation"] = json!(details);
            }
            return Ok(value);
        }
        let input = self
            .usage
            .input_tokens
            .ok_or(RelayError::Protocol("missing input usage"))?;
        let read = self
            .usage
            .cached_input_tokens
            .ok_or(RelayError::Protocol("missing cache read usage"))?;
        let write = self
            .usage
            .cache_creation_input_tokens
            .ok_or(RelayError::Protocol("missing cache creation usage"))?;
        let effective_write = self
            .usage
            .effective_cache_creation_input_tokens()?
            .ok_or(RelayError::Protocol("missing cache creation usage"))?;
        let uncached = input
            .checked_sub(read)
            .and_then(|n| n.checked_sub(effective_write))
            .ok_or(RelayError::Protocol("invalid cache usage"))?;
        let mut value = json!({"input_tokens":uncached,"output_tokens":self.usage.output_tokens.ok_or(RelayError::Protocol("missing output usage"))?,"cache_read_input_tokens":read,"cache_creation_input_tokens":write});
        if let Some(details) = self.usage.cache_creation_details {
            value["cache_creation"] = json!(details);
        }
        Ok(value)
    }
    fn content(&self, i: usize, empty: bool) -> Result<Value, RelayError> {
        let b = &self.blocks[i];
        let s = if empty { "" } else { &b.text };
        Ok(match &b.kind {
            BlockKind::Text => json!({"type":"text","text":s}),
            BlockKind::Thinking => {
                json!({"type":"thinking","thinking":s,"signature":if empty{""}else{&b.signature}})
            }
            BlockKind::Tool { id, name, .. } => {
                let input = if empty {
                    json!({})
                } else {
                    unique_json::parse(s.as_bytes())
                        .map_err(|_| RelayError::Protocol("invalid tool JSON"))?
                };
                json!({"type":"tool_use","id":id,"name":name,"input":input})
            }
            BlockKind::Refusal => return Err(RelayError::Unsupported("native refusal block")),
            BlockKind::ReasoningSummary => {
                return Err(RelayError::Unsupported(
                    "reasoning summary requires Responses or Gemini",
                ));
            }
        })
    }
    pub fn consume(&mut self, event: &Event) -> Result<Vec<Vec<u8>>, RelayError> {
        if self.done {
            return Err(RelayError::Protocol("event after done"));
        }
        let mut out = Vec::new();
        match event {
            Event::Start(_) => {
                if self.started {
                    return Err(RelayError::Protocol("duplicate start"));
                }
                self.started = true;
            }
            _ if !self.started => return Err(RelayError::Protocol("event before start")),
            Event::Block { index, kind } => {
                if matches!(
                    kind,
                    BlockKind::Tool {
                        responses: Some(_),
                        ..
                    }
                ) {
                    return Err(RelayError::Unsupported("Responses-native output tool"));
                }
                if self.finish.is_some()
                    || *index != self.blocks.len()
                    || self.blocks.len() >= self.limits.max_blocks
                    || self.blocks.iter().any(|b| !b.ended)
                {
                    return Err(RelayError::Protocol("invalid block order"));
                }
                if matches!(kind, BlockKind::Refusal) {
                    return Err(RelayError::Unsupported("native refusal block"));
                }
                if matches!(kind, BlockKind::ReasoningSummary) {
                    return Err(RelayError::Unsupported(
                        "reasoning summary requires Responses or Gemini",
                    ));
                }
                if let BlockKind::Tool { id, name, .. } = kind {
                    ident(&json!(id))?;
                    ident(&json!(name))?;
                    if self
                        .blocks
                        .iter()
                        .any(|b| matches!(&b.kind,BlockKind::Tool{id:old,..} if old==id))
                    {
                        return Err(RelayError::Protocol("duplicate tool ID"));
                    }
                    self.account(id.len() + name.len())?;
                }
                self.blocks.push(Block {
                    kind: kind.clone(),
                    text: String::new(),
                    signature: String::new(),
                    ended: false,
                });
                if self.stream {
                    out.push(self.packet(
                        "content_block_start",
                        json!({"index":index,"content_block":self.content(*index,true)?}),
                    )?);
                }
            }
            Event::Delta { index, text } => {
                self.account(text.len())?;
                let b = self
                    .blocks
                    .get_mut(*index)
                    .ok_or(RelayError::Protocol("unknown block"))?;
                if b.ended || self.finish.is_some() || !b.signature.is_empty() {
                    return Err(RelayError::Protocol("late delta"));
                }
                if matches!(b.kind, BlockKind::Tool { .. })
                    && b.text.len().saturating_add(text.len()) > self.limits.tool_argument_bytes
                {
                    return Err(RelayError::Limit("tool JSON"));
                }
                b.text.push_str(text);
                let d = match b.kind {
                    BlockKind::Text => json!({"type":"text_delta","text":text}),
                    BlockKind::Thinking => json!({"type":"thinking_delta","thinking":text}),
                    BlockKind::Tool { .. } => {
                        json!({"type":"input_json_delta","partial_json":text})
                    }
                    _ => return Err(RelayError::Unsupported("native content")),
                };
                if self.stream {
                    out.push(self.packet("content_block_delta", json!({"index":index,"delta":d}))?);
                }
            }
            Event::Signature {
                index,
                provider,
                value,
            } => {
                if *provider != UpstreamProtocol::Anthropic {
                    return Err(RelayError::Unsupported("foreign thinking signature"));
                }
                self.account(value.len())?;
                let b = self
                    .blocks
                    .get_mut(*index)
                    .ok_or(RelayError::Protocol("unknown signature block"))?;
                if b.ended || !matches!(b.kind, BlockKind::Thinking) || value.is_empty() {
                    return Err(RelayError::Protocol("invalid signature"));
                }
                b.signature.push_str(value);
                if self.stream {
                    out.push(self.packet(
                        "content_block_delta",
                        json!({"index":index,"delta":{"type":"signature_delta","signature":value}}),
                    )?);
                }
            }
            Event::ResponsesToolSnapshot { .. } => {
                return Err(RelayError::Unsupported("Responses-native output tool"));
            }
            Event::EndBlock(i) => {
                let b = self
                    .blocks
                    .get_mut(*i)
                    .ok_or(RelayError::Protocol("unknown block"))?;
                if b.ended {
                    return Err(RelayError::Protocol("duplicate block end"));
                }
                if matches!(b.kind, BlockKind::Thinking) && b.signature.is_empty() {
                    return Err(RelayError::Unsupported("unsigned native thinking"));
                }
                if matches!(b.kind, BlockKind::Tool { .. })
                    && !unique_json::parse(b.text.as_bytes())
                        .map_err(|_| RelayError::Protocol("invalid tool JSON"))?
                        .is_object()
                {
                    return Err(RelayError::Protocol("tool JSON must be object"));
                }
                b.ended = true;
                if self.stream {
                    out.push(self.packet("content_block_stop", json!({"index":i}))?);
                }
            }
            // This legacy test-only writer does not own native projection evidence.
            Event::AnthropicInputTokens(_) => {}
            Event::Usage(u) => {
                self.usage.merge(u.clone())?;
                if self
                    .usage
                    .output_tokens
                    .is_some_and(|n| n > u64::from(self.limits.max_output_tokens))
                {
                    return Err(RelayError::Limit("output tokens"));
                }
            }
            Event::ContinuationToken(token) => {
                // Anthropic has no continuation field. The finish maps to max_tokens.
                if !self.started
                    || token.is_empty()
                    || token.len() > self.limits.event_bytes
                    || token.chars().any(char::is_control)
                {
                    return Err(RelayError::Protocol("invalid Gemini continuation token"));
                }
            }
            Event::Images(_) => {
                return Err(RelayError::Unsupported(
                    "Chat image output requires a Chat client",
                ));
            }
            Event::GroundingMetadata(_) => {
                return Err(RelayError::Unsupported(
                    "grounding metadata requires native Gemini",
                ));
            }
            Event::StopSequence(sequence) => {
                if self.stop_sequence.is_some()
                    || self.finish.is_some()
                    || sequence.is_empty()
                    || sequence.len() > 1024
                {
                    return Err(RelayError::Protocol("invalid stop sequence receipt"));
                }
                self.account(sequence.len())?;
                self.stop_sequence = Some(sequence.clone());
            }
            Event::Finish(r) => {
                if self.stop_sequence.is_some() && *r != FinishReason::Stop {
                    return Err(RelayError::Protocol("stop sequence requires stop finish"));
                }
                if self.finish.is_some() || self.blocks.iter().any(|b| !b.ended) {
                    return Err(RelayError::Protocol("invalid finish"));
                }
                if *r == FinishReason::ContentFilter {
                    return Err(RelayError::Unsupported("native filter reason"));
                }
                if *r == FinishReason::ToolCalls
                    && !self
                        .blocks
                        .iter()
                        .any(|b| matches!(b.kind, BlockKind::Tool { .. }))
                {
                    return Err(RelayError::Protocol("tool finish mismatch"));
                }
                self.finish = Some(*r);
            }
            Event::Done => {
                if self.finish.is_none() {
                    return Err(RelayError::Truncated);
                }
                self.native_usage()?;
                self.done = true;
            }
        }
        if self.stream && !self.wire_started {
            if let Ok(usage) = self.native_usage() {
                let start = self.packet("message_start", json!({"message":{"id":self.id,"type":"message","role":"assistant","model":self.model,"content":[],"stop_reason":null,"stop_sequence":null,"usage":usage}}))?;
                self.wire_started = true;
                self.pending.extend(out);
                out = vec![start];
                out.append(&mut self.pending);
            } else {
                self.pending.extend(out);
                out = Vec::new();
            }
        }
        Ok(out)
    }
    pub fn terminal(&mut self) -> Result<Vec<Vec<u8>>, RelayError> {
        if !self.done || self.terminal_sent {
            return Err(RelayError::Protocol("invalid terminal boundary"));
        }
        let reason = match self.finish {
            Some(FinishReason::Stop) if self.stop_sequence.is_some() => "stop_sequence",
            Some(FinishReason::Stop) => "end_turn",
            Some(FinishReason::Length | FinishReason::Continuation) => "max_tokens",
            Some(FinishReason::ToolCalls) => "tool_use",
            _ => return Err(RelayError::Protocol("missing finish")),
        };
        let usage = self.native_usage()?;
        let mut out = Vec::new();
        if self.stream {
            out.push(self.packet(
                "message_delta",
                json!({"delta":{"stop_reason":reason,"stop_sequence":self.stop_sequence},"usage":usage}),
            )?);
            out.push(self.packet("message_stop", json!({}))?);
        } else {
            let content = (0..self.blocks.len())
                .map(|i| self.content(i, false))
                .collect::<Result<Vec<_>, _>>()?;
            let v = json!({"id":self.id,"type":"message","role":"assistant","model":self.model,"content":content,"stop_reason":reason,"stop_sequence":self.stop_sequence,"usage":usage});
            let b = serde_json::to_vec(&v).map_err(|_| RelayError::Protocol("encoding"))?;
            if b.len() > self.limits.output_bytes {
                return Err(RelayError::Limit("encoded output"));
            }
            out.push(b);
        }
        self.terminal_sent = true;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request(extra: Value) -> Vec<u8> {
        let mut v = json!({"model":"claude","max_tokens":128,"messages":[{"role":"user","content":"hello"}]});
        for (k, vv) in extra.as_object().unwrap() {
            v[k] = vv.clone();
        }
        serde_json::to_vec(&v).unwrap()
    }
    fn usage() -> Usage {
        Usage {
            input_tokens: Some(20),
            output_tokens: Some(4),
            cached_input_tokens: Some(5),
            cache_creation_input_tokens: Some(3),
            ..Usage::default()
        }
    }
    #[test]
    fn native_anthropic_accepts_fractional_sampling_parameters() {
        let body = request(json!({"temperature":0.25,"top_p":0.8}));
        let parsed = parse(&body, &Limits::default()).unwrap();
        assert_eq!(parsed.temperature, Some(0.25));
        assert_eq!(parsed.top_p, Some(0.8));
        for temperature in [json!(1.1), json!("0.25")] {
            assert!(
                parse(
                    &request(json!({"temperature":temperature})),
                    &Limits::default()
                )
                .is_err()
            );
        }
    }

    #[test]
    fn native_anthropic_cache_creation_details_preserve_only_present_dimensions() {
        for details in [
            Some(super::super::CacheCreationDetails {
                ephemeral_5m_input_tokens: Some(1),
                ephemeral_1h_input_tokens: Some(2),
            }),
            Some(super::super::CacheCreationDetails {
                ephemeral_5m_input_tokens: Some(0),
                ephemeral_1h_input_tokens: None,
            }),
            Some(super::super::CacheCreationDetails::default()),
            None,
        ] {
            for stream in [false, true] {
                let mut encoder = NativeEncoder::new("claude", "req", stream, &Limits::default());
                encoder.usage = Usage {
                    cache_creation_details: details,
                    ..usage()
                };
                let wire = encoder.native_usage().unwrap();
                assert_eq!(
                    wire.get("cache_creation").cloned(),
                    details.map(|v| json!(v))
                );
                assert_eq!(wire["input_tokens"], 12);
                assert_eq!(wire["cache_creation_input_tokens"], 3);
            }
        }
    }
    fn finish(e: &mut NativeEncoder, reason: FinishReason) {
        e.consume(&Event::Usage(usage())).unwrap();
        e.consume(&Event::Finish(reason)).unwrap();
        e.consume(&Event::Done).unwrap();
    }
    #[test]
    fn native_anthropic_parse_text_tools_and_signed_history() {
        let r=parse(&request(json!({"tools":[{"name":"lookup","input_schema":{"type":"object"}}],"messages":[{"role":"assistant","content":[{"type":"thinking","thinking":"thought","signature":"opaque"},{"type":"tool_use","id":"call_1","name":"lookup","input":{"q":"x"}}]},{"role":"user","content":[{"type":"tool_result","tool_use_id":"call_1","content":"result"}]}]})),&Limits::default()).unwrap();
        assert_eq!(r.tools.len(), 1);
        assert!(
            matches!(&r.messages[0].content[0],InputBlock::Thinking{signature:Some((UpstreamProtocol::Anthropic,s)),..} if s=="opaque")
        );
        let wire = r
            .upstream_to(UpstreamProtocol::Anthropic, "claude")
            .unwrap();
        assert_eq!(wire["messages"][0]["content"][0]["signature"], "opaque");
        assert_eq!(wire["messages"][0]["content"][1]["input"]["q"], "x");
    }
    #[test]
    fn native_anthropic_cache_control_preserves_prompt_boundaries_and_ttls() {
        for stream in [false, true] {
            let extra = json!({
                "stream":stream,
                "system":[
                    {"type":"text","text":"prefix"},
                    {"type":"text","text":"rules","cache_control":{"type":"ephemeral","ttl":"1h"}}
                ],
                "tools":[{"name":"lookup","input_schema":{"type":"object"},
                    "cache_control":{"type":"ephemeral","ttl":"1h"}}],
                "messages":[
                    {"role":"user","content":[{"type":"text","text":"first","cache_control":{"type":"ephemeral","ttl":"5m"}}]},
                    {"role":"user","content":[{"type":"text","text":"second","cache_control":{"type":"ephemeral"}}]}
                ]
            });
            let parsed = Request::parse(
                ClientProtocol::Anthropic,
                &request(extra.clone()),
                &Limits::default(),
            )
            .unwrap();
            let wire: Value = serde_json::from_slice(
                &parsed
                    .upstream_body_to(UpstreamProtocol::Anthropic, "chosen")
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(wire["model"], "chosen");
            assert_eq!(wire["stream"], stream);
            for key in ["system", "tools", "messages"] {
                assert_eq!(wire[key], extra[key], "{key}");
            }
            assert!(parsed.validate_exact_input_count().is_err());
            for protocol in [
                UpstreamProtocol::Chat,
                UpstreamProtocol::Responses,
                UpstreamProtocol::Gemini,
            ] {
                let error = parsed.upstream_body_to(protocol, "chosen").unwrap_err();
                assert!(matches!(error, RelayError::Unsupported(_)));
                assert_eq!(error.status(), 400);
            }
        }
    }

    #[test]
    fn native_anthropic_automatic_cache_and_tool_history_remain_native() {
        let extra = json!({
            "cache_control":{"type":"ephemeral","ttl":"1h"},
            "system":"rules",
            "tools":[{"name":"lookup","input_schema":{"type":"object"}}],
            "messages":[
                {"role":"assistant","content":[{"type":"tool_use","id":"call_1","name":"lookup","input":{"cache_control":"user data"},"cache_control":{"type":"ephemeral","ttl":"1h"}}]},
                {"role":"user","content":[{"type":"tool_result","tool_use_id":"call_1","content":[{"type":"text","text":"answer","cache_control":{"type":"ephemeral"}}],"cache_control":{"type":"ephemeral"}}]}
            ]
        });
        let parsed = Request::parse(
            ClientProtocol::Anthropic,
            &request(extra.clone()),
            &Limits::default(),
        )
        .unwrap();
        let wire = parsed
            .upstream_to(UpstreamProtocol::Anthropic, "chosen")
            .unwrap();
        for key in ["cache_control", "system", "tools", "messages"] {
            assert_eq!(wire[key], extra[key], "{key}");
        }
        let automatic = Request::parse(
            ClientProtocol::Anthropic,
            &request(json!({"cache_control":{"type":"ephemeral"}})),
            &Limits::default(),
        )
        .unwrap();
        assert!(automatic.validate_exact_input_count().is_err());
        for protocol in [
            UpstreamProtocol::Chat,
            UpstreamProtocol::Responses,
            UpstreamProtocol::Gemini,
        ] {
            assert!(matches!(
                automatic.upstream_to(protocol, "chosen"),
                Err(RelayError::Unsupported(_))
            ));
        }
    }

    #[test]
    fn native_anthropic_cached_images_keep_sources_and_order() {
        let content = json!([
            {"type":"text","text":"before"},
            {"type":"image","source":{"type":"url","url":"https://example.com/image.png"},"cache_control":{"type":"ephemeral"}},
            {"type":"text","text":"after"}
        ]);
        let parsed = Request::parse(
            ClientProtocol::Anthropic,
            &request(json!({"messages":[{"role":"user","content":content}]})),
            &Limits::default(),
        )
        .unwrap();
        let wire = parsed
            .upstream_to(UpstreamProtocol::Anthropic, "chosen")
            .unwrap();
        assert_eq!(wire["messages"][0]["content"], content);
    }

    #[test]
    fn native_anthropic_cache_control_rejects_invalid_and_lossy_inputs() {
        for control in [
            Value::Null,
            json!({}),
            json!("ephemeral"),
            json!({"type":"persistent"}),
            json!({"type":"ephemeral","ttl":"12h"}),
            json!({"type":"ephemeral","ttl":null}),
            json!({"type":"ephemeral","price":0}),
            json!({"type":"ephemeral","prewarm":true}),
        ] {
            for extra in [
                json!({"cache_control":control}),
                json!({"system":[{"type":"text","text":"rules","cache_control":control}]}),
                json!({"tools":[{"name":"f","input_schema":{},"cache_control":control}]}),
                json!({"messages":[{"role":"user","content":[{"type":"text","text":"hello","cache_control":control}]}]}),
            ] {
                assert!(
                    parse(&request(extra), &Limits::default()).is_err(),
                    "{control}"
                );
            }
        }
        for extra in [
            json!({"messages":[{"role":"assistant","content":[{"type":"thinking","thinking":"t","signature":"s","cache_control":{"type":"ephemeral"}}]}]}),
            json!({"cache_control":{"type":"ephemeral"},"messages":[{"role":"user","content":[{"type":"tool_result","tool_use_id":"orphan","content":"x"}]}]}),
        ] {
            assert!(parse(&request(extra), &Limits::default()).is_err());
        }
        let clean = request(
            json!({"cache_control":{"type":"ephemeral"},"messages":[{"role":"user","content":[{"type":"text","text":"hello"}]}]}),
        );
        let extended = request(
            json!({"cache_control":{"type":"ephemeral","other":true},"messages":[{"role":"user","content":[{"type":"text","text":"hello","sdk_extension":true}]}]}),
        );
        let clean = parse(&clean, &Limits::default()).unwrap();
        let extended = parse(&extended, &Limits::default()).unwrap();
        assert_eq!(
            clean.upstream_to(UpstreamProtocol::Anthropic, "m").unwrap(),
            extended
                .upstream_to(UpstreamProtocol::Anthropic, "m")
                .unwrap()
        );
        let duplicate = br#"{"model":"claude","max_tokens":10,"cache_control":{"type":"ephemeral","ttl":"5m","ttl":"1h"},"messages":[{"role":"user","content":"a"}]}"#;
        assert!(parse(duplicate, &Limits::default()).is_err());
    }

    #[test]
    fn native_anthropic_hosted_tools_are_explicitly_unsupported() {
        for tool in [
            json!({"type":"web_search_20250305","name":"web_search","max_uses":3}),
            json!({"type":"web_fetch_20250910","name":"web_fetch"}),
            json!({"type":"code_execution_20250522","name":"code_execution"}),
        ] {
            let error = parse(&request(json!({"tools":[tool]})), &Limits::default()).unwrap_err();
            assert!(matches!(error, RelayError::Unsupported(_)));
            assert_eq!(error.code(), "unsupported_feature");
        }
    }

    #[test]
    fn native_anthropic_output_effort_keeps_its_wire_value_and_output_limit() {
        // A nullable outer SDK option behaves like omission. An explicitly
        // configured effort must still be a recognized, non-null string.
        let omitted = parse(&request(json!({})), &Limits::default()).unwrap();
        let nullable = parse(&request(json!({"output_config":null})), &Limits::default()).unwrap();
        for protocol in [UpstreamProtocol::Anthropic, UpstreamProtocol::Chat] {
            let wire = nullable.upstream_to(protocol, "selected").unwrap();
            assert!(wire.get("output_config").is_none());
            assert_eq!(wire, omitted.upstream_to(protocol, "selected").unwrap());
        }
        for effort in ["low", "medium", "high", "xhigh", "max"] {
            let config = json!({"effort": effort});
            let body = request(json!({"output_config": config}));
            let parsed = parse(&body, &Limits::default()).unwrap();
            let wire = parsed
                .upstream_body_to(UpstreamProtocol::Anthropic, "selected")
                .unwrap();
            let wire: Value = serde_json::from_slice(&wire).unwrap();
            assert_eq!(wire["output_config"], config);
            assert_eq!(wire["max_tokens"], 128);
        }
        for invalid in [
            json!({"effort":"unbounded"}),
            json!({"effort":null}),
            json!({"effort":1}),
            json!({}),
            json!(false),
            json!([]),
        ] {
            let body = request(json!({"output_config": invalid}));
            assert!(matches!(
                parse(&body, &Limits::default()),
                Err(RelayError::Invalid(_))
            ));
        }
    }

    #[test]
    fn native_anthropic_structured_output_preserves_order_effort_and_route() {
        let schema = r#"{"type":"object","properties":{"z":{"type":"string"},"a":{"type":"integer"}},"required":["z","a"],"additionalProperties":false}"#;
        for (stream, effort) in [(false, ""), (true, r#","effort":"high""#)] {
            let body = format!(
                r#"{{"model":"claude","max_tokens":128,"stream":{stream},"messages":[{{"role":"user","content":"hello"}}],"output_config":{{"format":{{"type":"json_schema","schema":{schema}}}{effort}}}}}"#
            );
            let parsed = Request::parse(
                ClientProtocol::Anthropic,
                body.as_bytes(),
                &Limits::default(),
            )
            .unwrap();
            let upstream = parsed
                .upstream_body_to(UpstreamProtocol::Anthropic, "selected")
                .unwrap();
            let wire: Value = serde_json::from_slice(&upstream).unwrap();
            let original: Value = serde_json::from_str(&body).unwrap();
            assert_eq!(wire["output_config"], original["output_config"]);
            assert!(std::str::from_utf8(&upstream).unwrap().contains(schema));
            assert_eq!(wire["model"], "selected");
            assert_eq!(wire["stream"], stream);
            assert!(parsed.anthropic_control_betas.is_none());
            assert!(parsed.validate_exact_input_count().is_err());
            for target in [
                UpstreamProtocol::Chat,
                UpstreamProtocol::Responses,
                UpstreamProtocol::Gemini,
            ] {
                assert!(matches!(
                    parsed.upstream_body_to(target, "other"),
                    Err(RelayError::Unsupported(_))
                ));
            }
        }
    }

    #[test]
    fn native_anthropic_structured_output_rejects_invalid_and_per_turn_formats() {
        for format in [
            json!({"type":"json_schema"}),
            json!({"type":"json_schema","schema":[]}),
            json!({"type":"text","schema":{}}),
            json!({"type":"json_schema","schema":{},"name":"extra"}),
        ] {
            let body = request(json!({"output_config":{"effort":"high","format":format}}));
            assert!(parse(&body, &Limits::default()).is_err());
        }
        let body = request(json!({"messages":[
            {"role":"user","content":"hello"},
            {"role":"system","content":[],"output_config":{"format":{"type":"json_schema","schema":{}}}}
        ]}));
        assert!(
            matches!(parse(&body, &Limits::default()), Err(RelayError::UnsupportedField(field)) if field == "output_config.format")
        );
    }

    #[test]
    fn native_anthropic_strict_tools_coexist_with_cached_structured_output() {
        let tools = json!([
            {"name":"lookup","strict":true,"input_schema":{"type":"object","properties":{},"additionalProperties":false},"cache_control":{"type":"ephemeral"}},
            {"name":"other","strict":false,"input_schema":{"type":"object"}}
        ]);
        let config = json!({"format":{"type":"json_schema","schema":{"type":"object","properties":{},"additionalProperties":false}}});
        let thinking = json!({"type":"adaptive","display":"omitted"});
        let body = request(json!({"tools":tools,"output_config":config,"thinking":thinking}));
        let parsed = parse(&body, &Limits::default()).unwrap();
        let wire = parsed
            .upstream_to(UpstreamProtocol::Anthropic, "selected")
            .unwrap();
        assert_eq!(wire["tools"], tools);
        assert_eq!(wire["output_config"], config);
        assert_eq!(wire["thinking"], thinking);
        let strict = request(
            json!({"tools":[{"name":"lookup","strict":true,"input_schema":{"type":"object"}}]}),
        );
        let parsed = parse(&strict, &Limits::default()).unwrap();
        assert_eq!(
            parsed
                .upstream_to(UpstreamProtocol::Anthropic, "selected")
                .unwrap()["tools"][0]["strict"],
            true
        );
        assert!(
            parsed
                .upstream_to(UpstreamProtocol::Responses, "selected")
                .is_err()
        );
        let invalid =
            request(json!({"tools":[{"name":"lookup","strict":"true","input_schema":{}}]}));
        assert!(parse(&invalid, &Limits::default()).is_err());
    }

    #[test]
    fn native_anthropic_tool_history_keeps_numbers_and_text_block_boundaries() {
        let body = br#"{"model":"claude","max_tokens":128,"messages":[
            {"role":"assistant","content":[{"type":"tool_use","id":"call_1","name":"lookup","input":{"n":9007199254740993,"ratio":0.123456789012345678901,"label":"9007199254740993"}}]},
            {"role":"user","content":[{"type":"tool_result","tool_use_id":"call_1","content":[{"type":"text","text":"first"},{"type":"text","text":"second"}]}]}
        ]}"#;
        let parsed = parse(body, &Limits::default()).unwrap();
        let wire = parsed
            .upstream_body_to(UpstreamProtocol::Anthropic, "selected")
            .unwrap();
        let wire: Value = serde_json::from_slice(&wire).unwrap();
        let original: Value = serde_json::from_slice(body).unwrap();
        assert_eq!(wire["messages"], original["messages"]);
        assert!(
            parsed
                .upstream_to(UpstreamProtocol::Chat, "selected")
                .is_err()
        );
        let limited = Limits {
            max_blocks: 2,
            ..Limits::default()
        };
        assert!(matches!(
            parse(body, &limited),
            Err(RelayError::Limit("input blocks"))
        ));
        let mut invalid = original;
        invalid["messages"][1]["content"][0]["content"][1]["type"] = json!("unknown");
        assert!(parse(&serde_json::to_vec(&invalid).unwrap(), &Limits::default()).is_err());
    }

    #[test]
    fn native_anthropic_preserves_eager_tool_streaming() {
        let tools = json!([{
            "name":"lookup", "input_schema":{"type":"object"},
            "eager_input_streaming":true
        }]);
        let body = request(json!({"tools":tools}));
        let parsed = parse(&body, &Limits::default()).unwrap();
        let wire = parsed
            .upstream_body_to(UpstreamProtocol::Anthropic, "selected")
            .unwrap();
        let wire: Value = serde_json::from_slice(&wire).unwrap();
        assert_eq!(wire["tools"], tools);
        assert!(
            parsed
                .upstream_body_to(UpstreamProtocol::Responses, "selected")
                .is_err()
        );
    }

    #[test]
    fn native_anthropic_preserves_deferred_tool_loading() {
        let tools = json!([
            {"name":"lookup", "input_schema":{"type":"object"}, "defer_loading":true},
            {"name":"ready", "input_schema":{"type":"object"}, "defer_loading":false}
        ]);
        let body = request(json!({"tools":tools}));
        let parsed = parse(&body, &Limits::default()).unwrap();
        let wire = parsed
            .upstream_body_to(UpstreamProtocol::Anthropic, "selected")
            .unwrap();
        let wire: Value = serde_json::from_slice(&wire).unwrap();
        assert_eq!(wire["tools"], tools);
        assert!(
            parsed
                .upstream_body_to(UpstreamProtocol::Responses, "selected")
                .is_err()
        );

        let invalid = request(json!({"tools":[
            {"name":"lookup", "input_schema":{"type":"object"}, "defer_loading":"true"}
        ]}));
        assert!(matches!(
            parse(&invalid, &Limits::default()),
            Err(RelayError::Invalid("invalid Anthropic tool control"))
        ));
    }

    #[test]
    fn native_anthropic_preserves_failed_tool_results() {
        let messages = |is_error| {
            json!([
                {"role":"user","content":"check the requested item"},
                {"role":"assistant","content":[
                    {"type":"tool_use","id":"toolu_test","name":"lookup","input":{}}
                ]},
                {"role":"user","content":[
                    {"type":"tool_result","tool_use_id":"toolu_test",
                     "content":"The item was unavailable.","is_error":is_error}
                ]}
            ])
        };
        let failed = messages(json!(true));
        let parsed = parse(&request(json!({"messages":failed})), &Limits::default()).unwrap();
        let native = parsed
            .upstream_body_to(UpstreamProtocol::Anthropic, "selected")
            .unwrap();
        let native: Value = serde_json::from_slice(&native).unwrap();
        assert_eq!(native["messages"], failed);
        assert!(
            parsed
                .upstream_body_to(UpstreamProtocol::Responses, "selected")
                .is_err()
        );

        let success = messages(json!(false));
        let parsed = parse(&request(json!({"messages":success})), &Limits::default()).unwrap();
        assert!(
            parsed
                .upstream_body_to(UpstreamProtocol::Responses, "selected")
                .is_ok()
        );

        let invalid = messages(json!("true"));
        assert!(matches!(
            parse(&request(json!({"messages":invalid})), &Limits::default()),
            Err(RelayError::Invalid(
                "invalid Anthropic tool result error flag"
            ))
        ));
    }

    #[test]
    fn native_anthropic_keeps_inline_system_messages_at_their_original_position() {
        let messages = json!([
            {"role":"user","content":"hello"},
            {"role":"system","content":[{"type":"text","text":"new instruction"}],
                "output_config":{"effort":"low"}},
            {"role":"assistant","content":"answer"},
            {"role":"user","content":"follow up"}
        ]);
        let body = request(json!({"system":"prefix","messages":messages}));
        let parsed = parse(&body, &Limits::default()).unwrap();
        let wire = parsed
            .upstream_body_to(UpstreamProtocol::Anthropic, "selected")
            .unwrap();
        let wire: Value = serde_json::from_slice(&wire).unwrap();
        assert_eq!(wire["messages"], messages);
        assert_eq!(
            parsed.anthropic_control_betas.as_deref(),
            Some(PER_TURN_CONTROL_BETA)
        );
        assert!(
            parsed
                .upstream_body_to(UpstreamProtocol::Chat, "selected")
                .is_err()
        );
    }

    #[test]
    fn native_anthropic_preserves_thinking_and_context_controls() {
        let thinking = json!({"type":"adaptive","display":"omitted"});
        let context = json!({"edits":[{"type":"clear_thinking_20251015","keep":"all"}]});
        let body = request(json!({"thinking":thinking,"context_management":context}));
        let parsed = parse(&body, &Limits::default()).unwrap();
        assert!(parsed.anthropic_control_betas.is_some());
        let wire = parsed
            .upstream_body_to(UpstreamProtocol::Anthropic, "selected")
            .unwrap();
        let wire: Value = serde_json::from_slice(&wire).unwrap();
        assert_eq!(wire["thinking"], thinking);
        assert_eq!(wire["context_management"], context);
        assert!(
            parsed
                .upstream_body_to(UpstreamProtocol::Chat, "selected")
                .is_err()
        );
    }

    #[test]
    fn native_anthropic_negotiates_thinking_progress_updates() {
        let thinking = json!({"type":"adaptive","display":"updates"});
        let body = request(json!({
            "thinking":thinking,
            "context_management":{"edits":[{"type":"clear_thinking_20251015","keep":"all"}]},
        }));
        let parsed = parse(&body, &Limits::default()).unwrap();
        assert_eq!(
            parsed.anthropic_control_betas.as_deref(),
            Some("context-management-2025-06-27,thinking-display-updates-2026-08-18"),
        );
        let wire = parsed
            .upstream_body_to(UpstreamProtocol::Anthropic, "selected")
            .unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&wire).unwrap()["thinking"],
            thinking
        );
        let disabled = request(json!({"thinking":{"type":"disabled","display":"updates"}}));
        assert!(parse(&disabled, &Limits::default()).is_err());
    }

    #[test]
    fn native_anthropic_output_effort_rejects_lossy_protocol_conversion() {
        let body = request(json!({"output_config":{"effort":"high"}}));
        let parsed = parse(&body, &Limits::default()).unwrap();
        for target in [
            UpstreamProtocol::Chat,
            UpstreamProtocol::Responses,
            UpstreamProtocol::Gemini,
        ] {
            let error = parsed.upstream_body_to(target, "selected").unwrap_err();
            assert!(matches!(error, RelayError::Unsupported(_)));
        }
    }

    #[test]
    fn native_anthropic_preserves_validated_metadata_only_on_anthropic_wire() {
        for metadata in [
            json!({"user_id":"example-user"}),
            json!({"user_id":null}),
            json!({}),
        ] {
            let body = request(json!({"metadata":metadata}));
            let parsed = parse(&body, &Limits::default()).unwrap();
            let wire = parsed
                .upstream_to(UpstreamProtocol::Anthropic, "claude")
                .unwrap();
            assert_eq!(wire["metadata"], metadata);
            let wire = parsed.upstream_to(UpstreamProtocol::Chat, "chat").unwrap();
            assert!(wire.get("metadata").is_none());
        }
    }

    #[test]
    fn native_anthropic_rejects_conflicting_duplicates_and_invalid_known_fields() {
        let b=br#"{"model":"claude","max_tokens":10,"messages":[{"role":"user","content":"a","content":"b"}]}"#;
        assert!(parse(b, &Limits::default()).is_err());
        assert!(
            parse(
                &request(json!({"metadata":{"unknown":"x"}})),
                &Limits::default()
            )
            .is_ok()
        );
        for metadata in [json!({"user_id":42}), json!("x")] {
            assert!(parse(&request(json!({"metadata":metadata})), &Limits::default()).is_err());
        }
        let duplicate = br#"{"model":"claude","max_tokens":10,"metadata":{"user_id":"first","user_id":"second"},"messages":[{"role":"user","content":"hi"}]}"#;
        assert!(parse(duplicate, &Limits::default()).is_err());
        let b=br#"{"model":"claude","max_tokens":10,"messages":[{"role":"assistant","content":[{"type":"tool_use","id":"a","name":"f","input":{"q":1,"q":2}}]}]}"#;
        assert!(parse(b, &Limits::default()).is_err());
    }
    #[test]
    fn native_anthropic_rejects_media_servertools_and_lost_semantics() {
        for block in [
            json!({"type":"image","source":{"type":"base64","data":"a"}}),
            json!({"type":"server_tool_use","id":"a","name":"web_search","input":{}}),
        ] {
            assert!(
                parse(
                    &request(json!({"messages":[{"role":"user","content":[block]}]})),
                    &Limits::default()
                )
                .is_err()
            );
        }
        assert!(parse(&request(json!({"messages":[{"role":"user","content":[{"type":"tool_result","tool_use_id":"orphan","content":"x"}]}]})),&Limits::default()).is_err());
    }
    #[test]
    fn native_anthropic_nonstream_usage_cache_split_and_terminal_gate() {
        let mut e = NativeEncoder::new("claude", "req", false, &Limits::default());
        e.consume(&Event::Start("upstream".into())).unwrap();
        e.consume(&Event::Block {
            index: 0,
            kind: BlockKind::Text,
        })
        .unwrap();
        e.consume(&Event::Delta {
            index: 0,
            text: "hello".into(),
        })
        .unwrap();
        e.consume(&Event::EndBlock(0)).unwrap();
        assert!(e.terminal().is_err());
        finish(&mut e, FinishReason::Stop);
        let packets = e.terminal().unwrap();
        let v: Value = serde_json::from_slice(&packets[0]).unwrap();
        assert_eq!(v["content"][0]["text"], "hello");
        assert_eq!(v["usage"]["input_tokens"], 12);
        assert_eq!(v["usage"]["cache_read_input_tokens"], 5);
        assert_eq!(v["stop_reason"], "end_turn");
        assert!(e.terminal().is_err());
    }
    #[test]
    fn native_anthropic_sse_starts_with_observed_usage_and_settlement_gates_stop() {
        let mut e = NativeEncoder::new("claude", "req", true, &Limits::default());
        assert!(
            e.consume(&Event::Start("upstream".into()))
                .unwrap()
                .is_empty()
        );
        assert!(
            e.consume(&Event::Block {
                index: 0,
                kind: BlockKind::Text
            })
            .unwrap()
            .is_empty()
        );
        let packets = e.consume(&Event::Usage(usage())).unwrap();
        assert_eq!(packets.len(), 2);
        let first = String::from_utf8(packets[0].clone()).unwrap();
        assert!(first.starts_with("event: message_start\n"));
        assert!(first.contains("\"input_tokens\":12"));
        e.consume(&Event::Delta {
            index: 0,
            text: "hi".into(),
        })
        .unwrap();
        e.consume(&Event::EndBlock(0)).unwrap();
        finish(&mut e, FinishReason::Stop);
        let packets = e.terminal().unwrap();
        assert!(
            String::from_utf8(packets[0].clone())
                .unwrap()
                .starts_with("event: message_delta\n")
        );
        assert!(
            String::from_utf8(packets[1].clone())
                .unwrap()
                .starts_with("event: message_stop\n")
        );
    }
    #[test]
    fn native_anthropic_tool_and_signature_output_are_preserved() {
        let mut e = NativeEncoder::new("claude", "req", false, &Limits::default());
        e.consume(&Event::Start("up".into())).unwrap();
        e.consume(&Event::Block {
            index: 0,
            kind: BlockKind::Thinking,
        })
        .unwrap();
        e.consume(&Event::Delta {
            index: 0,
            text: "thought".into(),
        })
        .unwrap();
        e.consume(&Event::Signature {
            index: 0,
            provider: UpstreamProtocol::Anthropic,
            value: "sig".into(),
        })
        .unwrap();
        e.consume(&Event::EndBlock(0)).unwrap();
        e.consume(&Event::Block {
            index: 1,
            kind: BlockKind::Tool {
                id: "call_1".into(),
                name: "lookup".into(),
                responses: None,
            },
        })
        .unwrap();
        e.consume(&Event::Delta {
            index: 1,
            text: "{\"q\":\"x\"}".into(),
        })
        .unwrap();
        e.consume(&Event::EndBlock(1)).unwrap();
        finish(&mut e, FinishReason::ToolCalls);
        let v: Value = serde_json::from_slice(&e.terminal().unwrap()[0]).unwrap();
        assert_eq!(v["content"][0]["signature"], "sig");
        assert_eq!(v["content"][1]["input"]["q"], "x");
        assert_eq!(v["stop_reason"], "tool_use");
    }
    #[test]
    fn native_anthropic_stop_sequence_roundtrip_and_invalid_inputs() {
        let parsed = parse(
            &request(json!({"stop_sequences":["END", "STOP"]})),
            &Limits::default(),
        )
        .unwrap();
        assert_eq!(parsed.stop, ["END", "STOP"]);
        let upstream = parsed
            .upstream_to(UpstreamProtocol::Anthropic, "claude")
            .unwrap();
        assert_eq!(upstream["stop_sequences"], json!(["END", "STOP"]));
        for invalid in [
            json!([]),
            json!([""]),
            json!(["a", "b", "c", "d", "e"]),
            json!([1]),
            json!("END"),
            json!(["x".repeat(1025)]),
        ] {
            assert!(
                parse(
                    &request(json!({"stop_sequences":invalid})),
                    &Limits::default()
                )
                .is_err()
            );
        }
        for stream in [false, true] {
            let mut e = NativeEncoder::new("claude", "req", stream, &Limits::default());
            e.consume(&Event::Start("up".into())).unwrap();
            e.consume(&Event::Usage(usage())).unwrap();
            e.consume(&Event::StopSequence("END".into())).unwrap();
            finish(&mut e, FinishReason::Stop);
            let packets = e.terminal().unwrap();
            let wire = String::from_utf8(packets[0].clone()).unwrap();
            assert!(wire.contains("\"stop_reason\":\"stop_sequence\""));
            assert!(wire.contains("\"stop_sequence\":\"END\""));
        }
    }
    #[test]
    fn native_anthropic_invalid_stop_sequence_receipts_fail() {
        for invalid in [String::new(), "x".repeat(1025)] {
            let mut e = NativeEncoder::new("claude", "req", false, &Limits::default());
            e.consume(&Event::Start("up".into())).unwrap();
            assert!(e.consume(&Event::StopSequence(invalid)).is_err());
        }
        let mut e = NativeEncoder::new("claude", "req", false, &Limits::default());
        e.consume(&Event::Start("up".into())).unwrap();
        e.consume(&Event::StopSequence("END".into())).unwrap();
        assert!(e.consume(&Event::StopSequence("END".into())).is_err());
        assert!(e.consume(&Event::Finish(FinishReason::Length)).is_err());
        let mut e = NativeEncoder::new("claude", "req", false, &Limits::default());
        e.consume(&Event::Start("up".into())).unwrap();
        e.consume(&Event::Finish(FinishReason::Stop)).unwrap();
        assert!(e.consume(&Event::StopSequence("END".into())).is_err());
    }
    #[test]
    fn native_anthropic_output_bounds_and_invalid_tool_json_fail() {
        let limits = Limits {
            output_bytes: 200,
            ..Limits::default()
        };
        let mut e = NativeEncoder::new("claude", "req", false, &limits);
        e.consume(&Event::Start("up".into())).unwrap();
        e.consume(&Event::Block {
            index: 0,
            kind: BlockKind::Text,
        })
        .unwrap();
        assert!(
            e.consume(&Event::Delta {
                index: 0,
                text: "x".repeat(201)
            })
            .is_err()
        );
        let mut e = NativeEncoder::new("claude", "req", false, &Limits::default());
        e.consume(&Event::Start("up".into())).unwrap();
        e.consume(&Event::Block {
            index: 0,
            kind: BlockKind::Tool {
                id: "a".into(),
                name: "f".into(),
                responses: None,
            },
        })
        .unwrap();
        e.consume(&Event::Delta {
            index: 0,
            text: "{\"x\":1,\"x\":2}".into(),
        })
        .unwrap();
        assert!(e.consume(&Event::EndBlock(0)).is_err());
    }
    #[test]
    fn native_anthropic_unknown_usage_unsigned_thinking_and_foreign_signatures_fail() {
        let mut e = NativeEncoder::new("claude", "req", false, &Limits::default());
        e.consume(&Event::Start("up".into())).unwrap();
        e.consume(&Event::Finish(FinishReason::Stop)).unwrap();
        assert!(e.consume(&Event::Done).is_err());
        let mut e = NativeEncoder::new("claude", "req", false, &Limits::default());
        e.consume(&Event::Start("up".into())).unwrap();
        e.consume(&Event::Block {
            index: 0,
            kind: BlockKind::Thinking,
        })
        .unwrap();
        assert!(e.consume(&Event::EndBlock(0)).is_err());
        assert!(
            e.consume(&Event::Signature {
                index: 0,
                provider: UpstreamProtocol::Gemini,
                value: "sig".into()
            })
            .is_err()
        );
    }
}

#[cfg(test)]
mod generic_creation_tests {
    use super::*;
    use crate::routing::CacheCreationMode;

    #[test]
    fn native_generic_usage_subtracts_effective_creation_but_emits_reported_total() {
        for stream in [false, true] {
            let mut encoder = NativeEncoder::new("claude", "generic", stream, &Limits::default());
            encoder.usage = Usage {
                input_tokens: Some(37),
                uncached_input_tokens: Some(10),
                output_tokens: Some(1),
                cached_input_tokens: Some(20),
                cache_creation_input_tokens: Some(2),
                cache_creation_details: Some(super::super::CacheCreationDetails {
                    ephemeral_5m_input_tokens: Some(3),
                    ephemeral_1h_input_tokens: Some(4),
                }),
                cache_creation_mode: Some(CacheCreationMode::GenericRemainderV1),
                ..Usage::default()
            };
            let wire = encoder.native_usage().unwrap();
            assert_eq!(wire["input_tokens"], 10);
            assert_eq!(wire["cache_creation_input_tokens"], 2);
            assert_eq!(wire["cache_creation"]["ephemeral_5m_input_tokens"], 3);
            assert_eq!(wire["cache_creation"]["ephemeral_1h_input_tokens"], 4);
            assert!(wire.get("cache_creation_mode").is_none());
            assert!(wire.get("uncached_input_tokens").is_none());
        }
    }

    #[test]
    fn native_generic_does_not_fill_unknown_ttls_or_missing_aggregate() {
        let mut encoder = NativeEncoder::new("claude", "generic", false, &Limits::default());
        encoder.usage = Usage {
            input_tokens: Some(40),
            uncached_input_tokens: Some(10),
            output_tokens: Some(1),
            cached_input_tokens: Some(20),
            cache_creation_input_tokens: Some(10),
            cache_creation_mode: Some(CacheCreationMode::GenericRemainderV1),
            ..Usage::default()
        };
        let wire = encoder.native_usage().unwrap();
        assert_eq!(wire["input_tokens"], 10);
        assert!(wire.get("cache_creation").is_none());
        encoder.usage.cache_creation_input_tokens = None;
        encoder.usage.input_tokens = None;
        encoder.usage.cache_creation_details = Some(super::super::CacheCreationDetails {
            ephemeral_5m_input_tokens: Some(0),
            ephemeral_1h_input_tokens: Some(0),
        });
        let wire = encoder.native_usage().unwrap();
        assert_eq!(wire["input_tokens"], 10);
        assert!(wire.get("cache_creation_input_tokens").is_none());
        assert_eq!(wire["cache_creation"]["ephemeral_5m_input_tokens"], 0);
        assert_eq!(wire["cache_creation"]["ephemeral_1h_input_tokens"], 0);
        encoder.usage.cache_creation_mode = None;
        encoder.usage.uncached_input_tokens = None;
        encoder.usage.input_tokens = Some(40);
        assert!(encoder.native_usage().is_err());
    }

    #[test]
    fn native_generic_unknown_optional_counters_are_omitted_but_reported_zero_is_kept() {
        for stream in [false, true] {
            for counter in [None, Some(0)] {
                let mut encoder =
                    NativeEncoder::new("claude", "generic", stream, &Limits::default());
                encoder.usage = Usage {
                    uncached_input_tokens: Some(10),
                    output_tokens: Some(1),
                    cached_input_tokens: counter,
                    cache_creation_input_tokens: counter,
                    cache_creation_mode: Some(CacheCreationMode::GenericRemainderV1),
                    ..Usage::default()
                };
                let wire = encoder.native_usage().unwrap();
                let mut expected = json!({"input_tokens":10,"output_tokens":1});
                if let Some(value) = counter {
                    expected["cache_read_input_tokens"] = json!(value);
                    expected["cache_creation_input_tokens"] = json!(value);
                }
                assert_eq!(wire, expected);
                assert_eq!(encoder.usage.input_tokens, None);
                assert_eq!(encoder.usage.cache_creation_input_tokens, counter);
            }
        }
    }

    #[test]
    fn native_generic_requires_real_input_and_output_not_a_derived_input_guess() {
        let mut encoder = NativeEncoder::new("claude", "generic", false, &Limits::default());
        encoder.usage = Usage {
            input_tokens: Some(40),
            output_tokens: Some(1),
            cached_input_tokens: Some(20),
            cache_creation_input_tokens: Some(10),
            cache_creation_mode: Some(CacheCreationMode::GenericRemainderV1),
            ..Usage::default()
        };
        assert!(encoder.native_usage().is_err());
        encoder.usage.uncached_input_tokens = Some(10);
        encoder.usage.output_tokens = None;
        assert!(encoder.native_usage().is_err());
        encoder.usage.output_tokens = Some(1);
        assert!(encoder.native_usage().is_ok());
    }
}
