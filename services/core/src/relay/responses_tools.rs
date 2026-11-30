//! Same-wire declarations for client-executed Responses tools.
use super::{InputBlock, RelayError, arguments, boolean, keys, name, string};
use serde::Deserialize;
use serde_json::{Value, value::RawValue};
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
pub(super) struct ResponsesTools {
    wire: Box<RawValue>,
    choice: Value,
}

impl ResponsesTools {
    pub(super) fn parse(
        body: &[u8],
        request: &Value,
        max_tools: usize,
    ) -> Result<Option<Self>, RelayError> {
        let Some(tools) = request["tools"].as_array() else {
            return Ok(None);
        };
        if !tools.iter().any(|tool| {
            matches!(tool["type"].as_str(), Some("custom" | "namespace"))
                || tool.get("defer_loading").is_some()
        }) {
            return Ok(None);
        }
        let mut count = 0;
        let mut top_level = BTreeMap::new();
        for tool in tools {
            let kind = tool["type"]
                .as_str()
                .ok_or(RelayError::Invalid("missing Responses tool type"))?;
            if !matches!(kind, "function" | "custom" | "namespace") {
                return Err(RelayError::Unsupported(
                    "unsupported Responses client tool type",
                ));
            }
            let name = name(&tool["name"])?;
            if top_level.insert(name, kind).is_some() {
                return Err(RelayError::Invalid("duplicate Responses tool name"));
            }
            if kind == "namespace" {
                // Each namespace must contain a callable tool. Its container
                // does not consume an additional slot in the tool budget.
                keys(tool, &["type", "name", "description", "tools"])?;
                string(&tool["description"])?;
                let members = tool["tools"]
                    .as_array()
                    .filter(|list| !list.is_empty())
                    .ok_or(RelayError::Invalid("empty or invalid Responses namespace"))?;
                let mut names = std::collections::BTreeSet::new();
                for member in members {
                    count_tool(&mut count, max_tools)?;
                    if !names.insert(super::name(&member["name"])?) {
                        return Err(RelayError::Invalid("duplicate Responses namespace member"));
                    }
                    validate_leaf(member)?;
                }
            } else {
                count_tool(&mut count, max_tools)?;
                validate_leaf(tool)?;
            }
        }
        let choice = match &request["tool_choice"] {
            Value::Null => Value::String("auto".into()),
            value if matches!(value.as_str(), Some("none" | "auto" | "required")) => value.clone(),
            value if value.is_object() => {
                keys(value, &["type", "name"])?;
                let selected = name(&value["name"])?;
                let kind = value["type"].as_str();
                if !matches!(kind, Some("function" | "custom"))
                    || top_level.get(&selected).copied() != kind
                {
                    return Err(RelayError::Invalid(
                        "tool choice names an unknown Responses tool",
                    ));
                }
                value.clone()
            }
            _ => return Err(RelayError::Unsupported("unsupported Responses tool choice")),
        };

        #[derive(Deserialize)]
        struct Declarations {
            tools: Box<RawValue>,
        }
        let wire = serde_json::from_slice::<Declarations>(body)
            .map_err(|_| RelayError::Invalid("invalid Responses tool declarations"))?
            .tools;
        // Validate the order-preserving wire value too. In particular, reject
        // duplicate object keys before a provider can interpret them differently.
        let limits = zconv::json::Limits::default();
        let mut tokens = vec![zconv::json::Token::EMPTY; wire.get().len().min(limits.max_tokens)];
        zconv::json::parse(wire.get().as_bytes(), &mut tokens, limits)
            .map_err(|_| RelayError::Invalid("invalid or ambiguous Responses tool declarations"))?;
        Ok(Some(Self { wire, choice }))
    }

    pub(super) fn project(&self, payload: &mut Value) -> Result<(), RelayError> {
        payload["tools"] = serde_json::from_str(self.wire.get())
            .map_err(|_| RelayError::Invalid("invalid Responses tool declarations"))?;
        payload["tool_choice"] = self.choice.clone();
        Ok(())
    }

    pub(super) fn wire(&self) -> &str {
        self.wire.get()
    }
}

fn count_tool(count: &mut usize, max: usize) -> Result<(), RelayError> {
    *count += 1;
    if *count > max {
        return Err(RelayError::Limit("too many tools"));
    }
    Ok(())
}

