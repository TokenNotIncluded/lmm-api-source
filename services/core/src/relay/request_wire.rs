//! Ignore unrecognized request-envelope extensions and preserve known protocol data.
//!
//! Native requests should stay native (Magpie); compatibility projection is
//! separate from channel policy (New API). Never apply this to receipts,
//! user tool arguments, JSON schemas, or provider responses.
use super::{ClientProtocol, unique_json};
use serde::{
    Deserialize, Serializer,
    de::{MapAccess, Visitor},
    ser::SerializeMap,
};
use serde_json::value::RawValue;
use std::{borrow::Cow, collections::BTreeMap};

type Result<T> = serde_json::Result<T>;

// Strict JSON equality alone sorts objects, but tool/output schema property
// order can be observable at the provider. Check it before choosing a duplicate.
fn same_request_member(key: &str, left: &[u8], right: &[u8]) -> bool {
    unique_json::parse(left)
        .ok()
        .zip(unique_json::parse(right).ok())
        .is_some_and(|(a, b)| a == b)
        && super::schema_order::duplicate_schema_order_matches(key, left, right)
}

struct Members<'a> {
    fields: Vec<(String, &'a RawValue)>,
    repeated: bool,
}

impl<'de> Deserialize<'de> for Members<'de> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Members<'de>;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("an unambiguous request object")
            }
            fn visit_map<A: MapAccess<'de>>(
                self,
                mut a: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                let mut fields: Vec<(String, &'de RawValue)> = Vec::new();
                let mut seen: BTreeMap<String, usize> = BTreeMap::new();
                let mut repeated = false;
                while let Some(key) = a.next_key::<String>()? {
                    let value = a.next_value::<&'de RawValue>()?;
                    let folded = key.to_ascii_lowercase();
                    if let Some(&i) = seen.get(&folded) {
                        let (previous, raw) = &fields[i];
                        // Never accept case aliases or contradictory values.
                        // Compare strict JSON (not a lossy last-key-wins map).
                        let same =
                            same_request_member(&key, raw.get().as_bytes(), value.get().as_bytes());
                        if previous != &key || !same {
                            return Err(serde::de::Error::custom("conflicting request key"));
                        }
                        repeated = true;
                        continue;
                    }
                    seen.insert(folded, fields.len());
                    fields.push((key, value));
                }
                Ok(Members { fields, repeated })
            }
        }
        d.deserialize_map(V)
    }
}

const ROOT_FIELDS: &[&str] = &[
    "model",
    "messages",
    "input",
    "contents",
    "system",
    "systemInstruction",
    "instructions",
    "stream",
    "stream_options",
    "max_tokens",
    "max_completion_tokens",
    "max_output_tokens",
    "temperature",
    "top_p",
    "top_k",
    "stop",
    "stop_sequences",
    "tools",
    "tool_choice",
    "toolConfig",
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
    "include",
    "prompt_cache_options",
    "client_metadata",
    "text",
    "context",
    "originator",
    "service_tier",
    "serviceTier",
    "speed",
    "inference_geo",
    "safety_identifier",
    "background",
    "background_options",
    "access_programs",
    "storage_routing",
    "image",
    "truncation",
    "previous_response_id",
    "conversation",
    "max_tool_calls",
    "prompt",
    "prompt_cache_retention",
    "logprobs",
    "top_logprobs",
    "logit_bias",
    "seed",
    "presence_penalty",
    "frequency_penalty",
    "thinking",
    "context_management",
    "output_config",
    "container",
    "mcp_servers",
    "cache_control",
    "generationConfig",
    "continuationToken",
    "cacheControl",
    "type",
    "generate",
    "event_id",
    "stream_id",
    "request",
    "response",
    "audio",
    "functions",
    "function_call",
    "prediction",
    "web_search_options",
    "prompt_cache_breakpoint",
    "response_modalities",
    "output_format",
    "betas",
    "refusal_recovery",
    "resume_token",
    "safetySettings",
    "cachedContent",
    "labels",
    "routingConfig",
    "modelArmorConfig",
    "responseMimeType",
    "responseSchema",
    "responseJsonSchema",
    "generation_config",
    "system_instruction",
    "safety_settings",
    "cached_content",
    "tool_config",
    "request_options",
    "payload_policy",
    "allow_speed",
    "upstream_id",
    "channel_id",
    "channel",
    "api_key",
    "apiKey",
    "base_url",
    "baseURL",
    "provider",
    "group",
    "team_id",
    "user_id",
    "account_id",
    "authorization",
    "credential",
    "billing",
    "route",
    "route_id",
    "provider_id",
    "request_id",
    "priority",
    "extra_headers",
    "extra_query",
    "headers",
    "reasoning_budget",
    "moderation",
    "parallel_tool_use",
    "thinking_budget",
    "model_config",
    "output_modalities",
    "max_input_tokens",
    "payer",
    "url",
    "organization",
    "project",
    "token",
    "credential_id",
    "route_version",
    "price",
    "credits",
];

const RESPONSES_METADATA: &[&str] = &[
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
    "originator",
];

fn known(key: &str, fields: &[&str]) -> bool {
    fields.iter().any(|field| key.eq_ignore_ascii_case(field))
}

// Provider envelopes only. Never traverse user schemas, function arguments,
// function results represented as arbitrary JSON, metadata maps, or ciphertext.
// Recognized fields include unsupported standard controls: they must reach the
// existing validators, rather than silently changing routing, spend or meaning.
#[derive(Clone, Copy)]
enum Scope {
    Root,
    Message,
    Part,
    ImageUrl,
    AudioInput,
    AudioOutput,
    Source,
    Tool,
    Function,
    Config,
    Format,
    Stream,
    AnthropicMetadata,
    ClientMetadata,
    Signature,
}

