//! zconv 0.4 migration contracts at Core's admitted protocol boundary.
use super::{
    BlockKind, ClientProtocol, Event, InputBlock, Limits, RelayError, Request, UpstreamProtocol,
    decode::Decoder, encode::Encoder, sse::Frame,
};
use serde_json::{Value, json};

fn frame(decoder: &mut Decoder, value: Value) -> Result<Vec<Event>, RelayError> {
    decoder.frame(Frame {
        event: value["type"].as_str().map(str::to_owned),
        data: value.to_string(),
    })
}

fn encoder(client: ClientProtocol, stream: bool) -> Encoder {
    let limits = Limits::default();
    let mut request = Request::parse(
        ClientProtocol::Chat,
        br#"{"model":"m","messages":[{"role":"user","content":"hello"}]}"#,
        &limits,
    )
    .unwrap();
    request.client = client;
    request.stream = stream;
    Encoder::new(&request, "compat", &limits)
}

fn text_blocks(events: &[Event]) -> Vec<(&'static str, String)> {
    let mut blocks = Vec::new();
    for event in events {
        match event {
            Event::Block { index, kind } => {
                assert_eq!(*index, blocks.len());
                blocks.push((
                    match kind {
                        BlockKind::Thinking => "raw",
                        BlockKind::ReasoningSummary => "summary",
                        BlockKind::Text => "text",
                        BlockKind::Refusal => "refusal",
                        BlockKind::Tool { .. } => "tool",
                    },
                    String::new(),
                ));
            }
            Event::Delta { index, text } => blocks[*index].1.push_str(text),
            _ => {}
        }
    }
    blocks
}

fn encode(client: ClientProtocol, stream: bool, events: Vec<Event>) -> Vec<u8> {
    let mut encoder = encoder(client, stream);
    let mut bytes = Vec::new();
    for event in events {
        bytes.extend(encoder.consume(event).unwrap().concat());
    }
    bytes.extend(encoder.terminal().unwrap().concat());
    bytes
}

fn packets(bytes: &[u8]) -> Vec<Value> {
    std::str::from_utf8(bytes)
        .unwrap()
        .lines()
        .filter_map(|line| line.strip_prefix("data: "))
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn mixed_reasoning_response() -> Value {
    json!({
        "id":"resp_up","object":"response","model":"m","status":"completed",
        "output":[{"type":"reasoning","id":"rs_up","status":"completed",
            "summary":[{"type":"summary_text","text":"short explanation"}],
            "content":[{"type":"reasoning_text","text":"raw thought"}]}]
    })
}

#[test]
fn full_and_stream_responses_keep_raw_and_summary_in_distinct_blocks() {
    for stream in [false, true] {
        let response = mixed_reasoning_response();
        let mut decoder = Decoder::new(UpstreamProtocol::Responses, &Limits::default());
        let events = if stream {
            let mut events = Vec::new();
            for value in [
                json!({"type":"response.created","response":{"id":"resp_up","model":"m","status":"in_progress","output":[]}}),
                json!({"type":"response.output_item.added","output_index":0,"item":{"type":"reasoning","id":"rs_up","summary":[],"content":[]}}),
                json!({"type":"response.content_part.added","output_index":0,"content_index":0,"item_id":"rs_up","part":{"type":"reasoning_text","text":""}}),
                json!({"type":"response.reasoning_summary_part.added","output_index":0,"summary_index":0,"item_id":"rs_up","part":{"type":"summary_text","text":""}}),
                json!({"type":"response.reasoning_text.delta","output_index":0,"content_index":0,"item_id":"rs_up","delta":"raw "}),
                json!({"type":"response.reasoning_summary_text.delta","output_index":0,"summary_index":0,"item_id":"rs_up","delta":"short "}),
                json!({"type":"response.reasoning_text.delta","output_index":0,"content_index":0,"item_id":"rs_up","delta":"thought"}),
                json!({"type":"response.content_part.done","output_index":0,"content_index":0,"item_id":"rs_up"}),
                json!({"type":"response.reasoning_summary_text.delta","output_index":0,"summary_index":0,"item_id":"rs_up","delta":"explanation"}),
                json!({"type":"response.output_item.done","output_index":0,"item":response["output"][0]}),
                json!({"type":"response.completed","response":response}),
            ] {
                events.extend(frame(&mut decoder, value).unwrap());
            }
            events
        } else {
            decoder.json(&response).unwrap()
        };
        assert!(decoder.is_done());
        let mut content = text_blocks(&events);
        content.sort_by_key(|(kind, _)| *kind);
        assert_eq!(
            content,
            [
                ("raw", "raw thought".into()),
                ("summary", "short explanation".into())
            ]
        );
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, Event::EndBlock(_)))
                .count(),
            2
        );
        let bytes = encode(ClientProtocol::Responses, stream, events);
        let response = if stream {
            let packets = packets(&bytes);
            assert!(
                packets
                    .iter()
                    .any(|p| p["type"] == "response.reasoning_text.delta")
            );
            assert!(
                packets
                    .iter()
                    .any(|p| p["type"] == "response.reasoning_summary_text.delta")
            );
            packets.last().unwrap()["response"].clone()
        } else {
            serde_json::from_slice(&bytes).unwrap()
        };
        let items = response["output"].as_array().unwrap();
        let summaries: Vec<_> = items
            .iter()
            .flat_map(|v| v["summary"].as_array().unwrap())
            .collect();
        let raw: Vec<_> = items
            .iter()
            .filter_map(|v| v["content"].as_array())
            .flatten()
            .collect();
        assert_eq!(
            summaries,
            [&json!({"type":"summary_text","text":"short explanation"})]
        );
        assert_eq!(
            raw,
            [&json!({"type":"reasoning_text","text":"raw thought"})]
        );
    }
}