fn validate_leaf(tool: &Value) -> Result<(), RelayError> {
    match tool["type"].as_str() {
        Some("function") => {
            keys(
                tool,
                &[
                    "type",
                    "name",
                    "description",
                    "parameters",
                    "strict",
                    "defer_loading",
                ],
            )?;
            if tool
                .get("parameters")
                .is_some_and(|parameters| !parameters.is_object())
            {
                return Err(RelayError::Invalid("function parameters must be an object"));
            }
            boolean(tool.get("strict"))?;
        }
        Some("custom") => {
            keys(
                tool,
                &["type", "name", "description", "format", "defer_loading"],
            )?;
            if let Some(format) = tool.get("format") {
                match format["type"].as_str() {
                    Some("text") => keys(format, &["type"])?,
                    Some("grammar") => {
                        keys(format, &["type", "definition", "syntax"])?;
                        if !matches!(format["syntax"].as_str(), Some("lark" | "regex")) {
                            return Err(RelayError::Invalid("invalid custom tool grammar syntax"));
                        }
                        string(&format["definition"])?;
                    }
                    _ => return Err(RelayError::Invalid("invalid custom tool format")),
                }
            }
        }
        _ => return Err(RelayError::Unsupported("unsupported Responses client tool")),
    }
    boolean(tool.get("defer_loading"))?;
    if let Some(description) = tool.get("description") {
        string(description)?;
    }
    Ok(())
}

pub(super) fn replay_tool_call(item: &Value, max_input: usize) -> Result<InputBlock, RelayError> {
    let custom = item["type"] == "custom_tool_call";
    let payload = if custom { "input" } else { "arguments" };
    keys(
        item,
        &[
            "type",
            "call_id",
            "name",
            "namespace",
            payload,
            "id",
            "status",
        ],
    )?;
    validate_replayed_item(item)?;
    name(&item["name"])?;
    if let Some(ns) = item.get("namespace").filter(|value| !value.is_null()) {
        name(ns)?;
    }
    if custom {
        if string(&item[payload])?.len() > max_input {
            return Err(RelayError::Limit("custom tool input"));
        }
    } else {
        arguments(&item[payload], max_input)?;
    }
    Ok(InputBlock::ResponsesToolCall {
        id: name(&item["call_id"])?,
        custom,
        item: item.to_string(),
    })
}

pub(super) fn replay_custom_result(item: &Value) -> Result<InputBlock, RelayError> {
    keys(item, &["type", "call_id", "output", "id", "status"])?;
    validate_replayed_item(item)?;
    match &item["output"] {
        Value::String(_) => {}
        Value::Array(parts) => {
            for part in parts {
                keys(part, &["type", "text"])?;
                if part["type"] != "input_text" || !part["text"].is_string() {
                    return Err(RelayError::Unsupported("non-text custom tool result"));
                }
            }
        }
        _ => return Err(RelayError::Invalid("invalid custom tool result")),
    }
    Ok(InputBlock::ResponsesToolResult {
        id: name(&item["call_id"])?,
        item: item.to_string(),
    })
}