impl Scope {
    fn fields(self) -> &'static [&'static str] {
        match self {
            Self::Root => ROOT_FIELDS,
            Self::Message => &[
                "type",
                "role",
                "content",
                "parts",
                "id",
                "status",
                "phase",
                "name",
                "tool_calls",
                "tool_call_id",
                "function_call",
                "audio",
                "refusal",
                "reasoning_content",
                "reasoning",
                "content_details",
                "provider_metadata",
                "summary",
                "encrypted_content",
                "call_id",
                "arguments",
                "namespace",
                "input",
                "output",
                "author",
                "recipient",
                "output_config",
                "clear_at",
                "prompt_cache_breakpoint",
                "cache_control",
                "annotations",
                "images",
                "item_id",
                "server_tool_use_id",
                "action",
                "result",
                "results",
                "approval_request_id",
                "approve",
                "reason",
                "error",
                "queries",
                "query",
                "code",
                "container_id",
                "server_label",
                "tool_name",
                "file_id",
                "file_ids",
                "search_results",
                "safety_checks",
            ],
            Self::Part => &[
                "type",
                "text",
                "image_url",
                "detail",
                "file_id",
                "file_url",
                "file_data",
                "filename",
                "file",
                "input_audio",
                "audio_url",
                "video_id",
                "video_url",
                "execution",
                "audio",
                "source",
                "cache_control",
                "prompt_cache_breakpoint",
                "citations",
                "annotations",
                "refusal",
                "thinking",
                "signature",
                "id",
                "name",
                "input",
                "content",
                "tool_use_id",
                "is_error",
                "title",
                "context",
                "data",
                "media_type",
                "thought",
                "thoughtSignature",
                "inlineData",
                "fileData",
                "functionCall",
                "functionResponse",
                "executableCode",
                "codeExecutionResult",
                "videoMetadata",
                "mediaResolution",
                "partMetadata",
                "metadata",
                "verbalizationMode",
                "provider_metadata",
                "output",
                "mimeType",
                "server_name",
                "tool_name",
                "tool_use",
                "caller",
                "clear_at",
                "encrypted_content",
                "status",
                "index",
                "start_index",
                "end_index",
            ],
            Self::ImageUrl => &["url", "detail"],
            Self::AudioInput => &[
                "data",
                "format",
                "id",
                "file_id",
                "url",
                "duration",
                "sample_rate",
            ],
            Self::AudioOutput => &[
                "voice",
                "format",
                "speed",
                "instructions",
                "voice_id",
                "type",
                "id",
            ],
            Self::Source => &[
                "type",
                "url",
                "media_type",
                "data",
                "mimeType",
                "fileUri",
                "file_id",
                "content",
                "displayName",
                "filename",
            ],
            Self::Tool => &[
                "type",
                "id",
                "name",
                "description",
                "function",
                "parameters",
                "strict",
                "provider_metadata",
                "input_schema",
                "input_examples",
                "eager_input_streaming",
                "defer_loading",
                "allowed_callers",
                "cache_control",
                "prompt_cache_breakpoint",
                "format",
                "tools",
                "functionDeclarations",
                "googleSearch",
                "googleSearchRetrieval",
                "codeExecution",
                "retrieval",
                "urlContext",
                "fileSearch",
                "fileSearchStoreNames",
                "metadataFilter",
                "retrievalConfig",
                "functionResponse",
                "computerUse",
                "enterpriseWebSearch",
                "googleMaps",
                "mcpServers",
                "functionCallingConfig",
                "mode",
                "allowedFunctionNames",
                "disable_parallel_tool_use",
                "tool_choice",
                "allowed_tools",
                "tool_types",
                "max_uses",
                "max_results",
                "filters",
                "ranking_options",
                "vector_store_ids",
                "search_context_size",
                "user_location",
                "external_web_access",
                "server_label",
                "server_url",
                "connector_id",
                "authorization",
                "headers",
                "require_approval",
                "container",
                "display_width",
                "display_height",
                "display_number",
                "response",
                "responseJsonSchema",
                "parametersJsonSchema",
                "behavior",
                "responseSchema",
            ],
            Self::Function => &[
                "id",
                "name",
                "description",
                "arguments",
                "args",
                "input",
                "response",
                "parameters",
                "parametersJsonSchema",
                "strict",
                "responseSchema",
                "responseJsonSchema",
                "behavior",
                "scheduling",
                "willContinue",
                "parts",
                "thoughtSignature",
                "provider_metadata",
                "defer_loading",
                "allowed_callers",
                "input_examples",
                "cache_control",
                "prompt_cache_breakpoint",
            ],
            Self::Config => &[
                "type",
                "mode",
                "ttl",
                "format",
                "verbosity",
                "effort",
                "summary",
                "enabled",
                "exclude",
                "max_tokens",
                "budget_tokens",
                "display",
                "maxOutputTokens",
                "temperature",
                "topP",
                "topK",
                "stopSequences",
                "candidateCount",
                "thinkingConfig",
                "includeThoughts",
                "thinkingBudget",
                "thinkingLevel",
                "imageConfig",
                "imageSize",
                "aspectRatio",
                "image_size",
                "aspect_ratio",
                "include",
                "responseMimeType",
                "responseSchema",
                "responseJsonSchema",
                "responseModalities",
                "presencePenalty",
                "frequencyPenalty",
                "responseLogprobs",
                "logprobs",
                "seed",
                "speechConfig",
                "mediaResolution",
                "audioTimestamp",
                "enableEnhancedCivicAnswers",
                "routingConfig",
                "modelSelectionConfig",
                "transcriptionConfig",
                "transcriptionMode",
                "skipResponseCache",
                "verbalizationMode",
                "responseFormat",
                "task_budget",
                "budget",
                "edits",
                "clear_at",
                "functionCallingConfig",
                "allowedFunctionNames",
                "retrievalConfig",
                "json_schema",
                "schema",
                "name",
                "description",
                "strict",
                "definition",
                "syntax",
                "lifetime",
                // Explicit cache and billing controls are not harmless extensions.
                "prewarm",
                "price",
                "credits",
                "billing",
                "payer",
                "prompt_cache_breakpoint",
                "negativePrompt",
                "outputMimeType",
            ],
            Self::Format => &[
                "type",
                "name",
                "description",
                "schema",
                "strict",
                "json_schema",
                "definition",
                "syntax",
            ],
            Self::Stream => &["include_usage", "include_obfuscation"],
            Self::AnthropicMetadata => &["user_id"],
            Self::ClientMetadata => RESPONSES_METADATA,
            Self::Signature => &["protocol", "signature"],
        }
    }

    fn child(self, key: &str, client: ClientProtocol) -> Option<Self> {
        match (self, key) {
            (Self::Root, "messages" | "input" | "contents" | "systemInstruction") => {
                Some(Self::Message)
            }
            (Self::Root, "system") => Some(Self::Part),
            (Self::Root, "tools" | "tool_choice" | "toolConfig") => Some(Self::Tool),
            (Self::Root, "stream_options")
                if matches!(client, ClientProtocol::Chat | ClientProtocol::Responses) =>
            {
                Some(Self::Stream)
            }
            (Self::Root, "client_metadata") if client == ClientProtocol::Responses => {
                Some(Self::ClientMetadata)
            }
            (Self::Root, "metadata") if client == ClientProtocol::Anthropic => {
                Some(Self::AnthropicMetadata)
            }
            (
                Self::Root,
                "text"
                | "reasoning"
                | "thinking"
                | "imageConfig"
                | "image_config"
                | "usage"
                | "generationConfig"
                | "output_config"
                | "prompt_cache_options"
                | "cache_control"
                | "cacheControl",
            ) => Some(Self::Config),
            (Self::Root, "response_format") => Some(Self::Format),
            (Self::Root, "audio") => Some(Self::AudioOutput),
            (Self::Part, "input_audio") => Some(Self::AudioInput),
            (Self::Message, "content" | "parts" | "summary" | "output") => Some(Self::Part),
            (Self::Message, "tool_calls" | "function_call") => Some(Self::Tool),
            (Self::Message | Self::Part | Self::Tool | Self::Function, "provider_metadata") => {
                Some(Self::Signature)
            }
            (
                Self::Message | Self::Part | Self::Tool | Self::Function,
                "cache_control" | "prompt_cache_breakpoint",
            ) => Some(Self::Config),
            (Self::Message, "output_config") => Some(Self::Config),
            (Self::Part, "image_url" | "video_url") => Some(Self::ImageUrl),
            (Self::Part, "source" | "inlineData" | "fileData") => Some(Self::Source),
            (Self::Part, "content") => Some(Self::Part),
            (Self::Part, "functionCall" | "functionResponse") => Some(Self::Function),
            (Self::Tool, "function" | "functionDeclarations") => Some(Self::Function),
            (Self::Tool, "tools" | "allowed_tools" | "functionCallingConfig") => Some(Self::Tool),
            (Self::Tool | Self::Config, "format") | (Self::Format, "json_schema") => {
                Some(Self::Format)
            }
            (Self::Config, "thinkingConfig" | "imageConfig" | "json_schema") => Some(Self::Config),
            _ => None,
        }
    }

    fn optional_null(self, key: &str) -> bool {
        // SDKs serialize absent file IDs and image detail as null. A non-null
        // file reference or cache breakpoint remains a real semantic control.
        matches!(
            (self, key),
            (
                Self::Root,
                "access_programs" | "background_options" | "storage_routing" | "image"
            ) | (Self::Part, "file_id" | "detail" | "prompt_cache_breakpoint")
                | (Self::ImageUrl, "detail")
        )
    }
}

