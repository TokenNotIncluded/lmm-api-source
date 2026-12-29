use super::*;
use serde_json::{Value, json};

fn parse(body: &Value) -> Result<Request, RelayError> {
    Request::parse_deferred_openai(
        ClientProtocol::Responses,
        &serde_json::to_vec(body).unwrap(),
        &Limits::default(),
    )
}

fn first_turn() -> Value {
    json!({
        "model": "lmm/gpt-6.1-sol",
        "input": [{"role":"user", "content":[{"type":"input_text","text":"hi"}]}],
        "store":false,"stream":true,"reasoning":{"effort":"medium","summary":"auto"},
        "include":["reasoning.encrypted_content"],"prompt_cache_key":"example-session",
        "tools":[{"type":"function","name":"read","description":"Read a file",
            "parameters":{"type":"object","properties":{"path":{"type":"string"}}},"strict":false}]
    })
}

#[test]
fn codex_client_metadata_stays_on_responses_and_keeps_tool_gates() {
    let mut body = first_turn();
    body["client_metadata"] = json!({
        "turn_id":"synthetic-turn", "root_turn_id":"synthetic-root", "session_id":"synthetic-session",
        "thread_id":"synthetic-thread", "x-codex-window-id":"window",
        "x-codex-installation-id":"installation", "x-codex-turn-metadata":"{}"
    });
    let request = parse(&body).unwrap();
    let responses = request
        .upstream_to(UpstreamProtocol::Responses, "m")
        .unwrap();
    assert_eq!(responses["client_metadata"], body["client_metadata"]);
    let chat = request.upstream_to(UpstreamProtocol::Chat, "m").unwrap();
    assert!(chat.get("client_metadata").is_none());
    for kind in ["namespace", "web_search"] {
        let mut unsupported = body.clone();
        unsupported["tools"] = json!([{"type":kind}]);
        assert!(parse(&unsupported).is_err());
    }
    for bad in [
        json!({"turn_id":true}),
        json!({"turn_id":"x".repeat(4097)}),
        json!([]),
    ] {
        body["client_metadata"] = bad;
        assert!(parse(&body).is_err());
    }
}

#[test]
fn pi_responses_first_turn_projects_preferences_without_changing_spend_or_tools() {
    for mode in ["auto", "concise", "detailed"] {
        let mut body = first_turn();
        body["reasoning"]["summary"] = json!(mode);
        let request = parse(&body).unwrap();
        assert!(request.explicit_max_output_tokens.is_none());
        assert_eq!(
            request.legacy_precharge_body.as_deref().unwrap(),
            serde_json::to_vec(&body).unwrap()
        );
        let wire = request
            .upstream_to(UpstreamProtocol::Responses, "supplier-model")
            .unwrap();
        assert_eq!(wire["reasoning"], body["reasoning"]);
        assert_eq!(wire["store"], false);
        assert_eq!(wire["stream"], true);
        assert_eq!(wire["tools"][0]["name"], "read");
        assert_eq!(wire["prompt_cache_key"], body["prompt_cache_key"]);
        assert!(wire.get("include").is_none());
        let chat = request
            .upstream_to(UpstreamProtocol::Chat, "supplier-model")
            .unwrap();
        assert_eq!(chat["reasoning_effort"], "medium");
        assert_eq!(chat["tools"][0]["function"]["name"], "read");
        assert_eq!(chat["stream_options"]["include_usage"], true);
        assert!(chat.get("reasoning").is_none() && chat.get("include").is_none());
    }
}

