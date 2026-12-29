//! Bounded text, image and function-call conversion. Unsupported inputs fail closed.
use super::{ClientProtocol, ImageInput, Limits, RelayError, Route, UpstreamProtocol};
use crate::routing::Speed;
use serde::{
    Deserialize,
    de::{MapAccess, Visitor},
};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[path = "responses_tools.rs"]
mod responses_tools;
use responses_tools::ResponsesTools;

#[derive(Clone, Debug)]
pub enum InputBlock {
    Text(String),
    Image(ImageInput),
    Refusal(String),
    /// Provider thought text; this is not a generated reasoning summary.
    Thinking {
        text: String,
        signature: Option<(UpstreamProtocol, String)>,
    },
    /// Summary text, with source-owned replay material kept in its namespace.
    ReasoningSummary {
        text: String,
        signature: Option<(UpstreamProtocol, String)>,
    },
    ToolCall {
        id: String,
        name: String,
        arguments: String,
        signature: Option<(UpstreamProtocol, String)>,
    },
    ToolResult {
        id: String,
        content: String,
    },
    ResponsesToolCall {
        id: String,
        custom: bool,
        item: String,
    },
    ResponsesToolResult {
        id: String,
        custom: bool,
        contains_image: bool,
        item: String,
    },
    ResponsesAgentMessage {
        item: String,
    },
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role {
    System,
    Developer,
    User,
    Assistant,
    Tool,
}
impl Role {
    fn parse(v: &Value) -> Result<Self, RelayError> {
        match v.as_str() {
            Some("system") => Ok(Self::System),
            Some("developer") => Ok(Self::Developer),
            Some("user") => Ok(Self::User),
            Some("assistant") => Ok(Self::Assistant),
            Some("tool") => Ok(Self::Tool),
            _ => Err(RelayError::Invalid("unsupported message role")),
        }
    }
    #[cfg(test)]
    fn name(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Developer => "developer",
            Self::User => "user",
            Self::Assistant => "assistant",
            Self::Tool => "tool",
        }
    }
}
#[derive(Clone, Debug)]
pub struct Message {
    /// Native Responses identity for an inline input message; never used to retrieve history.
    pub(super) responses_input_id: Option<String>,
    pub role: Role,
    pub content: Vec<InputBlock>,
}
#[derive(Clone, Debug)]
pub struct FunctionTool {
    pub name: String,
    pub description: Option<String>,
    pub parameters: Value,
    pub strict: Option<bool>,
    /// Compact JSON for `parameters`, using the client's object-key order when
    /// that text still parses as the validated value.
    pub(crate) ordered_parameters: String,
}
#[derive(Clone, Debug)]
pub enum ToolChoice {
    Auto,
    None,
    Required,
    Named(String),
}
#[derive(Clone, Debug)]
pub struct Request {
    pub client: ClientProtocol,
    pub model: String,
    pub(crate) original_http_body: Option<axum::body::Bytes>,
    pub(crate) sse_ping: Option<std::time::Duration>,
    pub(crate) has_sse_policy: bool,
    pub stream: bool,
    pub max_output_tokens: u32,
    /// The client's validated output limit before the gateway applies its default.
    /// Legacy precharge estimates use the original value, including its absence.
    pub explicit_max_output_tokens: Option<u32>,
    /// Original bounded Chat/Responses bytes for the source precharge estimator.
    /// Route projection and compatibility normalization must not change them.
    pub(crate) legacy_precharge_body: Option<std::sync::Arc<[u8]>>,
    pub messages: Vec<Message>,
    pub tools: Vec<FunctionTool>,
    responses_tools: Option<ResponsesTools>,
    pub temperature: Option<f64>,
    pub top_p: Option<f64>,
    pub stop: Vec<String>,
    pub tool_choice: ToolChoice,
    pub parallel_tool_calls: Option<bool>,
    pub reasoning_effort: Option<String>,
    pub(super) text_verbosity: Option<&'static str>,
    responses_summary: Option<String>,
    responses_client_metadata: Option<Value>,
    // Client identifiers are not model input. Never translate them to a different wire.
    openai_metadata: Option<Value>,
    openai_user: Option<Value>,
    sdk_projection_required: bool,
    pub(crate) ignored_client_context: bool,
    ignored_responses_originator: bool,
    strip_responses_tool_result_decoration: bool,
    pub(crate) ignored_gemini_body_model: bool,
    responses_assistant_phases: Vec<Option<&'static str>>,
    has_display_summary: bool,
    // The stateless decoder cannot return provider-owned ciphertext.
    // A raw pass-through route cannot omit this projection from the request.
    requests_encrypted_output: bool,
    /// Native Google Search only; its supplier contract is selected by Core.
    pub(crate) google_search: bool,
    /// Bounded Responses cache controls; never evidence of actual billed writes.
    pub prompt_cache_options: Option<Value>,
    prompt_cache_key: Option<String>,
    pub(super) anthropic_metadata: Option<Value>,
    pub(super) anthropic_output_schema: Option<String>,
    pub(super) anthropic_controls: Map<String, Value>,
    pub(super) anthropic_ordered_messages: Option<Value>,
    pub(super) anthropic_native_tools: Option<Value>,
    pub(super) gemini_thinking_config: Option<Value>,
    /// Native Gemini cache-write opt-out; cached-read lookups remain allowed.
    pub(super) gemini_cache_write_disabled: bool,
    pub(super) anthropic_control_betas: Option<String>,
    /// Validated native prompt sections with cache breakpoints. Keep original
    /// block/message boundaries: normalization can change the cached prefix.
    pub(super) anthropic_cached_prompt: Option<Map<String, Value>>,
    /// Validated Chat image controls, only emitted on a Gemini route.
    image_config: Option<ImageConfig>,
    /// Explicit OpenRouter Chat controls, emitted only by its selected contract.
    openrouter: Map<String, Value>,
    pub(crate) include_usage: bool,
    /// Gemini Long Decode token. Present only when the native request sent a
    /// non-empty `continuationToken`. Other protocols cannot replay it.
    pub(crate) continuation_token: Option<String>,
    /// Untrusted compatibility values awaiting the actual selected route policy.
    compatibility: Map<String, Value>,
    body_tier: BodyTier,
    /// OpenAI Chat `response_format` and Responses `text.format`. Gemini receives `responseSchema` or
    /// `responseJsonSchema`; other protocols cannot represent it.
    response_format: Option<ResponseFormat>,
}

/// Keep the original presence separate from the fields authorized for a provider.
#[derive(Clone, Debug, Default)]
pub(super) struct BodyTier {
    service_tier: Option<Value>,
    camel_tier: Option<Value>,
    speed: Option<Value>,
    admitted: Option<Speed>,
    honored: bool,
    sanitized_http_body: Option<axum::body::Bytes>,
}

impl BodyTier {
    pub(super) fn take(fields: &mut Map<String, Value>) -> Self {
        Self {
            service_tier: fields.remove("service_tier"),
            camel_tier: fields.remove("serviceTier"),
            speed: fields.remove("speed"),
            ..Self::default()
        }
    }
}

#[derive(Clone, Debug)]
enum ResponseFormat {
    Text,
    JsonObject,
    JsonSchema(JsonSchemaFormat),
}

#[derive(Clone, Debug)]
struct JsonSchemaFormat {
    name: String,
    description: Option<String>,
    strict: Option<bool>,
    schema: Value,
    ordered: String,
}

impl ResponseFormat {
    fn to_chat_value(&self) -> Value {
        match self {
            Self::Text => json!({"type":"text"}),
            Self::JsonObject => json!({"type":"json_object"}),
            Self::JsonSchema(schema) => {
                let mut body = json!({"name": schema.name, "schema": schema.schema});
                if let Some(description) = &schema.description {
                    body["description"] = json!(description);
                }
                if let Some(strict) = schema.strict {
                    body["strict"] = json!(strict);
                }
                json!({"type":"json_schema","json_schema": body})
            }
        }
    }

    fn to_responses_value(&self) -> Value {
        let chat = self.to_chat_value();
        if let Self::JsonSchema(_) = self {
            let mut format = chat["json_schema"].clone();
            format["type"] = json!("json_schema");
            format
        } else {
            chat
        }
    }

    fn apply_gemini(&self, generation: &mut Value, client: ClientProtocol) {
        match self {
            Self::Text => {}
            Self::JsonObject => {
                generation["responseMimeType"] = json!("application/json");
            }
            Self::JsonSchema(schema) => {
                generation["responseMimeType"] = json!("application/json");
                if client == ClientProtocol::Responses {
                    // Keep Responses JSON Schema intact so the ordered-schema
                    // writer can match it, including additionalProperties.
                    generation["responseJsonSchema"] = schema.schema.clone();
                } else {
                    let placed = super::gemini_schema::response_schema(
                        &schema.schema,
                        super::gemini_schema::ACCEPTS_JSON_SCHEMA,
                    );
                    debug_assert!(placed.warnings.is_empty());
                    generation[placed.field] = placed.value;
                }
            }
        }
    }

    fn ordered_schema(&self) -> Option<&str> {
        match self {
            Self::JsonSchema(schema) => Some(schema.ordered.as_str()),
            Self::Text | Self::JsonObject => None,
        }
    }

    fn adopt_ordered_schema(&mut self, raw: &str) {
        let Self::JsonSchema(schema) = self else {
            return;
        };
        if let Some(text) = super::schema_order::ordered_json_matching(raw, &schema.schema) {
            schema.ordered = text;
        }
    }
}

fn object(v: &Value) -> Result<&Map<String, Value>, RelayError> {
    v.as_object()
        .ok_or(RelayError::Invalid("expected an object"))
}

/// Reject ambiguous top-level routing/control keys before Value can overwrite
/// a duplicate. Keys remain case-sensitive; case variants are never normalized.
struct RequestObject(Map<String, Value>);
impl<'de> Deserialize<'de> for RequestObject {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct ObjectVisitor;
        impl<'de> Visitor<'de> for ObjectVisitor {
            type Value = RequestObject;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("an unambiguous request object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut seen = BTreeSet::new();
                let mut values = Map::new();
                while let Some(key) = map.next_key::<String>()? {
                    if !seen.insert(key.to_ascii_lowercase()) {
                        return Err(serde::de::Error::custom("duplicate request key"));
                    }
                    let value = match key.as_str() {
                        "stream_options" => map.next_value::<StreamOptions>()?.0,
                        "client_metadata" => {
                            let raw = map.next_value::<&serde_json::value::RawValue>()?;
                            super::unique_json::parse(raw.get().as_bytes()).map_err(|_| {
                                serde::de::Error::custom(
                                    "invalid or ambiguous Responses client metadata",
                                )
                            })?
                        }
                        _ => map.next_value()?,
                    };
                    values.insert(key, value);
                }
                Ok(RequestObject(values))
            }
        }
        d.deserialize_map(ObjectVisitor)
    }
}
/// Parse only direct option keys on the existing deserializer so nested values
/// retain its depth limit. Never restart request parsing inside an option value.
struct StreamOptions(Value);
impl<'de> Deserialize<'de> for StreamOptions {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct OptionsVisitor;
        impl<'de> Visitor<'de> for OptionsVisitor {
            type Value = StreamOptions;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("null or an unambiguous stream options object")
            }
            fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(StreamOptions(Value::Null))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut seen = BTreeSet::new();
                let mut values = Map::new();
                while let Some(key) = map.next_key::<String>()? {
                    if !seen.insert(key.to_ascii_lowercase()) {
                        return Err(serde::de::Error::custom("duplicate stream option key"));
                    }
                    if !matches!(key.as_str(), "include_usage" | "include_obfuscation") {
                        return Err(serde::de::Error::custom("unsupported stream option key"));
                    }
                    values.insert(key, map.next_value::<Value>()?);
                }
                Ok(StreamOptions(Value::Object(values)))
            }
        }
        d.deserialize_any(OptionsVisitor)
    }
}
fn keys(v: &Value, allowed: &[&str]) -> Result<(), RelayError> {
    if let Some(field) = object(v)?
        .keys()
        .find(|key| !allowed.contains(&key.as_str()))
    {
        if !field.is_empty()
            && field.len() <= 64
            && field
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        {
            return Err(RelayError::UnsupportedField(field.clone()));
        }
        return Err(RelayError::Unsupported(
            "request contains an unsupported field",
        ));
    }
    Ok(())
}
fn string(v: &Value) -> Result<String, RelayError> {
    v.as_str()
        .map(str::to_owned)
        .ok_or(RelayError::Invalid("expected a string"))
}
fn responses_input_id(
    item: &Value,
    role: Role,
    content: &[InputBlock],
) -> Result<Option<String>, RelayError> {
    if role == Role::Assistant {
        return Ok(None);
    }
    let Some(id) = item.get("id").filter(|id| !id.is_null()) else {
        return Ok(None);
    };
    if !content
        .iter()
        .any(|part| !matches!(part, InputBlock::Text(text) if text.is_empty()))
    {
        return Err(RelayError::Invalid(
            "input message ID requires inline content",
        ));
    }
    name(id).map(Some)
}

fn name(v: &Value) -> Result<String, RelayError> {
    let s = string(v)?;
    if s.is_empty()
        || s.len() > 128
        || !s
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    {
        return Err(RelayError::Invalid("invalid function name or call ID"));
    }
    Ok(s)
}
fn boolean(v: Option<&Value>) -> Result<Option<bool>, RelayError> {
    v.filter(|v| !v.is_null())
        .map(|v| v.as_bool().ok_or(RelayError::Invalid("expected a boolean")))
        .transpose()
}
fn number(v: Option<&Value>, max: f64) -> Result<Option<f64>, RelayError> {
    v.filter(|v| !v.is_null())
        .map(|v| {
            v.as_f64()
                .filter(|n| n.is_finite() && *n >= 0.0 && *n <= max)
                .ok_or(RelayError::Invalid("invalid sampling value"))
        })
        .transpose()
}
fn image_config_value(v: &Value) -> Result<String, RelayError> {
    let value = string(v)?;
    if value.is_empty()
        || value.len() > 32
        || value
            .bytes()
            .any(|b| b.is_ascii_control() || b.is_ascii_whitespace())
    {
        return Err(RelayError::Invalid("invalid Gemini image config value"));
    }
    Ok(value)
}

#[derive(Clone, Debug)]
struct ImageConfig {
    image_size: Option<String>,
    aspect_ratio: Option<String>,
}

impl ImageConfig {
    fn parse(v: Option<&Value>) -> Result<Option<Self>, RelayError> {
        let Some(v) = v.filter(|v| !v.is_null()) else {
            return Ok(None);
        };
        keys(v, &["imageSize", "aspectRatio"])?;
        let config = Self {
            image_size: v.get("imageSize").map(image_config_value).transpose()?,
            aspect_ratio: v.get("aspectRatio").map(image_config_value).transpose()?,
        };
        if config.image_size.is_none() && config.aspect_ratio.is_none() {
            return Ok(None);
        }
        Ok(Some(config))
    }

    fn to_gemini_value(&self) -> Value {
        let mut value = Map::new();
        if let Some(image_size) = &self.image_size {
            value.insert("imageSize".into(), json!(image_size));
        }
        if let Some(aspect_ratio) = &self.aspect_ratio {
            value.insert("aspectRatio".into(), json!(aspect_ratio));
        }
        Value::Object(value)
    }
}

fn openrouter_options(v: &Value) -> Result<Map<String, Value>, RelayError> {
    let mut options = Map::new();
    for name in ["modalities", "image_config", "usage", "reasoning"] {
        let Some(value) = v.get(name).filter(|v| !v.is_null()) else {
            continue;
        };
        match name {
            "modalities" => {
                let values = value
                    .as_array()
                    .ok_or(RelayError::Invalid("invalid modalities"))?;
                let mut seen = std::collections::BTreeSet::new();
                if values.is_empty()
                    || values.len() > 2
                    || values.iter().any(|v| {
                        !matches!(v.as_str(), Some("text" | "image"))
                            || !seen.insert(v.as_str().unwrap())
                    })
                {
                    return Err(RelayError::Invalid("invalid modalities"));
                }
            }
            "image_config" => {
                keys(value, &["aspect_ratio", "image_size"])?;
                for (_, v) in object(value)? {
                    image_config_value(v)?;
                }
            }
            "usage" => {
                keys(value, &["include"])?;
                if !value["include"].is_boolean() {
                    return Err(RelayError::Invalid("invalid usage include"));
                }
            }
            "reasoning" => {
                keys(value, &["enabled", "effort", "max_tokens", "exclude"])?;
                for key in ["enabled", "exclude"] {
                    if value.get(key).is_some_and(|v| !v.is_boolean()) {
                        return Err(RelayError::Invalid("invalid reasoning boolean"));
                    }
                }
                if value
                    .get("max_tokens")
                    .is_some_and(|v| v.as_u64().is_none_or(|n| n == 0 || n > u32::MAX as u64))
                {
                    return Err(RelayError::Invalid("invalid reasoning max_tokens"));
                }
                if let Some(effort) = value.get("effort") {
                    image_config_value(effort)?;
                }
                if value.get("effort").is_some() && value.get("max_tokens").is_some() {
                    return Err(RelayError::Invalid("ambiguous reasoning budget"));
                }
            }
            _ => unreachable!(),
        }
        options.insert(name.into(), value.clone());
    }
    Ok(options)
}

fn chat_image_config(v: &Value) -> Result<Option<ImageConfig>, RelayError> {
    ImageConfig::parse(v.get("imageConfig"))
}