// Google's REST examples and SDKs use both protobuf JSON spellings.
// Only documented, explicitly known aliases are canonicalized; never rename
// arbitrary keys inside a schema or function payload.
fn gemini_alias(key: &str) -> Option<&'static str> {
    Some(match key {
        "system_instruction" => "systemInstruction",
        "generation_config" => "generationConfig",
        "tool_config" => "toolConfig",
        "safety_settings" => "safetySettings",
        "cached_content" => "cachedContent",
        "cache_control" => "cacheControl",
        "continuation_token" => "continuationToken",
        "model_armor_config" => "modelArmorConfig",
        "inline_data" => "inlineData",
        "file_data" => "fileData",
        "mime_type" => "mimeType",
        "file_uri" => "fileUri",
        "display_name" => "displayName",
        "function_call" => "functionCall",
        "function_response" => "functionResponse",
        "thought_signature" => "thoughtSignature",
        "executable_code" => "executableCode",
        "code_execution_result" => "codeExecutionResult",
        "video_metadata" => "videoMetadata",
        "media_resolution" => "mediaResolution",
        "part_metadata" => "partMetadata",
        "function_declarations" => "functionDeclarations",
        "function_calling_config" => "functionCallingConfig",
        "allowed_function_names" => "allowedFunctionNames",
        "parameters_json_schema" => "parametersJsonSchema",
        "response_json_schema" => "responseJsonSchema",
        "response_schema" => "responseSchema",
        "will_continue" => "willContinue",
        "google_search" => "googleSearch",
        "google_search_retrieval" => "googleSearchRetrieval",
        "code_execution" => "codeExecution",
        "url_context" => "urlContext",
        "file_search" => "fileSearch",
        "computer_use" => "computerUse",
        "enterprise_web_search" => "enterpriseWebSearch",
        "google_maps" => "googleMaps",
        "mcp_servers" => "mcpServers",
        "max_output_tokens" => "maxOutputTokens",
        "top_p" => "topP",
        "top_k" => "topK",
        "stop_sequences" => "stopSequences",
        "candidate_count" => "candidateCount",
        "thinking_config" => "thinkingConfig",
        "include_thoughts" => "includeThoughts",
        "thinking_budget" => "thinkingBudget",
        "thinking_level" => "thinkingLevel",
        "image_config" => "imageConfig",
        "image_size" => "imageSize",
        "aspect_ratio" => "aspectRatio",
        "response_mime_type" => "responseMimeType",
        "response_modalities" => "responseModalities",
        "presence_penalty" => "presencePenalty",
        "frequency_penalty" => "frequencyPenalty",
        "response_logprobs" => "responseLogprobs",
        "speech_config" => "speechConfig",
        "audio_timestamp" => "audioTimestamp",
        "enable_enhanced_civic_answers" => "enableEnhancedCivicAnswers",
        "routing_config" => "routingConfig",
        "model_selection_config" => "modelSelectionConfig",
        "retrieval_config" => "retrievalConfig",
        "transcription_config" => "transcriptionConfig",
        "transcription_mode" => "transcriptionMode",
        "skip_response_cache" => "skipResponseCache",
        "verbalization_mode" => "verbalizationMode",
        "response_format" => "responseFormat",
        "file_search_store_names" => "fileSearchStoreNames",
        "metadata_filter" => "metadataFilter",
        _ => return None,
    })
}