#[test]
fn gemini_complete_response_preserves_signed_parts_on_both_sides_of_a_tool() {
    let parts = json!([
        {"text":"before","thoughtSignature":"sig-before"},
        {"functionCall":{"id":"call_1","name":"lookup","args":{"n":1}}},
        {"text":"after","thoughtSignature":"sig-after"}
    ]);
    let response = json!({"responseId":"gemini_up","modelVersion":"m","candidates":[{
        "index":0,"content":{"role":"model","parts":parts},"finishReason":"STOP"
    }]});
    let mut decoder = Decoder::new(UpstreamProtocol::Gemini, &Limits::default());
    let events = decoder.json(&response).unwrap();
    assert_eq!(
        text_blocks(&events),
        [
            ("text", "before".into()),
            ("tool", r#"{"n":1}"#.into()),
            ("text", "after".into())
        ]
    );
    let bytes = encode(ClientProtocol::Gemini, false, events.clone());
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["candidates"][0]["content"]["parts"], parts);

    let bytes = encode(ClientProtocol::Responses, false, events);
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let items = body["output"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    assert_eq!(items[0]["content"][0]["text"], "before");
    assert_eq!(items[0]["provider_metadata"]["signature"], "sig-before");
    assert_eq!(items[1]["call_id"], "call_1");
    assert_eq!(items[2]["content"][0]["text"], "after");
    assert_eq!(items[2]["provider_metadata"]["signature"], "sig-after");
}

#[test]
fn gemini_stream_separates_signed_parts_and_resumes_the_last_text_across_frames() {
    let mut decoder = Decoder::new(UpstreamProtocol::Gemini, &Limits::default());
    let first = json!({"responseId":"r1","modelVersion":"m","candidates":[{"index":0,
        "content":{"role":"model","parts":[{"text":"pre","thoughtSignature":"sig-a"},
            {"text":"before","thoughtSignature":"sig-b"},
            {"functionCall":{"name":"lookup","args":{}}},{"text":"af"}]}}]});
    let last = json!({"candidates":[{"index":0,"content":{"role":"model","parts":[
        {"text":"ter","thoughtSignature":"sig-c"}]},"finishReason":"STOP"}]});
    let mut parser = super::sse::Parser::new(Limits::default().event_bytes);
    let mut events = Vec::new();
    for byte in format!("data: {first}\r\n\r\ndata: {last}\r\n\r\n").bytes() {
        if let Some(frame) = parser.feed(byte).unwrap() {
            events.extend(decoder.frame(frame).unwrap());
        }
    }
    parser.finish().unwrap();
    events.extend(decoder.eof().unwrap());
    let bytes = encode(ClientProtocol::Responses, true, events);
    let packets = packets(&bytes);
    let terminal = packets.last().unwrap();
    assert_eq!(terminal["type"], "response.completed");
    let output = terminal["response"]["output"].as_array().unwrap();
    assert_eq!(output.len(), 4);
    for (i, text, signature) in [
        (0, "pre", "sig-a"),
        (1, "before", "sig-b"),
        (3, "after", "sig-c"),
    ] {
        assert_eq!(output[i]["content"][0]["text"], text);
        assert_eq!(output[i]["provider_metadata"]["signature"], signature);
    }
    assert_eq!(output[2]["type"], "function_call");
    assert_eq!(output[2]["call_id"], "call_gemini_0");
}

#[test]
fn gemini_summary_survives_native_and_responses_json_and_stream_outputs() {
    for stream in [false, true] {
        for client in [ClientProtocol::Gemini, ClientProtocol::Responses] {
            let mut decoder = Decoder::new(UpstreamProtocol::Gemini, &Limits::default());
            let body = json!({"responseId":"gemini_up","modelVersion":"m","candidates":[{
                "index":0,"content":{"role":"model","parts":[
                    {"thought":true,"text":"explanation","thoughtSignature":"opaque"},
                    {"text":"answer"}
                ]},"finishReason":"STOP"
            }]});
            let events = if stream {
                let mut events = frame(&mut decoder, body).unwrap();
                events.extend(decoder.eof().unwrap());
                events
            } else {
                decoder.json(&body).unwrap()
            };
            assert_eq!(
                text_blocks(&events),
                [("summary", "explanation".into()), ("text", "answer".into())]
            );
            let bytes = encode(client, stream, events);
            let responses = if stream {
                packets(&bytes)
            } else {
                vec![serde_json::from_slice(&bytes).unwrap()]
            };
            if client == ClientProtocol::Responses {
                let response = if stream {
                    &responses.last().unwrap()["response"]
                } else {
                    &responses[0]
                };
                assert_eq!(response["output"][0]["summary"][0]["text"], "explanation");
                assert!(
                    response["output"][0]["content"].is_null()
                        || response["output"][0]["content"] == json!([])
                );
                assert_eq!(
                    response["output"][0]["provider_metadata"]["protocol"],
                    "gemini"
                );
                assert_eq!(
                    response["output"][0]["provider_metadata"]["signature"],
                    "opaque"
                );
            } else {
                assert!(responses.iter().any(|response| {
                    response["candidates"][0]["content"]["parts"]
                        .as_array()
                        .is_some_and(|parts| {
                            parts.iter().any(|part| {
                                part["thought"] == true
                                    && part["text"] == "explanation"
                                    && part["thoughtSignature"] == "opaque"
                            })
                        })
                }));
            }
        }
    }
}

#[test]
fn unsupported_reasoning_kind_fails_before_a_successful_terminal() {
    for stream in [false, true] {
        for (client, kind) in [
            (ClientProtocol::Chat, BlockKind::ReasoningSummary),
            (ClientProtocol::Anthropic, BlockKind::ReasoningSummary),
            (ClientProtocol::Gemini, BlockKind::Refusal),
        ] {
            let mut encoder = encoder(client, stream);
            encoder.consume(Event::Start("up".into())).unwrap();
            let error = encoder
                .consume(Event::Block { index: 0, kind })
                .unwrap_err();
            assert!(matches!(error, RelayError::Unsupported(_)));
            assert!(encoder.terminal().is_err());
            let packet = encoder.error_packet(&error).unwrap();
            let text = std::str::from_utf8(&packet).unwrap();
            assert!(text.contains("error"));
            assert!(!text.contains("response.completed"));
            assert!(!text.contains("[DONE]"));
        }
    }
}

#[test]
fn provider_owned_anthropic_blocks_never_become_local_tools_or_success() {
    for block in [
        json!({"type":"server_tool_use","id":"srvtoolu_1","name":"web_search","input":{"query":"rust"}}),
        json!({"type":"web_search_tool_result","tool_use_id":"srvtoolu_1","content":[]}),
        json!({"type":"redacted_thinking","data":"opaque"}),
        json!({"type":"text","text":"answer","citations":[{"type":"web_search_result_location","url":"https://example.test","title":"source","cited_text":"quote","encrypted_index":"index"}]}),
    ] {
        for stream in [false, true] {
            let mut decoder = Decoder::new(UpstreamProtocol::Anthropic, &Limits::default());
            let mut output = encoder(ClientProtocol::Responses, stream);
            let mut sent = Vec::new();
            let error = if stream {
                let start = frame(&mut decoder, json!({"type":"message_start","message":{"id":"msg_up","role":"assistant","content":[],"usage":{"input_tokens":1,"output_tokens":0}}})).unwrap();
                for event in start {
                    sent.extend(output.consume(event).unwrap().concat());
                }
                frame(
                    &mut decoder,
                    json!({"type":"content_block_start","index":0,"content_block":block}),
                )
                .unwrap_err()
            } else {
                decoder.json(&json!({"id":"msg_up","type":"message","role":"assistant","model":"m","content":[block],"stop_reason":"end_turn","stop_sequence":null,"usage":{"input_tokens":1,"output_tokens":1}})).unwrap_err()
            };
            assert!(matches!(error, RelayError::Unsupported(_)), "{error:?}");
            assert!(!decoder.is_done());
            assert!(decoder.eof().is_err());
            assert!(output.terminal().is_err());
            sent.extend(output.error_packet(&error).unwrap());
            let error_packet = std::str::from_utf8(&sent).unwrap();
            assert!(!error_packet.contains("function_call"));
            assert!(!error_packet.contains("response.completed"));
        }
    }
}

#[test]
fn provider_usage_details_fail_at_full_start_and_final_receipt_boundaries() {
    for (field, value) in [
        ("server_tool_use", json!({"web_search_requests":1})),
        ("service_tier", json!("batch")),
        ("inference_geo", json!("us")),
        (
            "iterations",
            json!([{ "type":"message", "input_tokens":1, "output_tokens":1 }]),
        ),
    ] {
        let mut usage = json!({"input_tokens":1,"output_tokens":1});
        usage[field] = value;
        let mut decoder = Decoder::new(UpstreamProtocol::Anthropic, &Limits::default());
        let error = decoder.json(&json!({"id":"msg_up","type":"message","role":"assistant","content":[],"stop_reason":"end_turn","usage":usage})).unwrap_err();
        assert!(matches!(
            error,
            RelayError::Unsupported("provider-owned usage details")
        ));
        assert!(!decoder.is_done());
        let mut decoder = Decoder::new(UpstreamProtocol::Anthropic, &Limits::default());
        let error = frame(&mut decoder, json!({"type":"message_start","message":{"id":"msg_up","role":"assistant","content":[],"usage":usage}})).unwrap_err();
        assert!(matches!(
            error,
            RelayError::Unsupported("provider-owned usage details")
        ));
        assert!(!decoder.is_done());
        let mut decoder = Decoder::new(UpstreamProtocol::Anthropic, &Limits::default());
        frame(&mut decoder, json!({"type":"message_start","message":{"id":"msg_up","role":"assistant","content":[],"usage":{"input_tokens":1,"output_tokens":0}}})).unwrap();
        let error = frame(&mut decoder, json!({"type":"message_delta","delta":{"stop_reason":"end_turn","stop_sequence":null},"usage":usage})).unwrap_err();
        assert!(matches!(
            error,
            RelayError::Unsupported("provider-owned usage details")
        ));
        assert!(!decoder.is_done());
        assert!(decoder.eof().is_err());
    }
}

#[test]
fn provider_citation_delta_is_explicitly_rejected_without_completing() {
    let mut decoder = Decoder::new(UpstreamProtocol::Anthropic, &Limits::default());
    frame(&mut decoder, json!({"type":"message_start","message":{"id":"msg_up","role":"assistant","content":[],"usage":{"input_tokens":1,"output_tokens":0}}})).unwrap();
    frame(
        &mut decoder,
        json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
    )
    .unwrap();
    let error = frame(&mut decoder, json!({"type":"content_block_delta","index":0,"delta":{"type":"citations_delta","citation":{"type":"web_search_result_location","url":"https://example.test","title":"source","cited_text":"quote","encrypted_index":"index"}}})).unwrap_err();
    assert!(matches!(
        error,
        RelayError::Unsupported("provider-owned output content")
    ));
    assert!(!decoder.is_done());
    assert!(decoder.eof().is_err());
}

#[test]
fn chat_reasoning_aliases_arrays_and_object_tool_arguments_use_library_normalization() {
    for field in ["reasoning", "reasoning_content"] {
        let mut message = json!({"role":"assistant","content":null,"tool_calls":[{"id":"call_1","type":"function","function":{"name":"search","arguments":{"query":"rust"}}}]});
        message[field] = json!(["first ", "second"]);
        let mut decoder = Decoder::new(UpstreamProtocol::Chat, &Limits::default());
        let events = decoder.json(&json!({"id":"chat_1","choices":[{"index":0,"message":message,"finish_reason":"tool_calls"}]})).unwrap();
        let blocks = text_blocks(&events);
        assert_eq!(blocks[0], ("raw", "first second".into()));
        assert_eq!(blocks[1].0, "tool");
        assert_eq!(
            serde_json::from_str::<Value>(&blocks[1].1).unwrap(),
            json!({"query":"rust"})
        );
        assert!(decoder.is_done());
    }
}

#[test]
fn gemini_signed_request_history_retains_summary_kind_and_provider_boundaries() {
    let request = super::native_gemini::parse(
        "m", false,
        br#"{"contents":[{"role":"model","parts":[{"text":"brief explanation","thought":true,"thoughtSignature":"opaque"}]},{"role":"user","parts":[{"text":"continue"}]}]}"#,
        &Limits::default(),
    ).unwrap();
    assert!(
        matches!(&request.messages[0].content[0], InputBlock::ReasoningSummary { signature: Some((UpstreamProtocol::Gemini, signature)), .. } if signature == "opaque")
    );
    let native = request.upstream_to(UpstreamProtocol::Gemini, "m").unwrap();
    assert_eq!(native["contents"][0]["parts"][0]["thought"], true);
    assert_eq!(
        native["contents"][0]["parts"][0]["text"],
        "brief explanation"
    );
    assert_eq!(
        native["contents"][0]["parts"][0]["thoughtSignature"],
        "opaque"
    );
    for target in [
        UpstreamProtocol::Chat,
        UpstreamProtocol::Anthropic,
        UpstreamProtocol::Responses,
    ] {
        assert!(matches!(
            request.upstream_to(target, "m"),
            Err(RelayError::Unsupported(_))
        ));
    }
}

#[test]
fn native_anthropic_stream_preserves_direct_tool_and_final_usage() {
    let mut decoder = Decoder::new(UpstreamProtocol::Anthropic, &Limits::default());
    let mut events = Vec::new();
    for value in [
        json!({"type":"message_start","message":{
            "id":"msg_probe","type":"message","role":"assistant","content":[],
            "usage":{"input_tokens":23,"output_tokens":0,"cache_read_input_tokens":0,
                "cache_creation_input_tokens":0}
        }}),
        json!({"type":"content_block_start","index":0,"content_block":{
            "type":"tool_use","id":"toolu_direct","name":"confirm_ready","input":{},
            "caller":{"type":"direct"}
        }}),
        json!({"type":"content_block_delta","index":0,"delta":{
            "type":"input_json_delta","partial_json":"{\"ready\":true}"
        }}),
        json!({"type":"content_block_stop","index":0}),
        json!({"type":"message_delta","delta":{"stop_reason":"tool_use","stop_sequence":null},
            "usage":{"input_tokens":23,"output_tokens":10,"cache_read_input_tokens":0,
                "cache_creation_input_tokens":0}}),
        json!({"type":"message_stop"}),
    ] {
        events.extend(frame(&mut decoder, value).unwrap());
    }
    assert!(decoder.is_done());
    assert!(events.iter().any(|event| matches!(
        event,
        Event::Usage(usage) if usage.input_tokens == Some(23) && usage.output_tokens == Some(10)
    )));
    let data = packets(&encode(ClientProtocol::Anthropic, true, events));
    assert!(data.iter().any(|event| {
        event["type"] == "content_block_start"
            && event["content_block"]["id"] == "toolu_direct"
            && event["content_block"]["name"] == "confirm_ready"
    }));
    assert_eq!(data.last().unwrap()["type"], "message_stop");
}

#[test]
fn responses_native_tools_round_trip_through_core_with_terminal_usage() {
    let output = json!([
        {"type":"custom_tool_call","id":"ctc_up","call_id":"call_edit","name":"edit",
         "input":"patch\n行","status":"completed"},
        {"type":"function_call","id":"fc_up","call_id":"call_read","name":"read",
         "namespace":"workspace","arguments":"{\"line\":1}","status":"completed"}
    ]);
    let response = json!({
        "id":"resp_up","object":"response","model":"m","status":"completed",
        "output":output,
        "usage":{"input_tokens":5,"output_tokens":3,"total_tokens":8,
                 "input_tokens_details":{"cached_tokens":0},
                 "output_tokens_details":{"reasoning_tokens":0}}
    });
    for (stream, envelope) in [
        (true, "typed"),
        (true, "message"),
        (true, "implicit"),
        (false, "json"),
    ] {
        let mut decoder = Decoder::new(UpstreamProtocol::Responses, &Limits::default());
        let events = if stream {
            let mut events = Vec::new();
            let mut custom = output[0].clone();
            custom["input"] = json!("");
            let mut function = output[1].clone();
            function["arguments"] = json!("");
            for value in [
                json!({"type":"response.created","response":{"id":"resp_up","model":"m"}}),
                json!({"type":"response.output_item.added","output_index":0,"item":custom}),
                json!({"type":"response.custom_tool_call_input.delta","output_index":0,"item_id":"ctc_up","delta":"patch\n"}),
                json!({"type":"response.custom_tool_call_input.delta","output_index":0,"item_id":"ctc_up","delta":"行"}),
                json!({"type":"response.custom_tool_call_input.done","output_index":0,"item_id":"ctc_up","input":"patch\n行"}),
                json!({"type":"response.output_item.done","output_index":0,"item":output[0]}),
                json!({"type":"response.output_item.added","output_index":1,"item":function}),
                json!({"type":"response.function_call_arguments.delta","output_index":1,"item_id":"fc_up","delta":"{\"line\":1}"}),
                json!({"type":"response.output_item.done","output_index":1,"item":output[1]}),
                json!({"type":"response.completed","response":response}),
            ] {
                let event = match envelope {
                    "typed" => value["type"].as_str().map(str::to_owned),
                    "message" => Some("message".to_owned()),
                    "implicit" => None,
                    _ => unreachable!(),
                };
                events.extend(
                    decoder
                        .frame(Frame {
                            event,
                            data: value.to_string(),
                        })
                        .unwrap(),
                );
            }
            events
        } else {
            decoder.json(&response).unwrap()
        };
        assert!(decoder.is_done());
        let mut foreign = encoder(ClientProtocol::Chat, stream);
        assert!(events.iter().cloned().any(|event| matches!(
            foreign.consume(event),
            Err(RelayError::Unsupported("Responses-native output tool"))
        )));
        let bytes = encode(ClientProtocol::Responses, stream, events);
        let emitted: Value = if stream {
            let packets = packets(&bytes);
            assert!(packets.iter().any(|event| {
                event["type"] == "response.custom_tool_call_input.done"
                    && event["input"] == "patch\n行"
                    && event["item_id"] == "ctc_up"
            }));
            assert_eq!(packets.last().unwrap()["type"], "response.completed");
            packets.last().unwrap()["response"].clone()
        } else {
            serde_json::from_slice(&bytes).unwrap()
        };
        assert_eq!(emitted["usage"]["total_tokens"], 8);
        assert_eq!(emitted["output"], output);
    }
}

#[test]
fn responses_native_tool_snapshot_must_match_streamed_input() {
    let mut decoder = Decoder::new(UpstreamProtocol::Responses, &Limits::default());
    let mut encoder = encoder(ClientProtocol::Responses, true);
    for value in [
        json!({"type":"response.created","response":{"id":"resp_up","model":"m"}}),
        json!({"type":"response.output_item.added","output_index":0,"item":{
            "type":"custom_tool_call","id":"ctc_up","call_id":"call_edit","name":"edit","input":""}}),
        json!({"type":"response.custom_tool_call_input.delta","output_index":0,"item_id":"ctc_up","delta":"original input"}),
    ] {
        for event in frame(&mut decoder, value).unwrap() {
            encoder.consume(event).unwrap();
        }
    }
    let snapshot = frame(
        &mut decoder,
        json!({
            "type":"response.custom_tool_call_input.done","output_index":0,
            "item_id":"ctc_up","input":"changed input"
        }),
    )
    .unwrap();
    assert!(matches!(
        encoder.consume(snapshot.into_iter().next().unwrap()),
        Err(RelayError::Protocol(
            "Responses tool snapshot differs from deltas"
        ))
    ));
}

#[test]
fn responses_json_keeps_text_and_receipt_without_relaying_reasoning_ciphertext() {
    let mut body = json!({
        "id":"resp_up","object":"response","model":"m","status":"completed",
        "output":[{"id":"rs_up","type":"reasoning","summary":[],"encrypted_content":"opaque-private"},
            {"id":"msg_up","type":"message","role":"assistant","status":"completed",
             "content":[{"type":"output_text","text":"answer","annotations":[]}]}],
        "usage":{"input_tokens":12,"output_tokens":4,"total_tokens":16,
                 "output_tokens_details":{"reasoning_tokens":2}}
    });
    let decode = |body: &Value| {
        Decoder::new(UpstreamProtocol::Responses, &Limits::default())
            .json_bytes(&serde_json::to_vec(body).unwrap())
    };
    let events = decode(&body).unwrap();
    assert_eq!(text_blocks(&events), [("text", "answer".into())]);
    assert!(events.iter().any(|event| matches!(event, Event::Usage(u)
        if u.input_tokens == Some(12) && u.output_tokens == Some(4) && u.reasoning_output_tokens == Some(2))));
    assert!(matches!(events.last(), Some(Event::Done)));
    for client in [ClientProtocol::Responses, ClientProtocol::Chat] {
        let wire = String::from_utf8(encode(client, false, events.clone())).unwrap();
        assert!(wire.contains("answer"));
        assert!(!wire.contains("opaque-private"));
    }
    body["output"][0]["encrypted_content"] = json!(false);
    assert!(decode(&body).is_err());
    body["output"][0]["encrypted_content"] = json!("opaque");
    body["output"][1]["encrypted_content"] = json!("opaque");
    assert!(decode(&body).is_err());
    body["output"][1]
        .as_object_mut()
        .unwrap()
        .remove("encrypted_content");
    body["usage"]["total_tokens"] = json!(12);
    assert!(decode(&body).is_err());
}

#[test]
fn responses_ciphertext_projection_rejects_ambiguous_receipts() {
    let raw = r#"{"id":"resp_up","status":"completed","output":[{"type":"reasoning","summary":[],"encrypted_content":"opaque"}],"usage":{"input_tokens":900,"input_tokens":12,"output_tokens":4}}"#;
    let mut decoder = Decoder::new(UpstreamProtocol::Responses, &Limits::default());
    assert!(decoder.json_bytes(raw.as_bytes()).is_err());
    frame(
        &mut decoder,
        json!({"type":"response.created","response":{"id":"resp_up"}}),
    )
    .unwrap();
    assert!(
        decoder
            .frame(Frame {
                event: Some("response.completed".into()),
                data: format!(r#"{{"type":"response.completed","response":{raw}}}"#),
            })
            .is_err()
    );
    assert!(!decoder.is_done());
}
