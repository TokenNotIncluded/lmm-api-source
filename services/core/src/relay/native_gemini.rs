//! Native Gemini text/image/function adapter. Routing and settlement remain host-owned.
//! Wire reference: googleapis/python-genai ddd7d821497afe97a392e599ccffd5dd5011e44c
//! (Apache-2.0); independently implemented, no upstream source copied.
use super::request::BodyTier;
use super::unique_json;
#[cfg(test)]
use super::{BlockKind, Event, FinishReason, Usage};
use super::{ClientProtocol, Limits, RelayError, Request, UpstreamProtocol};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

fn keys<'a>(v: &'a Value, allowed: &[&str]) -> Result<&'a Map<String, Value>, RelayError> {
    let o = v
        .as_object()
        .ok_or(RelayError::Invalid("expected Gemini object"))?;
    if o.keys().any(|k| !allowed.contains(&k.as_str())) {
        return Err(RelayError::Unsupported("unsupported Gemini field"));
    }
    Ok(o)
}
fn array(v: &Value) -> Result<&Vec<Value>, RelayError> {
    v.as_array()
        .ok_or(RelayError::Invalid("expected Gemini array"))
}
fn string(v: &Value) -> Result<&str, RelayError> {
    v.as_str()
        .ok_or(RelayError::Invalid("expected Gemini string"))
}
fn schema(v: &Value) -> Result<Value, RelayError> {
    // const / oneOf / $ref / type arrays cannot be expressed by typed Schema.
    // Keep them as JSON Schema instead of rejecting the declaration.
    if super::gemini_schema::inbound_json_schema_fallback(v) {
        if !v.is_object() {
            return Err(RelayError::Invalid("expected Gemini object"));
        }
        return Ok(super::gemini_schema::rewrite_gemini_types(v));
    }
    keys(v, super::gemini_schema::INBOUND_TYPED_FIELDS)?;
    let mut out = v.clone();
    if let Some(t) = v.get("type") {
        let t = match string(t)? {
            "OBJECT" => "object",
            "ARRAY" => "array",
            "STRING" => "string",
            "NUMBER" => "number",
            "INTEGER" => "integer",
            "BOOLEAN" => "boolean",
            _ => return Err(RelayError::Unsupported("unsupported Gemini schema type")),
        };
        out["type"] = json!(t);
    }
    if let Some(p) = v.get("properties") {
        let p = p
            .as_object()
            .ok_or(RelayError::Invalid("invalid Gemini properties"))?;
        let mut converted = Map::new();
        for (k, v) in p {
            converted.insert(k.clone(), schema(v)?);
        }
        out["properties"] = Value::Object(converted);
    }
    if let Some(i) = v.get("items") {
        out["items"] = schema(i)?;
    }
    // Gemini's typed Schema only accepts string enums. Numeric and boolean
    // values are removed here; a schema that also has JSON Schema keywords
    // took the fallback above and still carries those enum values.
    if v.get("enum")
        .is_some_and(|value| !super::gemini_schema::is_string_enum(value))
    {
        out.as_object_mut()
            .ok_or(RelayError::Invalid("expected Gemini object"))?
            .remove("enum");
    }
    Ok(out)
}