fn rewrite<'a>(
    body: &'a [u8],
    scope: Scope,
    client: ClientProtocol,
    depth: usize,
) -> Result<Cow<'a, [u8]>> {
    if depth > 64 {
        return Err(serde::de::Error::custom(
            "request envelope too deeply nested",
        ));
    }
    let text = std::str::from_utf8(body)
        .map_err(<serde_json::Error as serde::de::Error>::custom)?
        .trim();
    if text.starts_with('[') && !matches!(scope, Scope::Root) {
        let items: Vec<&RawValue> = serde_json::from_slice(body)?;
        let mut changed = false;
        let mut values = Vec::with_capacity(items.len());
        for item in items {
            let next = rewrite(item.get().as_bytes(), scope, client, depth + 1)?;
            changed |= matches!(next, Cow::Owned(_));
            values.push(next);
        }
        if !changed {
            return Ok(Cow::Borrowed(body));
        }
        let mut out = Vec::with_capacity(body.len());
        out.push(b'[');
        for (i, value) in values.iter().enumerate() {
            if i != 0 {
                out.push(b',');
            }
            out.extend_from_slice(value);
        }
        out.push(b']');
        return Ok(Cow::Owned(out));
    }
    if !text.starts_with('{') && !matches!(scope, Scope::Root) {
        return Ok(Cow::Borrowed(body));
    }
    let members: Members<'_> = serde_json::from_slice(body)?;
    let mut changed = members.repeated;
    let mut retained = Vec::with_capacity(members.fields.len());
    let mut aliases = BTreeMap::<String, usize>::new();
    for (mut key, raw) in members.fields {
        if client == ClientProtocol::Gemini {
            let folded = key.to_ascii_lowercase();
            if folded != key
                && gemini_alias(&folded).is_some_and(|name| scope.fields().contains(&name))
            {
                return Err(serde::de::Error::custom("ambiguous Gemini field spelling"));
            }
            if let Some(canonical) = gemini_alias(&key).filter(|name| scope.fields().contains(name))
            {
                key = canonical.to_owned();
                changed = true;
            }
        }
        let text = raw.get().trim();
        // Ignore unrecognized extension members by default, never forward them.
        // Recognized case variants remain for strict validation; do not guess.
        if !known(&key, scope.fields()) || (text == "null" && scope.optional_null(&key)) {
            changed = true;
            continue;
        }
        let projected = if let Some(child) = scope.child(&key, client) {
            rewrite(raw.get().as_bytes(), child, client, depth + 1)?
        } else {
            Cow::Borrowed(raw.get().as_bytes())
        };
        // An optional control containing *only* discarded extensions must not
        // create a native-only requirement or a malformed empty option. Keep
        // explicitly supplied empty objects and required structured objects.
        if matches!(projected, Cow::Owned(_))
            && projected.as_ref() == b"{}"
            && matches!(
                (scope, key.as_str()),
                (
                    Scope::Root,
                    "stream_options"
                        | "reasoning"
                        | "thinking"
                        | "imageConfig"
                        | "image_config"
                        | "usage"
                        | "prompt_cache_options"
                        | "output_config"
                        | "client_metadata"
                        | "metadata"
                ) | (Scope::Config, "thinkingConfig" | "imageConfig")
            )
        {
            changed = true;
            continue;
        }
        changed |= matches!(projected, Cow::Owned(_));
        if let Some(&i) = aliases.get(&key) {
            let (_, previous): &(String, Cow<'_, [u8]>) = &retained[i];
            let same = same_request_member(&key, previous.as_ref(), projected.as_ref());
            if !same {
                return Err(serde::de::Error::custom("conflicting Gemini field aliases"));
            }
            changed = true;
            continue;
        }
        aliases.insert(key.clone(), retained.len());
        retained.push((key, projected));
    }
    if !changed {
        return Ok(Cow::Borrowed(body));
    }
    let mut out = Vec::with_capacity(body.len());
    let mut serializer = serde_json::Serializer::new(&mut out);
    let mut map = serializer.serialize_map(Some(retained.len()))?;
    for (key, value) in retained {
        let raw: &RawValue = serde_json::from_slice(&value)?;
        map.serialize_entry(&key, raw)?;
    }
    map.end()?;
    Ok(Cow::Owned(out))
}

// Bound the entire incoming envelope before dropping unknown members. RawValue
// deliberately keeps opaque payloads, so a discarded extension must not bypass
// the depth fence in unique_json. JSON syntax is still checked by serde.
fn check_envelope_depth(body: &[u8]) -> Result<()> {
    let mut depth = 0usize;
    let mut quoted = false;
    let mut escaped = false;
    for &byte in body {
        if quoted {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                quoted = false;
            }
            continue;
        }
        match byte {
            b'"' => quoted = true,
            b'{' | b'[' => {
                depth += 1;
                if depth > 128 {
                    return Err(serde::de::Error::custom(
                        "request envelope too deeply nested",
                    ));
                }
            }
            b'}' | b']' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    Ok(())
}

pub(crate) fn normalize(client: ClientProtocol, body: &[u8]) -> Result<Cow<'_, [u8]>> {
    check_envelope_depth(body)?;
    rewrite(body, Scope::Root, client, 0)
}