fn validate_replayed_item(item: &Value) -> Result<(), RelayError> {
    if let Some(id) = item.get("id").filter(|value| !value.is_null()) {
        name(id)?;
    }
    if item
        .get("status")
        .is_some_and(|status| !status.is_null() && status != "completed")
    {
        return Err(RelayError::Unsupported(
            "only completed Responses history can be replayed",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::{ClientProtocol, Limits, RelayError, Request, UpstreamProtocol};
    use serde_json::{Value, json};

    const BODY: &[u8] = br#"{
      "model":"client-model","stream":true,"max_output_tokens":64,
      "text":{"verbosity":"medium"},
      "input":[
        {"type":"message","role":"user","content":"count these items"},
        {"type":"function_call","call_id":"c1","name":"count","namespace":"inventory","arguments":"{}"},
        {"type":"function_call_output","call_id":"c1","output":"3"},
        {"type":"custom_tool_call","call_id":"c2","name":"format","input":"three"},
        {"type":"custom_tool_call_output","call_id":"c2","output":[{"type":"input_text","text":"3"}]}
      ],
      "tools":[
        {"type":"custom","name":"format","format":{"type":"grammar","syntax":"regex","definition":"[a-z]+"}},
        {"type":"namespace","name":"inventory","description":"Inventory","tools":[
          {"type":"function","name":"count","parameters":{"type":"object","properties":{"z":{"type":"string"},"a":{"type":"integer"}}}}
        ]}
      ],
      "tool_choice":{"type":"custom","name":"format"}
    }"#;

    #[test]
    fn relay_admits_and_preserves_responses_client_tools() {
        let request =
            Request::parse_deferred_openai(ClientProtocol::Responses, BODY, &Limits::default())
                .unwrap();
        let wire = request
            .upstream_body_to(UpstreamProtocol::Responses, "upstream-model")
            .unwrap();
        let original: Value = serde_json::from_slice(BODY).unwrap();
        let projected: Value = serde_json::from_slice(&wire).unwrap();
        assert_eq!(projected["model"], "upstream-model");
        assert_eq!(projected["store"], false);
        assert_eq!(projected["max_output_tokens"], 64);
        assert_eq!(projected["tools"], original["tools"]);
        assert_eq!(projected["text"], original["text"]);
        assert_eq!(projected["tool_choice"], original["tool_choice"]);
        for index in 1..5 {
            assert_eq!(projected["input"][index], original["input"][index]);
        }
        assert!(
            String::from_utf8(wire)
                .unwrap()
                .contains(r#""properties":{"z":{"type":"string"},"a":{"type":"integer"}}"#)
        );
        assert!(
            request
                .upstream_body_to(UpstreamProtocol::Chat, "upstream-model")
                .is_err()
        );
    }

    #[test]
    fn relay_rejects_mismatched_results_and_hosted_namespace_members() {
        let original: Value = serde_json::from_slice(BODY).unwrap();
        let mut body = original.clone();
        body["input"][4]["call_id"] = json!("c1");
        assert!(
            Request::parse(
                ClientProtocol::Responses,
                &serde_json::to_vec(&body).unwrap(),
                &Limits::default(),
            )
            .is_err()
        );
        let mut body = original;
        body["tools"][1]["tools"][0]["type"] = json!("web_search");
        assert!(
            Request::parse(
                ClientProtocol::Responses,
                &serde_json::to_vec(&body).unwrap(),
                &Limits::default(),
            )
            .is_err()
        );
    }

    #[test]
    fn responses_preserves_deferred_tool_declarations() {
        let body = json!({"model":"m","input":"hi","tools":[
            {"type":"function","name":"lookup","parameters":{},"defer_loading":true},
            {"type":"namespace","name":"docs","description":"Docs","tools":[
                {"type":"custom","name":"read","defer_loading":false}
            ]}
        ]});
        let payload = serde_json::to_vec(&body).unwrap();
        let request =
            Request::parse_deferred_openai(ClientProtocol::Responses, &payload, &Limits::default())
                .unwrap();
        let sent: Value = serde_json::from_slice(
            &request
                .upstream_body_to(UpstreamProtocol::Responses, "m")
                .unwrap(),
        )
        .unwrap();
        assert_eq!(sent["tools"], body["tools"]);
        assert!(
            request
                .upstream_body_to(UpstreamProtocol::Chat, "m")
                .is_err()
        );
    }

    #[test]
    fn unsupported_field_reports_only_a_bounded_field_name() {
        let body = br#"{"model":"m","input":"hi","unknown_option":"private value"}"#;
        let error =
            Request::parse_deferred_openai(ClientProtocol::Responses, body, &Limits::default())
                .err()
                .unwrap();
        assert_eq!(
            error.to_string(),
            "unsupported_feature: unsupported field unknown_option"
        );
    }

    #[test]
    fn namespace_members_share_the_callable_tool_budget() {
        let mut body: Value = serde_json::from_slice(BODY).unwrap();
        body["tools"][1]["tools"] = json!(
            (0..127)
                .map(|index| json!({"type":"function","name":format!("tool_{index}")}))
                .collect::<Vec<_>>()
        );
        body["input"] = json!("list the available tools");
        let limits = Limits {
            max_tools: 128,
            ..Limits::default()
        };
        let payload = serde_json::to_vec(&body).unwrap();
        let request =
            Request::parse_deferred_openai(ClientProtocol::Responses, &payload, &limits).unwrap();
        let wire = request
            .upstream_body_to(UpstreamProtocol::Responses, "upstream-model")
            .unwrap();
        let upstream: Value = serde_json::from_slice(&wire).unwrap();
        assert_eq!(upstream["tools"], body["tools"]);

        body["tools"][1]["tools"]
            .as_array_mut()
            .unwrap()
            .push(json!({"type":"function","name":"one_over"}));
        let payload = serde_json::to_vec(&body).unwrap();
        assert!(
            Request::parse_deferred_openai(ClientProtocol::Responses, &payload, &Limits::default())
                .is_ok()
        );
        assert!(matches!(
            Request::parse_deferred_openai(ClientProtocol::Responses, &payload, &limits),
            Err(RelayError::Limit("too many tools"))
        ));
    }
}