pub(crate) fn parse(
    model: &str,
    stream: bool,
    body: &[u8],
    limits: &Limits,
) -> Result<Request, RelayError> {
    limits.validate()?;
    if body.len() > limits.request_bytes {
        return Err(RelayError::Limit("request body"));
    }
    let normalized = super::request_wire::normalize(ClientProtocol::Gemini, body)
        .map_err(|_| RelayError::Invalid("invalid or ambiguous Gemini JSON"))?;
    let body = normalized.as_ref();
    let mut v = unique_json::parse(body)
        .map_err(|_| RelayError::Invalid("invalid or ambiguous Gemini JSON"))?;
    let object = v
        .as_object_mut()
        .ok_or(RelayError::Invalid("expected Gemini object"))?;
    // Some Gemini-compatible clients repeat the model from the decoded URL.
    // The path alone selects the route and price. The documented models/
    // resource-name prefix is not a different model or a routing alias.
    let redundant_model = object.remove("model");
    if let Some(body_model) = redundant_model.as_ref() {
        let body_model = string(body_model)?;
        if body_model.is_empty()
            || body_model.len() > 256
            || (body_model != model && body_model.strip_prefix("models/") != Some(model))
        {
            return Err(RelayError::Invalid(
                "Gemini body model must match URL model",
            ));
        }
    }
    let tier = BodyTier::take(object);
    keys(
        &v,
        &[
            "contents",
            "systemInstruction",
            "tools",
            "toolConfig",
            "generationConfig",
            "continuationToken",
            "cacheControl",
        ],
    )?;
    // Gemini v1beta RequestCacheControl: OFF disables writes, not reads.
    // Absence preserves the platform default; do not infer a cache-write count.
    let cache_write_disabled = if let Some(control) = v.get("cacheControl") {
        keys(control, &["mode"])?;
        if control.get("mode").and_then(Value::as_str) != Some("OFF") {
            return Err(RelayError::Invalid("invalid Gemini cacheControl mode"));
        }
        true
    } else {
        false
    };
    let mut messages = Vec::new();
    if let Some(s) = v.get("systemInstruction") {
        keys(s, &["parts", "role"])?;
        if s.get("role").is_some_and(|r| r != "system") {
            return Err(RelayError::Unsupported(
                "unsupported system instruction role",
            ));
        }
        let mut content = Vec::new();
        for p in array(&s["parts"])? {
            keys(p, &["text"])?;
            content.push(json!({"type":"text","text":string(&p["text"])?}));
        }
        if content.is_empty() {
            return Err(RelayError::Invalid("empty system instruction"));
        }
        messages.push(json!({"role":"system","content":content}));
    }
    let mut calls: BTreeMap<String, (String, bool)> = BTreeMap::new();
    for c in array(&v["contents"])? {
        keys(c, &["role", "parts"])?;
        let role = match c.get("role").map(string).transpose()?.unwrap_or("user") {
            "user" => "user",
            "model" => "assistant",
            _ => return Err(RelayError::Invalid("invalid Gemini role")),
        };
        let parts = array(&c["parts"])?;
        if parts.is_empty() {
            return Err(RelayError::Invalid("empty Gemini content"));
        }
        for p in parts {
            keys(
                p,
                &[
                    "text",
                    "thought",
                    "thoughtSignature",
                    "functionCall",
                    "functionResponse",
                    "inlineData",
                ],
            )?;
            let count = ["text", "functionCall", "functionResponse", "inlineData"]
                .iter()
                .filter(|k| p.get(**k).is_some())
                .count();
            if count != 1 {
                return Err(RelayError::Invalid(
                    "Gemini part must have exactly one payload",
                ));
            }
            let thought = p
                .get("thought")
                .map(|t| {
                    t.as_bool()
                        .ok_or(RelayError::Invalid("invalid thought flag"))
                })
                .transpose()?
                .unwrap_or(false);
            let sig = p.get("thoughtSignature").map(string).transpose()?;
            if sig.is_some_and(str::is_empty) {
                return Err(RelayError::Invalid("empty thought signature"));
            }
            if let Some(text) = p.get("text") {
                let text = string(text)?;
                if thought {
                    if role != "assistant" || sig.is_none() {
                        return Err(RelayError::Unsupported(
                            "thought history requires model role and original signature",
                        ));
                    }
                    messages.push(json!({"role":role,"reasoning_content":text,"provider_metadata":{"protocol":"gemini","signature":sig},"content":null}));
                } else {
                    if sig.is_some() {
                        return Err(RelayError::Unsupported(
                            "signed ordinary text history cannot be represented",
                        ));
                    }
                    messages.push(json!({"role":role,"content":text}));
                }
            } else if let Some(image) = p.get("inlineData") {
                if role != "user" || thought || sig.is_some() {
                    return Err(RelayError::Unsupported(
                        "image input requires unsigned user content",
                    ));
                }
                let image = super::ImageInput::gemini_inline(image)?;
                messages.push(json!({"role":role,"content":[image.wire(UpstreamProtocol::Chat)?]}));
            } else if let Some(f) = p.get("functionCall") {
                if role != "assistant" || thought {
                    return Err(RelayError::Invalid("function call requires model role"));
                }
                keys(f, &["id", "name", "args"])?;
                let name = string(&f["name"])?;
                let id = f
                    .get("id")
                    .map(string)
                    .transpose()?
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("gemini_call_{}", calls.len()));
                if calls.insert(id.clone(), (name.to_owned(), false)).is_some() {
                    return Err(RelayError::Invalid("duplicate function call ID"));
                }
                if !f["args"].is_object() {
                    return Err(RelayError::Invalid("function arguments must be object"));
                }
                let mut call = json!({"id":id,"type":"function","function":{"name":name,"arguments":f["args"].to_string()}});
                if let Some(sig) = sig {
                    call["provider_metadata"] = json!({"protocol":"gemini","signature":sig});
                }
                messages.push(json!({"role":role,"content":null,"tool_calls":[call]}));
            } else {
                if role != "user" || thought || sig.is_some() {
                    return Err(RelayError::Invalid("invalid function response part"));
                }
                let f = &p["functionResponse"];
                keys(f, &["id", "name", "response"])?;
                let name = string(&f["name"])?;
                if !f["response"].is_object() {
                    return Err(RelayError::Invalid("function response must be object"));
                }
                let id = if let Some(id) = f.get("id") {
                    string(id)?.to_owned()
                } else {
                    let matches: Vec<_> = calls
                        .iter()
                        .filter(|(_, (n, used))| n == name && !used)
                        .map(|(id, _)| id.clone())
                        .collect();
                    if matches.len() != 1 {
                        return Err(RelayError::Invalid("ambiguous or orphan function response"));
                    }
                    matches[0].clone()
                };
                let entry = calls
                    .get_mut(&id)
                    .ok_or(RelayError::Invalid("orphan function response"))?;
                if entry.0 != name || entry.1 {
                    return Err(RelayError::Invalid(
                        "mismatched or duplicate function response",
                    ));
                }
                entry.1 = true;
                messages.push(
                    json!({"role":"tool","tool_call_id":id,"content":f["response"].to_string()}),
                );
            }
        }
    }
    if messages.len() > 1024 {
        return Err(RelayError::Limit("message count"));
    }
    let mut canonical = json!({"model":model,"stream":stream,"messages":messages});
    let mut thinking = None;
    if let Some(g) = v.get("generationConfig") {
        keys(
            g,
            &[
                "maxOutputTokens",
                "temperature",
                "topP",
                "stopSequences",
                "candidateCount",
                "thinkingConfig",
            ],
        )?;
        thinking = g.get("thinkingConfig").map(thinking_config).transpose()?;
        for (native, chat) in [
            ("maxOutputTokens", "max_tokens"),
            ("temperature", "temperature"),
            ("topP", "top_p"),
            ("stopSequences", "stop"),
            ("candidateCount", "n"),
        ] {
            if let Some(value) = g.get(native) {
                if value.is_null() {
                    return Err(RelayError::Invalid("null generation option"));
                }
                canonical[chat] = value.clone();
            }
        }
    }
    let mut tools = Vec::new();
    let mut google_search = false;
    if let Some(ts) = v.get("tools") {
        for t in array(ts)? {
            if t.get("googleSearch").is_some() {
                keys(t, &["googleSearch"])?;
                keys(&t["googleSearch"], &[])?;
                if google_search || array(ts)?.len() != 1 {
                    return Err(RelayError::Unsupported("mixed Gemini Google Search tools"));
                }
                google_search = true;
                continue;
            }
            keys(t, &["functionDeclarations"])?;
            for f in array(&t["functionDeclarations"])? {
                keys(
                    f,
                    &["name", "description", "parameters", "parametersJsonSchema"],
                )?;
                if f.get("parameters").is_some() && f.get("parametersJsonSchema").is_some() {
                    return Err(RelayError::Invalid("conflicting function schemas"));
                }
                let mut function = json!({"name":string(&f["name"])?});
                if let Some(d) = f.get("description") {
                    function["description"] = json!(string(d)?);
                }
                if let Some(p) = f.get("parametersJsonSchema") {
                    function["parameters"] = p.clone();
                }
                if let Some(p) = f.get("parameters") {
                    function["parameters"] = schema(p)?;
                }
                tools.push(json!({"type":"function","function":function}));
            }
        }
    }
    canonical["tools"] = json!(tools);
    if google_search && (v.get("toolConfig").is_some() || v.get("continuationToken").is_some()) {
        return Err(RelayError::Unsupported(
            "Google Search tool configuration or continuation",
        ));
    }
    if let Some(t) = v.get("toolConfig") {
        keys(t, &["functionCallingConfig"])?;
        let f = &t["functionCallingConfig"];
        keys(f, &["mode", "allowedFunctionNames"])?;
        let mode = f.get("mode").map(string).transpose()?.unwrap_or("AUTO");
        canonical["tool_choice"] = match mode {
            "AUTO" => json!("auto"),
            "NONE" => json!("none"),
            "ANY" => json!("required"),
            _ => return Err(RelayError::Unsupported("unsupported function calling mode")),
        };
        if let Some(names) = f.get("allowedFunctionNames") {
            let names = array(names)?;
            if mode != "ANY" || names.len() != 1 {
                return Err(RelayError::Unsupported(
                    "only a single named function choice is supported",
                ));
            }
            canonical["tool_choice"] =
                json!({"type":"function","function":{"name":string(&names[0])?}});
        }
    }
    let bytes = serde_json::to_vec(&canonical)
        .map_err(|_| RelayError::Invalid("Gemini conversion failed"))?;
    let mut request = Request::parse(ClientProtocol::Chat, &bytes, limits)?;
    // The temporary Chat envelope only admits and bounds the input. Gemini's
    // thought:true wire content is a summary, not raw Chat reasoning_content.
    for block in request
        .messages
        .iter_mut()
        .flat_map(|message| &mut message.content)
    {
        if let super::InputBlock::Thinking { text, signature } = block {
            *block = super::InputBlock::ReasoningSummary {
                text: std::mem::take(text),
                signature: signature.take(),
            };
        }
    }
    request.client = ClientProtocol::Gemini;
    request.ignored_gemini_body_model = redundant_model.is_some();
    request.gemini_thinking_config = thinking;
    request.gemini_cache_write_disabled = cache_write_disabled;
    request.set_body_tier(tier);
    request.google_search = google_search;
    request.continuation_token = continuation_token(v.get("continuationToken"), limits)?;
    if let Some(captured) = super::schema_order::gemini_schemas(body) {
        request.assign_ordered_schemas(&captured);
    }
    Ok(request)
}
fn thinking_config(value: &Value) -> Result<Value, RelayError> {
    let mut config = keys(
        value,
        &["includeThoughts", "thinkingBudget", "thinkingLevel"],
    )?
    .clone();
    if config
        .get("includeThoughts")
        .is_some_and(|v| !v.is_boolean())
        || config.get("thinkingBudget").is_some_and(|v| {
            v.as_i64()
                .is_none_or(|n| n < -1 || i32::try_from(n).is_err())
        })
    {
        return Err(RelayError::Invalid("invalid Gemini thinkingConfig"));
    }
    if let Some(level) = config.get_mut("thinkingLevel") {
        let canonical = level
            .as_str()
            .ok_or(RelayError::Invalid("invalid Gemini thinkingLevel"))?
            .to_ascii_uppercase();
        if !matches!(
            canonical.as_str(),
            "THINKING_LEVEL_UNSPECIFIED" | "MINIMAL" | "LOW" | "MEDIUM" | "HIGH" | "XHIGH"
        ) {
            return Err(RelayError::Invalid("invalid Gemini thinkingLevel"));
        }
        *level = Value::String(canonical);
    }
    Ok(Value::Object(config))
}