#[test]
fn pi_responses_replays_completed_assistant_and_tool_items_in_order() {
    let mut body = first_turn();
    let items = body["input"].as_array_mut().unwrap();
    let public_id = format!("rs_resp_{}_1", "a".repeat(64));
    items.extend([
        json!({"id":public_id,"type":"reasoning","summary":[{"type":"summary_text","text":"display detail"}],"content":[],"status":"completed"}),
        json!({"id":"msg_a","type":"message","role":"assistant","status":"completed","phase":"commentary","content":[{"type":"output_text","text":"checking","annotations":[]}]}),
        json!({"id":"fc_public","type":"function_call","status":"completed","call_id":"call_a","name":"read","arguments":"{\"path\":\"hello\"}"}),
        json!({"type":"function_call_output","call_id":"call_a","output":"hello"}),
        json!({"id":"msg_b","type":"message","role":"assistant","status":"completed","phase":"final_answer","content":[{"type":"output_text","text":"answer","annotations":[]}]}),
        json!({"role":"user","content":[{"type":"input_text","text":"next"}]}),
    ]);
    let request = parse(&body).unwrap();
    let wire = request
        .upstream_to(UpstreamProtocol::Responses, "supplier-model")
        .unwrap();
    let items = wire["input"].as_array().unwrap();
    assert_eq!(items.len(), 6);
    assert_eq!(items[1]["phase"], "commentary");
    assert_eq!(items[1]["content"][0]["text"], "checking");
    assert_eq!(items[2]["call_id"], "call_a");
    assert_eq!(items[2]["arguments"], "{\"path\":\"hello\"}");
    assert_eq!(items[3]["output"], "hello");
    assert_eq!(items[4]["phase"], "final_answer");
    assert_eq!(items[5]["content"][0]["text"], "next");
    assert!(!wire.to_string().contains("display detail"));
    assert!(
        request
            .upstream_to(UpstreamProtocol::Chat, "supplier-model")
            .is_err()
    );

    body["input"][2].as_object_mut().unwrap().remove("phase");
    let chat = parse(&body)
        .unwrap()
        .upstream_to(UpstreamProtocol::Chat, "supplier-model")
        .unwrap();
    assert!(
        chat["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["tool_call_id"] == "call_a" && item["content"] == "hello")
    );
}

#[test]
fn codex_responses_replays_display_only_reasoning_without_item_id() {
    for reasoning in [
        json!({"type":"reasoning","summary":[{"type":"summary_text","text":"checking"}],"content":null,"encrypted_content":null}),
        json!({"id":null,"type":"reasoning","summary":[{"type":"summary_text","text":"checking"}]}),
        json!({"id":"rs_provider","type":"reasoning","summary":[{"type":"summary_text","text":"checking"}]}),
        json!({"type":"reasoning","summary":[],"content":[{"type":"reasoning_text","text":"checking"}]}),
        json!({"id":format!("rs_resp_{}_0", "c".repeat(64)),"type":"reasoning","summary":[],"content":[{"type":"reasoning_text","text":"checking"}]}),
        json!({"type":"reasoning","content":[{"type":"text","text":"checking"}]}),
    ] {
        let mut body = first_turn();
        let items = body["input"].as_array_mut().unwrap();
        items.extend([
            reasoning,
            json!({"id":"fc_public","type":"function_call","status":"completed","call_id":"call_a","name":"read","arguments":"{\"path\":\"hello\"}"}),
            json!({"type":"function_call_output","call_id":"call_a","output":"hello"}),
        ]);
        let request = parse(&body).unwrap();
        let wire = request
            .upstream_to(UpstreamProtocol::Responses, "supplier-model")
            .unwrap();
        let wire_items = wire["input"].as_array().unwrap();
        assert_eq!(wire_items.len(), 3);
        assert_eq!(wire_items[1]["call_id"], "call_a");
        assert_eq!(wire_items[2]["output"], "hello");
        assert!(!wire.to_string().contains("checking"));
    }
}

#[test]
fn pi_responses_keeps_provider_state_status_and_tool_validation() {
    for extra in [
        json!({"previous_response_id":"resp_other"}),
        json!({"store":true}),
        json!({"include":["other.contract"]}),
        json!({"reasoning":{"effort":"medium","summary":true}}),
        json!({"input":[{"type":"reasoning","summary":[],"encrypted_content":"opaque"}]}),
        json!({"input":[{"type":"reasoning","id":format!("rs_resp_{}_0", "c".repeat(64)),"summary":[], "encrypted_content":"opaque"}]}),
        json!({"input":[{"type":"reasoning","summary":[],"content":[{"type":"encrypted_content","text":"private"}]}]}),
        json!({"input":[{"type":"reasoning","id":123,"summary":[]}]}),
        json!({"input":[{"type":"message","role":"assistant","status":"in_progress","content":"unfinished"}]}),
        json!({"input":[{"type":"function_call","name":"f","call_id":"a","arguments":"not-json","status":"completed"}]}),
        json!({"input":[{"type":"function_call_output","call_id":"unpaired","output":"no"}]}),
        json!({"input":[{"type":"item_reference","id":"other"}]}),
    ] {
        let mut body = first_turn();
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        assert!(parse(&body).is_err(), "{body}");
    }
}

#[test]
fn sdk_fields_responses_normalizes_defaults_without_changing_limits_or_history() {
    let body = json!({"model":"m","input":[{"role":"user","status":"completed","id":null,"content":"hi"}],
        "stream":true,"stream_options":{"include_usage":true},"metadata":{"source":"sdk"},
        "user":"client","reasoning_effort":"medium","max_tokens":128,"store":false,
        "client_metadata":{"x-codex-thread-id":"bounded"},"previous_response_id":null,
        "background":false,"truncation":"disabled","prompt_cache_retention":null});
    let request = parse(&body).unwrap();
    assert_eq!(request.explicit_max_output_tokens, Some(128));
    assert_eq!(request.reasoning_effort.as_deref(), Some("medium"));
    let wire = request
        .upstream_to(UpstreamProtocol::Responses, "m")
        .unwrap();
    assert_eq!(wire["metadata"], body["metadata"]);
    assert_eq!(wire["user"], body["user"]);
    assert!(wire["stream_options"]["include_usage"].is_null());
    let chat = request.upstream_to(UpstreamProtocol::Chat, "m").unwrap();
    assert!(chat.get("metadata").is_none() && chat.get("user").is_none());
    for extras in [
        json!({"max_output_tokens":32}),
        json!({"reasoning":{"effort":"low"}}),
        json!({"stream_options":{"include_usage":"yes"}}),
        json!({"background":true}),
        json!({"metadata":{"nested":[]}}),
        json!({"metadata":{"k":"a".repeat(513)}}),
        json!({"truncation":"auto"}),
        json!({"prompt_cache_retention":"24h"}),
        json!({"max_tokens":1}),
    ] {
        let mut bad = body.clone();
        bad.as_object_mut()
            .unwrap()
            .extend(extras.as_object().unwrap().clone());
        assert!(parse(&bad).is_err(), "{extras}");
    }
    let err =
        parse(&json!({"model":"m","input":"hi","conversation":"private-marker"})).unwrap_err();
    assert_eq!(err.json()["error"]["param"], "conversation");
    assert!(!err.json().to_string().contains("private-marker"));
}

#[test]
fn sdk_fields_chat_rejects_non_neutral_controls_and_preserves_usage() {
    let mut body = json!({"model":"m","messages":[{"role":"user","content":"hi"}],"stream":true,
        "max_output_tokens":128,"stream_options":{"include_usage":true},"metadata":{"k":"v"},
        "n":null,"frequency_penalty":0.0,"presence_penalty":0,"logit_bias":{},"logprobs":false,"seed":null});
    let parse_chat = |v: &Value| {
        Request::parse_deferred_openai(
            ClientProtocol::Chat,
            &serde_json::to_vec(v).unwrap(),
            &Limits::default(),
        )
    };
    let req = parse_chat(&body).unwrap();
    assert_eq!(req.max_output_tokens, 128);
    let wire = req.upstream_to(UpstreamProtocol::Chat, "m").unwrap();
    assert_eq!(wire["stream_options"]["include_usage"], true);
    assert_eq!(wire["metadata"], body["metadata"]);
    for (key, val) in [
        ("logprobs", json!(true)),
        ("frequency_penalty", json!(0.2)),
        ("max_tokens", json!(24)),
        ("n", json!(2)),
    ] {
        let mut bad = body.clone();
        bad[key] = val;
        assert!(parse_chat(&bad).is_err());
    }
    body["stream_options"] = json!({"include_usage":false,"unknown":null});
    assert!(parse_chat(&body).is_ok());
    body["stream_options"]["unknown"] = json!(true);
    assert!(parse_chat(&body).is_ok());
}
#[test]
fn sdk_fields_anthropic_nullable_controls_and_custom_tools_keep_schema() {
    let mut body = json!({"model":"claude","max_tokens":128,"system":null,"temperature":null,"top_p":null,
        "metadata":null,"thinking":null,"output_config":null,"mcp_servers":[],
        "messages":[{"role":"user","content":"hello"}],"tools":[{"type":"custom","name":"read","strict":true,
        "input_schema":{"type":"object","properties":{"metadata":{"type":"string"}}}}]});
    let claude = |v: &Value| {
        Request::parse(
            ClientProtocol::Anthropic,
            &serde_json::to_vec(v).unwrap(),
            &Limits::default(),
        )
    };
    let req = claude(&body).unwrap();
    let wire = req
        .upstream_to(UpstreamProtocol::Anthropic, "claude")
        .unwrap();
    assert_eq!(wire["tools"][0]["strict"], true);
    assert_eq!(
        wire["tools"][0]["input_schema"],
        body["tools"][0]["input_schema"]
    );
    body["tools"][0]["type"] = json!("web_search_20250305");
    assert!(claude(&body).is_err());
}

fn complete_tool_result_body() -> Value {
    json!({"model":"tool-fixture","max_output_tokens":32,"input":[
        {"role":"user","content":"fixture"},
        {"type":"function_call","id":"fc_fixture","status":"completed","name":"read","arguments":"{\"id\":\"retain nested argument\"}","call_id":"call_fixture"},
        {"type":"function_call_output","id":"fco_fixture","status":"completed","call_id":"call_fixture","output":"literal tool result"}
    ]})
}

#[test]
fn inline_function_result_item_metadata_is_not_the_tool_pairing_authority() {
    for item_id in [json!("fco_fixture"), Value::Null] {
        let mut body = complete_tool_result_body();
        body["input"][2]["id"] = item_id;
        let raw = serde_json::to_vec(&body).unwrap();
        let mut request = parse(&body).unwrap();
        let project = |json: &Value| {
            let result = json["input"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["type"] == "function_call_output")
                .unwrap();
            assert_eq!(result["call_id"], "call_fixture");
            assert_eq!(result["output"], "literal tool result");
            assert!(result.get("id").is_none() && result.get("status").is_none());
        };
        project(
            &request
                .upstream_to(UpstreamProtocol::Responses, "tool-fixture")
                .unwrap(),
        );
        let chat = request
            .upstream_to(UpstreamProtocol::Chat, "provider")
            .unwrap();
        let result = chat["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["role"] == "tool")
            .unwrap();
        assert_eq!(result["tool_call_id"], "call_fixture");
        assert_eq!(result["content"], "literal tool result");
        assert!(result.get("id").is_none() && result.get("status").is_none());

        request
            .set_http_passthrough_body(raw.clone().into())
            .unwrap();
        let route = Route::new(
            "fixture".into(),
            UpstreamProtocol::Responses,
            "https://fixture.invalid/v1/responses",
            "tool-fixture".into(),
            "synthetic",
            1,
        )
        .unwrap()
        .with_payload_policy(crate::routing::PayloadPolicy::Passthrough);
        let encoded = request.passthrough_body(&route).unwrap();
        let output: Value = serde_json::from_slice(&encoded).unwrap();
        project(&output);
        assert_eq!(output["input"][1], body["input"][1]);
        assert_eq!(
            request.legacy_precharge_body.as_deref(),
            Some(raw.as_slice())
        );
    }
}

#[test]
fn inline_function_result_item_metadata_cannot_admit_orphan_or_incomplete_history() {
    let base = complete_tool_result_body();
    for (key, val) in [
        ("id", json!(17)),
        ("id", json!("bad ID")),
        ("id", json!("a".repeat(129))),
        ("status", json!("in_progress")),
        ("status", json!("incomplete")),
        ("call_id", json!("fco_fixture")),
        ("role", json!("user")),
        (
            "output",
            json!([{"type":"unknown_tool_part","text":"unsupported output"}]),
        ),
    ] {
        let mut body = base.clone();
        body["input"][2][key] = val;
        assert!(parse(&body).is_err(), "{body}");
    }
    // Well-formed structured content is supported on native Responses.
    let mut structured = base.clone();
    structured["input"][2]["output"] = json!([{"type":"input_text","text":"rich tool result"}]);
    let projected = parse(&structured)
        .unwrap()
        .upstream_to(UpstreamProtocol::Responses, "tool-fixture")
        .unwrap();
    let result = projected["input"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["type"] == "function_call_output")
        .unwrap();
    assert_eq!(result["call_id"], "call_fixture");
    assert_eq!(result["output"], structured["input"][2]["output"]);
    assert!(result.get("id").is_none() && result.get("status").is_none());
    structured["input"][2]["call_id"] = json!("not_paired");
    assert!(parse(&structured).is_err());
    for field in ["output", "call_id"] {
        let mut body = base.clone();
        body["input"][2].as_object_mut().unwrap().remove(field);
        assert!(parse(&body).is_err(), "{body}");
    }
    let mut duplicate = base.clone();
    duplicate["input"].as_array_mut().unwrap().push(json!({
        "type":"function_call_output","id":"different_item_id","call_id":"call_fixture","output":"duplicate"
    }));
    assert!(matches!(
        parse(&duplicate),
        Err(RelayError::Invalid("orphan or duplicate tool result"))
    ));
    let mut referenced = base.clone();
    referenced["input"][2] = json!({"type":"item_reference","id":"fco_fixture"});
    assert!(parse(&referenced).is_err());
    let raw_dupe = serde_json::to_string(&base).unwrap().replace(
        r#""id":"fco_fixture""#,
        r#""id":"fco_fixture","id":"different""#,
    );
    assert!(
        Request::parse_deferred_openai(
            ClientProtocol::Responses,
            raw_dupe.as_bytes(),
            &Limits::default()
        )
        .is_err()
    );
}

fn codex_agent_fixture(author: &str) -> Value {
    json!({"type":"agent_message","id":format!("msg_{author}"),"author":author,
           "recipient":"synthetic-parent","content":[{"type":"input_text","text":"synthetic review result"}]})
}

#[test]
fn codex_plaintext_agent_message_replays_only_on_native_responses() {
    let mut body = complete_tool_result_body();
    let one = codex_agent_fixture("fixture_child_a");
    let two = codex_agent_fixture("fixture_child_b");
    let input = body["input"].as_array_mut().unwrap();
    input.insert(1, one.clone());
    input.insert(3, two.clone());
    input.extend([
        json!({"type":"function_call","name":"read","arguments":"{}","call_id":"call_b"}),
        json!({"type":"function_call_output","id":"fco_b","call_id":"call_b","output":"second complete result"}),
    ]);
    let raw = serde_json::to_vec(&body).unwrap();
    let mut request = parse(&body).unwrap();
    let wire = request
        .upstream_to(UpstreamProtocol::Responses, "tool-fixture")
        .unwrap();
    assert_eq!(wire["input"][1], one);
    assert_eq!(wire["input"][3], two);
    assert_eq!(wire["input"][2]["call_id"], "call_fixture");
    assert_eq!(wire["input"][4]["call_id"], "call_fixture");
    assert_eq!(wire["input"][5]["call_id"], "call_b");
    assert_eq!(wire["input"][6]["call_id"], "call_b");
    assert!(wire["input"][6].get("id").is_none());
    for target in [
        UpstreamProtocol::Chat,
        UpstreamProtocol::Anthropic,
        UpstreamProtocol::Gemini,
    ] {
        assert!(matches!(
            request.upstream_to(target, "provider"),
            Err(RelayError::Unsupported(
                "Responses agent messages require a native Responses route"
            ))
        ));
    }
    request
        .set_http_passthrough_body(raw.clone().into())
        .unwrap();
    let route = Route::new(
        "fixture".into(),
        UpstreamProtocol::Responses,
        "https://fixture.invalid/v1/responses",
        "tool-fixture".into(),
        "synthetic",
        1,
    )
    .unwrap()
    .with_payload_policy(crate::routing::PayloadPolicy::Passthrough);
    let raw_wire: Value =
        serde_json::from_slice(&request.passthrough_body(&route).unwrap()).unwrap();
    assert_eq!(raw_wire["input"][1], one);
    assert_eq!(raw_wire["input"][3], two);
    assert!(raw_wire["input"][4].get("id").is_none());
    assert_eq!(
        request.legacy_precharge_body.as_deref(),
        Some(raw.as_slice())
    );
}

#[test]
fn codex_plaintext_agent_message_rejects_nested_ciphertext_and_ambiguous_members() {
    let agent = codex_agent_fixture("fixture_child_a");
    for mut item in [
        {
            let mut x = agent.clone();
            x["content"] =
                json!([{"type":"encrypted_content","encrypted_content":"fixture ciphertext"}]);
            x
        },
        {
            let mut x = agent.clone();
            x["content"][0]["encrypted_content"] = json!("fixture ciphertext");
            x
        },
        {
            let mut x = agent.clone();
            x["content"][0]["text"] = json!("x".repeat(65537));
            x
        },
        {
            let mut x = agent.clone();
            x["recipient"] = Value::Null;
            x
        },
        {
            let mut x = agent.clone();
            x["encrypted_content"] = json!("fixture ciphertext");
            x
        },
        json!({"type":"item_reference","id":"msg_fixture_child_a"}),
    ] {
        let mut body = complete_tool_result_body();
        body["input"].as_array_mut().unwrap().push(item.take());
        assert!(
            parse(&body).is_err(),
            "invalid agent history must not be accepted"
        );
    }
    let mut body = complete_tool_result_body();
    body["input"].as_array_mut().unwrap().push(agent);
    let raw = serde_json::to_string(&body).unwrap().replace(
        r#""author":"fixture_child_a""#,
        r#""author":"other","author":"fixture_child_a""#,
    );
    assert!(
        Request::parse_deferred_openai(
            ClientProtocol::Responses,
            raw.as_bytes(),
            &Limits::default()
        )
        .is_err()
    );
}

#[test]
fn identical_sdk_limit_aliases_are_projected_once_but_conflicting_aliases_fail() {
    for (client, upstream, mut body) in [
        (
            ClientProtocol::Responses,
            UpstreamProtocol::Responses,
            json!({"model":"m","input":"hello","max_tokens":128,
                "max_completion_tokens":128,"max_output_tokens":128}),
        ),
        (
            ClientProtocol::Chat,
            UpstreamProtocol::Chat,
            json!({"model":"m","messages":[{"role":"user","content":"hello"}],
                "max_tokens":128,"max_completion_tokens":128,"max_output_tokens":128}),
        ),
    ] {
        let parse = |body: &Value| {
            Request::parse_deferred_openai(
                client,
                &serde_json::to_vec(body).unwrap(),
                &Limits::default(),
            )
        };
        let request = parse(&body).unwrap();
        assert_eq!(request.max_output_tokens, 128);
        let wire = request.upstream_to(upstream, "m").unwrap();
        let limits: Vec<_> = ["max_tokens", "max_completion_tokens", "max_output_tokens"]
            .iter()
            .filter_map(|key| wire.get(*key))
            .collect();
        assert_eq!(limits, vec![&json!(128)]);
        body["max_tokens"] = json!(129);
        assert!(matches!(
            parse(&body),
            Err(RelayError::Invalid("conflicting output limits"))
        ));
    }
}

#[test]
fn identical_reasoning_aliases_keep_one_effort_but_conflicts_fail() {
    let mut body = json!({"model":"m","input":"hello",
        "reasoning":{"effort":"medium"},"reasoning_effort":"medium"});
    let request = parse(&body).unwrap();
    let wire = request
        .upstream_to(UpstreamProtocol::Responses, "m")
        .unwrap();
    assert_eq!(wire["reasoning"]["effort"], "medium");
    assert!(wire.get("reasoning_effort").is_none());
    body["reasoning_effort"] = json!("high");
    assert!(matches!(
        parse(&body),
        Err(RelayError::Invalid("conflicting reasoning effort"))
    ));
}

#[test]
fn responses_replays_output_text_with_empty_annotations_and_logprobs() {
    for part in [
        json!({"type":"output_text","text":"OK","annotations":[]}),
        json!({"type":"output_text","text":"OK","annotations":null}),
        json!({"type":"output_text","text":"OK","annotations":[],"logprobs":[]}),
        json!({"type":"output_text","text":"OK","annotations":null,"logprobs":null}),
    ] {
        let mut body = first_turn();
        body["input"].as_array_mut().unwrap().push(json!({
            "type":"message",
            "role":"assistant",
            "status":"completed",
            "content":[part],
        }));
        let request = parse(&body).unwrap_or_else(|e| panic!("rejected {body}: {e:?}"));
        let wire = request
            .upstream_to(UpstreamProtocol::Responses, "supplier-model")
            .unwrap();
        assert_eq!(wire["input"][1]["content"][0]["text"], "OK");
    }
    for bad in [
        json!({"type":"output_text","text":"OK","annotations":[{"type":"url_citation"}]}),
        json!({"type":"output_text","text":"OK","annotations":"bad"}),
    ] {
        let mut body = first_turn();
        body["input"].as_array_mut().unwrap().push(json!({
            "type":"message",
            "role":"assistant",
            "status":"completed",
            "content":[bad],
        }));
        assert!(parse(&body).is_err(), "expected rejection for {body}");
    }
}

#[test]
fn display_only_reasoning_items_do_not_consume_message_count_limit() {
    let mut items = Vec::with_capacity(1101);
    for idx in 0..550 {
        items.push(json!({
            "type":"reasoning",
            "id":format!("rs_{idx}"),
            "summary":[{"type":"summary_text","text":"thinking"}],
            "content":[{"type":"reasoning_text","text":"raw"}],
        }));
        items.push(json!({
            "type":"message",
            "role":if idx % 2 == 0 { "user" } else { "assistant" },
            "status":"completed",
            "content":format!("turn {idx}"),
        }));
    }
    items.push(json!({
        "type":"message",
        "role":"user",
        "content":"final",
    }));
    let body = json!({"model":"m","input":items});
    let request =
        parse(&body).unwrap_or_else(|e| panic!("rejected 551 messages + 550 reasoning: {e:?}"));
    let wire = request
        .upstream_to(UpstreamProtocol::Responses, "supplier-model")
        .unwrap();
    assert_eq!(wire["input"].as_array().unwrap().len(), 551);
}