/// Shared filtering for public non-generative JSON requests. Keep documented
/// controls and authority keys for the endpoint's strict semantic validator.
pub(crate) fn normalize_auxiliary<'a>(
    body: &'a [u8],
    endpoint_fields: &[&str],
) -> Result<Cow<'a, [u8]>> {
    check_envelope_depth(body)?;
    let members: Members<'_> = serde_json::from_slice(body)?;
    let mut changed = members.repeated;
    let retained: Vec<_> = members
        .fields
        .into_iter()
        .filter(|(key, _)| {
            let keep = known(key, ROOT_FIELDS) || known(key, endpoint_fields);
            changed |= !keep;
            keep
        })
        .collect();
    if !changed {
        return Ok(Cow::Borrowed(body));
    }
    let mut out = Vec::with_capacity(body.len());
    let mut serializer = serde_json::Serializer::new(&mut out);
    let mut map = serializer.serialize_map(Some(retained.len()))?;
    for (key, value) in retained {
        map.serialize_entry(&key, value)?;
    }
    map.end()?;
    Ok(Cow::Owned(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relay::{Limits, Request, UpstreamProtocol};
    use serde_json::json;

    #[test]
    fn equal_duplicates_and_neutral_sdk_fields_preserve_native_request() {
        let raw = br#"{"model":"m","model":"m","input":"hi","stream":true,"max_output_tokens":16,"future_sdk_option":null,"client_metadata":{"turn_id":"t","future_diagnostic":"debug"},"tools":[{"type":"function","name":"f","parameters":{"type":"object","properties":{"z":{"type":"string"},"a":{"type":"number"}}}}]}"#;
        let req =
            Request::parse_deferred_openai(ClientProtocol::Responses, raw, &Limits::default())
                .unwrap();
        let adapted = req.upstream_to(UpstreamProtocol::Responses, "m").unwrap();
        assert_eq!(adapted["client_metadata"], json!({"turn_id":"t"}));
        assert_eq!(req.explicit_max_output_tokens, Some(16));
        let mut req = req;
        req.set_http_passthrough_body(axum::body::Bytes::copy_from_slice(raw))
            .unwrap();
        let wire = std::str::from_utf8(req.original_http_body.as_deref().unwrap()).unwrap();
        assert_eq!(wire.matches(r#""model":"m""#).count(), 1);
        assert!(!wire.contains("future_"));
        assert!(wire.find(r#""z":"#).unwrap() < wire.find(r#""a":"#).unwrap());
        let clean = br#"{"model":"m","input":"hi"}"#;
        assert!(matches!(
            normalize(ClientProtocol::Responses, clean).unwrap(),
            Cow::Borrowed(_)
        ));
    }

    #[test]
    fn duplicate_schema_order_is_not_silently_selected() {
        // The same properties in a different order may change generated output.
        // Envelope object key order and insignificant JSON whitespace remain neutral.
        let a = r#"{"type":"object","properties":{"z":{"type":"string"},"a":{"type":"number"}}}"#;
        let b = r#"{"type":"object","properties":{"a":{"type":"number"},"z":{"type":"string"}}}"#;
        for (client, left, right) in [
            (
                ClientProtocol::Chat,
                format!(r#"[{{"type":"function","function":{{"name":"f","parameters":{a}}}}}]"#),
                format!(r#"[{{"type":"function","function":{{"name":"f","parameters":{b}}}}}]"#),
            ),
            (
                ClientProtocol::Responses,
                format!(r#"[{{"type":"function","name":"f","parameters":{a}}}]"#),
                format!(r#"[{{"type":"function","name":"f","parameters":{b}}}]"#),
            ),
            (
                ClientProtocol::Anthropic,
                format!(r#"[{{"name":"f","input_schema":{a}}}]"#),
                format!(r#"[{{"name":"f","input_schema":{b}}}]"#),
            ),
            (
                ClientProtocol::Gemini,
                format!(
                    r#"[{{"functionDeclarations":[{{"name":"f","parametersJsonSchema":{a}}}]}}]"#
                ),
                format!(
                    r#"[{{"functionDeclarations":[{{"name":"f","parametersJsonSchema":{b}}}]}}]"#
                ),
            ),
        ] {
            let conflict = format!(r#"{{"tools":{left},"tools":{right}}}"#);
            assert!(
                normalize(client, conflict.as_bytes()).is_err(),
                "{client:?}"
            );
            let duplicate = format!(r#"{{"tools":{left},"tools": {left}}}"#);
            let out = normalize(client, duplicate.as_bytes()).unwrap();
            let wire = std::str::from_utf8(&out).unwrap();
            assert_eq!(wire.matches(r#""tools":"#).count(), 1);
            assert!(wire.find(r#""z":"#).unwrap() < wire.find(r#""a":"#).unwrap());
        }
        let nested = format!(
            r#"{{"tools":[{{"type":"function","name":"f","parameters":{a},"parameters":{b}}}]}}"#
        );
        assert!(normalize(ClientProtocol::Responses, nested.as_bytes()).is_err());
        let alias = format!(
            r#"{{"tools":[{{"functionDeclarations":[{{"name":"f","parametersJsonSchema":{a},"parameters_json_schema":{b}}}]}}]}}"#
        );
        assert!(normalize(ClientProtocol::Gemini, alias.as_bytes()).is_err());
        let wrapped = format!(
            r#"{{"type":"response.create","request":{{"tools":[{{"type":"function","name":"f","parameters":{a}}}]}},"request":{{"tools":[{{"type":"function","name":"f","parameters":{b}}}]}}}}"#
        );
        assert!(normalize(ClientProtocol::Responses, wrapped.as_bytes()).is_err());
        let format = format!(
            r#"{{"response_format":{{"type":"json_schema","json_schema":{{"name":"f","schema":{a}}}}},"response_format":{{"type":"json_schema","json_schema":{{"name":"f","schema":{b}}}}}}}"#
        );
        assert!(normalize(ClientProtocol::Chat, format.as_bytes()).is_err());
        let harmless =
            br#"{"metadata":{"z":1,"a":2},"metadata":{"a":2,"z":1},"model":"m","model":"\u006d"}"#;
        let normalized = normalize(ClientProtocol::Responses, harmless).unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&normalized).unwrap(),
            serde_json::json!({"metadata":{"z":1,"a":2},"model":"m"})
        );
        let same_schema = format!(
            r#"{{"tools":[{{"name":"f","type":"function","parameters":{a}}}],"tools":[{{"parameters": {a},"type":"function","name":"f"}}]}}"#
        );
        assert!(normalize(ClientProtocol::Responses, same_schema.as_bytes()).is_ok());
    }

    #[test]
    fn no_op_normalization_keeps_conflicts_semantic_controls_and_user_data() {
        for raw in [
            br#"{"model":"m","model":"other","input":"hi"}"#.as_slice(),
            br#"{"model":"m","MODEL":"m","input":"hi"}"#.as_slice(),
            br#"{"model":"m","input":"hi","background":true}"#.as_slice(),
            br#"{"model":"m","input":"hi","stream_options":{"include_usage":true,"include_usage":false}}"#.as_slice(),
        ] {
            assert!(Request::parse_deferred_openai(ClientProtocol::Responses, raw, &Limits::default()).is_err());
        }
        let raw = br#"{"model":"m","input":"hi","speed":null,"metadata":{"custom":"retain"},"tools":[{"type":"function","name":"f","parameters":{"type":"object","properties":{"custom":null}}}]}"#;
        assert_eq!(
            normalize(ClientProtocol::Responses, raw).unwrap().as_ref(),
            raw
        );
    }

    #[test]
    fn discarded_extensions_cannot_bypass_the_incoming_depth_limit() {
        let deep = format!("{}null{}", "[".repeat(256), "]".repeat(256));
        let raw = format!(r#"{{"model":"m","input":"hi","future":{deep}}}"#);
        assert!(normalize(ClientProtocol::Responses, raw.as_bytes()).is_err());
        assert!(normalize_auxiliary(raw.as_bytes(), &[]).is_err());
        let quoted = json!({"model":"m","input":"hi","future":"[\"{".repeat(256)});
        let raw = serde_json::to_vec(&quoted).unwrap();
        assert!(normalize(ClientProtocol::Responses, &raw).is_ok());
        assert!(normalize_auxiliary(&raw, &[]).is_ok());
    }

    #[test]
    fn neutral_fields_apply_to_all_four_client_envelopes() {
        let chat = br#"{"model":"m","messages":[{"role":"user","content":"hi"}],"max_tokens":16,"stream":true,"stream_options":{"include_usage":true,"extra":null,"include_usage":true},"extra":null}"#;
        let req =
            Request::parse_deferred_openai(ClientProtocol::Chat, chat, &Limits::default()).unwrap();
        assert_eq!(
            req.upstream_to(UpstreamProtocol::Chat, "m").unwrap()["stream_options"]["include_usage"],
            true
        );
        let claude = br#"{"model":"m","model":"m","max_tokens":16,"messages":[{"role":"user","content":"hi"}],"new_sdk_control":null}"#;
        assert!(Request::parse(ClientProtocol::Anthropic, claude, &Limits::default()).is_ok());
        let gemini = br#"{"model":"m","model":"m","contents":[{"role":"user","parts":[{"text":"hi"}]}],"new_sdk_control":null}"#;
        assert!(crate::relay::native_gemini::parse("m", false, gemini, &Limits::default()).is_ok());
    }

    #[test]
    fn extensions_are_removed_from_all_four_wire_envelopes_but_payloads_are_not() {
        let url = "data:image/png;base64,AQID";
        let cases = [
            (
                ClientProtocol::Chat,
                UpstreamProtocol::Chat,
                json!({
                    "model":"m","future_root":{"x":true},
                    "messages":[{"role":"user","future_message":42,"content":[{"type":"image_url","future_part":[1],"image_url":{"url":url,"detail":null,"future_image":true}}]}],
                    "tools":[{"type":"function","function":{"name":"f","future_tool":true,"parameters":{"type":"object","properties":{"future_tool":{"type":"string"}}}}}]
                }),
            ),
            (
                ClientProtocol::Responses,
                UpstreamProtocol::Responses,
                json!({
                    "model":"m","future_root":{"x":true},
                    "input":[{"role":"user","future_message":42,"content":[{"type":"input_image","image_url":url,"file_id":null,"detail":null,"future_part":[1]}]}],
                    "tools":[{"type":"function","name":"f","future_tool":true,"parameters":{"type":"object","properties":{"future_tool":{"type":"string"}}}}]
                }),
            ),
            (
                ClientProtocol::Anthropic,
                UpstreamProtocol::Anthropic,
                json!({
                    "model":"m","max_tokens":32,"future_root":{"x":true},
                    "messages":[{"role":"user","future_message":42,"content":[{"type":"image","future_part":[1],"source":{"type":"base64","media_type":"image/png","data":"AQID","future_image":true}}]}],
                    "tools":[{"name":"f","future_tool":true,"input_schema":{"type":"object","properties":{"future_tool":{"type":"string"}}}}]
                }),
            ),
            (
                ClientProtocol::Gemini,
                UpstreamProtocol::Gemini,
                json!({
                    "future_root":{"x":true},
                    "contents":[{"role":"user","future_message":42,"parts":[{"future_part":[1],"inlineData":{"mimeType":"image/png","data":"AQID","future_image":true}}]}],
                    "tools":[{"functionDeclarations":[{"name":"f","future_tool":true,"parametersJsonSchema":{"type":"object","properties":{"future_tool":{"type":"string"}}}}]}]
                }),
            ),
        ];
        for (client, upstream, body) in cases {
            let raw = serde_json::to_vec(&body).unwrap();
            let normalized = normalize(client, &raw).unwrap();
            let normalized_text = std::str::from_utf8(&normalized).unwrap();
            for key in [
                "future_root",
                "future_message",
                "future_part",
                "future_image",
            ] {
                assert!(!normalized_text.contains(key), "{client:?}: {key}");
            }
            assert_eq!(normalized_text.matches("future_tool").count(), 1);
            let mut req = if client == ClientProtocol::Gemini {
                crate::relay::native_gemini::parse("m", false, &raw, &Limits::default()).unwrap()
            } else {
                Request::parse_deferred_openai(client, &raw, &Limits::default()).unwrap()
            };
            req.set_http_passthrough_body(axum::body::Bytes::copy_from_slice(&raw))
                .unwrap();
            let replay = req.original_http_body.as_deref().unwrap();
            assert_eq!(replay, normalized.as_ref());
            let projected = req.upstream_to(upstream, "chosen").unwrap();
            assert!(projected.to_string().contains("AQID"));
            assert!(projected.to_string().contains("future_tool"));
        }
    }

    // Seeded, repeatable mutation of protocol envelope locations, not user payload.
    // Compare conversion with the unmodified request for every upstream protocol.
    #[test]
    fn extension_mutation_stress_preserves_multiturn_vision_projection() {
        use serde_json::Value;
        let image = "data:image/png;base64,AQID";
        let cases = [
            (
                ClientProtocol::Chat,
                "messages",
                "content",
                json!({"model":"m","messages":[{"role":"user","content":[{"type":"text","text":"first"}]},{"role":"assistant","content":"answer"},{"role":"user","content":[{"type":"text","text":"second"},{"type":"image_url","image_url":{"url":image}}]}],"max_tokens":32}),
            ),
            (
                ClientProtocol::Responses,
                "input",
                "content",
                json!({"model":"m","input":[{"role":"user","content":[{"type":"input_text","text":"first"}]},{"role":"assistant","content":[{"type":"output_text","text":"answer"}]},{"role":"user","content":[{"type":"input_text","text":"second"},{"type":"input_image","image_url":image}]}],"max_output_tokens":32}),
            ),
            (
                ClientProtocol::Anthropic,
                "messages",
                "content",
                json!({"model":"m","messages":[{"role":"user","content":[{"type":"text","text":"first"}]},{"role":"assistant","content":"answer"},{"role":"user","content":[{"type":"text","text":"second"},{"type":"image","source":{"type":"base64","media_type":"image/png","data":"AQID"}}]}],"max_tokens":32}),
            ),
            (
                ClientProtocol::Gemini,
                "contents",
                "parts",
                json!({"contents":[{"role":"user","parts":[{"text":"first"}]},{"role":"model","parts":[{"text":"answer"}]},{"role":"user","parts":[{"text":"second"},{"inlineData":{"mimeType":"image/png","data":"AQID"}}]}],"generationConfig":{"maxOutputTokens":32}}),
            ),
        ];
        let upstreams = [
            UpstreamProtocol::Chat,
            UpstreamProtocol::Responses,
            UpstreamProtocol::Anthropic,
            UpstreamProtocol::Gemini,
        ];
        let mut projections = 0;
        for (client, messages, parts, base) in cases {
            let parse = |raw: &[u8]| {
                if client == ClientProtocol::Gemini {
                    crate::relay::native_gemini::parse("m", false, raw, &Limits::default())
                } else {
                    Request::parse_deferred_openai(client, raw, &Limits::default())
                }
            };
            let raw = serde_json::to_vec(&base).unwrap();
            let original = parse(&raw).unwrap();
            let expected: Vec<_> = upstreams
                .iter()
                .map(|p| original.upstream_to(*p, "chosen"))
                .collect();
            assert!(
                expected.iter().all(|result| result.is_ok()),
                "{client:?}: {expected:?}"
            );
            for seed in 0..256u64 {
                let mut changed = base.clone();
                let mut state = seed.wrapping_add(0x9e3779b97f4a7c15);
                for slot in 0..8 {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    let marker = format!("x_sdk_future_{seed}_{slot}");
                    let value = match state % 5 {
                        0 => Value::Null,
                        1 => json!(state),
                        2 => json!({"nested":[null,{"arbitrary":"值🚀"}]}),
                        3 => json!([true, "text", state]),
                        _ => json!("🚀\n\r quote \""),
                    };
                    let target = match state % 4 {
                        0 => &mut changed,
                        1 => &mut changed[messages][0],
                        2 => &mut changed[messages][2][parts][0],
                        _ => &mut changed[messages][2][parts][1],
                    };
                    target[marker] = value;
                }
                let input = serde_json::to_vec(&changed).unwrap();
                let normalized = normalize(client, &input).unwrap();
                assert_eq!(
                    serde_json::from_slice::<Value>(&normalized).unwrap(),
                    base,
                    "{client:?} seed {seed}"
                );
                assert_eq!(
                    normalize(client, &normalized).unwrap().as_ref(),
                    normalized.as_ref()
                );
                let actual = parse(&input).unwrap();
                for (p, baseline) in upstreams.iter().zip(&expected) {
                    assert_eq!(
                        &actual.upstream_to(*p, "chosen").unwrap(),
                        baseline.as_ref().unwrap(),
                        "{client:?} -> {p:?}, seed {seed}"
                    );
                    projections += 1;
                }
            }
        }
        assert_eq!(projections, 4096);
        println!("extension_mutation_stress projections={projections} seeds=1024");
    }

    #[test]
    fn standard_unsupported_controls_and_malformed_known_values_stay_visible() {
        for (client, body) in [
            (
                ClientProtocol::Chat,
                json!({"model":"m","messages":[{"role":"user","content":[{"type":"image_url","image_url":{"url":42}}]}]}),
            ),
            (
                ClientProtocol::Chat,
                json!({"model":"m","messages":[{"role":"user","content":[{"type":"image_url","image_url":{"url":"data:image/png;base64,AQID"},"prompt_cache_breakpoint":{"mode":"explicit"}}]}]}),
            ),
            (
                ClientProtocol::Responses,
                json!({"model":"m","input":[{"role":"user","content":[{"type":"input_image","image_url":"https://example.org/image.png","file_id":"file_other_user"}]}]}),
            ),
            (
                ClientProtocol::Responses,
                json!({"model":"m","input":"hi","background":true}),
            ),
            (
                ClientProtocol::Anthropic,
                json!({"model":"m","max_tokens":32,"messages":[{"role":"user","content":"hi"}],"container":"foreign"}),
            ),
            (
                ClientProtocol::Gemini,
                json!({"contents":[{"parts":[{"text":"hi"}]}],"safetySettings":[{"category":"HARM_CATEGORY_HARASSMENT","threshold":"BLOCK_NONE"}]}),
            ),
            (
                ClientProtocol::Gemini,
                json!({"contents":[{"parts":[{"fileData":{"mimeType":"image/png","fileUri":"gs://foreign/image"}}]}]}),
            ),
        ] {
            let raw = serde_json::to_vec(&body).unwrap();
            let parsed = if client == ClientProtocol::Gemini {
                crate::relay::native_gemini::parse("m", false, &raw, &Limits::default())
            } else {
                Request::parse_deferred_openai(client, &raw, &Limits::default())
            };
            assert!(parsed.is_err(), "{client:?}: {body}");
        }
    }

    #[test]
    fn current_responses_controls_do_not_disappear_as_extensions() {
        use serde_json::Value;
        for (key, value) in [
            ("access_programs", json!({"cyber":"standard"})),
            ("background_options", json!({"completion_window":"2h"})),
            ("storage_routing", json!({"type":"customer"})),
            ("image", json!({"detail":"original"})),
        ] {
            let mut request = json!({"model":"m","input":"hi","sdk_extension":1});
            request[key] = value.clone();
            let raw = serde_json::to_vec(&request).unwrap();
            let normalized = normalize(ClientProtocol::Responses, &raw).unwrap();
            let parsed: Value = serde_json::from_slice(&normalized).unwrap();
            assert_eq!(parsed[key], value);
            assert!(parsed.get("sdk_extension").is_none());
            assert!(Request::parse(ClientProtocol::Responses, &raw, &Limits::default()).is_err());
        }
    }

    #[test]
    fn arbitrary_tool_payloads_and_schema_order_are_opaque() {
        let raw = br#"{"model":"m","messages":[{"role":"user","content":"hi"},{"role":"assistant","tool_calls":[{"id":"call_1","type":"function","function":{"name":"f","arguments":"{\"now_unknown\":42}","unknown_transport":"omit"}}]},{"role":"tool","tool_call_id":"call_1","content":"{\"now_unknown\":true}"}],"tools":[{"type":"function","function":{"name":"f","parameters":{"type":"object","properties":{"z":{"type":"string"},"now_unknown":{"type":"boolean"},"a":{"type":"number"}}}}}],"mystery":true}"#;
        let wire = normalize(ClientProtocol::Chat, raw).unwrap();
        let wire = std::str::from_utf8(&wire).unwrap();
        assert!(!wire.contains("unknown_transport"));
        assert!(!wire.contains("mystery"));
        assert_eq!(wire.matches("now_unknown").count(), 3);
        assert!(wire.find(r#""z":"#).unwrap() < wire.find(r#""a":"#).unwrap());
        let req = Request::parse_deferred_openai(
            ClientProtocol::Chat,
            wire.as_bytes(),
            &Limits::default(),
        )
        .unwrap();
        assert!(req.upstream_to(UpstreamProtocol::Chat, "chosen").is_ok());
    }

    #[test]
    fn gemini_documented_snake_case_is_canonical_and_conflicts_fail() {
        let raw = br#"{"model":"models/m","system_instruction":{"parts":[{"text":"system"}]},"contents":[{"parts":[{"inline_data":{"mime_type":"image/png","data":"AQID"}}]}],"generation_config":{"max_output_tokens":32,"maxOutputTokens":32,"thinking_config":{"include_thoughts":true,"thinking_level":"low"}}}"#;
        let mut req =
            crate::relay::native_gemini::parse("m", false, raw, &Limits::default()).unwrap();
        assert_eq!(req.explicit_max_output_tokens, Some(32));
        req.set_http_passthrough_body(axum::body::Bytes::copy_from_slice(raw))
            .unwrap();
        let wire: serde_json::Value =
            serde_json::from_slice(req.original_http_body.as_deref().unwrap()).unwrap();
        assert!(wire.get("model").is_none());
        assert_eq!(wire["generationConfig"]["maxOutputTokens"], 32);
        assert_eq!(
            wire["contents"][0]["parts"][0]["inlineData"]["mimeType"],
            "image/png"
        );
        assert_eq!(
            wire["generationConfig"]["thinkingConfig"]["includeThoughts"],
            true
        );
        assert!(wire.get("generation_config").is_none());
        for bad in [
            br#"{"contents":[{"parts":[{"text":"hi"}]}],"generation_config":{"max_output_tokens":32,"maxOutputTokens":64}}"#.as_slice(),
            br#"{"contents":[{"parts":[{"inline_data":{"mime_type":"image/png","mimeType":"image/jpeg","data":"AQID"}}]}]}"#.as_slice(),
            br#"{"model":"models/foreign","contents":[{"parts":[{"text":"hi"}]}]}"#.as_slice(),
            br#"{"contents":[{"parts":[{"text":"hi"}]}],"generation_config":{"response_mime_type":"application/json"}}"#.as_slice(),
        ] {
            assert!(crate::relay::native_gemini::parse("m", false, bad, &Limits::default()).is_err());
        }
    }
}