fn continuation_token(v: Option<&Value>, limits: &Limits) -> Result<Option<String>, RelayError> {
    let Some(v) = v.filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let token = string(v)?;
    if token.is_empty() {
        return Ok(None);
    }
    if token.len() > limits.event_bytes || token.chars().any(char::is_control) {
        return Err(RelayError::Invalid("invalid Gemini continuation token"));
    }
    Ok(Some(token.to_owned()))
}

#[cfg(test)]
struct Block {
    kind: BlockKind,
    text: String,
    signature: Option<String>,
    ended: bool,
}
#[cfg(test)]
pub(crate) struct NativeEncoder {
    model: String,
    id: String,
    stream: bool,
    limits: Limits,
    blocks: Vec<Block>,
    usage: Usage,
    grounding_metadata: Option<Value>,
    finish: Option<FinishReason>,
    continuation_token: Option<String>,
    started: bool,
    done: bool,
    emitted: bool,
    bytes: usize,
    wire_bytes: usize,
}
#[cfg(test)]
impl NativeEncoder {
    pub(crate) fn new(model: &str, request_id: &str, stream: bool, limits: &Limits) -> Self {
        Self {
            model: model.into(),
            id: request_id.into(),
            stream,
            limits: limits.clone(),
            blocks: Vec::new(),
            usage: Usage::default(),
            grounding_metadata: None,
            finish: None,
            continuation_token: None,
            started: false,
            done: false,
            emitted: false,
            bytes: 0,
            wire_bytes: 0,
        }
    }
    fn account(&mut self, n: usize) -> Result<(), RelayError> {
        self.bytes = self
            .bytes
            .checked_add(n)
            .ok_or(RelayError::Limit("Gemini output"))?;
        if self.bytes > self.limits.output_bytes {
            return Err(RelayError::Limit("Gemini output"));
        }
        Ok(())
    }
    fn packet(&mut self, value: &Value) -> Result<Vec<u8>, RelayError> {
        let data = serde_json::to_vec(value)
            .map_err(|_| RelayError::Protocol("Gemini encoding failed"))?;
        self.wire_bytes = self
            .wire_bytes
            .checked_add(data.len().saturating_add(8))
            .ok_or(RelayError::Limit("encoded Gemini output"))?;
        if self.wire_bytes
            > self
                .limits
                .output_bytes
                .saturating_mul(8)
                .saturating_add(self.limits.max_blocks.saturating_mul(4096))
        {
            return Err(RelayError::Limit("encoded Gemini output"));
        }
        if self.stream {
            let mut packet = b"data: ".to_vec();
            packet.extend(data);
            packet.extend_from_slice(b"\n\n");
            Ok(packet)
        } else {
            Ok(data)
        }
    }
    fn part(b: &Block) -> Result<Value, RelayError> {
        let mut p = match &b.kind {
            BlockKind::Text => json!({"text":b.text}),
            BlockKind::ReasoningSummary => json!({"text":b.text,"thought":true}),
            BlockKind::Thinking => {
                return Err(RelayError::Unsupported(
                    "raw thinking cannot become a Gemini summary",
                ));
            }
            BlockKind::Tool { id, name, .. } => {
                let args = unique_json::parse(b.text.as_bytes())
                    .map_err(|_| RelayError::Protocol("incomplete function arguments"))?;
                if !args.is_object() {
                    return Err(RelayError::Protocol("function arguments must be object"));
                }
                json!({"functionCall":{"id":id,"name":name,"args":args}})
            }
            BlockKind::Refusal => return Err(RelayError::Unsupported("Gemini refusal text")),
        };
        if let Some(s) = &b.signature {
            p["thoughtSignature"] = json!(s);
        }
        Ok(p)
    }
    pub(crate) fn consume(&mut self, event: &Event) -> Result<Vec<Vec<u8>>, RelayError> {
        if self.done {
            return Err(RelayError::Protocol("event after Gemini completion"));
        }
        let mut output_part = None;
        match event {
            Event::Start(_) if !self.started => self.started = true,
            Event::Start(_) => return Err(RelayError::Protocol("duplicate Gemini start")),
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
                if !self.started || self.finish.is_some() || *index != self.blocks.len() {
                    return Err(RelayError::Protocol("invalid Gemini block order"));
                }
                if self.blocks.len() >= self.limits.max_blocks {
                    return Err(RelayError::Limit("Gemini blocks"));
                }
                if matches!(kind, BlockKind::Refusal) {
                    return Err(RelayError::Unsupported("Gemini has no refusal text part"));
                }
                if matches!(kind, BlockKind::Thinking) {
                    return Err(RelayError::Unsupported(
                        "raw thinking cannot become a Gemini summary",
                    ));
                }
                if let BlockKind::Tool { id, name, .. } = kind {
                    self.account(id.len().saturating_add(name.len()))?;
                }
                self.blocks.push(Block {
                    kind: kind.clone(),
                    text: String::new(),
                    signature: None,
                    ended: false,
                });
            }
            Event::Delta { index, text } => {
                self.account(text.len())?;
                let b = self
                    .blocks
                    .get_mut(*index)
                    .ok_or(RelayError::Protocol("unknown Gemini block"))?;
                if b.ended || self.finish.is_some() {
                    return Err(RelayError::Protocol("delta after Gemini block end"));
                }
                if matches!(b.kind, BlockKind::Tool { .. })
                    && b.text.len().saturating_add(text.len()) > self.limits.tool_argument_bytes
                {
                    return Err(RelayError::Limit("tool arguments"));
                }
                b.text.push_str(text);
                if self.stream && matches!(b.kind, BlockKind::Text) && !text.is_empty() {
                    output_part = Some(json!({"text":text}));
                }
            }
            Event::Signature {
                index,
                provider,
                value,
            } => {
                if *provider != UpstreamProtocol::Gemini {
                    return Err(RelayError::Unsupported(
                        "foreign signature cannot be emitted as Gemini",
                    ));
                }
                self.account(value.len())?;
                let b = self
                    .blocks
                    .get_mut(*index)
                    .ok_or(RelayError::Protocol("unknown signed Gemini block"))?;
                if b.ended || b.signature.is_some() || value.is_empty() {
                    return Err(RelayError::Protocol("invalid Gemini signature"));
                }
                if self.stream && matches!(b.kind, BlockKind::Text) {
                    return Err(RelayError::Unsupported(
                        "streaming ordinary text signatures cannot be preserved",
                    ));
                }
                b.signature = Some(value.clone());
            }
            Event::ResponsesToolSnapshot { .. } => {
                return Err(RelayError::Unsupported("Responses-native output tool"));
            }
            Event::EndBlock(index) => {
                let b = self
                    .blocks
                    .get_mut(*index)
                    .ok_or(RelayError::Protocol("unknown Gemini block"))?;
                if b.ended {
                    return Err(RelayError::Protocol("duplicate Gemini block end"));
                }
                b.ended = true;
                // Tool arguments and thinking wait for the complete signed Part;
                // ordinary text is emitted immediately by the Delta branch.
                if self.stream && !matches!(b.kind, BlockKind::Text) {
                    output_part = Some(Self::part(b)?);
                }
            }
            // This legacy test-only writer does not own native projection evidence.
            Event::AnthropicInputTokens(_) => {}
            Event::Usage(u) => {
                if !self.started {
                    return Err(RelayError::Protocol("usage before Gemini start"));
                }
                self.usage.merge(u.clone())?;
            }
            Event::Images(_) => {
                return Err(RelayError::Unsupported(
                    "Chat image output requires a Chat client",
                ));
            }
            Event::GroundingMetadata(metadata) => {
                let bytes = serde_json::to_vec(metadata)
                    .map_err(|_| RelayError::Protocol("invalid grounding metadata"))?;
                if bytes.len() > self.limits.event_bytes {
                    return Err(RelayError::Limit("grounding metadata"));
                }
                self.grounding_metadata = Some(metadata.clone());
            }
            Event::StopSequence(sequence) => {
                if !self.started
                    || self.finish.is_some()
                    || sequence.is_empty()
                    || sequence.len() > 1024
                {
                    return Err(RelayError::Protocol("invalid stop sequence receipt"));
                }
                // Gemini reports STOP for a matched sequence; its native
                // response does not expose Anthropic's stop_sequence field.
                self.account(sequence.len())?;
            }
            Event::ContinuationToken(token) => {
                if !self.started
                    || token.is_empty()
                    || token.len() > self.limits.event_bytes
                    || token.chars().any(char::is_control)
                {
                    return Err(RelayError::Protocol("invalid Gemini continuation token"));
                }
                match &self.continuation_token {
                    Some(existing) if existing != token => {
                        return Err(RelayError::Protocol(
                            "conflicting Gemini continuation token",
                        ));
                    }
                    Some(_) => {}
                    None => {
                        self.account(token.len())?;
                        self.continuation_token = Some(token.clone());
                    }
                }
            }
            Event::Finish(r) => {
                if !self.started || self.finish.is_some() {
                    return Err(RelayError::Protocol("invalid Gemini finish"));
                }
                self.finish = Some(*r);
            }
            Event::Done => {
                if !self.started || self.finish.is_none() || self.blocks.iter().any(|b| !b.ended) {
                    return Err(RelayError::Truncated);
                }
                self.done = true;
            }
        }
        if let Some(part) = output_part {
            let value = json!({"responseId":self.id,"modelVersion":self.model,"candidates":[{"index":0,"content":{"role":"model","parts":[part]}}]});
            return Ok(vec![self.packet(&value)?]);
        }
        Ok(Vec::new())
    }
    pub(crate) fn terminal(&mut self) -> Result<Vec<Vec<u8>>, RelayError> {
        if !self.done || self.emitted {
            return Err(RelayError::Truncated);
        }
        let finish = self.finish.ok_or(RelayError::Truncated)?;
        if finish == FinishReason::ToolCalls
            && !self
                .blocks
                .iter()
                .any(|b| matches!(b.kind, BlockKind::Tool { .. }))
        {
            return Err(RelayError::Protocol("tool finish without tools"));
        }
        let mut parts = Vec::new();
        for b in &self.blocks {
            let part = Self::part(b)?;
            if !self.stream {
                parts.push(part);
            }
        }
        self.usage.validate()?;
        if self
            .usage
            .cache_creation_input_tokens
            .is_some_and(|v| v != 0)
            || self.usage.cache_creation_details.is_some_and(|details| {
                details.ephemeral_5m_input_tokens.is_some_and(|v| v != 0)
                    || details.ephemeral_1h_input_tokens.is_some_and(|v| v != 0)
            })
        {
            return Err(RelayError::Unsupported("Gemini cache write usage"));
        }
        let mut usage = Map::new();
        for (key, value) in [
            ("promptTokenCount", self.usage.input_tokens),
            ("cachedContentTokenCount", self.usage.cached_input_tokens),
            ("thoughtsTokenCount", self.usage.reasoning_output_tokens),
            ("toolUsePromptTokenCount", self.usage.tool_use_prompt_tokens),
        ] {
            if let Some(n) = value {
                usage.insert(key.into(), json!(n));
            }
        }
        // Canonical output includes reasoning. Missing reasoning is unknown,
        // never evidence that candidatesTokenCount equals the output total.
        if let (Some(o), Some(r)) = (self.usage.output_tokens, self.usage.reasoning_output_tokens) {
            usage.insert(
                "candidatesTokenCount".into(),
                json!(
                    o.checked_sub(r)
                        .ok_or(RelayError::Protocol("invalid reasoning usage"))?
                ),
            );
        }
        if let (Some(i), Some(o)) = (self.usage.input_tokens, self.usage.output_tokens)
            && (self.usage.google_search_grounded_requests.is_none()
                || self.usage.tool_use_prompt_tokens.is_some())
        {
            usage.insert(
                "totalTokenCount".into(),
                json!(
                    i.checked_add(o)
                        .and_then(|total| total
                            .checked_add(self.usage.tool_use_prompt_tokens.unwrap_or(0)))
                        .ok_or(RelayError::Protocol("usage overflow"))?
                ),
            );
        }
        let finish_reason = match finish {
            FinishReason::Stop | FinishReason::ToolCalls => "STOP",
            FinishReason::Length => "MAX_TOKENS",
            FinishReason::Continuation => "CONTINUATION",
            FinishReason::ContentFilter => "SAFETY",
        };
        let mut candidate = json!({"index":0,"content":{"role":"model","parts":parts},"finishReason":finish_reason});
        if let Some(token) = &self.continuation_token {
            candidate["continuationToken"] = json!(token);
        }
        if let Some(metadata) = &self.grounding_metadata {
            candidate["groundingMetadata"] = metadata.clone();
        }
        let mut response =
            json!({"responseId":self.id,"modelVersion":self.model,"candidates":[candidate]});
        if !usage.is_empty() {
            response["usageMetadata"] = Value::Object(usage);
        }
        let data = self.packet(&response)?;
        self.emitted = true;
        Ok(vec![data])
    }
    pub(crate) fn error_packet(&self, error: &RelayError) -> Result<Vec<u8>, RelayError> {
        let status = match error.status() {
            400 => "INVALID_ARGUMENT",
            401 => "UNAUTHENTICATED",
            402 | 403 => "PERMISSION_DENIED",
            409 => "ABORTED",
            413 | 429 => "RESOURCE_EXHAUSTED",
            499 => "CANCELLED",
            503 => "UNAVAILABLE",
            504 => "DEADLINE_EXCEEDED",
            _ => "INTERNAL",
        };
        let data = serde_json::to_vec(
            &json!({"error":{"code":error.status(),"message":error.to_string(),"status":status}}),
        )
        .map_err(|_| RelayError::Protocol("Gemini error encoding failed"))?;
        if self.stream {
            let mut packet = b"data: ".to_vec();
            packet.extend(data);
            packet.extend_from_slice(b"\n\n");
            Ok(packet)
        } else {
            Ok(data)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAGPIE_MODEL: &str = "gemini-2.5-flash";
    const MAGPIE_DETECT: &[u8] = br#"{"model":"gemini-2.5-flash","contents":[{"role":"user","parts":[{"text":"hi"}]}],"generationConfig":{"maxOutputTokens":16}}"#;

    #[test]
    fn magpie_gemini_probe_uses_path_model_and_strips_redundant_body_model() {
        for stream in [false, true] {
            let mut request =
                parse(MAGPIE_MODEL, stream, MAGPIE_DETECT, &Limits::default()).unwrap();
            assert_eq!(request.model, MAGPIE_MODEL);
            assert_eq!(request.stream, stream);
            assert_eq!(request.explicit_max_output_tokens, Some(16));
            assert!(request.ignored_gemini_body_model);

            let selected = "selected-provider-model";
            let native = request
                .upstream_to(UpstreamProtocol::Gemini, selected)
                .unwrap();
            assert!(native.get("model").is_none());
            assert_eq!(native["contents"][0]["parts"][0]["text"], "hi");
            assert_eq!(native["generationConfig"]["maxOutputTokens"], 16);

            let portable = request
                .upstream_to(UpstreamProtocol::Chat, selected)
                .unwrap();
            assert_eq!(portable["model"], selected);
            assert_eq!(portable["messages"][0]["role"], "user");

            request
                .set_http_passthrough_body(axum::body::Bytes::from_static(MAGPIE_DETECT))
                .unwrap();
            assert_eq!(
                request.original_http_body.as_deref().unwrap(),
                br#"{"contents":[{"role":"user","parts":[{"text":"hi"}]}],"generationConfig":{"maxOutputTokens":16}}"#
            );
        }
    }

    #[test]
    fn magpie_gemini_probe_does_not_relax_model_or_other_field_validation() {
        for value in [
            json!("gemini-2.5-pro"),
            json!("models/gemini-2.5-pro"),
            json!(""),
            json!("x".repeat(257)),
            json!({"name":MAGPIE_MODEL}),
            json!(null),
        ] {
            let mut body: Value = serde_json::from_slice(MAGPIE_DETECT).unwrap();
            body["model"] = value;
            assert!(
                parse(
                    MAGPIE_MODEL,
                    false,
                    &serde_json::to_vec(&body).unwrap(),
                    &Limits::default()
                )
                .is_err()
            );
        }
        for raw in [
            br#"{"model":"gemini-2.5-flash","MODEL":"gemini-2.5-flash","contents":[{"parts":[{"text":"hi"}]}]}"#.as_slice(),
            br#"{"model":"gemini-2.5-flash","safetySettings":[],"contents":[{"parts":[{"text":"hi"}]}]}"#.as_slice(),
        ] {
            assert!(parse(MAGPIE_MODEL, false, raw, &Limits::default()).is_err());
        }
        let canonical = br#"{"contents":[{"parts":[{"text":"hi"}]}]}"#;
        let request = parse(MAGPIE_MODEL, false, canonical, &Limits::default()).unwrap();
        assert!(!request.ignored_gemini_body_model);
    }

    #[test]
    fn native_gemini_preserves_validated_thinking_configuration() {
        let fixture = |thinking| {
            serde_json::to_vec(&json!({
                "systemInstruction":{"parts":[{"text":"Be concise."}]},
                "contents":[{"role":"user","parts":[{"text":"Reply READY."}]}],
                "generationConfig":{"maxOutputTokens":256,"thinkingConfig":thinking}
            }))
            .unwrap()
        };
        let body = fixture(json!({"includeThoughts":true,"thinkingLevel":"high"}));
        let parsed = parse("selected", true, &body, &Limits::default()).unwrap();
        let wire = parsed
            .upstream_body_to(UpstreamProtocol::Gemini, "selected")
            .unwrap();
        let wire: Value = serde_json::from_slice(&wire).unwrap();
        assert_eq!(
            wire["generationConfig"]["thinkingConfig"],
            json!({"includeThoughts":true,"thinkingLevel":"HIGH"})
        );
        assert_eq!(wire["generationConfig"]["maxOutputTokens"], 256);
        assert!(
            parsed
                .upstream_body_to(UpstreamProtocol::Anthropic, "selected")
                .is_err()
        );

        let extension = fixture(json!({"includeThoughts":false,"unrecognized":true}));
        let parsed = parse("selected", false, &extension, &Limits::default()).unwrap();
        let projected = parsed
            .upstream_to(UpstreamProtocol::Gemini, "selected")
            .unwrap();
        assert_eq!(
            projected["generationConfig"]["thinkingConfig"],
            json!({"includeThoughts":false})
        );
        let only_extension = fixture(json!({"unrecognized":true}));
        let parsed = parse("selected", false, &only_extension, &Limits::default()).unwrap();
        assert!(
            parsed
                .upstream_to(UpstreamProtocol::Chat, "selected")
                .is_ok()
        );
        let old = fixture(json!({"includeThoughts":false,"thinkingBudget":-1}));
        assert!(parse("selected", false, &old, &Limits::default()).is_ok());
        for invalid in [
            json!({"includeThoughts":"true"}),
            json!({"thinkingBudget":-2}),
            json!({"thinkingLevel":"unbounded"}),
        ] {
            assert!(parse("selected", false, &fixture(invalid), &Limits::default()).is_err());
        }
    }

    #[test]
    fn native_gemini_cache_write_opt_out_survives_both_wire_modes() {
        let body = json!({
            "contents":[{"parts":[{"text":"synthetic"}]}],
            "cacheControl":{"mode":"OFF"}
        });
        for stream in [false, true] {
            let request = parse(
                "model",
                stream,
                &serde_json::to_vec(&body).unwrap(),
                &Limits::default(),
            )
            .unwrap();
            let wire = request
                .upstream_body_to(UpstreamProtocol::Gemini, "selected")
                .unwrap();
            let wire: Value = serde_json::from_slice(&wire).unwrap();
            assert_eq!(wire["cacheControl"], body["cacheControl"]);
            for protocol in [
                UpstreamProtocol::Chat,
                UpstreamProtocol::Responses,
                UpstreamProtocol::Anthropic,
            ] {
                assert!(request.upstream_to(protocol, "selected").is_err());
            }
            assert!(request.validate_exact_input_count().is_err());
        }

        let mut omitted = body.clone();
        omitted.as_object_mut().unwrap().remove("cacheControl");
        let request = parse(
            "model",
            false,
            &serde_json::to_vec(&omitted).unwrap(),
            &Limits::default(),
        )
        .unwrap();
        let wire = request
            .upstream_to(UpstreamProtocol::Gemini, "selected")
            .unwrap();
        assert!(wire.get("cacheControl").is_none());
    }

    #[test]
    fn native_gemini_rejects_unrecognized_or_ambiguous_cache_control() {
        for control in [
            Value::Null,
            json!({}),
            json!("OFF"),
            json!({"mode":null}),
            json!({"mode":"MODE_UNSPECIFIED"}),
            json!({"mode":"ON"}),
            json!({"mode":"OFF","ttl":"300s"}),
        ] {
            let body = json!({
                "contents":[{"parts":[{"text":"synthetic"}]}],
                "cacheControl":control
            });
            assert!(
                parse(
                    "model",
                    false,
                    &serde_json::to_vec(&body).unwrap(),
                    &Limits::default(),
                )
                .is_err(),
                "{control}"
            );
        }
        let duplicate = br#"{"contents":[{"parts":[{"text":"synthetic"}]}],"cacheControl":{"mode":"OFF","mode":"ON"}}"#;
        assert!(parse("model", false, duplicate, &Limits::default()).is_err());
    }

    #[test]
    fn case_sensitive_tool_keys_survive_native_round_trip() {
        let body = json!({
            "contents":[
                {"role":"user","parts":[{"text":"run f"}]},
                {"role":"model","parts":[{"functionCall":{"id":"call_1","name":"f","args":{"a":1,"A":2}}}]},
                {"role":"user","parts":[{"functionResponse":{"id":"call_1","name":"f","response":{"a":3,"A":4}}}]}
            ],
            "tools":[{"functionDeclarations":[{"name":"f","parameters":{
                "type":"OBJECT","properties":{"a":{"type":"INTEGER"},"A":{"type":"INTEGER"}},"required":["a","A"]
            }}]}]
        });
        for stream in [false, true] {
            let request = parse(
                "model",
                stream,
                &serde_json::to_vec(&body).unwrap(),
                &Limits::default(),
            )
            .unwrap();
            let wire = request
                .upstream_to(UpstreamProtocol::Gemini, "model")
                .unwrap();
            let properties =
                &wire["tools"][0]["functionDeclarations"][0]["parametersJsonSchema"]["properties"];
            assert!(properties.get("a").is_some());
            assert!(properties.get("A").is_some());
            let parts: Vec<_> = wire["contents"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|c| c["parts"].as_array().unwrap())
                .collect();
            assert!(
                parts
                    .iter()
                    .any(|p| p["functionCall"]["args"] == json!({"a":1,"A":2}))
            );
            assert!(
                parts
                    .iter()
                    .any(|p| p["functionResponse"]["response"] == json!({"a":3,"A":4}))
            );
        }
        for duplicate in [
            br#"{"a":1,"a":2}"#.as_slice(),
            br#"{"nested":{"a":1,"\u0061":2}}"#.as_slice(),
        ] {
            assert!(unique_json::parse(duplicate).is_err());
        }
    }

    #[test]
    fn gemini_grounding_request_is_native_and_does_not_mix_tool_semantics() {
        let body =
            json!({"contents":[{"parts":[{"text":"search"}]}],"tools":[{"googleSearch":{}}]});
        let request = parse(
            "model",
            false,
            &serde_json::to_vec(&body).unwrap(),
            &Limits::default(),
        )
        .unwrap();
        assert!(request.google_search);
        assert_eq!(
            request
                .upstream_to(UpstreamProtocol::Gemini, "model")
                .unwrap()["tools"],
            body["tools"]
        );
        assert!(
            request
                .upstream_to(UpstreamProtocol::Chat, "model")
                .is_err()
        );
        for tools in [
            json!([{"googleSearch":{}},{"functionDeclarations":[{"name":"f"}]}]),
            json!([{"googleSearch":{},"urlContext":{}}]),
            json!([{"googleSearch":{"maxSearchQueries":1}}]),
        ] {
            let mut invalid = body.clone();
            invalid["tools"] = tools;
            assert!(
                parse(
                    "model",
                    false,
                    &serde_json::to_vec(&invalid).unwrap(),
                    &Limits::default()
                )
                .is_err()
            );
        }
    }
    #[test]
    fn gemini_native_rejects_nonzero_cache_creation_details_without_aggregate() {
        for details in [
            super::super::CacheCreationDetails {
                ephemeral_5m_input_tokens: Some(1),
                ephemeral_1h_input_tokens: None,
            },
            super::super::CacheCreationDetails {
                ephemeral_5m_input_tokens: None,
                ephemeral_1h_input_tokens: Some(1),
            },
        ] {
            let mut encoder = NativeEncoder::new("m", "req", false, &Limits::default());
            for event in [
                Event::Start("up".into()),
                Event::Usage(Usage {
                    input_tokens: Some(2),
                    cache_creation_details: Some(details),
                    ..Usage::default()
                }),
                Event::Finish(FinishReason::Stop),
                Event::Done,
            ] {
                encoder.consume(&event).unwrap();
            }
            assert_eq!(
                encoder.terminal(),
                Err(RelayError::Unsupported("Gemini cache write usage"))
            );
        }
    }
    #[test]
    fn gemini_native_rejects_nested_duplicates_unknown_and_media() {
        for body in [
            r#"{"contents":[{"parts":[{"text":"a","text":"b"}]}]}"#,
            r#"{"contents":[{"parts":[{"inlineData":{"mimeType":"image/png","data":"a"}}]}]}"#,
            r#"{"contents":[{"parts":[{"text":"a"}]}],"safetySettings":[]}"#,
        ] {
            assert!(parse("m", false, body.as_bytes(), &Limits::default()).is_err());
        }
    }
    #[test]
    fn gemini_native_preserves_signed_thought_calls_and_function_response() {
        let body = br#"{"contents":[{"role":"model","parts":[{"text":"plan","thought":true,"thoughtSignature":"sig"},{"functionCall":{"name":"weather","args":{"city":"Taipei"}},"thoughtSignature":"call-sig"}]},{"role":"user","parts":[{"functionResponse":{"name":"weather","response":{"ok":true}}}]}]}"#;
        let r = parse("m", true, body, &Limits::default()).unwrap();
        assert_eq!(r.messages.len(), 3);
        assert!(
            matches!(&r.messages[0].content[0],super::super::InputBlock::ReasoningSummary {signature:Some((UpstreamProtocol::Gemini,s)),..} if s=="sig")
        );
        assert!(
            matches!(&r.messages[1].content[0],super::super::InputBlock::ToolCall {signature:Some((UpstreamProtocol::Gemini,s)),..} if s=="call-sig")
        );
        assert!(r.upstream_to(UpstreamProtocol::Gemini, "m").is_ok());
        assert!(r.upstream_to(UpstreamProtocol::Chat, "m").is_err());
    }
    #[test]
    fn gemini_native_rejects_ambiguous_function_response_and_signed_text() {
        for body in [
            r#"{"contents":[{"role":"model","parts":[{"functionCall":{"name":"f","args":{}}},{"functionCall":{"name":"f","args":{}}}]},{"parts":[{"functionResponse":{"name":"f","response":{}}}]}]}"#,
            r#"{"contents":[{"role":"model","parts":[{"text":"a","thoughtSignature":"sig"}]}]}"#,
        ] {
            assert!(parse("m", false, body.as_bytes(), &Limits::default()).is_err());
        }
    }
    #[test]
    fn gemini_native_maps_tools_sampling_and_limits() {
        let body=br#"{"contents":[{"parts":[{"text":"a"}]}],"tools":[{"functionDeclarations":[{"name":"f","parameters":{"type":"OBJECT","properties":{"x":{"type":"STRING"}}}}]}],"toolConfig":{"functionCallingConfig":{"mode":"ANY","allowedFunctionNames":["f"]}},"generationConfig":{"maxOutputTokens":8,"temperature":0.5,"topP":0.8,"stopSequences":["end"]}}"#;
        let r = parse("m", false, body, &Limits::default()).unwrap();
        assert_eq!(r.temperature, Some(0.5));
        assert_eq!(r.top_p, Some(0.8));
        assert_eq!(r.max_output_tokens, 8);
        assert_eq!(r.tools[0].parameters["properties"]["x"]["type"], "string");
        let limits = Limits {
            request_bytes: 10,
            ..Limits::default()
        };
        assert!(matches!(
            parse("m", false, body, &limits),
            Err(RelayError::Limit(_))
        ));
    }
    #[test]
    fn gemini_native_terminal_requires_finish_and_preserves_usage_unknowns() {
        let mut e = NativeEncoder::new("m", "id", false, &Limits::default());
        assert!(e.terminal().is_err());
        for event in [
            Event::Start("up".into()),
            Event::Block {
                index: 0,
                kind: BlockKind::Text,
            },
            Event::Delta {
                index: 0,
                text: "answer".into(),
            },
            Event::Signature {
                index: 0,
                provider: UpstreamProtocol::Gemini,
                value: "sig".into(),
            },
            Event::EndBlock(0),
            Event::Usage(Usage {
                input_tokens: Some(3),
                output_tokens: Some(7),
                ..Usage::default()
            }),
            Event::Finish(FinishReason::Stop),
            Event::Done,
        ] {
            assert!(e.consume(&event).unwrap().is_empty());
        }
        let packets = e.terminal().unwrap();
        let s = std::str::from_utf8(&packets[0]).unwrap();
        let v: Value = serde_json::from_str(s).unwrap();
        assert_eq!(
            v["candidates"][0]["content"]["parts"][0]["thoughtSignature"],
            "sig"
        );
        assert_eq!(v["usageMetadata"]["totalTokenCount"], 10);
        assert!(v["usageMetadata"].get("candidatesTokenCount").is_none());
        assert!(v["usageMetadata"].get("cachedContentTokenCount").is_none());
        assert!(e.terminal().is_err());
    }
    #[test]
    fn gemini_native_rejects_foreign_signature_and_partial_tool_json() {
        let mut e = NativeEncoder::new("m", "id", false, &Limits::default());
        e.consume(&Event::Start("up".into())).unwrap();
        e.consume(&Event::Block {
            index: 0,
            kind: BlockKind::Tool {
                id: "call".into(),
                name: "f".into(),
                responses: None,
            },
        })
        .unwrap();
        assert!(
            e.consume(&Event::Signature {
                index: 0,
                provider: UpstreamProtocol::Anthropic,
                value: "s".into()
            })
            .is_err()
        );
        for event in [
            Event::Delta {
                index: 0,
                text: "{".into(),
            },
            Event::EndBlock(0),
            Event::Finish(FinishReason::Length),
            Event::Done,
        ] {
            e.consume(&event).unwrap();
        }
        assert!(e.terminal().is_err());
    }
    #[test]
    fn gemini_native_streams_text_before_terminal_and_buffers_signed_tools() {
        let mut e = NativeEncoder::new("m", "id", true, &Limits::default());
        e.consume(&Event::Start("up".into())).unwrap();
        e.consume(&Event::Block {
            index: 0,
            kind: BlockKind::Text,
        })
        .unwrap();
        let text = e
            .consume(&Event::Delta {
                index: 0,
                text: "live".into(),
            })
            .unwrap();
        assert_eq!(text.len(), 1);
        assert!(std::str::from_utf8(&text[0]).unwrap().contains("live"));
        assert!(e.terminal().is_err());
        e.consume(&Event::EndBlock(0)).unwrap();
        e.consume(&Event::Block {
            index: 1,
            kind: BlockKind::Tool {
                id: "c".into(),
                name: "f".into(),
                responses: None,
            },
        })
        .unwrap();
        assert!(
            e.consume(&Event::Delta {
                index: 1,
                text: "{}".into()
            })
            .unwrap()
            .is_empty()
        );
        e.consume(&Event::Signature {
            index: 1,
            provider: UpstreamProtocol::Gemini,
            value: "sig".into(),
        })
        .unwrap();
        let tool = e.consume(&Event::EndBlock(1)).unwrap();
        assert_eq!(tool.len(), 1);
        assert!(
            std::str::from_utf8(&tool[0])
                .unwrap()
                .contains("thoughtSignature")
        );
        e.consume(&Event::Finish(FinishReason::ToolCalls)).unwrap();
        e.consume(&Event::Done).unwrap();
        let end = e.terminal().unwrap();
        assert!(
            !std::str::from_utf8(&end[0])
                .unwrap()
                .contains("functionCall")
        );
    }
    #[test]
    fn gemini_native_error_envelope_is_native_sse() {
        let e = NativeEncoder::new("m", "id", true, &Limits::default());
        let bytes = e.error_packet(&RelayError::Unauthorized).unwrap();
        let text = std::str::from_utf8(&bytes).unwrap();
        assert!(text.starts_with("data: "));
        assert!(text.ends_with("\n\n"));
        assert!(text.contains("UNAUTHENTICATED"));
    }
    #[test]
    fn gemini_request_forwards_continuation_token_and_omits_empty() {
        let with =
            br#"{"contents":[{"parts":[{"text":"go"}]}],"continuationToken":"CiQ4ZmQ3-token"}"#;
        let request = parse("m", true, with, &Limits::default()).unwrap();
        assert_eq!(
            request.continuation_token.as_deref(),
            Some("CiQ4ZmQ3-token")
        );
        let upstream = request.upstream_to(UpstreamProtocol::Gemini, "m").unwrap();
        assert_eq!(upstream["continuationToken"], "CiQ4ZmQ3-token");
        assert!(request.upstream_to(UpstreamProtocol::Chat, "m").is_err());
        for body in [
            br#"{"contents":[{"parts":[{"text":"go"}]}]}"#.as_slice(),
            br#"{"contents":[{"parts":[{"text":"go"}]}],"continuationToken":""}"#,
            br#"{"contents":[{"parts":[{"text":"go"}]}],"continuationToken":null}"#,
        ] {
            let request = parse("m", false, body, &Limits::default()).unwrap();
            assert!(request.continuation_token.is_none());
            let upstream = request.upstream_to(UpstreamProtocol::Gemini, "m").unwrap();
            assert!(upstream.get("continuationToken").is_none());
        }
        assert!(
            parse(
                "m",
                false,
                br#"{"contents":[{"parts":[{"text":"go"}]}],"continuationToken":1}"#,
                &Limits::default()
            )
            .is_err()
        );
    }
}