fn response_format(v: &Value) -> Result<Option<ResponseFormat>, RelayError> {
    let Some(v) = v.get("response_format").filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    keys(v, &["type", "json_schema"])?;
    let kind = v
        .get("type")
        .map(string)
        .transpose()?
        .ok_or(RelayError::Invalid("invalid response format"))?;
    match kind.as_str() {
        "text" => {
            if v.get("json_schema").is_some() {
                return Err(RelayError::Invalid("text response format has a schema"));
            }
            Ok(Some(ResponseFormat::Text))
        }
        "json_object" => {
            if v.get("json_schema").is_some() {
                return Err(RelayError::Invalid(
                    "json_object response format has a schema",
                ));
            }
            Ok(Some(ResponseFormat::JsonObject))
        }
        "json_schema" => {
            let schema = v.get("json_schema").ok_or(RelayError::Invalid(
                "json_schema response format requires a schema",
            ))?;
            Ok(Some(ResponseFormat::JsonSchema(json_schema_format(
                schema,
            )?)))
        }
        _ => Err(RelayError::Unsupported("unsupported response format")),
    }
}

fn text_verbosity(
    client: ClientProtocol,
    request: &Value,
) -> Result<Option<&'static str>, RelayError> {
    let value = if client == ClientProtocol::Responses {
        request["text"].get("verbosity")
    } else {
        request.get("verbosity")
    };
    match value.filter(|value| !value.is_null()) {
        None => Ok(None),
        Some(value) => ["low", "medium", "high"]
            .into_iter()
            .find(|candidate| value.as_str() == Some(*candidate))
            .map(Some)
            .ok_or(RelayError::Invalid("invalid text verbosity")),
    }
}

fn responses_text_format(v: &Value) -> Result<Option<ResponseFormat>, RelayError> {
    let Some(text) = v.get("text").filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    keys(text, &["format", "verbosity"])?;
    let Some(format) = text.get("format").filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    if format["type"] == "json_schema" {
        keys(format, &["type", "name", "description", "schema", "strict"])?;
        let mut schema = object(format)?.clone();
        schema.remove("type");
        Ok(Some(ResponseFormat::JsonSchema(json_schema_format(
            &Value::Object(schema),
        )?)))
    } else {
        response_format(&json!({"response_format": format}))
    }
}

fn json_schema_format(v: &Value) -> Result<JsonSchemaFormat, RelayError> {
    keys(v, &["name", "description", "schema", "strict"])?;
    let name = schema_name(
        v.get("name")
            .ok_or(RelayError::Invalid("response schema requires a name"))?,
    )?;
    let schema = v
        .get("schema")
        .ok_or(RelayError::Invalid("response schema must be an object"))?;
    if !schema.is_object() {
        return Err(RelayError::Invalid("response schema must be an object"));
    }
    let description = v.get("description").map(string).transpose()?;
    let strict = boolean(v.get("strict"))?;
    let ordered = serde_json::to_string(schema)
        .map_err(|_| RelayError::Invalid("response schema encoding failed"))?;
    Ok(JsonSchemaFormat {
        name,
        description,
        strict,
        schema: schema.clone(),
        ordered,
    })
}

fn schema_name(v: &Value) -> Result<String, RelayError> {
    let name = string(v)?;
    if name.is_empty()
        || name.len() > 64
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
    {
        return Err(RelayError::Invalid("invalid response schema name"));
    }
    Ok(name)
}

fn signature(v: Option<&Value>) -> Result<Option<(UpstreamProtocol, String)>, RelayError> {
    let Some(v) = v.filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    keys(v, &["protocol", "signature"])?;
    let protocol = match v["protocol"].as_str() {
        Some("anthropic") => UpstreamProtocol::Anthropic,
        Some("gemini") => UpstreamProtocol::Gemini,
        Some("chat") => UpstreamProtocol::Chat,
        Some("responses") => UpstreamProtocol::Responses,
        _ => return Err(RelayError::Invalid("invalid signature provider")),
    };
    Ok(Some((protocol, string(&v["signature"])?)))
}
fn validate_replayed_output(item: &Value) -> Result<(), RelayError> {
    if let Some(id) = item.get("id").filter(|value| !value.is_null()) {
        name(id)?;
    }
    if item
        .get("status")
        .is_some_and(|s| !s.is_null() && s != "completed")
    {
        return Err(RelayError::Unsupported(
            "only completed Responses history can be replayed",
        ));
    }
    Ok(())
}

pub(crate) fn validate_responses_agent_message(item: &Value) -> Result<(), RelayError> {
    keys(item, &["type", "id", "author", "recipient", "content"])?;
    validate_replayed_output(item)?;
    for field in ["author", "recipient"] {
        if !item[field].as_str().is_some_and(|id| {
            !id.is_empty()
                && id.len() <= 128
                && id
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_./:".contains(&byte))
        }) {
            return Err(RelayError::Invalid(
                "invalid Responses agent message participant",
            ));
        }
    }
    let parts = item["content"].as_array().ok_or(RelayError::Invalid(
        "invalid Responses agent message content",
    ))?;
    if parts.is_empty() || parts.len() > 64 {
        return Err(RelayError::Limit("Responses agent message parts"));
    }
    let mut bytes = 0usize;
    for part in parts {
        if part["type"] != "input_text" {
            return Err(RelayError::Unsupported(
                "Responses agent message requires plaintext inline content",
            ));
        }
        keys(part, &["type", "text"])?;
        let text = part["text"]
            .as_str()
            .ok_or(RelayError::Invalid("invalid Responses agent message text"))?;
        bytes = bytes.saturating_add(text.len());
        if bytes > 65536 {
            return Err(RelayError::Limit("Responses agent message content"));
        }
    }
    if bytes == 0 {
        return Err(RelayError::Invalid("empty Responses agent message content"));
    }
    Ok(())
}

fn arguments(v: &Value, limit: usize) -> Result<String, RelayError> {
    let text = string(v)?;
    if text.len() > limit {
        return Err(RelayError::Limit("tool arguments"));
    }
    let parsed: Value = serde_json::from_str(&text)
        .map_err(|_| RelayError::Invalid("tool arguments must be JSON"))?;
    if !parsed.is_object() {
        return Err(RelayError::Invalid("tool arguments must be an object"));
    }
    Ok(text)
}
fn text_blocks(
    v: &Value,
    role: Role,
    client: ClientProtocol,
) -> Result<Vec<InputBlock>, RelayError> {
    if v.is_null() {
        return Ok(Vec::new());
    }
    if let Some(s) = v.as_str() {
        return Ok(vec![InputBlock::Text(s.into())]);
    }
    let parts = v
        .as_array()
        .ok_or(RelayError::Invalid("invalid message content"))?;
    let mut out = Vec::new();
    for p in parts {
        match p["type"].as_str() {
            Some("text" | "input_text" | "output_text") => {
                keys(p, &["type", "text", "annotations", "logprobs"])?;
                if p.get("annotations")
                    .filter(|a| !a.is_null())
                    .is_some_and(|a| a.as_array().is_none_or(|a| !a.is_empty()))
                {
                    return Err(RelayError::Unsupported("annotated input content"));
                }
                if p.get("logprobs")
                    .filter(|l| !l.is_null())
                    .is_some_and(|l| l.as_array().is_none_or(|l| !l.is_empty()))
                {
                    return Err(RelayError::Unsupported("logprobs input content"));
                }
                out.push(InputBlock::Text(string(&p["text"])?));
            }
            Some("video_url") if role == Role::User && client == ClientProtocol::Chat => {
                out.push(InputBlock::Image(ImageInput::video(p)?));
            }
            Some("image_url") if role == Role::User && client == ClientProtocol::Chat => {
                out.push(InputBlock::Image(ImageInput::openai(p, client)?));
            }
            Some("input_image") if role == Role::User && client == ClientProtocol::Responses => {
                out.push(InputBlock::Image(ImageInput::openai(p, client)?));
            }
            Some("refusal") if role == Role::Assistant => {
                keys(p, &["type", "refusal"])?;
                out.push(InputBlock::Refusal(string(&p["refusal"])?));
            }
            _ => {
                return Err(RelayError::Unsupported("unsupported message content block"));
            }
        }
    }
    Ok(out)
}

