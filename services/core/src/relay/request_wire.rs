//! Canonicalize only transport-level no-ops, preserving native protocol data.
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
use serde_json::{Value, value::RawValue};
use std::{borrow::Cow, collections::BTreeMap};

type Result<T> = serde_json::Result<T>;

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
                        let same = unique_json::parse(raw.get().as_bytes())
                            .ok()
                            .zip(unique_json::parse(value.get().as_bytes()).ok())
                            .is_some_and(|(a, b)| a == b);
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

fn rewrite<'a>(
    body: &'a [u8],
    fields: &[&str],
    diagnostic: bool,
    client: Option<ClientProtocol>,
) -> Result<Cow<'a, [u8]>> {
    let members: Members<'_> = serde_json::from_slice(body)?;
    let mut changed = members.repeated;
    let mut retained = Vec::with_capacity(members.fields.len());
    for (key, raw) in members.fields {
        let text = raw.get().trim();
        // Unknown null SDK placeholders are indistinguishable from omission.
        // Only in the expressly diagnostic client_metadata container may an
        // unknown bounded string be ignored. Non-null controls still fail.
        if !known(&key, fields)
            && (text == "null"
                || (diagnostic
                    && serde_json::from_str::<Value>(text)
                        .is_ok_and(|v| v.as_str().is_some_and(|s| s.len() <= 4096))))
        {
            changed = true;
            continue;
        }
        let projected = if text.starts_with('{')
            && matches!(
                client,
                Some(ClientProtocol::Chat | ClientProtocol::Responses)
            )
            && key == "stream_options"
        {
            rewrite(
                text.as_bytes(),
                &["include_usage", "include_obfuscation"],
                false,
                None,
            )?
        } else if text.starts_with('{')
            && client == Some(ClientProtocol::Responses)
            && key == "client_metadata"
        {
            rewrite(text.as_bytes(), RESPONSES_METADATA, true, None)?
        } else {
            Cow::Borrowed(raw.get().as_bytes())
        };
        changed |= matches!(projected, Cow::Owned(_));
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

pub(crate) fn normalize(client: ClientProtocol, body: &[u8]) -> Result<Cow<'_, [u8]>> {
    rewrite(body, ROOT_FIELDS, false, Some(client))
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
    fn no_op_normalization_keeps_conflicts_semantic_controls_and_user_data() {
        for raw in [
            br#"{"model":"m","model":"other","input":"hi"}"#.as_slice(),
            br#"{"model":"m","MODEL":"m","input":"hi"}"#.as_slice(),
            br#"{"model":"m","input":"hi","unknown_control":true}"#.as_slice(),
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
}