/// Ephemeral input to local route selection. It never authorizes cache reads,
/// changes a provider payload, or establishes billable cache usage.
pub(crate) enum PromptCacheHint<'a> {
    OpenAiKey(&'a str),
    AnthropicUser(&'a str),
    AnthropicPrefix(&'a str),
}

impl Request {
    pub(super) fn set_body_tier(&mut self, tier: BodyTier) {
        self.body_tier = tier;
    }

    pub(crate) fn can_forward_original_tier(&self) -> bool {
        self.body_tier.service_tier.is_none()
            && self.body_tier.camel_tier.is_none()
            && self.body_tier.speed.is_none()
    }

    pub(crate) fn set_http_passthrough_body(
        &mut self,
        body: axum::body::Bytes,
    ) -> Result<(), RelayError> {
        // HTTP dispatch supplies the bounded bytes accepted by the native parser.
        // The precharge representation can instead be a translated Chat envelope.
        let body = match super::request_wire::normalize(self.client, &body)
            .map_err(|_| RelayError::RouteUnavailable)?
        {
            std::borrow::Cow::Borrowed(_) => body,
            std::borrow::Cow::Owned(projected) => projected.into(),
        };
        let body = if self.ignored_client_context
            || self.ignored_responses_originator
            || self.ignored_gemini_body_model
        {
            super::schema_order::remove_client_fields(
                &body,
                self.ignored_client_context,
                self.ignored_responses_originator,
                self.ignored_gemini_body_model,
            )
            .map_err(|_| RelayError::RouteUnavailable)?
            .into()
        } else {
            body
        };
        let body = if self.strip_responses_tool_result_decoration {
            super::schema_order::remove_responses_tool_result_decoration(&body)
                .map_err(|_| RelayError::RouteUnavailable)?
                .into()
        } else {
            body
        };
        if self.can_forward_original_tier() {
            self.original_http_body = Some(body);
        } else {
            let sanitized = super::schema_order::project_request_tier(&body, None)
                .map_err(|_| RelayError::RouteUnavailable)?;
            self.body_tier.sanitized_http_body = Some(sanitized.into());
        }
        Ok(())
    }

    pub(crate) fn apply_service_tier_policy(
        &mut self,
        honor: bool,
    ) -> Result<Option<Speed>, RelayError> {
        self.body_tier.admitted = None;
        self.body_tier.honored = false;
        if !honor || self.can_forward_original_tier() {
            return Ok(None);
        }
        let requested = Self::requested_service_speed_fields(
            self.client,
            self.body_tier.service_tier.as_ref(),
            self.body_tier.camel_tier.as_ref(),
            self.body_tier.speed.as_ref(),
        )?;
        self.body_tier.admitted = requested;
        self.body_tier.honored = true;
        Ok(requested)
    }

    pub(crate) fn requested_service_speed_fields(
        client: ClientProtocol,
        service_tier: Option<&Value>,
        camel_tier: Option<&Value>,
        speed: Option<&Value>,
    ) -> Result<Option<Speed>, RelayError> {
        let mut selected = None;
        for (option, native_speed) in [(service_tier, false), (camel_tier, false), (speed, true)] {
            let Some(value) = option else { continue };
            if !native_speed && value.is_null() {
                continue;
            }
            let text = value
                .as_str()
                .ok_or(RelayError::Invalid("invalid service tier field"))?;
            let grade = match (native_speed, text) {
                (true, "standard") | (false, "default" | "standard") => Speed::Standard,
                (false, "standard_only") if client == ClientProtocol::Anthropic => Speed::Standard,
                (true, "fast") | (false, "priority") => Speed::Fast,
                (false, "fast")
                    if matches!(client, ClientProtocol::Chat | ClientProtocol::Responses) =>
                {
                    Speed::Fast
                }
                (true, "ultrafast") => Speed::Ultrafast,
                (false, "ultrafast") if client == ClientProtocol::Responses => Speed::Ultrafast,
                _ => return Err(RelayError::Unsupported("unsupported service tier field")),
            };
            if selected.is_some_and(|previous| previous != grade) {
                return Err(RelayError::Invalid("conflicting service tier fields"));
            }
            selected = Some(grade);
        }
        Ok(selected)
    }

    pub(crate) fn prompt_cache_hint(&self) -> Option<PromptCacheHint<'_>> {
        if let Some(key) = self
            .prompt_cache_key
            .as_deref()
            .filter(|key| !key.is_empty())
        {
            return Some(PromptCacheHint::OpenAiKey(key));
        }
        // Only a validated, explicitly cache-enabled native Claude request
        // supplies a prefix hint. No customer text is persisted or forwarded.
        self.anthropic_cached_prompt.as_ref()?;
        if let Some(user) = self
            .anthropic_metadata
            .as_ref()
            .and_then(|m| m["user_id"].as_str())
            .filter(|u| !u.is_empty())
        {
            return Some(PromptCacheHint::AnthropicUser(user));
        }
        let first = self.messages.first()?.content.first()?;
        match first {
            InputBlock::Text(prefix) if !prefix.is_empty() => {
                Some(PromptCacheHint::AnthropicPrefix(prefix))
            }
            _ => None,
        }
    }

    /// The first counter contract covers only stateless, nonstreaming text.
    pub(crate) fn validate_exact_input_count(&self) -> Result<(), RelayError> {
        // @context-fold begin exact-count-request-contract
        if self.stream
            || !self.tools.is_empty()
            || self.needs_responses_tools()
            || !matches!(self.tool_choice, ToolChoice::Auto)
            || self.parallel_tool_calls.is_some()
            || self.prompt_cache_options.is_some()
            || self.anthropic_cached_prompt.is_some()
            || !self.anthropic_controls.is_empty()
            || self.anthropic_ordered_messages.is_some()
            || self.anthropic_native_tools.is_some()
            || self.gemini_thinking_config.is_some()
            || self.gemini_cache_write_disabled
            || self.reasoning_effort.is_some()
            || self.responses_summary.is_some()
            || self.requests_encrypted_output
            || self.google_search
            || self.temperature.is_some()
            || self.top_p.is_some()
            || !self.stop.is_empty()
            || self.continuation_token.is_some()
            || self.image_config.is_some()
            || self.openai_metadata.is_some()
            || self.openai_user.is_some()
            || !self.openrouter.is_empty()
            || self.response_format.is_some()
            || !self.compatibility.is_empty()
            || self.messages.iter().any(|message| {
                message
                    .content
                    .iter()
                    .any(|block| !matches!(block, InputBlock::Text(_)))
            })
        {
            return Err(RelayError::Unsupported(
                "exact input count requires stateless text",
            ));
        }
        Ok(())
        // @context-fold end exact-count-request-contract
    }

    /// Admit only the five legacy fields provisionally. No policy is authorized
    /// until `upstream` receives the immutable route selected by the bridge.
    pub(crate) fn parse_deferred_openai(
        client: ClientProtocol,
        body: &[u8],
        limits: &Limits,
    ) -> Result<Self, RelayError> {
        Self::parse_deferred_openai_mode(client, body, limits, false, false)
    }

    /// Only the admitted native WS envelope may supply these stateful facts.
    /// This does not synthesize history/tool calls to satisfy HTTP validation.
    pub(crate) fn parse_responses_ws(
        body: &[u8],
        limits: &Limits,
        has_previous_response: bool,
        generate: Option<bool>,
    ) -> Result<Self, RelayError> {
        Self::parse_deferred_openai_mode(
            ClientProtocol::Responses,
            body,
            limits,
            has_previous_response || generate == Some(false),
            has_previous_response,
        )
    }

    /// Some Responses-compatible clients mirror the Codex originator header
    /// into their JSON. It is local compatibility metadata, never trusted
    /// identity, provider input, or a source of routing or capability policy.
    pub(crate) fn take_responses_originator(
        client: ClientProtocol,
        fields: &mut Map<String, Value>,
    ) -> Result<bool, RelayError> {
        if client != ClientProtocol::Responses {
            return Ok(false);
        }
        let top = fields.remove("originator");
        let client_metadata = fields
            .get_mut("client_metadata")
            .and_then(Value::as_object_mut)
            .and_then(|metadata| metadata.remove("originator"));
        let removed = top.is_some() || client_metadata.is_some();
        for originator in top.into_iter().chain(client_metadata) {
            if !originator.as_str().is_some_and(|value| {
                !value.is_empty() && value.len() <= 256 && !value.chars().any(char::is_control)
            }) {
                return Err(RelayError::Invalid("invalid Responses originator"));
            }
        }
        if removed {
            eprintln!("core_request_warning protocol=Responses code=client_originator_omitted");
        }
        Ok(removed)
    }

    pub(crate) fn validate_responses_client_metadata(metadata: &Value) -> Result<(), RelayError> {
        keys(
            metadata,
            &[
                "root_turn_id",
                "turn_id",
                "session_id",
                "thread_id",
                "x-codex-window-id",
                "x-codex-installation-id",
                "x-codex-turn-metadata",
                "x-codex-session-id",
                "x-codex-thread-id",
                "x-codex-turn-id",
                "x-codex-parent-thread-id",
                "x-codex-agent-id",
                "x-codex-agent-nickname",
                "x-codex-agent-role",
                "x-codex-subagent",
            ],
        )?;
        if object(metadata)?
            .values()
            .any(|v| !v.as_str().is_some_and(|s| s.len() <= 4096))
        {
            return Err(RelayError::Invalid("invalid Responses client metadata"));
        }
        Ok(())
    }

    // Use the same neutral SDK defaults and unambiguous aliases at the ordinary
    // and encrypted-history boundary. Do not inspect arbitrary tool inputs or JSON schemas.
    pub(crate) fn normalize_sdk_fields(
        client: ClientProtocol,
        fields: &mut Map<String, Value>,
    ) -> Result<bool, RelayError> {
        let responses = client == ClientProtocol::Responses;
        let mut changed = false;
        for name in [
            "metadata",
            "user",
            "logprobs",
            "top_logprobs",
            "logit_bias",
            "seed",
            "presence_penalty",
            "frequency_penalty",
            "prompt_cache_retention",
            "stream_options",
            "n",
        ] {
            if fields.get(name).is_some_and(Value::is_null) {
                fields.remove(name);
                changed = true;
            }
        }
        if let Some(value) = fields.get("metadata") {
            let meta = value
                .as_object()
                .ok_or(RelayError::Invalid("metadata must be an object"))?;
            if meta.len() > 16
                || meta.iter().any(|(key, value)| {
                    key.is_empty()
                        || key.chars().count() > 64
                        || !value.as_str().is_some_and(|s| s.chars().count() <= 512)
                })
            {
                return Err(RelayError::Invalid("invalid metadata key, value or count"));
            }
        }
        if fields.get("user").is_some_and(|v| {
            !v.as_str()
                .is_some_and(|s| s.chars().count() <= 256 && !s.chars().any(char::is_control))
        }) {
            return Err(RelayError::Invalid("invalid user identifier"));
        }
        if responses {
            for name in [
                "background",
                "truncation",
                "previous_response_id",
                "conversation",
                "max_tool_calls",
                "prompt",
                "safety_identifier",
            ] {
                if fields.get(name).is_some_and(Value::is_null) {
                    fields.remove(name);
                    changed = true;
                }
            }
            for (name, default) in [
                ("background", json!(false)),
                ("truncation", json!("disabled")),
            ] {
                if fields.get(name) == Some(&default) {
                    fields.remove(name);
                    changed = true;
                }
            }
            if let Some(opts) = fields.get_mut("stream_options") {
                keys(opts, &["include_usage", "include_obfuscation"])?;
                let opts = opts.as_object_mut().expect("keys validated the object");
                if let Some(flag) = opts.remove("include_usage") {
                    // Responses reports usage on its terminal frame, never via the Chat flag.
                    boolean(Some(&flag))?;
                    changed = true;
                }
                if opts.is_empty() {
                    fields.remove("stream_options");
                    changed = true;
                }
            }
            if let Some(effort) = fields.remove("reasoning_effort") {
                changed = true;
                if !effort.is_null() {
                    let reasoning = fields.entry("reasoning").or_insert(Value::Null);
                    if reasoning.is_null() {
                        *reasoning = json!({});
                    }
                    if !reasoning["effort"].is_null() && reasoning["effort"] != effort {
                        return Err(RelayError::Invalid("conflicting reasoning effort"));
                    }
                    reasoning
                        .as_object_mut()
                        .ok_or(RelayError::Invalid("reasoning must be an object"))?
                        .insert("effort".into(), effort);
                }
            }
        } else {
            for name in [
                "frequency_penalty",
                "presence_penalty",
                "top_logprobs",
                "logprobs",
                "logit_bias",
            ] {
                if fields.get(name).is_some_and(|v| match name {
                    "logprobs" => v == false,
                    "logit_bias" => v.as_object().is_some_and(Map::is_empty),
                    _ => v.as_f64() == Some(0.0),
                }) {
                    fields.remove(name);
                    changed = true;
                }
            }
        }
        let target = if responses {
            "max_output_tokens"
        } else {
            "max_completion_tokens"
        };
        for alias in if responses {
            &["max_tokens", "max_completion_tokens"][..]
        } else {
            &["max_output_tokens"][..]
        } {
            if let Some(limit) = fields.remove(*alias) {
                changed = true;
                if !limit.is_null() {
                    if fields
                        .get(target)
                        .is_some_and(|v| !v.is_null() && v != &limit)
                    {
                        return Err(RelayError::Invalid("conflicting output limits"));
                    }
                    fields.insert(target.into(), limit);
                }
            }
        }
        // Keep a lone legacy Chat limit intact for wire compatibility. If
        // both names are supplied, normalize only identical values.
        if !responses
            && let Some(legacy) = fields.get("max_tokens").filter(|v| !v.is_null())
            && let Some(current) = fields.get(target).filter(|v| !v.is_null())
        {
            if legacy != current {
                return Err(RelayError::Invalid("conflicting output limits"));
            }
            fields.remove("max_tokens");
            changed = true;
        }
        Ok(changed)
    }

    fn parse_deferred_openai_mode(
        client: ClientProtocol,
        body: &[u8],
        limits: &Limits,
        allow_empty_input: bool,
        allow_previous_tool_result: bool,
    ) -> Result<Self, RelayError> {
        if !matches!(client, ClientProtocol::Chat | ClientProtocol::Responses) {
            return Self::parse(client, body, limits);
        }
        limits.validate()?;
        if body.len() > limits.request_bytes {
            return Err(RelayError::Limit("request body"));
        }
        let normalized = super::request_wire::normalize(client, body)
            .map_err(|_| RelayError::Invalid("invalid or ambiguous JSON body"))?;
        let body = normalized.as_ref();
        let mut fields = serde_json::from_slice::<RequestObject>(body)
            .map_err(|_| RelayError::Invalid("invalid or ambiguous JSON body"))?
            .0;
        let ignored_client_context = fields.remove("context").is_some();
        let ignored_responses_originator = Self::take_responses_originator(client, &mut fields)?;
        let sdk_projection_required = Self::normalize_sdk_fields(client, &mut fields)?;
        let body_tier = BodyTier::take(&mut fields);
        let mut compatibility = Map::new();
        for name in ["inference_geo", "safety_identifier"] {
            if let Some(value) = fields.remove(name) {
                compatibility.insert(name.into(), value);
            }
        }
        if let Some(options) = fields.get_mut("stream_options").filter(|v| !v.is_null()) {
            keys(
                options,
                if client == ClientProtocol::Chat {
                    &["include_usage", "include_obfuscation"]
                } else {
                    &["include_obfuscation"]
                },
            )?;
            if let Some(value) = options
                .as_object_mut()
                .and_then(|o| o.remove("include_obfuscation"))
            {
                compatibility.insert("include_obfuscation".into(), value);
            }
            if options.as_object().is_some_and(Map::is_empty) {
                fields.remove("stream_options");
            }
        }
        let mut request = Self::parse_openai_fields(
            client,
            body,
            limits,
            Value::Object(fields),
            allow_empty_input,
            allow_previous_tool_result,
        )?;
        request.sdk_projection_required = sdk_projection_required;
        request.ignored_client_context = ignored_client_context;
        request.ignored_responses_originator = ignored_responses_originator;
        request.compatibility = compatibility;
        request.body_tier = body_tier;
        Ok(request)
    }

    pub fn parse(client: ClientProtocol, body: &[u8], limits: &Limits) -> Result<Self, RelayError> {
        limits.validate()?;
        if client == ClientProtocol::Anthropic {
            let mut request = super::native_anthropic::parse(body, limits)?;
            request.client = client;
            return Ok(request);
        }
        if client == ClientProtocol::Gemini {
            return Err(RelayError::Invalid(
                "native Gemini requires its path model and operation",
            ));
        }
        if body.len() > limits.request_bytes {
            return Err(RelayError::Limit("request body"));
        }
        let normalized = super::request_wire::normalize(client, body)
            .map_err(|_| RelayError::Invalid("invalid or ambiguous JSON body"))?;
        let body = normalized.as_ref();
        let fields = serde_json::from_slice::<RequestObject>(body)
            .map_err(|_| RelayError::Invalid("invalid or ambiguous JSON body"))?;
        let mut fields = fields.0;
        let ignored_client_context = fields.remove("context").is_some();
        let ignored_responses_originator = Self::take_responses_originator(client, &mut fields)?;
        let projected = Self::normalize_sdk_fields(client, &mut fields)?;
        let mut request =
            Self::parse_openai_fields(client, body, limits, Value::Object(fields), false, false)?;
        request.sdk_projection_required = projected;
        request.ignored_client_context = ignored_client_context;
        request.ignored_responses_originator = ignored_responses_originator;
        Ok(request)
    }

    fn parse_openai_fields(
        client: ClientProtocol,
        body: &[u8],
        limits: &Limits,
        v: Value,
        allow_empty_input: bool,
        allow_previous_tool_result: bool,
    ) -> Result<Self, RelayError> {
        match client {
            ClientProtocol::Chat => keys(
                &v,
                &[
                    "model",
                    "messages",
                    "stream",
                    "stream_options",
                    "max_tokens",
                    "max_completion_tokens",
                    "temperature",
                    "top_p",
                    "stop",
                    "tools",
                    "tool_choice",
                    "parallel_tool_calls",
                    "n",
                    "reasoning_effort",
                    "verbosity",
                    "store",
                    "metadata",
                    "user",
                    "prompt_cache_key",
                    "imageConfig",
                    "modalities",
                    "image_config",
                    "usage",
                    "reasoning",
                    "response_format",
                ],
            )?,
            ClientProtocol::Anthropic | ClientProtocol::Gemini => {
                unreachable!("native request dispatched before OpenAI field parsing")
            }
            ClientProtocol::Responses => keys(
                &v,
                &[
                    "model",
                    "input",
                    "instructions",
                    "stream",
                    "max_output_tokens",
                    "temperature",
                    "top_p",
                    "tools",
                    "tool_choice",
                    "parallel_tool_calls",
                    "reasoning",
                    "include",
                    "store",
                    "metadata",
                    "user",
                    "prompt_cache_options",
                    "prompt_cache_key",
                    "client_metadata",
                    "text",
                ],
            )?,
        }
        let model = string(&v["model"])?;
        if model.is_empty() || model.len() > 256 {
            return Err(RelayError::Invalid("invalid model"));
        }
        if boolean(v.get("store"))? == Some(true) {
            return Err(RelayError::Unsupported(
                "stored responses are not implemented",
            ));
        }
        if v.get("n").is_some_and(|n| n.as_u64() != Some(1)) {
            return Err(RelayError::Unsupported("only one candidate is supported"));
        }
        let stream = boolean(v.get("stream"))?.unwrap_or(false);
        let include_usage = if let Some(opts) = v.get("stream_options").filter(|v| !v.is_null()) {
            keys(opts, &["include_usage"])?;
            boolean(opts.get("include_usage"))?.unwrap_or(false)
        } else {
            false
        };
        let token_values: Vec<&Value> =
            ["max_tokens", "max_completion_tokens", "max_output_tokens"]
                .iter()
                .filter_map(|k| v.get(k))
                .filter(|v| !v.is_null())
                .collect();
        if token_values.len() > 1 {
            return Err(RelayError::Invalid("conflicting output limits"));
        }
        let explicit_max_output_tokens = token_values
            .first()
            .map(|n| {
                n.as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|n| *n > 0 && *n <= limits.max_output_tokens)
                    .ok_or(RelayError::Invalid("invalid output token limit"))
            })
            .transpose()?;
        if client == ClientProtocol::Responses
            && explicit_max_output_tokens.is_some_and(|limit| limit < 16)
        {
            return Err(RelayError::Invalid("max_output_tokens must be at least 16"));
        }
        let max_output_tokens =
            explicit_max_output_tokens.unwrap_or(4096.min(limits.max_output_tokens));
        let mut stop = Vec::new();
        if let Some(s) = v.get("stop").filter(|s| !s.is_null()) {
            if let Some(s) = s.as_str() {
                stop.push(s.to_owned());
            } else {
                for s in s
                    .as_array()
                    .ok_or(RelayError::Invalid("invalid stop sequences"))?
                {
                    stop.push(string(s)?);
                }
            }
        }
        if stop.len() > 4 || stop.iter().any(|s| s.is_empty() || s.len() > 1024) {
            return Err(RelayError::Invalid("invalid stop sequences"));
        }
        let responses_tools = if client == ClientProtocol::Responses {
            ResponsesTools::parse(body, &v, limits.max_tools)?
        } else {
            None
        };
        let mut tools = Vec::new();
        let mut tool_names = BTreeSet::new();
        if let Some(raw) = v
            .get("tools")
            .filter(|v| !v.is_null() && responses_tools.is_none())
        {
            for t in raw.as_array().ok_or(RelayError::Invalid("invalid tools"))? {
                if t["type"] != "function" {
                    return Err(RelayError::Unsupported("only function tools are supported"));
                }
                let f = match client {
                    ClientProtocol::Chat | ClientProtocol::Anthropic | ClientProtocol::Gemini => {
                        keys(t, &["type", "function"])?;
                        &t["function"]
                    }
                    ClientProtocol::Responses => t,
                };
                keys(f, &["type", "name", "description", "parameters", "strict"])?;
                let name = name(&f["name"])?;
                if !tool_names.insert(name.clone()) {
                    return Err(RelayError::Invalid("duplicate function name"));
                }
                let parameters = f
                    .get("parameters")
                    .cloned()
                    .unwrap_or_else(|| json!({"type":"object","properties":{}}));
                if !parameters.is_object() {
                    return Err(RelayError::Invalid("function parameters must be an object"));
                }
                let ordered_parameters = serde_json::to_string(&parameters)
                    .map_err(|_| RelayError::Invalid("function schema encoding failed"))?;
                tools.push(FunctionTool {
                    name,
                    parameters,
                    description: f
                        .get("description")
                        .filter(|v| !v.is_null())
                        .map(string)
                        .transpose()?,
                    strict: boolean(f.get("strict"))?,
                    ordered_parameters,
                });
            }
        }
        if tools.len() > limits.max_tools {
            return Err(RelayError::Limit("too many tools"));
        }
        let tool_choice = match v
            .get("tool_choice")
            .filter(|v| !v.is_null() && responses_tools.is_none())
        {
            None => ToolChoice::Auto,
            Some(Value::String(s)) => match s.as_str() {
                "auto" => ToolChoice::Auto,
                "none" => ToolChoice::None,
                "required" => ToolChoice::Required,
                _ => return Err(RelayError::Unsupported("unsupported tool choice")),
            },
            Some(t) => {
                if t["type"] != "function" {
                    return Err(RelayError::Unsupported("unsupported tool choice"));
                }
                let n = match client {
                    ClientProtocol::Chat | ClientProtocol::Anthropic | ClientProtocol::Gemini => {
                        keys(t, &["type", "function"])?;
                        keys(&t["function"], &["name"])?;
                        &t["function"]["name"]
                    }
                    ClientProtocol::Responses => {
                        keys(t, &["type", "name"])?;
                        &t["name"]
                    }
                };
                let n = name(n)?;
                if !tool_names.contains(&n) {
                    return Err(RelayError::Invalid("tool choice names an unknown function"));
                }
                ToolChoice::Named(n)
            }
        };
        if tools.is_empty() && matches!(tool_choice, ToolChoice::Required | ToolChoice::Named(_)) {
            return Err(RelayError::Invalid("tool choice requires tools"));
        }
        let reasoning_effort = match client {
            ClientProtocol::Chat | ClientProtocol::Anthropic | ClientProtocol::Gemini => v
                .get("reasoning_effort")
                .filter(|v| !v.is_null())
                .map(string)
                .transpose()?,
            ClientProtocol::Responses => {
                if let Some(r) = v.get("reasoning").filter(|v| !v.is_null()) {
                    keys(r, &["effort", "summary"])?;
                    r.get("effort")
                        .filter(|v| !v.is_null())
                        .map(string)
                        .transpose()?
                } else {
                    None
                }
            }
        };
        let (responses_summary, requests_encrypted_output) = if client == ClientProtocol::Responses
        {
            let summary = match v["reasoning"]["summary"].as_str() {
                Some(mode @ ("auto" | "concise" | "detailed")) => Some(mode.to_owned()),
                None if v["reasoning"]["summary"].is_null() => None,
                _ => return Err(RelayError::Invalid("invalid reasoning.summary")),
            };
            let encrypted = match v.get("include").filter(|value| !value.is_null()) {
                None => false,
                Some(Value::Array(fields)) => {
                    if fields
                        .iter()
                        .any(|field| field != "reasoning.encrypted_content")
                    {
                        return Err(RelayError::Unsupported("unsupported Responses include"));
                    }
                    !fields.is_empty()
                }
                Some(_) => return Err(RelayError::Invalid("Responses include must be an array")),
            };
            (summary, encrypted)
        } else {
            (None, false)
        };
        if reasoning_effort.as_ref().is_some_and(|s| {
            !["none", "minimal", "low", "medium", "high", "xhigh", "max"].contains(&s.as_str())
        }) {
            return Err(RelayError::Unsupported("unsupported reasoning effort"));
        }
        // Keep the requested effort intact. DeepSeek accepts aliases such as
        // xhigh, but other OpenAI-compatible providers give them distinct
        // meanings. The selected provider interprets its own vocabulary.
        let mut messages = Vec::new();
        let mut responses_assistant_phases = Vec::new();
        let mut has_display_summary = false;
        let mut strip_responses_tool_result_decoration = false;
        let mut has_structured_responses_result = false;
        let mut has_responses_agent_message = false;
        if let Some(s) = v.get("instructions").filter(|v| !v.is_null()) {
            messages.push(Message {
                responses_input_id: None,
                role: Role::System,
                content: vec![InputBlock::Text(string(s)?)],
            });
        }
        match client {
            ClientProtocol::Chat | ClientProtocol::Anthropic | ClientProtocol::Gemini => {
                for m in v["messages"]
                    .as_array()
                    .ok_or(RelayError::Invalid("messages must be an array"))?
                {
                    keys(
                        m,
                        &[
                            "role",
                            "content",
                            "tool_calls",
                            "tool_call_id",
                            "reasoning_content",
                            "provider_metadata",
                            "refusal",
                        ],
                    )?;
                    let role = Role::parse(&m["role"])?;
                    if role == Role::Tool {
                        keys(m, &["role", "content", "tool_call_id"])?;
                    } else if m.get("tool_call_id").is_some() {
                        return Err(RelayError::Invalid("tool_call_id requires tool role"));
                    }
                    let mut content = Vec::new();
                    if role == Role::Tool {
                        content.push(InputBlock::ToolResult {
                            id: name(&m["tool_call_id"])?,
                            content: string(&m["content"])?,
                        });
                    } else {
                        if let Some(t) = m.get("reasoning_content").filter(|v| !v.is_null()) {
                            if role != Role::Assistant {
                                return Err(RelayError::Invalid(
                                    "reasoning requires assistant role",
                                ));
                            }
                            content.push(InputBlock::Thinking {
                                text: string(t)?,
                                signature: signature(m.get("provider_metadata"))?,
                            });
                        } else if m.get("provider_metadata").is_some() {
                            return Err(RelayError::Invalid("signature without reasoning content"));
                        }
                        content.extend(text_blocks(&m["content"], role, client)?);
                        if let Some(t) = m.get("refusal").filter(|v| !v.is_null()) {
                            if role != Role::Assistant {
                                return Err(RelayError::Invalid("refusal requires assistant role"));
                            }
                            content.push(InputBlock::Refusal(string(t)?));
                        }
                    }
                    if let Some(calls) = m.get("tool_calls").filter(|v| !v.is_null()) {
                        if role != Role::Assistant {
                            return Err(RelayError::Invalid("tool calls require assistant role"));
                        }
                        for c in calls
                            .as_array()
                            .ok_or(RelayError::Invalid("invalid tool calls"))?
                        {
                            keys(c, &["id", "type", "function", "provider_metadata"])?;
                            keys(&c["function"], &["name", "arguments"])?;
                            if c["type"] != "function" {
                                return Err(RelayError::Unsupported("unsupported tool call"));
                            }
                            content.push(InputBlock::ToolCall {
                                id: name(&c["id"])?,
                                name: name(&c["function"]["name"])?,
                                arguments: arguments(
                                    &c["function"]["arguments"],
                                    limits.tool_argument_bytes,
                                )?,
                                signature: signature(c.get("provider_metadata"))?,
                            });
                        }
                    }
                    messages.push(Message {
                        responses_input_id: None,
                        role,
                        content,
                    });
                }
            }
            ClientProtocol::Responses => {
                let input = &v["input"];
                if let Some(s) = input.as_str() {
                    messages.push(Message {
                        responses_input_id: None,
                        role: Role::User,
                        content: vec![InputBlock::Text(s.into())],
                    });
                } else {
                    let empty = Vec::new();
                    let items = if allow_empty_input && v.get("input").is_none() {
                        &empty
                    } else {
                        input
                            .as_array()
                            .ok_or(RelayError::Invalid("input must be a string or array"))?
                    };
                    // Allow display-only reasoning items beyond the 1024 message budget,
                    // while keeping a bounded ceiling on raw input items.
                    if items.len() > 4096 {
                        return Err(RelayError::Limit("message count"));
                    }
                    for i in items {
                        let kind = match i.get("type") {
                            None => "message",
                            Some(kind) => kind
                                .as_str()
                                .ok_or(RelayError::Invalid("invalid Responses input type"))?,
                        };
                        match kind {
                            "message" => {
                                let role = Role::parse(&i["role"])?;
                                let phase = if role == Role::Assistant {
                                    keys(i, &["type", "role", "content", "id", "status", "phase"])?;
                                    validate_replayed_output(i)?;
                                    match i.get("phase").filter(|p| !p.is_null()) {
                                        None => None,
                                        Some(p) if p == "final_answer" => Some("final_answer"),
                                        Some(p) if p == "commentary" => Some("commentary"),
                                        Some(_) => {
                                            return Err(RelayError::Invalid(
                                                "invalid assistant message phase",
                                            ));
                                        }
                                    }
                                } else {
                                    keys(i, &["type", "role", "content", "id", "status"])?;
                                    validate_replayed_output(i)?;
                                    None
                                };
                                if role == Role::Tool {
                                    return Err(RelayError::Invalid("use function_call_output"));
                                }
                                let content = text_blocks(&i["content"], role, client)?;
                                if role == Role::Assistant && !content.is_empty() {
                                    responses_assistant_phases.push(phase);
                                }
                                let responses_input_id = responses_input_id(i, role, &content)?;
                                messages.push(Message {
                                    responses_input_id,
                                    role,
                                    content,
                                });
                            }
                            "custom_tool_call" | "function_call"
                                if kind == "custom_tool_call" || i.get("namespace").is_some() =>
                            {
                                messages.push(Message {
                                    responses_input_id: None,
                                    role: Role::Assistant,
                                    content: vec![responses_tools::replay_tool_call(
                                        i,
                                        limits.tool_argument_bytes,
                                    )?],
                                });
                            }
                            "custom_tool_call_output" => {
                                has_structured_responses_result = true;
                                messages.push(Message {
                                    responses_input_id: None,
                                    role: Role::Tool,
                                    content: vec![responses_tools::replay_result(i, true)?],
                                });
                            }
                            "function_call" => {
                                keys(
                                    i,
                                    &[
                                        "type",
                                        "call_id",
                                        "name",
                                        "arguments",
                                        "provider_metadata",
                                        "id",
                                        "status",
                                    ],
                                )?;
                                validate_replayed_output(i)?;
                                messages.push(Message {
                                    responses_input_id: None,
                                    role: Role::Assistant,
                                    content: vec![InputBlock::ToolCall {
                                        id: name(&i["call_id"])?,
                                        name: name(&i["name"])?,
                                        arguments: arguments(
                                            &i["arguments"],
                                            limits.tool_argument_bytes,
                                        )?,
                                        signature: signature(i.get("provider_metadata"))?,
                                    }],
                                });
                            }
                            "reasoning" => {
                                // A stateless client may echo visible reasoning items
                                // (summary or plaintext reasoning_text) from prior turns.
                                // They are display metadata, never model input or a
                                // reference to stored or encrypted provider state.
                                keys(
                                    i,
                                    &[
                                        "type",
                                        "id",
                                        "status",
                                        "summary",
                                        "content",
                                        "encrypted_content",
                                    ],
                                )?;
                                validate_replayed_output(i)?;
                                if !i["encrypted_content"].is_null() {
                                    return Err(RelayError::Unsupported(
                                        "provider reasoning history requires native Responses context",
                                    ));
                                }
                                has_display_summary = true;
                                if let Some(parts) = i.get("summary").filter(|v| !v.is_null()) {
                                    let parts = parts.as_array().ok_or(RelayError::Invalid(
                                        "expected a Responses reasoning summary array",
                                    ))?;
                                    for part in parts {
                                        keys(part, &["type", "text"])?;
                                        if part["type"] != "summary_text"
                                            || !part["text"].is_string()
                                        {
                                            return Err(RelayError::Invalid(
                                                "invalid Responses reasoning summary",
                                            ));
                                        }
                                    }
                                }
                                if let Some(parts) = i.get("content").filter(|v| !v.is_null()) {
                                    let parts = parts.as_array().ok_or(RelayError::Invalid(
                                        "expected a Responses reasoning content array",
                                    ))?;
                                    for part in parts {
                                        keys(part, &["type", "text"])?;
                                        if !matches!(
                                            part["type"].as_str(),
                                            Some("reasoning_text" | "text")
                                        ) || !part["text"].is_string()
                                        {
                                            return Err(RelayError::Invalid(
                                                "invalid Responses reasoning content",
                                            ));
                                        }
                                    }
                                }
                            }
                            "agent_message" => {
                                validate_responses_agent_message(i)?;
                                has_responses_agent_message = true;
                                messages.push(Message {
                                    responses_input_id: None,
                                    role: Role::Assistant,
                                    content: vec![InputBlock::ResponsesAgentMessage {
                                        item: i.to_string(),
                                    }],
                                });
                            }
                            "function_call_output" => {
                                keys(i, &["type", "call_id", "output", "id", "status"])?;
                                validate_replayed_output(i)?;
                                // A complete inline result is paired only via call_id.
                                // Its SDK item ID/status are not references or tool input.
                                strip_responses_tool_result_decoration |=
                                    i.get("id").is_some() || i.get("status").is_some();
                                let result = if i["output"].is_array() {
                                    has_structured_responses_result = true;
                                    responses_tools::replay_result(i, false)?
                                } else {
                                    InputBlock::ToolResult {
                                        id: name(&i["call_id"])?,
                                        content: string(&i["output"])?,
                                    }
                                };
                                messages.push(Message {
                                    responses_input_id: None,
                                    role: Role::Tool,
                                    content: vec![result],
                                });
                            }
                            _ => {
                                return Err(RelayError::Unsupported(
                                    "stateful, encrypted or non-text Responses input",
                                ));
                            }
                        }
                    }
                }
            }
        }
        if strip_responses_tool_result_decoration || has_structured_responses_result {
            super::schema_order::validate_responses_tool_result_decoration(body)?;
        }
        if has_responses_agent_message {
            super::schema_order::validate_responses_agent_message_members(body)?;
        }
        if (messages.is_empty() && !allow_empty_input) || messages.len() > 1024 {
            return Err(RelayError::Limit("message count"));
        }
        let mut calls = BTreeMap::new();
        let mut results = BTreeSet::new();
        let mut count = 0usize;
        for m in &messages {
            for b in &m.content {
                count += 1;
                match b {
                    InputBlock::ToolCall { id, .. } | InputBlock::ResponsesToolCall { id, .. } => {
                        let custom =
                            matches!(b, InputBlock::ResponsesToolCall { custom: true, .. });
                        if calls.insert(id, custom).is_some() {
                            return Err(RelayError::Invalid("duplicate call ID"));
                        }
                    }
                    InputBlock::ToolResult { id, .. }
                    | InputBlock::ResponsesToolResult { id, .. } => {
                        let custom =
                            matches!(b, InputBlock::ResponsesToolResult { custom: true, .. });
                        if calls.get(id).is_some_and(|call| *call != custom) {
                            return Err(RelayError::Invalid(
                                "tool result does not match its call type",
                            ));
                        }
                        if (!calls.contains_key(id) && !allow_previous_tool_result)
                            || !results.insert(id)
                        {
                            return Err(RelayError::Invalid("orphan or duplicate tool result"));
                        }
                    }
                    _ => {}
                }
            }
        }
        if count > 4096 {
            return Err(RelayError::Limit("input block count"));
        }
        let image_config = if client == ClientProtocol::Chat {
            chat_image_config(&v)?
        } else {
            None
        };
        // Codex sends client diagnostics alongside its Responses input. Keep them
        // out of model input, route selection and cross-protocol conversions.
        let responses_client_metadata = v
            .get("client_metadata")
            .filter(|value| !value.is_null())
            .map(|metadata| {
                Self::validate_responses_client_metadata(metadata).map(|()| metadata.clone())
            })
            .transpose()?;
        let prompt_cache_options = v
            .get("prompt_cache_options")
            .filter(|value| !value.is_null())
            .map(|options| {
                keys(options, &["mode", "ttl"])?;
                if options
                    .get("mode")
                    .is_some_and(|mode| mode.as_str() != Some("implicit"))
                {
                    return Err(RelayError::Unsupported(
                        "explicit cache breakpoints are not supported",
                    ));
                }
                if !matches!(
                    options.get("ttl").and_then(Value::as_str),
                    Some("30m" | "12h")
                ) {
                    return Err(RelayError::Invalid("cache lifetime must be 30m or 12h"));
                }
                Ok(options.clone())
            })
            .transpose()?;
        let mut request = Self {
            client,
            model,
            stream,
            max_output_tokens,
            explicit_max_output_tokens,
            original_http_body: None,
            sse_ping: None,
            has_sse_policy: false,
            legacy_precharge_body: Some(std::sync::Arc::from(body)),
            messages,
            tools,
            responses_tools,
            stop,
            tool_choice,
            include_usage,
            temperature: number(v.get("temperature"), 2.0)?,
            top_p: number(v.get("top_p"), 1.0)?,
            parallel_tool_calls: boolean(v.get("parallel_tool_calls"))?,
            reasoning_effort,
            text_verbosity: text_verbosity(client, &v)?,
            responses_summary,
            responses_assistant_phases,
            has_display_summary,
            requests_encrypted_output,
            google_search: false,
            prompt_cache_options,
            prompt_cache_key: v
                .get("prompt_cache_key")
                .filter(|value| !value.is_null())
                .map(string)
                .transpose()?,
            responses_client_metadata,
            openai_metadata: v.get("metadata").filter(|v| !v.is_null()).cloned(),
            openai_user: v.get("user").filter(|v| !v.is_null()).cloned(),
            sdk_projection_required: false,
            ignored_client_context: false,
            ignored_responses_originator: false,
            strip_responses_tool_result_decoration,
            ignored_gemini_body_model: false,
            anthropic_metadata: None,
            anthropic_output_schema: None,
            anthropic_controls: Map::new(),
            anthropic_ordered_messages: None,
            anthropic_native_tools: None,
            gemini_thinking_config: None,
            gemini_cache_write_disabled: false,
            anthropic_control_betas: None,
            anthropic_cached_prompt: None,
            image_config,
            openrouter: if client == ClientProtocol::Chat {
                openrouter_options(&v)?
            } else {
                Map::new()
            },
            continuation_token: None,
            compatibility: Map::new(),
            body_tier: BodyTier::default(),
            response_format: if client == ClientProtocol::Responses {
                responses_text_format(&v)?
            } else {
                response_format(&v)?
            },
        };
        request.capture_ordered_schemas(client, body);
        Ok(request)
    }

    fn capture_ordered_schemas(&mut self, client: ClientProtocol, body: &[u8]) {
        let captured = match client {
            ClientProtocol::Chat => super::schema_order::chat_schemas(body),
            ClientProtocol::Responses => super::schema_order::responses_schemas(body),
            ClientProtocol::Anthropic | ClientProtocol::Gemini => None,
        };
        if let Some(captured) = captured {
            self.assign_ordered_schemas(&captured);
        }
        let response_schema = match client {
            ClientProtocol::Chat => super::schema_order::chat_response_schema(body),
            ClientProtocol::Responses => super::schema_order::nested_response_schema(body),
            ClientProtocol::Anthropic | ClientProtocol::Gemini => None,
        };
        if let Some(raw) = response_schema
            && let Some(format) = self.response_format.as_mut()
        {
            format.adopt_ordered_schema(&raw);
        }
    }

    pub(crate) fn assign_ordered_schemas(
        &mut self,
        captured: &[Option<super::schema_order::RawSchema>],
    ) {
        if captured.len() != self.tools.len() {
            return;
        }
        for (tool, item) in self.tools.iter_mut().zip(captured) {
            let Some(item) = item else { continue };
            let ordered = match item {
                super::schema_order::RawSchema::Json(raw) => {
                    super::schema_order::ordered_json_matching(raw, &tool.parameters)
                }
                super::schema_order::RawSchema::GeminiOpenApi(raw) => {
                    super::schema_order::ordered_gemini_schema(raw, &tool.parameters).or_else(
                        || super::schema_order::ordered_inbound_json_schema(raw, &tool.parameters),
                    )
                }
            };
            if let Some(text) = ordered {
                tool.ordered_parameters = text;
            }
        }
    }

    pub(crate) fn passthrough_body(
        &self,
        route: &Route,
    ) -> Result<std::borrow::Cow<'_, [u8]>, RelayError> {
        let same_protocol = matches!(
            (self.client, route.protocol),
            (ClientProtocol::Chat, UpstreamProtocol::Chat)
                | (ClientProtocol::Responses, UpstreamProtocol::Responses)
                | (ClientProtocol::Anthropic, UpstreamProtocol::Anthropic)
                | (ClientProtocol::Gemini, UpstreamProtocol::Gemini)
        );
        if !same_protocol
            || self.sdk_projection_required
            || self.model != route.model
            || !self.compatibility.is_empty()
            || self.requests_encrypted_output
            || self.has_display_summary
            || self.explicit_max_output_tokens.is_none()
            || (self.client == ClientProtocol::Chat && self.stream && !self.include_usage)
            || route
                .overrides
                .as_ref()
                .is_some_and(|o| !o.parameters.is_empty())
        {
            return Err(RelayError::RouteUnavailable);
        }
        let source = if self.can_forward_original_tier() {
            self.original_http_body.as_deref()
        } else {
            self.body_tier.sanitized_http_body.as_deref()
        }
        .ok_or(RelayError::RouteUnavailable)?;
        if let Some(field) = self.selected_acceleration(route)? {
            return super::schema_order::project_request_tier(source, Some(field))
                .map(std::borrow::Cow::Owned)
                .map_err(|_| RelayError::RouteUnavailable);
        }
        Ok(std::borrow::Cow::Borrowed(source))
    }

    /// Encode only after applying the immutable selected-route payload policy.
    pub(crate) fn upstream_body(&self, route: &Route) -> Result<Vec<u8>, RelayError> {
        if route.payload_policy == crate::routing::PayloadPolicy::Passthrough {
            return Ok(self.passthrough_body(route)?.into_owned());
        }
        let mut payload = self.upstream(route)?;
        if let Some(overrides) = &route.overrides
            && !overrides.parameters.is_empty()
        {
            if route.protocol == UpstreamProtocol::Gemini {
                let generation = payload
                    .as_object_mut()
                    .ok_or(RelayError::RouteUnavailable)?
                    .entry("generationConfig")
                    .or_insert_with(|| json!({}));
                for (key, value) in &overrides.parameters {
                    generation[if key == "top_p" {
                        "topP"
                    } else {
                        "temperature"
                    }] = Value::Number(value.clone());
                }
            } else {
                for (key, value) in &overrides.parameters {
                    payload[key] = Value::Number(value.clone());
                }
            }
        }
        self.ordered_payload_body(&payload, route.protocol)
    }

    /// Strict protocol/model encoding for the isolated uncharged transport.
    /// It cannot authorize deferred compatibility fields or accept a Route.
    pub(crate) fn upstream_body_to(
        &self,
        protocol: UpstreamProtocol,
        model: &str,
    ) -> Result<Vec<u8>, RelayError> {
        let payload = self.upstream_to(protocol, model)?;
        self.ordered_payload_body(&payload, protocol)
    }

    fn ordered_payload_body(
        &self,
        payload: &Value,
        protocol: UpstreamProtocol,
    ) -> Result<Vec<u8>, RelayError> {
        let schemas: Vec<String> = self
            .tools
            .iter()
            .map(|tool| tool.ordered_parameters.clone())
            .collect();
        super::schema_order::encode_ordered_schemas(
            payload,
            protocol,
            &schemas,
            self.response_format
                .as_ref()
                .and_then(ResponseFormat::ordered_schema)
                .or(self.anthropic_output_schema.as_deref()),
            self.responses_tools.as_ref().map(ResponsesTools::wire),
        )
    }

    pub(crate) fn responses_tool_bytes(&self) -> usize {
        self.responses_tools
            .as_ref()
            .map_or(0, |tools| tools.wire().len())
    }

    fn needs_responses_tools(&self) -> bool {
        self.responses_tools.is_some()
            || self.messages.iter().any(|message| {
                message.content.iter().any(|block| {
                    matches!(
                        block,
                        InputBlock::ResponsesToolCall { .. }
                            | InputBlock::ResponsesToolResult { .. }
                            | InputBlock::ResponsesAgentMessage { .. }
                    )
                })
            })
    }

    fn selected_acceleration(
        &self,
        route: &Route,
    ) -> Result<Option<(&'static str, &'static str)>, RelayError> {
        use crate::routing::Protocol;
        let admitted = self.body_tier.admitted;
        let Some(attempt) = route.model_attempt.as_ref() else {
            return if admitted.is_some_and(|s| s != Speed::Standard) {
                Err(RelayError::RouteUnavailable)
            } else {
                Ok(None)
            };
        };
        let speed = attempt.speed();
        if admitted.is_some_and(|s| {
            s != speed
                || !attempt
                    .model_policy
                    .as_ref()
                    .is_some_and(|p| p.config.honor_request_service_tier)
        }) {
            return Err(RelayError::RouteUnavailable);
        }
        if speed == Speed::Standard {
            return Ok(None);
        }
        if attempt.payload_policy() != route.payload_policy {
            return Err(RelayError::RouteUnavailable);
        }
        let protocol = match route.protocol {
            UpstreamProtocol::Chat => Protocol::OpenAiChat,
            UpstreamProtocol::Responses => Protocol::OpenAiResponses,
            UpstreamProtocol::Anthropic => Protocol::AnthropicMessages,
            UpstreamProtocol::Gemini => Protocol::Gemini,
        };
        route
            .payload_policy
            .accelerated_field(protocol, speed)
            .map(Some)
            .ok_or(RelayError::Unsupported(
                "selected provider cannot encode its priced speed",
            ))
    }

    pub(crate) fn upstream(&self, route: &Route) -> Result<Value, RelayError> {
        let field = self.selected_acceleration(route)?;
        let mut payload = self.adapted_payload(route)?;
        if let Some((key, value)) = field {
            payload[key] = json!(value);
        }
        Ok(payload)
    }

    fn adapted_payload(&self, route: &Route) -> Result<Value, RelayError> {
        use crate::routing::PayloadPolicy;
        if route.payload_policy == PayloadPolicy::LegacyAnthropicHaikuSystemCacheV1 {
            if route.protocol != UpstreamProtocol::Anthropic {
                return Err(RelayError::Unsupported(
                    "legacy system cache policy requires Anthropic",
                ));
            }
            if !self.compatibility.is_empty() || !self.openrouter.is_empty() {
                return Err(RelayError::Unsupported("incompatible fields for Anthropic"));
            }
            let mut payload = self.encode_upstream(route.protocol, &route.model)?;
            if self.client == ClientProtocol::Chat
                && route.model.starts_with("claude-haiku-4-5")
                && let Some(last) = payload
                    .get_mut("system")
                    .and_then(Value::as_array_mut)
                    .and_then(|system| system.last_mut())
                    .and_then(Value::as_object_mut)
            {
                last.entry("cache_control")
                    .or_insert_with(|| json!({"type":"ephemeral"}));
            }
            return Ok(payload);
        }
        if route.payload_policy.openrouter_chat() {
            if route.protocol != UpstreamProtocol::Chat {
                return Err(RelayError::Unsupported(
                    "OpenRouter requires an upstream Chat Completions endpoint",
                ));
            }
            if route.payload_policy == PayloadPolicy::LegacyOpenRouterChatUsageV1
                && self.client != ClientProtocol::Chat
            {
                return Err(RelayError::Unsupported(
                    "legacy OpenRouter usage requires Chat Completions input",
                ));
            }
            if let Some(field) = self.compatibility.keys().next() {
                return Err(RelayError::Unsupported(match field.as_str() {
                    "inference_geo" => {
                        "inference_geo is unsupported by this OpenRouter Chat policy"
                    }
                    "safety_identifier" => {
                        "safety_identifier is unsupported by this OpenRouter Chat policy"
                    }
                    "include_obfuscation" => {
                        "stream_options.include_obfuscation is unsupported by this OpenRouter Chat policy"
                    }
                    _ => "unsupported OpenAI compatibility field for OpenRouter Chat",
                }));
            }
            let mut payload = self.encode_upstream(route.protocol, &route.model)?;
            let object = payload.as_object_mut().unwrap();
            object.remove("stream_options");
            object.remove("reasoning_effort");
            object.insert("usage".into(), json!({"include":true}));
            if let Some(effort) = &self.reasoning_effort
                && effort != "none"
            {
                object.insert("reasoning".into(), json!({"enabled":true,"effort":effort}));
            }
            object.extend(self.openrouter.clone());
            return Ok(payload);
        }
        if !self.openrouter.is_empty() {
            return Err(RelayError::Unsupported(
                "OpenRouter fields require its selected route contract",
            ));
        }
        if route.payload_policy == PayloadPolicy::Adapt {
            return self.encode_upstream(route.protocol, &route.model);
        }
        let PayloadPolicy::LegacyOpenai {
            allow_service_tier,
            allow_inference_geo,
            allow_speed,
            allow_safety_identifier,
            allow_include_obfuscation,
        } = route.payload_policy
        else {
            return self.upstream_to(route.protocol, &route.model);
        };
        let same_wire = matches!(
            (self.client, route.protocol),
            (ClientProtocol::Chat, UpstreamProtocol::Chat)
                | (ClientProtocol::Responses, UpstreamProtocol::Responses)
        );
        if !same_wire {
            return Err(RelayError::Unsupported(
                "legacy OpenAI policy requires the same wire protocol",
            ));
        }
        let mut payload = self.encode_upstream(route.protocol, &route.model)?;
        if self.body_tier.honored
            && self.body_tier.admitted.unwrap_or_default() == Speed::Standard
            && route
                .model_attempt
                .as_ref()
                .is_none_or(|attempt| attempt.speed() == Speed::Standard)
        {
            if allow_service_tier
                && let Some(tier) = self
                    .body_tier
                    .service_tier
                    .as_ref()
                    .or(self.body_tier.camel_tier.as_ref())
            {
                payload["service_tier"] = if tier.is_null() {
                    Value::Null
                } else {
                    json!("default")
                };
            }
            if allow_speed && self.body_tier.speed.is_some() {
                payload["speed"] = json!("standard");
            }
        }
        for (name, allowed) in [
            ("inference_geo", allow_inference_geo),
            ("safety_identifier", allow_safety_identifier),
            ("include_obfuscation", allow_include_obfuscation),
        ] {
            let Some(value) = self.compatibility.get(name).filter(|_| allowed) else {
                continue;
            };
            if name == "include_obfuscation" {
                if !self.stream {
                    return Err(RelayError::Unsupported("stream options require streaming"));
                }
                if !value.is_boolean() {
                    return Err(RelayError::Invalid("include_obfuscation must be a boolean"));
                }
                if payload.get("stream_options").is_none() {
                    payload["stream_options"] = json!({});
                }
                payload["stream_options"][name] = value.clone();
            } else {
                // The pinned OpenAI contract permits explicit null for these fields.
                if value.is_null() && name == "safety_identifier" {
                    payload[name] = Value::Null;
                    continue;
                }
                // Regional values are provider extensions: bound the string
                // without inventing or translating a provider's enum vocabulary.
                let limit = if name == "safety_identifier" {
                    128
                } else {
                    256
                };
                let text = value
                    .as_str()
                    .filter(|s| {
                        !s.is_empty()
                            && s.chars().count() <= limit
                            && !s.chars().any(char::is_control)
                    })
                    .ok_or(RelayError::Invalid("invalid legacy OpenAI string field"))?;
                payload[name] = Value::String(text.to_owned());
            }
        }
        Ok(payload)
    }

    /// Encode the existing bounded request for a server-owned protocol/model.
    /// This carries neither routing prices nor spending authority.
    pub(crate) fn upstream_to(
        &self,
        protocol: UpstreamProtocol,
        model: &str,
    ) -> Result<Value, RelayError> {
        if !self.compatibility.is_empty()
            || !self.openrouter.is_empty()
            || self
                .body_tier
                .admitted
                .is_some_and(|speed| speed != Speed::Standard)
        {
            return Err(RelayError::Unsupported(
                "legacy fields require an explicit selected route policy",
            ));
        }
        self.encode_upstream(protocol, model)
    }

    fn encode_upstream(
        &self,
        protocol: UpstreamProtocol,
        model: &str,
    ) -> Result<Value, RelayError> {
        if protocol != UpstreamProtocol::Responses
            && self.messages.iter().any(|m| {
                m.content
                    .iter()
                    .any(|b| matches!(b, InputBlock::ResponsesAgentMessage { .. }))
            })
        {
            return Err(RelayError::Unsupported(
                "Responses agent messages require a native Responses route",
            ));
        }
        if protocol != UpstreamProtocol::Responses && self.needs_responses_tools() {
            return Err(RelayError::Unsupported(
                "native Responses client tools require a Responses route",
            ));
        }
        if (!self.anthropic_controls.is_empty()
            || self.anthropic_ordered_messages.is_some()
            || self.anthropic_native_tools.is_some())
            && protocol != UpstreamProtocol::Anthropic
        {
            return Err(RelayError::Unsupported(
                "Anthropic controls require an Anthropic route",
            ));
        }
        if self.gemini_thinking_config.is_some() && protocol != UpstreamProtocol::Gemini {
            return Err(RelayError::Unsupported(
                "Gemini thinkingConfig requires a Gemini route",
            ));
        }
        if self.gemini_cache_write_disabled && protocol != UpstreamProtocol::Gemini {
            return Err(RelayError::Unsupported(
                "Gemini cacheControl requires a Gemini route",
            ));
        }
        if self.anthropic_cached_prompt.is_some() && protocol != UpstreamProtocol::Anthropic {
            return Err(RelayError::Unsupported(
                "Anthropic cache_control requires an Anthropic route",
            ));
        }
        if self.google_search
            && (self.client != ClientProtocol::Gemini
                || protocol != UpstreamProtocol::Gemini
                || !self.tools.is_empty()
                || self.continuation_token.is_some())
        {
            return Err(RelayError::Unsupported(
                "Google Search requires a native Gemini request without mixed tools or continuation",
            ));
        }
        if protocol != UpstreamProtocol::Responses
            && self
                .responses_assistant_phases
                .contains(&Some("commentary"))
        {
            return Err(RelayError::Unsupported(
                "assistant commentary phase requires a Responses route",
            ));
        }
        if self.prompt_cache_options.is_some() && protocol != UpstreamProtocol::Responses {
            return Err(RelayError::Unsupported(
                "cache lifetime controls require a Responses route",
            ));
        }
        if self.continuation_token.is_some() && protocol != UpstreamProtocol::Gemini {
            return Err(RelayError::Unsupported(
                "Gemini continuation tokens require a Gemini route",
            ));
        }
        for m in &self.messages {
            for b in &m.content {
                if let InputBlock::Image(image) = b {
                    image.wire(protocol)?;
                }
                if protocol == UpstreamProtocol::Anthropic
                    && matches!(
                        b,
                        InputBlock::ToolCall {
                            signature: Some(_),
                            ..
                        }
                    )
                {
                    return Err(RelayError::Unsupported(
                        "Anthropic tool history cannot carry standalone signatures",
                    ));
                }
                let sig = match b {
                    InputBlock::Thinking { signature, .. }
                    | InputBlock::ReasoningSummary { signature, .. }
                    | InputBlock::ToolCall { signature, .. } => signature,
                    _ => continue,
                };
                if sig.as_ref().is_some_and(|(p, _)| *p != protocol) {
                    return Err(RelayError::Unsupported(
                        "provider signatures cannot be replayed to a different protocol",
                    ));
                }
            }
        }
        if self.image_config.is_some() && protocol != UpstreamProtocol::Gemini {
            return Err(RelayError::Unsupported(
                "imageConfig requires a Gemini route",
            ));
        }
        if self.response_format.is_some()
            && !matches!(
                protocol,
                UpstreamProtocol::Chat | UpstreamProtocol::Responses | UpstreamProtocol::Gemini
            )
        {
            return Err(RelayError::Unsupported(
                "response_format requires a Chat, Responses or Gemini route",
            ));
        }
        if matches!(
            protocol,
            UpstreamProtocol::Anthropic | UpstreamProtocol::Gemini
        ) && (self.reasoning_effort.is_some()
            || self.tools.iter().any(|t| t.strict == Some(true)))
        {
            return Err(RelayError::Unsupported(
                "reasoning effort or strict tools require an OpenAI protocol route",
            ));
        }
        if protocol == UpstreamProtocol::Responses && !self.stop.is_empty() {
            return Err(RelayError::Unsupported("Responses stop sequences"));
        }
        if protocol == UpstreamProtocol::Anthropic && self.temperature.is_some_and(|t| t > 1.0) {
            return Err(RelayError::Unsupported("Anthropic temperature exceeds one"));
        }
        if protocol == UpstreamProtocol::Gemini && self.parallel_tool_calls == Some(false) {
            return Err(RelayError::Unsupported(
                "Gemini cannot enforce serial tool calls",
            ));
        }
        if matches!(
            protocol,
            UpstreamProtocol::Anthropic | UpstreamProtocol::Gemini
        ) {
            self.validate_system(
                protocol == UpstreamProtocol::Anthropic
                    && self.anthropic_ordered_messages.is_some(),
            )?;
        }
        for block in self.messages.iter().flat_map(|message| &message.content) {
            match block {
                InputBlock::Thinking { signature, .. } => match protocol {
                    UpstreamProtocol::Gemini => {
                        return Err(RelayError::Unsupported(
                            "raw thinking cannot become a Gemini summary",
                        ));
                    }
                    UpstreamProtocol::Responses => {
                        return Err(RelayError::Unsupported(
                            "Responses reasoning history requires native item identity",
                        ));
                    }
                    UpstreamProtocol::Chat if signature.is_some() => {
                        return Err(RelayError::Unsupported("opaque Chat reasoning signatures"));
                    }
                    UpstreamProtocol::Anthropic if signature.is_none() => {
                        return Err(RelayError::Unsupported(
                            "native thinking history needs its original signature",
                        ));
                    }
                    _ => {}
                },
                InputBlock::ReasoningSummary { signature, .. } => match protocol {
                    UpstreamProtocol::Responses => {
                        return Err(RelayError::Unsupported(
                            "Responses reasoning history requires native item identity",
                        ));
                    }
                    UpstreamProtocol::Gemini if signature.is_some() => {}
                    UpstreamProtocol::Gemini => {
                        return Err(RelayError::Unsupported(
                            "native thinking history needs its original signature",
                        ));
                    }
                    _ => {
                        return Err(RelayError::Unsupported(
                            "reasoning summary cannot become raw thinking",
                        ));
                    }
                },
                InputBlock::ToolCall {
                    signature: Some(_), ..
                } if matches!(
                    protocol,
                    UpstreamProtocol::Chat | UpstreamProtocol::Responses
                ) =>
                {
                    return Err(RelayError::Unsupported("opaque OpenAI tool signatures"));
                }
                _ => {}
            }
        }
        let mut converted = super::zconv_request::encode(self, protocol, model)?;
        // Core owns the selected supplier's controls and schema dialect policy.
        // Message bodies, tool definitions and tool choice come from zconv IR.
        if protocol == UpstreamProtocol::Chat {
            if let Some(format) = &self.response_format {
                converted["response_format"] = format.to_chat_value();
            }
            if self.stream {
                converted["stream_options"] = json!({"include_usage":true});
            }
        }
        if matches!(
            protocol,
            UpstreamProtocol::Chat | UpstreamProtocol::Responses
        ) {
            if matches!(
                (self.client, protocol),
                (ClientProtocol::Chat, UpstreamProtocol::Chat)
                    | (ClientProtocol::Responses, UpstreamProtocol::Responses)
            ) {
                if let Some(metadata) = &self.openai_metadata {
                    converted["metadata"] = metadata.clone();
                }
                if let Some(user) = &self.openai_user {
                    converted["user"] = user.clone();
                }
            }
            converted["store"] = json!(false);
            if let Some(key) = &self.prompt_cache_key {
                converted["prompt_cache_key"] = json!(key);
            }
        }
        if protocol == UpstreamProtocol::Responses {
            if let Some(tools) = &self.responses_tools {
                tools.project(&mut converted)?;
            }
            if let Some(metadata) = &self.responses_client_metadata {
                converted["client_metadata"] = metadata.clone();
            }
            if let Some(summary) = &self.responses_summary {
                converted["reasoning"]["summary"] = json!(summary);
            }
            if self.responses_assistant_phases.iter().any(Option::is_some) {
                // Each admitted Responses message has only ordinary content
                // blocks; separately encoded function calls have no role field.
                let mut assistant = converted["input"]
                    .as_array_mut()
                    .ok_or(RelayError::Protocol("missing projected Responses input"))?
                    .iter_mut()
                    .filter(|item| item["role"] == "assistant");
                for phase in &self.responses_assistant_phases {
                    let item = assistant
                        .next()
                        .ok_or(RelayError::Protocol("missing projected assistant message"))?;
                    if let Some(phase) = phase {
                        item["phase"] = json!(phase);
                    }
                }
            }
            // The native continuity path forwards encrypted_content on its bound
            // provider. The stateless relay can only return visible summaries.
            if let Some(format) = &self.response_format {
                converted["text"]["format"] = format.to_responses_value();
            }
            if let Some(options) = &self.prompt_cache_options {
                converted["prompt_cache_options"] = options.clone();
            }
        }
        if protocol == UpstreamProtocol::Anthropic {
            for (name, value) in &self.anthropic_controls {
                converted[name] = value.clone();
            }
            if let Some(messages) = &self.anthropic_ordered_messages {
                converted["messages"] = messages.clone();
            }
            if let Some(tools) = &self.anthropic_native_tools {
                converted["tools"] = tools.clone();
            }
            if let Some(metadata) = &self.anthropic_metadata {
                converted["metadata"] = metadata.clone();
            }
            // No system section is emitted for absence. The native parser
            // rejects an explicitly empty content array; do not invent one.
            if let Some(prompt) = &self.anthropic_cached_prompt {
                for (key, value) in prompt {
                    converted[key] = value.clone();
                }
            }
        }
        if protocol == UpstreamProtocol::Gemini {
            if self.gemini_cache_write_disabled {
                converted["cacheControl"] = json!({"mode":"OFF"});
            }
            if let Some(thinking) = &self.gemini_thinking_config {
                converted["generationConfig"]["thinkingConfig"] = thinking.clone();
            }
            if let Some(image_config) = &self.image_config {
                converted["generationConfig"]["imageConfig"] = image_config.to_gemini_value();
            }
            if let Some(format) = &self.response_format {
                format.apply_gemini(&mut converted["generationConfig"], self.client);
            }
            if let Some(token) = &self.continuation_token {
                converted["continuationToken"] = json!(token);
            }
            if self.google_search {
                converted["tools"] = json!([{"googleSearch":{}}]);
            }
        }
        Ok(converted)
    }
    // Frozen legacy writers are test oracles only. Production encodes from IR.
    #[cfg(test)]
    fn openai_tools(&self, chat: bool) -> Vec<Value> {
        self.tools
            .iter()
            .map(|t| {
                let mut v = json!({"name":t.name,"parameters":t.parameters});
                if let Some(d) = &t.description {
                    v["description"] = json!(d);
                }
                if let Some(s) = t.strict {
                    v["strict"] = json!(s);
                }
                if chat {
                    json!({"type":"function","function":v})
                } else {
                    v["type"] = json!("function");
                    v
                }
            })
            .collect()
    }
    #[cfg(test)]
    fn openai_choice(&self, chat: bool) -> Value {
        match &self.tool_choice {
            ToolChoice::Auto => json!("auto"),
            ToolChoice::None => json!("none"),
            ToolChoice::Required => json!("required"),
            ToolChoice::Named(n) => {
                if chat {
                    json!({"type":"function","function":{"name":n}})
                } else {
                    json!({"type":"function","name":n})
                }
            }
        }
    }
    #[cfg(test)]
    fn sampling(&self, v: &mut Value) {
        if let Some(n) = self.temperature {
            v["temperature"] = json!(n);
        }
        if let Some(n) = self.top_p {
            v["top_p"] = json!(n);
        }
    }
    #[cfg(test)]
    fn chat(&self, model: &str) -> Result<Value, RelayError> {
        let mut messages = Vec::new();
        for m in &self.messages {
            let mut v = json!({"role":m.role.name(),"content":Value::Null});
            let has_images = m
                .content
                .iter()
                .any(|block| matches!(block, InputBlock::Image(_)));
            let mut text = String::new();
            let mut parts = Vec::new();
            let mut thoughts = String::new();
            let mut refusals = String::new();
            let mut calls = Vec::new();
            for b in &m.content {
                match b {
                    InputBlock::Text(s) => {
                        if has_images {
                            parts.push(json!({"type":"text", "text":s}));
                        } else {
                            text.push_str(s);
                        }
                    }
                    InputBlock::Image(image) => parts.push(image.wire(UpstreamProtocol::Chat)?),
                    InputBlock::Refusal(s) => refusals.push_str(s),
                    InputBlock::Thinking { text, signature } => {
                        thoughts.push_str(text);
                        if signature.is_some() {
                            return Err(RelayError::Unsupported(
                                "opaque Chat reasoning signatures",
                            ));
                        }
                    }
                    InputBlock::ReasoningSummary { .. } => {
                        return Err(RelayError::Unsupported(
                            "reasoning summary cannot become raw thinking",
                        ));
                    }
                    InputBlock::ToolCall {
                        id,
                        name,
                        arguments,
                        signature,
                    } => {
                        if signature.is_some() {
                            return Err(RelayError::Unsupported("opaque Chat tool signatures"));
                        }
                        calls.push(json!({"id":id,"type":"function","function":{"name":name,"arguments":arguments}}));
                    }
                    InputBlock::ToolResult { id, content } => {
                        v["tool_call_id"] = json!(id);
                        text.push_str(content);
                    }
                    InputBlock::ResponsesToolCall { .. }
                    | InputBlock::ResponsesToolResult { .. }
                    | InputBlock::ResponsesAgentMessage { .. } => {
                        return Err(RelayError::Unsupported("native Responses tool item"));
                    }
                }
            }
            if has_images {
                v["content"] = json!(parts);
            } else if !text.is_empty() || m.role != Role::Assistant {
                v["content"] = json!(text);
            }
            if !thoughts.is_empty() {
                v["reasoning_content"] = json!(thoughts);
            }
            if !refusals.is_empty() {
                v["refusal"] = json!(refusals);
            }
            if !calls.is_empty() {
                v["tool_calls"] = json!(calls);
            }
            messages.push(v);
        }
        let mut v = json!({"model":model,"messages":messages,"stream":self.stream,"max_completion_tokens":self.max_output_tokens,"store":false});
        if self.stream {
            v["stream_options"] = json!({"include_usage":true});
        }
        if !self.tools.is_empty() {
            v["tools"] = json!(self.openai_tools(true));
            v["tool_choice"] = self.openai_choice(true);
        }
        if let Some(p) = self.parallel_tool_calls {
            v["parallel_tool_calls"] = json!(p);
        }
        if let Some(e) = &self.reasoning_effort {
            v["reasoning_effort"] = json!(e);
        }
        if !self.stop.is_empty() {
            v["stop"] = json!(self.stop);
        }
        if let Some(format) = &self.response_format {
            v["response_format"] = format.to_chat_value();
        }
        self.sampling(&mut v);
        Ok(v)
    }
    #[cfg(test)]
    fn responses(&self, model: &str) -> Result<Value, RelayError> {
        if !self.stop.is_empty() {
            return Err(RelayError::Unsupported("Responses stop sequences"));
        }
        let mut input = Vec::new();
        for m in &self.messages {
            if m.content
                .iter()
                .any(|block| matches!(block, InputBlock::Image(_)))
            {
                let content = m
                    .content
                    .iter()
                    .map(|block| match block {
                        InputBlock::Text(text) => Ok(json!({"type":"input_text", "text":text})),
                        InputBlock::Image(image) => image.wire(UpstreamProtocol::Responses),
                        _ => Err(RelayError::Unsupported("unsupported image message content")),
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                input.push(json!({"role":m.role.name(), "content":content}));
                continue;
            }
            for b in &m.content {
                match b {
            InputBlock::Text(s) => input.push(json!({"role":m.role.name(),"content":[{"type":if m.role == Role::Assistant {"output_text"} else {"input_text"},"text":s}]})),
            InputBlock::Image(_) => unreachable!("image messages converted above"),
            InputBlock::Refusal(s) => input.push(json!({"role":"assistant","content":[{"type":"refusal","refusal":s}]})),
            InputBlock::Thinking { .. } | InputBlock::ReasoningSummary { .. } => return Err(RelayError::Unsupported("Responses reasoning history requires native item identity")),
            InputBlock::ToolCall { id, name, arguments, signature } => {
                if signature.is_some() { return Err(RelayError::Unsupported("opaque Responses tool signatures")); }
                input.push(json!({"type":"function_call","call_id":id,"name":name,"arguments":arguments}));
            }
            InputBlock::ToolResult { id, content } => input.push(json!({"type":"function_call_output","call_id":id,"output":content})),
            InputBlock::ResponsesToolCall { item, .. } | InputBlock::ResponsesToolResult { item, .. } | InputBlock::ResponsesAgentMessage { item } =>
                input.push(serde_json::from_str(item).map_err(|_| RelayError::Invalid("invalid Responses tool item"))?),
        }
            }
        }
        let mut v = json!({"model":model,"input":input,"stream":self.stream,"max_output_tokens":self.max_output_tokens,"store":false});
        if let Some(options) = &self.prompt_cache_options {
            v["prompt_cache_options"] = options.clone();
        }
        if !self.tools.is_empty() {
            v["tools"] = json!(self.openai_tools(false));
            v["tool_choice"] = self.openai_choice(false);
        }
        if let Some(p) = self.parallel_tool_calls {
            v["parallel_tool_calls"] = json!(p);
        }
        if let Some(e) = &self.reasoning_effort {
            v["reasoning"] = json!({"effort":e});
        }
        self.sampling(&mut v);
        Ok(v)
    }
    fn validate_system(&self, retain_native_order: bool) -> Result<(), RelayError> {
        let mut conversation = false;
        for message in &self.messages {
            if matches!(message.role, Role::System | Role::Developer) {
                if conversation && !(retain_native_order && message.role == Role::System) {
                    return Err(RelayError::Unsupported(
                        "late system instructions cannot be reordered",
                    ));
                }
                if message
                    .content
                    .iter()
                    .any(|block| !matches!(block, InputBlock::Text(_)))
                {
                    return Err(RelayError::Unsupported("non-text system instruction"));
                }
            } else {
                conversation = true;
            }
        }
        Ok(())
    }
    #[cfg(test)]
    fn split_system(&self) -> Result<(Vec<Value>, Vec<&Message>), RelayError> {
        let mut system = Vec::new();
        let mut messages = Vec::new();
        for m in &self.messages {
            if matches!(m.role, Role::System | Role::Developer) {
                if !messages.is_empty() {
                    return Err(RelayError::Unsupported(
                        "late system instructions cannot be reordered",
                    ));
                }
                for b in &m.content {
                    match b {
                        InputBlock::Text(s) => system.push(json!({"type":"text","text":s})),
                        _ => return Err(RelayError::Unsupported("non-text system instruction")),
                    }
                }
            } else {
                messages.push(m);
            }
        }
        Ok((system, messages))
    }
    #[cfg(test)]
    fn anthropic(&self, model: &str) -> Result<Value, RelayError> {
        if self.temperature.is_some_and(|t| t > 1.0) {
            return Err(RelayError::Unsupported("Anthropic temperature exceeds one"));
        }
        let (system, source) = self.split_system()?;
        let mut messages: Vec<(Role, Vec<Value>)> = Vec::new();
        for m in source {
            let mut content = Vec::new();
            for b in &m.content {
                content.push(match b {
                InputBlock::Text(s) | InputBlock::Refusal(s) => json!({"type":"text","text":s}),
                InputBlock::Image(image) => image.wire(UpstreamProtocol::Anthropic)?,
                InputBlock::Thinking { text, signature: Some((UpstreamProtocol::Anthropic, s)) } => json!({"type":"thinking","thinking":text,"signature":s}),
                InputBlock::Thinking { .. } => return Err(RelayError::Unsupported("Anthropic thinking history needs its original signature")),
                InputBlock::ReasoningSummary { .. } => return Err(RelayError::Unsupported("reasoning summary cannot become raw thinking")),
                InputBlock::ToolCall { id, name, arguments, .. } => json!({"type":"tool_use","id":id,"name":name,"input":serde_json::from_str::<Value>(arguments).map_err(|_| RelayError::Invalid("invalid tool JSON"))?}),
                InputBlock::ToolResult { id, content } => json!({"type":"tool_result","tool_use_id":id,"content":content}),
                InputBlock::ResponsesToolCall { .. } | InputBlock::ResponsesToolResult { .. } | InputBlock::ResponsesAgentMessage { .. } =>
                    return Err(RelayError::Unsupported("native Responses tool item")),
            });
            }
            let role = if m.role == Role::Assistant {
                Role::Assistant
            } else {
                Role::User
            };
            if let Some((last_role, last_content)) = messages.last_mut()
                && *last_role == role
            {
                last_content.extend(content);
            } else {
                messages.push((role, content));
            }
        }
        let messages = messages
            .into_iter()
            .map(|(role, content)| {
                json!({"role":if role == Role::Assistant {"assistant"} else {"user"},"content":content})
            })
            .collect::<Vec<_>>();
        let mut v = json!({"model":model,"system":system,"messages":messages,"stream":self.stream,"max_tokens":self.max_output_tokens});
        if !self.tools.is_empty() {
            v["tools"] = json!(
                self.tools
                    .iter()
                    .map(|t| {
                        let mut v = json!({"name":t.name,"input_schema":t.parameters});
                        if let Some(d) = &t.description {
                            v["description"] = json!(d);
                        }
                        v
                    })
                    .collect::<Vec<_>>()
            );
            v["tool_choice"] = match &self.tool_choice {
                ToolChoice::Auto => json!({"type":"auto"}),
                ToolChoice::None => json!({"type":"none"}),
                ToolChoice::Required => json!({"type":"any"}),
                ToolChoice::Named(n) => json!({"type":"tool","name":n}),
            };
            if let Some(p) = self.parallel_tool_calls {
                v["tool_choice"]["disable_parallel_tool_use"] = json!(!p);
            }
        }
        if !self.stop.is_empty() {
            v["stop_sequences"] = json!(self.stop);
        }
        self.sampling(&mut v);
        if let Some(prompt) = &self.anthropic_cached_prompt {
            for (key, value) in prompt {
                v[key] = value.clone();
            }
        }
        Ok(v)
    }
    #[cfg(test)]
    fn gemini(&self) -> Result<Value, RelayError> {
        if self.parallel_tool_calls == Some(false) {
            return Err(RelayError::Unsupported(
                "Gemini cannot enforce serial tool calls",
            ));
        }
        let (system, source) = self.split_system()?;
        let mut calls = BTreeMap::new();
        let mut contents = Vec::new();
        for m in source {
            let mut parts = Vec::new();
            for b in &m.content {
                parts.push(match b {
                InputBlock::Text(s) | InputBlock::Refusal(s) => json!({"text":s}),
                InputBlock::Image(image) => image.wire(UpstreamProtocol::Gemini)?,
                InputBlock::ReasoningSummary { text, signature: Some((UpstreamProtocol::Gemini, s)) } => json!({"text":text,"thought":true,"thoughtSignature":s}),
                InputBlock::ReasoningSummary { .. } => return Err(RelayError::Unsupported("Gemini thinking history needs its original signature")),
                InputBlock::Thinking { .. } => return Err(RelayError::Unsupported("raw thinking cannot become a Gemini summary")),
                InputBlock::ToolCall { id, name, arguments, signature } => {
                    calls.insert(id, name);
                    let mut p = json!({"functionCall":{"id":id,"name":name,"args":serde_json::from_str::<Value>(arguments).map_err(|_| RelayError::Invalid("invalid tool JSON"))?}});
                    if let Some((_, s)) = signature { p["thoughtSignature"] = json!(s); } p
                }
                InputBlock::ToolResult { id, content } => {
                    let name = calls.get(id).ok_or(RelayError::Invalid("Gemini tool result requires its original call"))?;
                    let result = serde_json::from_str::<Value>(content).ok().filter(Value::is_object).unwrap_or_else(|| json!({"output":content}));
                    json!({"functionResponse":{"id":id,"name":name,"response":result}})
                }
                InputBlock::ResponsesToolCall { .. } | InputBlock::ResponsesToolResult { .. } | InputBlock::ResponsesAgentMessage { .. } =>
                    return Err(RelayError::Unsupported("native Responses tool item")),
            });
            }
            contents.push(
                json!({"role":if m.role == Role::Assistant {"model"} else {"user"},"parts":parts}),
            );
        }
        let mut generation = json!({"maxOutputTokens":self.max_output_tokens,"candidateCount":1});
        if let Some(t) = self.temperature {
            generation["temperature"] = json!(t);
        }
        if let Some(t) = self.top_p {
            generation["topP"] = json!(t);
        }
        if !self.stop.is_empty() {
            generation["stopSequences"] = json!(self.stop);
        }
        if let Some(image_config) = &self.image_config {
            generation["imageConfig"] = image_config.to_gemini_value();
        }
        if let Some(format) = &self.response_format {
            format.apply_gemini(&mut generation, self.client);
        }
        let mut v = json!({"contents":contents,"generationConfig":generation});
        if let Some(token) = &self.continuation_token {
            v["continuationToken"] = json!(token);
        }
        if !system.is_empty() {
            v["systemInstruction"] = json!({"parts":system.iter().map(|v| json!({"text":v["text"]})).collect::<Vec<_>>()});
        }
        if !self.tools.is_empty() {
            v["tools"] = json!([{"functionDeclarations":self.tools.iter().map(|t| {
                let mut v = json!({"name":t.name});
                let placed = super::gemini_schema::function_parameters(&t.parameters, super::gemini_schema::ACCEPTS_JSON_SCHEMA);
                debug_assert!(placed.warnings.is_empty());
                if let Some(value) = placed.value {
                    v[placed.field] = value;
                }
                if let Some(d) = &t.description { v["description"] = json!(d); } v }).collect::<Vec<_>>()}]);
            v["toolConfig"] = match &self.tool_choice {
                ToolChoice::Auto => json!({"functionCallingConfig":{"mode":"AUTO"}}),
                ToolChoice::None => json!({"functionCallingConfig":{"mode":"NONE"}}),
                ToolChoice::Required => json!({"functionCallingConfig":{"mode":"ANY"}}),
                ToolChoice::Named(n) => {
                    json!({"functionCallingConfig":{"mode":"ANY","allowedFunctionNames":[n]}})
                }
            };
        }
        if self.google_search {
            v["tools"] = json!([{"googleSearch":{}}]);
        }
        Ok(v)
    }
}

#[cfg(test)]
mod affinity_input_tests {
    use super::*;

    #[test]
    fn openai_cache_key_is_preserved_on_openai_wires_only() {
        let limits = Limits::default();
        for (client, mut input) in [
            (
                ClientProtocol::Chat,
                json!({"model":"gpt-test","messages":[{"role":"user","content":"hi"}]}),
            ),
            (
                ClientProtocol::Responses,
                json!({"model":"gpt-test","input":"hi"}),
            ),
        ] {
            input["prompt_cache_key"] = json!("example-context");
            let body = serde_json::to_vec(&input).unwrap();
            let request = Request::parse_deferred_openai(client, &body, &limits).unwrap();
            for protocol in [UpstreamProtocol::Chat, UpstreamProtocol::Responses] {
                let wire = request.upstream_to(protocol, "upstream").unwrap();
                assert_eq!(wire["prompt_cache_key"], "example-context");
            }
            let wire = request
                .upstream_to(UpstreamProtocol::Anthropic, "upstream")
                .unwrap();
            assert!(wire.get("prompt_cache_key").is_none());

            input["prompt_cache_key"] = Value::Null;
            let body = serde_json::to_vec(&input).unwrap();
            let request = Request::parse_deferred_openai(client, &body, &limits).unwrap();
            assert!(request.prompt_cache_key.is_none());
            input["prompt_cache_key"] = json!({"value":"example-context"});
            let body = serde_json::to_vec(&input).unwrap();
            assert!(Request::parse_deferred_openai(client, &body, &limits).is_err());
        }
    }
}

#[cfg(test)]
mod output_limit_tests {
    use super::*;

    #[test]
    fn responses_reject_small_explicit_output_limits_before_dispatch() {
        let limits = Limits::default();
        for limit in [1, 15, 16] {
            let body =
                serde_json::to_vec(&json!({"model":"m","input":"hello","max_output_tokens":limit}))
                    .unwrap();
            let http = Request::parse_deferred_openai(ClientProtocol::Responses, &body, &limits);
            let ws = Request::parse_responses_ws(&body, &limits, false, None);
            for parsed in [http, ws] {
                if limit < 16 {
                    assert_eq!(
                        parsed.unwrap_err(),
                        RelayError::Invalid("max_output_tokens must be at least 16")
                    );
                } else {
                    assert_eq!(parsed.unwrap().max_output_tokens, limit);
                }
            }
        }
        let chat = br#"{"model":"m","messages":[{"role":"user","content":"hi"}],"max_completion_tokens":1}"#;
        assert_eq!(
            Request::parse_deferred_openai(ClientProtocol::Chat, chat, &limits)
                .unwrap()
                .max_output_tokens,
            1
        );
    }

    #[test]
    fn source_precharge_preserves_original_openai_bytes() {
        let body = br#"{ "model": "gpt-4o", "input": "hi", "service_tier": "auto" }"#;
        let request =
            Request::parse_deferred_openai(ClientProtocol::Responses, body, &Limits::default())
                .unwrap();
        assert_eq!(
            request.legacy_precharge_body.as_deref(),
            Some(body.as_slice())
        );
        let cloned = request.clone();
        assert!(std::sync::Arc::ptr_eq(
            request.legacy_precharge_body.as_ref().unwrap(),
            cloned.legacy_precharge_body.as_ref().unwrap(),
        ));
        let chat_body = br#"{ "model": "gpt-4o", "messages": [{"role":"user","content":"hi"}], "service_tier":"auto" }"#;
        let chat =
            Request::parse_deferred_openai(ClientProtocol::Chat, chat_body, &Limits::default())
                .unwrap();
        assert_eq!(
            chat.legacy_precharge_body.as_deref(),
            Some(chat_body.as_slice())
        );
        let native = Request::parse(
            ClientProtocol::Responses,
            br#"{ "model": "gpt-4o", "input": "hi" }"#,
            &Limits::default(),
        )
        .unwrap();
        assert_eq!(
            native.legacy_precharge_body.as_deref(),
            Some(br#"{ "model": "gpt-4o", "input": "hi" }"#.as_slice()),
        );
    }

    #[test]
    fn developer_guide_explicit_output_caps_survive_protocol_conversion() {
        let guide: Value = serde_json::from_str(include_str!(
            "../../tests/fixtures/developer_request_examples.json"
        ))
        .unwrap();
        let model = guide["model"].as_str().unwrap();
        let cap = u32::try_from(guide["max_output_tokens"].as_u64().unwrap()).unwrap();
        let limits = Limits {
            max_output_tokens: 4096,
            ..Limits::default()
        };
        for case in guide["cases"].as_array().unwrap() {
            let client = match case["shape"].as_str().unwrap() {
                "responses" => ClientProtocol::Responses,
                "openai" => ClientProtocol::Chat,
                "anthropic" => ClientProtocol::Anthropic,
                "gemini" => ClientProtocol::Gemini,
                _ => panic!("unknown guide protocol"),
            };
            let body = serde_json::to_vec(&case["body"]).unwrap();
            let request = if client == ClientProtocol::Gemini {
                crate::relay::native_gemini::parse(model, false, &body, &limits)
            } else {
                Request::parse(client, &body, &limits)
            }
            .unwrap();
            assert_eq!(request.max_output_tokens, cap);
            assert_eq!(request.explicit_max_output_tokens, Some(cap));
            for (wire, pointer) in [
                (UpstreamProtocol::Chat, "/max_completion_tokens"),
                (UpstreamProtocol::Responses, "/max_output_tokens"),
                (UpstreamProtocol::Anthropic, "/max_tokens"),
                (
                    UpstreamProtocol::Gemini,
                    "/generationConfig/maxOutputTokens",
                ),
            ] {
                // Routing rejects this pair because the usage partitions cannot
                // be represented faithfully, independently of payload encoding.
                if client == ClientProtocol::Anthropic && wire == UpstreamProtocol::Gemini {
                    continue;
                }
                let payload = request.upstream_to(wire, "provider-model").unwrap();
                assert_eq!(
                    payload.pointer(pointer).and_then(Value::as_u64),
                    Some(u64::from(cap)),
                    "{client:?} -> {wire:?}"
                );
            }
        }
    }

    #[test]
    fn source_output_limit_stays_distinct_from_provider_default() {
        let limits = Limits::default();
        let chat = |body| Request::parse_deferred_openai(ClientProtocol::Chat, body, &limits);
        let implicit =
            chat(br#"{"model":"m","messages":[{"role":"user","content":"hi"}]}"#).unwrap();
        let explicit = chat(
            br#"{"model":"m","messages":[{"role":"user","content":"hi"}],"max_completion_tokens":4096}"#,
        )
        .unwrap();
        assert_eq!(implicit.max_output_tokens, explicit.max_output_tokens);
        assert_eq!(implicit.explicit_max_output_tokens, None);
        assert_eq!(explicit.explicit_max_output_tokens, Some(4096));

        let ws = Request::parse_responses_ws(
            br#"{"model":"m","input":"hi","max_output_tokens":32}"#,
            &limits,
            false,
            None,
        )
        .unwrap();
        assert_eq!(ws.explicit_max_output_tokens, Some(32));
        let anthropic = Request::parse(
            ClientProtocol::Anthropic,
            br#"{"model":"m","max_tokens":32,"messages":[{"role":"user","content":"hi"}]}"#,
            &limits,
        )
        .unwrap();
        assert_eq!(anthropic.explicit_max_output_tokens, Some(32));
        let gemini = crate::relay::native_gemini::parse(
            "m",
            false,
            br#"{"contents":[{"parts":[{"text":"hi"}]}]}"#,
            &limits,
        )
        .unwrap();
        assert_eq!(gemini.explicit_max_output_tokens, None);
        assert_eq!(gemini.max_output_tokens, 4096);
    }
}

#[cfg(test)]
mod responses_ws_parse_tests {
    use super::*;

    fn body(input: Option<Value>) -> Vec<u8> {
        let mut v = json!({"model":"m","max_output_tokens":32});
        if let Some(input) = input {
            v["input"] = input;
        }
        serde_json::to_vec(&v).unwrap()
    }

    #[test]
    fn warmup_and_previous_state_allow_empty_input_only_in_ws() {
        let limits = Limits::default();
        for input in [None, Some(json!([]))] {
            let bytes = body(input);
            assert!(Request::parse(ClientProtocol::Responses, &bytes, &limits).is_err());
            assert!(
                Request::parse_deferred_openai(ClientProtocol::Responses, &bytes, &limits).is_err()
            );
            assert!(Request::parse_responses_ws(&bytes, &limits, false, None).is_err());
            let warmup = Request::parse_responses_ws(&bytes, &limits, false, Some(false)).unwrap();
            assert!(warmup.messages.is_empty());
            let continuation = Request::parse_responses_ws(&bytes, &limits, true, None).unwrap();
            assert!(continuation.messages.is_empty());
        }
        assert!(
            Request::parse_responses_ws(&body(Some(Value::Null)), &limits, true, Some(false))
                .is_err()
        );
    }

    #[test]
    fn previous_turn_tool_result_keeps_duplicate_and_http_rejection() {
        let limits = Limits::default();
        let item = json!({"type":"function_call_output","call_id":"old-call","output":"ok"});
        let bytes = body(Some(json!([item.clone()])));
        assert!(Request::parse(ClientProtocol::Responses, &bytes, &limits).is_err());
        assert!(Request::parse_responses_ws(&bytes, &limits, false, Some(false)).is_err());
        let continued = Request::parse_responses_ws(&bytes, &limits, true, None).unwrap();
        assert!(
            matches!(&continued.messages[0].content[0], InputBlock::ToolResult {id,..} if id == "old-call")
        );
        assert!(
            Request::parse_responses_ws(
                &body(Some(json!([item.clone(), item]))),
                &limits,
                true,
                None
            )
            .is_err()
        );
    }
}

#[cfg(test)]
mod zconv_tests {
    use super::*;
    fn parse(protocol: UpstreamProtocol, body: &Value, stream: bool) -> Request {
        let raw = serde_json::to_vec(body).unwrap();
        match protocol {
            UpstreamProtocol::Chat => {
                Request::parse(ClientProtocol::Chat, &raw, &Limits::default()).unwrap()
            }
            UpstreamProtocol::Responses => {
                Request::parse(ClientProtocol::Responses, &raw, &Limits::default()).unwrap()
            }
            UpstreamProtocol::Anthropic => {
                Request::parse(ClientProtocol::Anthropic, &raw, &Limits::default()).unwrap()
            }
            UpstreamProtocol::Gemini => {
                super::super::native_gemini::parse("provider", stream, &raw, &Limits::default())
                    .unwrap()
            }
        }
    }
    #[test]
    fn video_roundtrip_and_protocol_boundaries() {
        let part = json!({"type":"video_url","video_url":{"url":"data:video/mp4;base64,AQID"}});
        let mut body =
            json!({"model":"provider","messages":[{"role":"user","content":[part.clone()]}]});
        let request = parse(UpstreamProtocol::Chat, &body, false);
        let gemini = request
            .upstream_to(UpstreamProtocol::Gemini, "provider")
            .unwrap();
        assert_eq!(
            gemini["contents"][0]["parts"][0]["inlineData"],
            json!({"mimeType":"video/mp4","data":"AQID"})
        );
        let native = json!({"contents":[{"role":"user","parts":[{"inlineData":{"mimeType":"video/mp4","data":"AQID"}}]}]});
        let chat = parse(UpstreamProtocol::Gemini, &native, false)
            .upstream_to(UpstreamProtocol::Chat, "provider")
            .unwrap();
        assert_eq!(chat["messages"][0]["content"][0], part);
        for target in [UpstreamProtocol::Responses, UpstreamProtocol::Anthropic] {
            assert!(request.upstream_to(target, "provider").is_err());
        }
        for url in [
            "http://example.org/v",
            "https://user@example.org/v",
            "data:image/png;base64,AQID",
            "data:video/mp4;base64,!",
        ] {
            body["messages"][0]["content"][0]["video_url"]["url"] = json!(url);
            assert!(
                Request::parse(
                    ClientProtocol::Chat,
                    &serde_json::to_vec(&body).unwrap(),
                    &Limits::default()
                )
                .is_err()
            );
        }
        body["messages"][0]["content"][0]["video_url"]["url"] = json!("https://example.org/v.mp4");
        let remote = parse(UpstreamProtocol::Chat, &body, false);
        assert!(
            remote
                .upstream_to(UpstreamProtocol::Gemini, "provider")
                .is_err()
        );
        let chat = remote
            .upstream_to(UpstreamProtocol::Chat, "provider")
            .unwrap();
        assert_eq!(
            chat["messages"][0]["content"],
            body["messages"][0]["content"]
        );
    }

    #[test]
    fn direct_ir_covers_every_source_and_target() {
        let protocols = [
            UpstreamProtocol::Chat,
            UpstreamProtocol::Responses,
            UpstreamProtocol::Anthropic,
            UpstreamProtocol::Gemini,
        ];
        let canonical = parse(
            UpstreamProtocol::Chat,
            &json!({
                "model":"provider", "max_tokens":32,
                "messages":[{"role":"system","content":"be precise"},{"role":"user","content":"hello"}],
                "temperature":1,"top_p":1
            }),
            false,
        );
        for source in protocols {
            // Integral sampling values are accepted by every current native
            // admission visitor with serde_json arbitrary_precision enabled.
            let source_body = canonical.upstream_to(source, "provider").unwrap();
            let request = parse(source, &source_body, false);
            for target in protocols {
                let actual = request.upstream_to(target, "provider").unwrap();
                let projected = parse(target, &actual, false);
                assert_eq!(
                    format!("{:?}", projected.messages),
                    format!("{:?}", canonical.messages),
                    "{source:?}->{target:?}"
                );
                assert_eq!(projected.max_output_tokens, 32);
                assert_eq!(projected.temperature, Some(1.0));
                assert_eq!(projected.top_p, Some(1.0));
            }
        }
    }

    #[test]
    fn direct_ir_preserves_fractional_sampling_in_every_target() {
        let request = parse(
            UpstreamProtocol::Chat,
            &json!({
                "model":"provider", "messages":[{"role":"user","content":"hello"}],
                "temperature":0.5, "top_p":0.9
            }),
            false,
        );
        for target in [
            UpstreamProtocol::Chat,
            UpstreamProtocol::Responses,
            UpstreamProtocol::Anthropic,
            UpstreamProtocol::Gemini,
        ] {
            let output = request.upstream_to(target, "provider").unwrap();
            let (temperature, top_p) = if target == UpstreamProtocol::Gemini {
                (
                    &output["generationConfig"]["temperature"],
                    &output["generationConfig"]["topP"],
                )
            } else {
                (&output["temperature"], &output["top_p"])
            };
            assert_eq!(temperature.as_f64(), Some(0.5), "{target:?}");
            assert_eq!(top_p.as_f64(), Some(0.9), "{target:?}");
        }
    }

    #[test]
    fn direct_ir_omits_absent_anthropic_system() {
        let request = parse(
            UpstreamProtocol::Chat,
            &json!({
                "model":"provider", "messages":[{"role":"user","content":"hello"}]
            }),
            false,
        );
        let native = request
            .upstream_to(UpstreamProtocol::Anthropic, "provider")
            .unwrap();
        assert!(native.get("system").is_none());
        let back = parse(UpstreamProtocol::Anthropic, &native, false)
            .upstream_to(UpstreamProtocol::Chat, "provider")
            .unwrap();
        assert_eq!(back["messages"], json!([{"role":"user","content":"hello"}]));
    }

    #[test]
    fn direct_ir_keeps_native_signed_history_and_cache_boundaries() {
        for target in [UpstreamProtocol::Anthropic, UpstreamProtocol::Gemini] {
            let mut request = parse(
                UpstreamProtocol::Chat,
                &json!({
                    "model":"provider","messages":[{"role":"user","content":"hello"}]
                }),
                false,
            );
            request.client = if target == UpstreamProtocol::Anthropic {
                ClientProtocol::Anthropic
            } else {
                ClientProtocol::Gemini
            };
            request.messages.push(Message {
                responses_input_id: None,
                role: Role::Assistant,
                content: vec![
                    if target == UpstreamProtocol::Gemini {
                        InputBlock::ReasoningSummary {
                            text: "reasoning summary".into(),
                            signature: Some((target, "signed-thought".into())),
                        }
                    } else {
                        InputBlock::Thinking {
                            text: "private thought".into(),
                            signature: Some((target, "signed-thought".into())),
                        }
                    },
                    InputBlock::ToolCall {
                        id: "call-1".into(),
                        name: "f".into(),
                        arguments: "{}".into(),
                        signature: if target == UpstreamProtocol::Gemini {
                            Some((target, "signed-call".into()))
                        } else {
                            None
                        },
                    },
                ],
            });
            let actual = request.upstream_to(target, "provider").unwrap();
            if target == UpstreamProtocol::Anthropic {
                assert_eq!(
                    actual["messages"][1]["content"][0]["signature"],
                    "signed-thought"
                );
                let system =
                    json!([{"type":"text","text":"cached","cache_control":{"type":"ephemeral"}}]);
                request.anthropic_cached_prompt =
                    Some(Map::from_iter([("system".into(), system.clone())]));
                assert_eq!(
                    request.upstream_to(target, "provider").unwrap()["system"],
                    system
                );
            } else {
                assert_eq!(
                    actual["contents"][1]["parts"][0]["thoughtSignature"],
                    "signed-thought"
                );
                assert_eq!(
                    actual["contents"][1]["parts"][1]["thoughtSignature"],
                    "signed-call"
                );
            }
            assert!(
                request
                    .upstream_to(UpstreamProtocol::Chat, "provider")
                    .is_err()
            );
        }
    }

    fn old(request: &Request, protocol: UpstreamProtocol) -> Value {
        match protocol {
            UpstreamProtocol::Chat => request.chat("provider"),
            UpstreamProtocol::Responses => request.responses("provider"),
            UpstreamProtocol::Anthropic => request.anthropic("provider"),
            UpstreamProtocol::Gemini => request.gemini(),
        }
        .unwrap()
    }
    #[test]
    fn zconv_six_directions_match_existing_text_tool_image_semantics() {
        for other in [
            UpstreamProtocol::Responses,
            UpstreamProtocol::Anthropic,
            UpstreamProtocol::Gemini,
        ] {
            for (source, target) in [
                (UpstreamProtocol::Chat, other),
                (other, UpstreamProtocol::Chat),
            ] {
                for stream in [false, true] {
                    for kind in ["text", "tool", "image"] {
                        let mut body = json!({"model":"provider","stream":stream,"max_tokens":32,"messages":[{"role":"system","content":"be precise"},{"role":"user","content":"hello"}]});
                        if kind == "tool" {
                            body["tools"] = json!([{"type":"function","function":{"name":"weather","description":"Get weather","parameters":{"type":"object","properties":{"city":{"type":"string"}},"required":["city"]}}}]);
                            body["tool_choice"] =
                                json!({"type":"function","function":{"name":"weather"}});
                            body["messages"].as_array_mut().unwrap().extend([
                                json!({"role":"assistant","content":null,"tool_calls":[{"id":"call-1","type":"function","function":{"name":"weather","arguments":"{\"city\":\"Taipei\"}"}}]}),
                                json!({"role":"tool","tool_call_id":"call-1","content":"{\"temp\":20}"})]);
                        }
                        if kind == "image" {
                            body["messages"][1]["content"] = json!([{"type":"text","text":"read"},{"type":"image_url","image_url":{"url":"data:image/png;base64,AQID"}}]);
                        }
                        let canonical = parse(UpstreamProtocol::Chat, &body, stream);
                        let source_body = old(&canonical, source);
                        let mut request = parse(source, &source_body, stream);
                        request.client = match source {
                            UpstreamProtocol::Chat => ClientProtocol::Chat,
                            UpstreamProtocol::Responses => ClientProtocol::Responses,
                            UpstreamProtocol::Anthropic => ClientProtocol::Anthropic,
                            UpstreamProtocol::Gemini => ClientProtocol::Gemini,
                        };
                        let expected = old(&request, target);
                        let actual = request.upstream_to(target, "provider").unwrap_or_else(|e| {
                            panic!("{source:?}->{target:?} {kind} stream={stream}: {e:?}")
                        });
                        println!(
                            "ZCONV_DIFF {source:?}->{target:?} {kind} stream={stream}\nOLD={expected}\nACTUAL={actual}"
                        );
                        let mut comparable = expected.clone();
                        if target == UpstreamProtocol::Chat {
                            for message in comparable["messages"].as_array_mut().unwrap() {
                                if message.get("tool_call_id").is_some() {
                                    // Old writer carried Anthropic's user role
                                    // into Chat, producing invalid wire. zconv
                                    // correctly emits Chat's required tool role.
                                    message["role"] = json!("tool");
                                }
                            }
                            for message in actual["messages"].as_array().unwrap() {
                                if message.get("tool_call_id").is_some() {
                                    assert_eq!(message["role"], "tool");
                                }
                            }
                        }
                        let mut expected_request = parse(target, &comparable, stream);
                        // zconv direct.rs preserves Chat's non-strict default;
                        // the old writer incorrectly left Responses' different
                        // default implicit. Do not erase the explicit false.
                        if source == UpstreamProtocol::Chat && target == UpstreamProtocol::Responses
                        {
                            for tool in &mut expected_request.tools {
                                if tool.strict.is_none() {
                                    tool.strict = Some(false);
                                }
                            }
                        }
                        let actual_request = parse(target, &actual, stream);
                        if source == UpstreamProtocol::Responses && target == UpstreamProtocol::Chat
                        {
                            for tool in &mut expected_request.tools {
                                if tool.strict.is_none() {
                                    tool.strict = Some(false);
                                }
                            }
                        }
                        assert_eq!(
                            format!("{:?}", actual_request.messages),
                            format!("{:?}", expected_request.messages),
                            "{source:?}->{target:?} {kind}"
                        );
                        assert_eq!(
                            format!("{:?}", actual_request.tools),
                            format!("{:?}", expected_request.tools)
                        );
                        assert_eq!(
                            format!("{:?}", actual_request.tool_choice),
                            format!("{:?}", expected_request.tool_choice)
                        );
                        assert_eq!(actual_request.max_output_tokens, 32);
                        assert_eq!(actual_request.stream, stream);
                        if target == UpstreamProtocol::Chat && stream {
                            assert_eq!(actual["stream_options"]["include_usage"], true);
                        }
                        if target != UpstreamProtocol::Gemini {
                            assert_eq!(actual["model"], "provider");
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn zconv_provider_controls_and_strict_defaults() {
        for strict in [None, Some(false), Some(true)] {
            let mut body = json!({"model":"provider","messages":[{"role":"user","content":"hi"}],"tools":[{"type":"function","function":{"name":"f","parameters":{"type":"object","properties":{}}}}]});
            if let Some(value) = strict {
                body["tools"][0]["function"]["strict"] = json!(value);
            }
            let request = parse(UpstreamProtocol::Chat, &body, false);
            let actual = request
                .upstream_to(UpstreamProtocol::Responses, "provider")
                .unwrap();
            assert_eq!(actual["tools"][0]["strict"], json!(strict.unwrap_or(false)));
            println!("STRICT {strict:?} {actual}");
        }
        for effort in ["none", "minimal", "low", "medium", "high", "xhigh", "max"] {
            for source in [UpstreamProtocol::Chat, UpstreamProtocol::Responses] {
                let body = if source == UpstreamProtocol::Chat {
                    json!({"model":"provider","messages":[{"role":"user","content":"hi"}],"reasoning_effort":effort})
                } else {
                    json!({"model":"provider","input":"hi","reasoning":{"effort":effort}})
                };
                let request = parse(source, &body, false);
                let target = if source == UpstreamProtocol::Chat {
                    UpstreamProtocol::Responses
                } else {
                    UpstreamProtocol::Chat
                };
                let actual = request.upstream_to(target, "provider").unwrap();
                assert_eq!(
                    if target == UpstreamProtocol::Chat {
                        &actual["reasoning_effort"]
                    } else {
                        &actual["reasoning"]["effort"]
                    },
                    effort
                );
                println!("REASONING {source:?}->{target:?} {actual}");
            }
        }
        for parallel in [false, true] {
            let body = json!({"model":"provider","messages":[{"role":"user","content":"hi"}],"tools":[{"type":"function","function":{"name":"f","parameters":{"type":"object","properties":{}}}}],"parallel_tool_calls":parallel});
            let request = parse(UpstreamProtocol::Chat, &body, false);
            let anthropic = request
                .upstream_to(UpstreamProtocol::Anthropic, "provider")
                .unwrap();
            assert_eq!(
                anthropic["tool_choice"]["disable_parallel_tool_use"],
                !parallel
            );
            let back = parse(UpstreamProtocol::Anthropic, &anthropic, false)
                .upstream_to(UpstreamProtocol::Chat, "provider")
                .unwrap();
            assert_eq!(back["parallel_tool_calls"], parallel);
            assert_eq!(
                request
                    .upstream_to(UpstreamProtocol::Gemini, "provider")
                    .is_ok(),
                parallel
            );
            println!("PARALLEL {parallel} {anthropic} BACK={back}");
        }
        for strict in [
            None,
            Some(Value::Null),
            Some(json!(false)),
            Some(json!(true)),
        ] {
            let schema = json!({"type":"object","properties":{"optional":{"type":"string"}},"additionalProperties":true});
            let mut body = json!({"model":"provider","input":"hi","tools":[{"type":"function","name":"f","parameters":schema}]});
            if let Some(value) = &strict {
                body["tools"][0]["strict"] = value.clone();
            }
            let request = parse(UpstreamProtocol::Responses, &body, false);
            let actual = request
                .upstream_to(UpstreamProtocol::Chat, "provider")
                .unwrap();
            let resolved = strict.as_ref().and_then(Value::as_bool).unwrap_or(false);
            assert_eq!(actual["tools"][0]["function"]["strict"], resolved);
            assert_eq!(actual["tools"][0]["function"]["parameters"], schema);
            let native = request
                .upstream_to(UpstreamProtocol::Responses, "provider")
                .unwrap();
            assert_eq!(
                native["tools"][0].get("strict"),
                strict.as_ref().filter(|value| !value.is_null())
            );
            assert_eq!(native["tools"][0]["parameters"], schema);
            println!("CORE_CHAT_ROUTE_STRICT {strict:?} CHAT={actual} NATIVE={native}");
        }
        let preserved = json!({"type":"object","properties":{},"default":{"type":"image_url","image_url":{"url":"x","detail":"auto"}},"examples":[{"type":"input_image","detail":"auto","image_url":"x"}]});
        let schema_request = parse(
            UpstreamProtocol::Chat,
            &json!({"model":"provider","messages":[{"role":"user","content":"hi"}],"tools":[{"type":"function","function":{"name":"f","parameters":preserved}}]}),
            false,
        );
        let native = schema_request
            .upstream_to(UpstreamProtocol::Anthropic, "provider")
            .unwrap();
        assert_eq!(native["tools"][0]["input_schema"], preserved);
        println!("SCHEMA_DEFAULT_PRESERVED {native}");
        let schema = json!({"type":"object","properties":{"x":{"type":"string"}},"additionalProperties":false,"default":{"type":"image_url","image_url":{"url":"x","detail":"auto"}}});
        let body = json!({"model":"provider","messages":[{"role":"user","content":"hi"}],"tools":[{"type":"function","function":{"name":"f","parameters":schema}}],"response_format":{"type":"json_schema","json_schema":{"name":"s","schema":schema}}});
        let request = parse(UpstreamProtocol::Chat, &body, false);
        let gemini = request
            .upstream_to(UpstreamProtocol::Gemini, "provider")
            .unwrap();
        assert_eq!(
            gemini["tools"][0]["functionDeclarations"][0]["parametersJsonSchema"],
            schema
        );
        assert_eq!(
            gemini["generationConfig"],
            old(&request, UpstreamProtocol::Gemini)["generationConfig"]
        );
        // Native Gemini input has never admitted responseSchema controls.
        // Verify only its supported tool-schema reverse direction, retaining
        // the native admission boundary rather than adding a new protocol.
        assert!(
            super::super::native_gemini::parse(
                "provider",
                false,
                &serde_json::to_vec(&gemini).unwrap(),
                &Limits::default()
            )
            .is_err()
        );
        let mut tool_only = gemini.clone();
        for key in ["responseMimeType", "responseSchema", "responseJsonSchema"] {
            tool_only["generationConfig"]
                .as_object_mut()
                .unwrap()
                .remove(key);
        }
        let back = parse(UpstreamProtocol::Gemini, &tool_only, false)
            .upstream_to(UpstreamProtocol::Chat, "provider")
            .unwrap();
        assert_eq!(back["tools"][0]["function"]["parameters"], schema);
        println!("SCHEMA GEMINI={gemini} BACK={back}");
        for detail in ["auto", "high"] {
            let body = json!({"model":"provider","messages":[{"role":"user","content":[{"type":"image_url","image_url":{"url":"data:image/png;base64,AQID","detail":detail}}]}]});
            let request = parse(UpstreamProtocol::Chat, &body, false);
            for target in [UpstreamProtocol::Anthropic, UpstreamProtocol::Gemini] {
                let actual = request.upstream_to(target, "provider");
                assert_eq!(
                    actual.is_ok(),
                    detail == "auto",
                    "{target:?} {detail}: {actual:?}"
                );
                println!("IMAGE_DETAIL {target:?} {detail} {actual:?}");
            }
        }
    }
}

#[cfg(test)]
#[path = "responses_format_tests.rs"]
mod responses_format_tests;

#[cfg(test)]
#[path = "responses_input_id_tests.rs"]
mod responses_input_id_tests;

#[cfg(test)]
mod text_verbosity_tests {
    use super::*;

    #[test]
    fn responses_verbosity_is_forwarded_alongside_the_output_format() {
        let body = br#"{"model":"m","input":"hello","text":{"verbosity":"medium","format":{"type":"json_object"}}}"#;
        let limits = Limits::default();
        for req in [
            Request::parse_deferred_openai(ClientProtocol::Responses, body, &limits),
            Request::parse_responses_ws(body, &limits, false, None),
        ] {
            let request = req.unwrap();
            assert_eq!(
                request
                    .upstream_to(UpstreamProtocol::Responses, "m")
                    .unwrap()["text"],
                json!({"verbosity":"medium","format":{"type":"json_object"}})
            );
            assert_eq!(
                request.upstream_to(UpstreamProtocol::Chat, "m").unwrap()["verbosity"],
                "medium"
            );
        }
        let chat =
            br#"{"model":"m","messages":[{"role":"user","content":"hello"}],"verbosity":"high"}"#;
        let request = Request::parse_deferred_openai(ClientProtocol::Chat, chat, &limits).unwrap();
        assert_eq!(
            request
                .upstream_to(UpstreamProtocol::Responses, "m")
                .unwrap()["text"]["verbosity"],
            "high"
        );
        let invalid = br#"{"model":"m","input":"hello","text":{"verbosity":"maximum"}}"#;
        assert_eq!(
            Request::parse_deferred_openai(ClientProtocol::Responses, invalid, &limits)
                .unwrap_err(),
            RelayError::Invalid("invalid text verbosity")
        );
    }
}

#[cfg(test)]
mod client_context_tests {
    use super::*;

    #[test]
    fn ignores_only_top_level_context_without_forwarding_it() {
        for (client, raw, field) in [
            (ClientProtocol::Responses, br#"{"model":"fixture","input":"Hello","max_output_tokens":16,"context":{"detail":"private-placeholder"},"metadata":{"context":"retain"}}"#.as_slice(), "input"),
            (ClientProtocol::Chat, br#"{"model":"fixture","messages":[{"role":"user","content":"Hello"}],"max_completion_tokens":16,"context":null,"metadata":{"context":"retain"}}"#.as_slice(), "messages"),
        ] {
            let mut request = Request::parse_deferred_openai(client, raw, &Limits::default()).unwrap();
            assert!(request.ignored_client_context);
            request.set_http_passthrough_body(axum::body::Bytes::copy_from_slice(raw)).unwrap();
            let wire: Value = serde_json::from_slice(request.original_http_body.as_deref().unwrap()).unwrap();
            assert!(wire.get("context").is_none());
            assert_eq!(wire["metadata"]["context"], "retain");
            assert!(wire.get(field).is_some());
        }
    }

    #[test]
    fn context_does_not_relax_semantic_or_duplicate_validation() {
        for raw in [
            br#"{"model":"fixture","input":"Hello","context":null,"CONTEXT":{}}"#.as_slice(),
            br#"{"model":"fixture","input":"Hello","context":{},"store":true}"#.as_slice(),
            br#"{"model":"fixture","input":"Hello","context":{},"background":true}"#.as_slice(),
        ] {
            assert!(
                Request::parse_deferred_openai(ClientProtocol::Responses, raw, &Limits::default())
                    .is_err()
            );
        }
        let clean = Request::parse_deferred_openai(
            ClientProtocol::Responses,
            br#"{"model":"fixture","input":"Hello"}"#,
            &Limits::default(),
        )
        .unwrap();
        assert!(!clean.ignored_client_context);
    }
}
