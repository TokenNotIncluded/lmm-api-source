//! Independent synthetic vendor fixtures; no network, account or paid API dependencies.
use super::{
    BlockKind, ClientProtocol, Event, Limits, RelayError, Request, UpstreamProtocol, Usage,
    decode::Decoder,
    encode::Encoder,
    sse::{Frame, Parser},
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const TEXT: &str = "Hello 世界🌍";
const UPSTREAMS: [UpstreamProtocol; 4] = [
    UpstreamProtocol::Chat,
    UpstreamProtocol::Responses,
    UpstreamProtocol::Anthropic,
    UpstreamProtocol::Gemini,
];
const CLIENTS: [ClientProtocol; 4] = [
    ClientProtocol::Chat,
    ClientProtocol::Responses,
    ClientProtocol::Anthropic,
    ClientProtocol::Gemini,
];

fn response_item() -> Value {
    json!({"id":"msg_fixture","type":"message","role":"assistant","status":"completed",
        "content":[{"type":"output_text","text":TEXT,"annotations":[]}]})
}
fn receipt(protocol: UpstreamProtocol) -> Value {
    match protocol {
        UpstreamProtocol::Chat => {
            json!({"prompt_tokens":13,"completion_tokens":7,"total_tokens":20,
            "prompt_tokens_details":{"cached_tokens":2,"cache_write_tokens":0},"completion_tokens_details":{"reasoning_tokens":0}})
        }
        UpstreamProtocol::Responses => {
            json!({"input_tokens":13,"output_tokens":7,"total_tokens":20,
            "input_tokens_details":{"cached_tokens":2,"cache_write_tokens":0},"output_tokens_details":{"reasoning_tokens":0}})
        }
        UpstreamProtocol::Anthropic => json!({"input_tokens":11,"output_tokens":7,
            "cache_read_input_tokens":2,"cache_creation_input_tokens":0}),
        UpstreamProtocol::Gemini => json!({"promptTokenCount":13,"candidatesTokenCount":7,
            "cachedContentTokenCount":2,"totalTokenCount":20}),
    }
}
fn full(protocol: UpstreamProtocol) -> Value {
    let usage = receipt(protocol);
    match protocol {
        UpstreamProtocol::Chat => {
            json!({"id":"chat_fixture","object":"chat.completion","model":"m",
            "choices":[{"index":0,"message":{"role":"assistant","content":TEXT},"finish_reason":"stop"}],"usage":usage})
        }
        UpstreamProtocol::Responses => json!({"id":"resp_fixture","object":"response","model":"m",
            "status":"completed","output":[response_item()],"usage":usage}),
        UpstreamProtocol::Anthropic => {
            json!({"id":"msg_fixture","type":"message","role":"assistant",
            "model":"m","content":[{"type":"text","text":TEXT}],"stop_reason":"end_turn","usage":usage})
        }
        UpstreamProtocol::Gemini => json!({"responseId":"gemini_fixture","modelVersion":"m",
            "candidates":[{"index":0,"content":{"role":"model","parts":[{"text":TEXT}]},"finishReason":"STOP"}],
            "usageMetadata":usage}),
    }
}
fn stream_values(protocol: UpstreamProtocol) -> Vec<String> {
    let usage = receipt(protocol);
    let values = match protocol {
        UpstreamProtocol::Chat => vec![
            json!({"id":"chat_fixture","choices":[{"index":0,"delta":{"role":"assistant","content":"Hello "}}]}),
            json!({"id":"chat_fixture","choices":[{"index":0,"delta":{"content":"世界🌍"}}]}),
            json!({"id":"chat_fixture","choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}),
            json!({"id":"chat_fixture","choices":[],"usage":usage}),
        ],
        UpstreamProtocol::Responses => vec![
            json!({"type":"response.created","response":{"id":"resp_fixture","model":"m","status":"in_progress","output":[]}}),
            json!({"type":"response.output_item.added","output_index":0,"item":{"id":"msg_fixture","type":"message","role":"assistant","status":"in_progress","content":[]}}),
            json!({"type":"response.content_part.added","output_index":0,"content_index":0,"item_id":"msg_fixture","part":{"type":"output_text","text":"","annotations":[]}}),
            json!({"type":"response.output_text.delta","output_index":0,"content_index":0,"item_id":"msg_fixture","delta":"Hello "}),
            json!({"type":"response.output_text.delta","output_index":0,"content_index":0,"item_id":"msg_fixture","delta":"世界🌍"}),
            json!({"type":"response.output_text.done","output_index":0,"content_index":0,"item_id":"msg_fixture","text":TEXT}),
            json!({"type":"response.content_part.done","output_index":0,"content_index":0,"item_id":"msg_fixture","part":{"type":"output_text","text":TEXT,"annotations":[]}}),
            json!({"type":"response.output_item.done","output_index":0,"item":response_item()}),
            json!({"type":"response.completed","response":full(protocol)}),
        ],
        UpstreamProtocol::Anthropic => vec![
            json!({"type":"message_start","message":{"id":"msg_fixture","type":"message","role":"assistant","content":[],
                "usage":{"input_tokens":11,"output_tokens":0,"cache_read_input_tokens":2,"cache_creation_input_tokens":0}}}),
            json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hello "}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"世界🌍"}}),
            json!({"type":"content_block_stop","index":0}),
            json!({"type":"message_delta","delta":{"stop_reason":"end_turn","stop_sequence":null},"usage":usage}),
            json!({"type":"message_stop"}),
        ],
        UpstreamProtocol::Gemini => vec![
            json!({"responseId":"gemini_fixture","candidates":[{"index":0,"content":{"role":"model","parts":[{"text":"Hello "}]}}]}),
            json!({"responseId":"gemini_fixture","candidates":[{"index":0,"content":{"role":"model","parts":[{"text":"世界🌍"}]}}]}),
            json!({"responseId":"gemini_fixture","candidates":[{"index":0,"finishReason":"STOP"}],"usageMetadata":usage}),
        ],
    };
    let mut data: Vec<_> = values.into_iter().map(|v| v.to_string()).collect();
    if protocol == UpstreamProtocol::Chat {
        data.push("[DONE]".into());
    }
    data
}

fn packet(data: &str, envelope: &str) -> Frame {
    let event = match envelope {
        "typed" => serde_json::from_str::<Value>(data)
            .ok()
            .and_then(|v| v["type"].as_str().map(str::to_owned)),
        "message" => Some("message".into()),
        "implicit" => None,
        _ => unreachable!(),
    };
    Frame {
        event,
        data: data.to_owned(),
    }
}
fn wire(values: &[String], envelope: &str, newline: &str) -> String {
    let mut raw = String::from("\u{feff}");
    for (index, data) in values.iter().enumerate() {
        raw.push_str(&format!(
            ": fixture {index}{newline}id: fixture{newline}retry: 50{newline}"
        ));
        let frame = packet(data, envelope);
        if let Some(name) = frame.event {
            raw.push_str(&format!("event: {name}{newline}"));
        }
        let pretty = serde_json::from_str::<Value>(data)
            .ok()
            .map(|v| serde_json::to_string_pretty(&v).unwrap())
            .unwrap_or_else(|| data.clone());
        for line in pretty.lines() {
            raw.push_str(&format!("data: {line}{newline}"));
        }
        raw.push_str(newline);
    }
    raw
}
fn decode_wire(protocol: UpstreamProtocol, raw: &str) -> Result<Vec<Vec<Event>>, RelayError> {
    let limits = Limits::default();
    let mut parser = Parser::new(limits.event_bytes);
    let mut decoder = Decoder::new(protocol, &limits);
    let mut frames = Vec::new();
    for byte in raw.bytes() {
        if let Some(frame) = parser.feed(byte)? {
            frames.push(decoder.frame(frame)?);
        }
    }
    parser.finish()?;
    frames.push(decoder.eof()?);
    assert!(decoder.is_done());
    Ok(frames)
}
fn encoder(client: ClientProtocol, stream: bool) -> Encoder {
    let limits = Limits::default();
    let mut request = Request::parse(
        ClientProtocol::Chat,
        if stream {
            br#"{"model":"m","messages":[{"role":"user","content":"synthetic"}],"stream":true,"stream_options":{"include_usage":true}}"#
        } else {
            br#"{"model":"m","messages":[{"role":"user","content":"synthetic"}]}"#
        },
        &limits,
    ).unwrap();
    request.client = client;
    request.stream = stream;
    Encoder::new(&request, "matrix-fixture", &limits)
}
fn try_render(
    client: ClientProtocol,
    stream: bool,
    frames: &[Vec<Event>],
) -> Result<(String, Usage), RelayError> {
    let mut enc = encoder(client, stream);
    let mut bytes = Vec::new();
    for events in frames {
        enc.prepare_frame(events)?;
        for event in events.iter().cloned() {
            bytes.extend(enc.consume(event)?.concat());
        }
    }
    bytes.extend(enc.terminal()?.concat());
    assert!(
        enc.terminal().is_err(),
        "duplicate client terminal accepted"
    );
    Ok((String::from_utf8(bytes).unwrap(), enc.usage()))
}
fn render(client: ClientProtocol, stream: bool, frames: &[Vec<Event>]) -> (String, Usage) {
    try_render(client, stream, frames).unwrap_or_else(|e| panic!("{client:?} stream={stream}: {e}"))
}
fn values(body: &str) -> Vec<Value> {
    body.lines()
        .filter_map(|line| line.strip_prefix("data: "))
        .filter(|line| *line != "[DONE]")
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}
fn assert_text(client: ClientProtocol, stream: bool, body: &str) {
    if stream {
        let data = values(body);
        let text: String = match client {
            ClientProtocol::Chat => data
                .iter()
                .filter_map(|v| v["choices"][0]["delta"]["content"].as_str())
                .collect(),
            ClientProtocol::Responses => data
                .iter()
                .filter(|v| v["type"] == "response.output_text.delta")
                .filter_map(|v| v["delta"].as_str())
                .collect(),
            ClientProtocol::Anthropic => data
                .iter()
                .filter(|v| v["type"] == "content_block_delta")
                .filter_map(|v| v["delta"]["text"].as_str())
                .collect(),
            ClientProtocol::Gemini => data
                .iter()
                .filter_map(|v| v["candidates"][0]["content"]["parts"].as_array())
                .flatten()
                .filter_map(|p| p["text"].as_str())
                .collect(),
        };
        assert_eq!(text, TEXT, "{client:?} wire {body}");
        let terminals = data
            .iter()
            .filter(|v| match client {
                ClientProtocol::Chat => v["choices"][0]["finish_reason"].as_str().is_some(),
                ClientProtocol::Responses => v["type"] == "response.completed",
                ClientProtocol::Anthropic => v["type"] == "message_stop",
                ClientProtocol::Gemini => v["candidates"][0]["finishReason"].as_str().is_some(),
            })
            .count();
        assert_eq!(terminals, 1, "{client:?} wire {body}");
        if client == ClientProtocol::Chat {
            assert_eq!(body.matches("data: [DONE]").count(), 1);
        }
    } else {
        let v: Value = serde_json::from_str(body).unwrap();
        let text = match client {
            ClientProtocol::Chat => &v["choices"][0]["message"]["content"],
            ClientProtocol::Responses => &v["output"][0]["content"][0]["text"],
            ClientProtocol::Anthropic => &v["content"][0]["text"],
            ClientProtocol::Gemini => &v["candidates"][0]["content"]["parts"][0]["text"],
        };
        assert_eq!(text, TEXT, "{client:?} wire {body}");
    }
}
fn assert_receipt(usage: &Usage) {
    assert_eq!(usage.input_tokens, Some(13));
    assert_eq!(usage.output_tokens, Some(7));
    assert_eq!(usage.cached_input_tokens, Some(2));
    usage.validate().unwrap();
}

fn check_text_projection(
    upstream: UpstreamProtocol,
    client: ClientProtocol,
    stream: bool,
    frames: &[Vec<Event>],
) {
    // Gemini reports inclusive input and cache-read but no independent cache-write
    // counter. Anthropic needs an uncached input projection and may not invent it.
    if upstream == UpstreamProtocol::Gemini && client == ClientProtocol::Anthropic {
        assert_eq!(
            try_render(client, stream, frames).unwrap_err(),
            RelayError::Protocol("missing cache creation usage"),
            "{upstream:?}->{client:?} stream={stream}"
        );
    } else {
        let (body, usage) = render(client, stream, frames);
        assert_text(client, stream, &body);
        assert_receipt(&usage);
    }
}

#[test]
fn protocol_matrix_text_json_and_sse_all_client_supplier_pairs() {
    let mut cases = 0;
    for upstream in UPSTREAMS {
        let mut d = Decoder::new(upstream, &Limits::default());
        let frames = vec![d.json(&full(upstream)).unwrap()];
        assert!(d.is_done());
        for client in CLIENTS {
            check_text_projection(upstream, client, false, &frames);
            cases += 1;
        }
        let envelopes: &[&str] = if matches!(
            upstream,
            UpstreamProtocol::Responses | UpstreamProtocol::Anthropic
        ) {
            &["typed", "message", "implicit"]
        } else {
            &["message", "implicit"]
        };
        let data = stream_values(upstream);
        for envelope in envelopes {
            let raw = wire(&data, envelope, "\r\n");
            let frames = decode_wire(upstream, &raw)
                .unwrap_or_else(|e| panic!("{upstream:?}/{envelope}: {e}"));
            assert_eq!(
                frames
                    .iter()
                    .flatten()
                    .filter(|e| matches!(e, Event::Done))
                    .count(),
                1
            );
            for client in CLIENTS {
                check_text_projection(upstream, client, true, &frames);
                cases += 1;
            }
        }
    }
    assert_eq!(cases, 56);
}

#[test]
fn protocol_matrix_byte_boundaries_newlines_comments_and_truncation() {
    // Every split boundary through four UTF-8 bytes, metadata, multi-line JSON,
    // comments, ignored id/retry and complete terminal. Coalesced and bytewise
    // input are identical because only the incremental parser decides framing.
    let data = vec![
        json!({"type":"response.output_text.delta","delta":TEXT}).to_string(),
        json!({"type":"response.completed","response":{"id":"fixture"}}).to_string(),
    ];
    let mut splits = 0;
    for newline in ["\n", "\r\n", "\r"] {
        let raw = wire(&data, "message", newline);
        for split in 0..=raw.len() {
            let mut parser = Parser::new(8192);
            let mut frames = Vec::new();
            for chunk in [&raw.as_bytes()[..split], &raw.as_bytes()[split..]] {
                for &byte in chunk {
                    if let Some(frame) = parser.feed(byte).unwrap() {
                        frames.push((
                            frame.event,
                            serde_json::from_str::<Value>(&frame.data).unwrap(),
                        ));
                    }
                }
            }
            parser.finish().unwrap();
            assert_eq!(frames.len(), 2);
            for (i, (name, body)) in frames.iter().enumerate() {
                assert_eq!(name.as_deref(), Some("message"));
                assert_eq!(*body, serde_json::from_str::<Value>(&data[i]).unwrap());
            }
            splits += 1;
        }
    }
    assert!(splits > 500, "actual split boundaries {splits}");
    for bytes in [
        b"data: {".as_slice(),
        b"data: {}\n".as_slice(),
        b"event: message\ndata: text".as_slice(),
    ] {
        let mut p = Parser::new(512);
        for b in bytes {
            p.feed(*b).unwrap();
        }
        assert_eq!(p.finish(), Err(RelayError::Truncated));
    }
}

#[test]
fn protocol_matrix_terminal_eof_and_malformed_events_fail_closed() {
    for upstream in UPSTREAMS {
        for envelope in ["message", "implicit"] {
            let data = stream_values(upstream);
            let truncated = wire(&data[..data.len() - 1], envelope, "\n");
            assert!(
                decode_wire(upstream, &truncated).is_err(),
                "{upstream:?} missing terminal"
            );
            let mut decoder = Decoder::new(upstream, &Limits::default());
            for input in &data {
                decoder.frame(packet(input, envelope)).unwrap();
            }
            decoder.eof().unwrap();
            assert!(decoder.is_done());
            assert!(
                decoder
                    .frame(packet(data.last().unwrap(), envelope))
                    .is_err(),
                "{upstream:?} second terminal"
            );
            let mut decoder = Decoder::new(upstream, &Limits::default());
            decoder.frame(packet(&data[0], envelope)).unwrap();
            assert!(decoder.frame(packet("{\"type\":", envelope)).is_err());
            assert!(!decoder.is_done());
            assert!(decoder.eof().is_err());
        }
    }
}

fn parallel_tools() -> Vec<String> {
    [
        json!({"id":"tool_fixture","choices":[{"index":0,"delta":{"tool_calls":[
            {"index":0,"id":"call_a","type":"function","function":{"name":"first","arguments":"{\"A\":1,"}},
            {"index":1,"id":"call_b","type":"function","function":{"name":"second","arguments":"{\"q\":\""}}
        ]}}]}),
        json!({"id":"tool_fixture","choices":[{"index":0,"delta":{"tool_calls":[
            {"index":1,"function":{"arguments":"世界\"}"}},
            {"index":0,"function":{"arguments":"\"a\":2}"}}
        ]}}]}),
        json!({"id":"tool_fixture","choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}]}),
        json!({"id":"tool_fixture","choices":[],"usage":receipt(UpstreamProtocol::Chat)}),
    ].into_iter().map(|v|v.to_string()).chain(std::iter::once("[DONE]".to_owned())).collect()
}
#[test]
fn protocol_matrix_parallel_tools_keep_independent_arguments_and_ids() {
    for envelope in ["message", "implicit"] {
        let data = parallel_tools();
        let frames = decode_wire(UpstreamProtocol::Chat, &wire(&data, envelope, "\n")).unwrap();
        let mut tools: BTreeMap<usize, (String, String, String)> = BTreeMap::new();
        for event in frames.iter().flatten() {
            match event {
                Event::Block {
                    index,
                    kind: BlockKind::Tool { id, name, .. },
                } => {
                    tools.insert(*index, (id.clone(), name.clone(), String::new()));
                }
                Event::Delta { index, text } => tools.get_mut(index).unwrap().2.push_str(text),
                _ => {}
            }
        }
        assert_eq!(tools.len(), 2);
        let args: Vec<_> = tools
            .values()
            .map(|(id, name, arg)| {
                (
                    id.as_str(),
                    name.as_str(),
                    serde_json::from_str::<Value>(arg).unwrap(),
                )
            })
            .collect();
        assert_eq!(
            args,
            [
                ("call_a", "first", json!({"A":1,"a":2})),
                ("call_b", "second", json!({"q":"世界"}))
            ]
        );
        // Full responses can project portable tools to every wire; only a
        // serial native stream must reject interleaved open tool blocks.
        for client in CLIENTS {
            let (body, usage) = render(client, false, &frames);
            assert_receipt(&usage);
            let v: Value = serde_json::from_str(&body).unwrap();
            let records: Vec<(&str, Value)> = match client {
                ClientProtocol::Chat => v["choices"][0]["message"]["tool_calls"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|t| {
                        (
                            t["function"]["name"].as_str().unwrap(),
                            serde_json::from_str(t["function"]["arguments"].as_str().unwrap())
                                .unwrap(),
                        )
                    })
                    .collect(),
                ClientProtocol::Responses => v["output"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|t| t["type"] == "function_call")
                    .map(|t| {
                        (
                            t["name"].as_str().unwrap(),
                            serde_json::from_str(t["arguments"].as_str().unwrap()).unwrap(),
                        )
                    })
                    .collect(),
                ClientProtocol::Anthropic => v["content"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|t| t["type"] == "tool_use")
                    .map(|t| (t["name"].as_str().unwrap(), t["input"].clone()))
                    .collect(),
                ClientProtocol::Gemini => v["candidates"][0]["content"]["parts"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(|t| t.get("functionCall"))
                    .map(|t| (t["name"].as_str().unwrap(), t["args"].clone()))
                    .collect(),
            };
            assert_eq!(
                records,
                [
                    ("first", json!({"A":1,"a":2})),
                    ("second", json!({"q":"世界"}))
                ],
                "{client:?} {body}"
            );
            if client != ClientProtocol::Gemini {
                assert!(
                    body.contains("call_a") && body.contains("call_b"),
                    "{client:?} {body}"
                );
            }
        }
        let mut d = Decoder::new(UpstreamProtocol::Chat, &Limits::default());
        d.frame(packet(&data[0], envelope)).unwrap();
        let wrong = json!({"id":"tool_fixture","choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"call_b","function":{"arguments":"}"}}]}}]});
        assert!(d.frame(packet(&wrong.to_string(), envelope)).is_err());
        assert!(!d.is_done());
    }
}

#[test]
fn protocol_matrix_usage_mutations_do_not_invent_or_double_count() {
    let mut cases = 0;
    for protocol in UPSTREAMS {
        let (input, output, cache) = match protocol {
            UpstreamProtocol::Chat => (
                "/prompt_tokens",
                "/completion_tokens",
                "/prompt_tokens_details/cached_tokens",
            ),
            UpstreamProtocol::Responses => (
                "/input_tokens",
                "/output_tokens",
                "/input_tokens_details/cached_tokens",
            ),
            UpstreamProtocol::Anthropic => (
                "/input_tokens",
                "/output_tokens",
                "/cache_read_input_tokens",
            ),
            UpstreamProtocol::Gemini => (
                "/promptTokenCount",
                "/candidatesTokenCount",
                "/cachedContentTokenCount",
            ),
        };
        let full = receipt(protocol);
        let exact = super::provider_usage(protocol, &full).unwrap();
        assert_receipt(&exact);
        for field in [input, output, cache] {
            for invalid in [
                json!(-1),
                json!(1.5),
                json!("7"),
                json!(true),
                json!({}),
                json!([]),
            ] {
                let mut bad = full.clone();
                *bad.pointer_mut(field).unwrap() = invalid;
                assert!(
                    super::provider_usage(protocol, &bad).is_err(),
                    "{protocol:?} accepted {bad}"
                );
                cases += 1;
            }
        }
        let mut missing = full.clone();
        *missing.pointer_mut(output).unwrap() = Value::Null;
        assert_eq!(
            super::provider_usage(protocol, &missing)
                .unwrap()
                .output_tokens,
            None
        );
        let mut overflow = full.clone();
        *overflow.pointer_mut(input).unwrap() = json!(u64::MAX);
        assert!(super::provider_usage(protocol, &overflow).is_err());
        let mut merged = Usage::default();
        merged.merge(exact.clone()).unwrap();
        merged.merge(exact.clone()).unwrap();
        assert_eq!(
            merged, exact,
            "same cumulative receipt was counted twice: {protocol:?}"
        );
        let mut decreasing = full.clone();
        *decreasing.pointer_mut(output).unwrap() = json!(0);
        let decrease = super::provider_usage(protocol, &decreasing);
        // Providers that explicitly supply a total reject inconsistent totals;
        // providers without a total still cannot replace a larger observed count.
        if let Ok(decrease) = decrease {
            // 92789d0 clamps decreasing usage counters to monotonic max.
            merged.merge(decrease).unwrap();
            assert_eq!(merged, exact);
        }
        cases += 4;
    }
    assert_eq!(cases, 88);
}

#[test]
fn protocol_matrix_blank_event_resets_to_default_message() {
    let raw = concat!(
        "event: response.created\nevent:\ndata: {\"type\":\"response.created\",\"response\":{\"id\":\"fixture\"}}\n\n",
        "event: response.metadata\ndata: {\"type\":\"response.metadata\",\"metadata\":{}}\n\n",
        "data: {\"type\":\"response.metadata\",\"metadata\":{}}\n\n",
        "event: message\ndata: {\"type\":\"response.metadata\",\"metadata\":{}}\n\n",
        "event: response.completed\ndata: {\"type\":\"response.metadata\",\"metadata\":{}}\n\n",
    );
    let mut parser = Parser::new(512);
    let mut frames = Vec::new();
    for byte in raw.bytes() {
        if let Some(frame) = parser.feed(byte).unwrap() {
            frames.push(frame);
        }
    }
    parser.finish().unwrap();
    assert_eq!(
        frames
            .iter()
            .map(|f| f.event.as_deref())
            .collect::<Vec<_>>(),
        [
            None,
            Some("response.metadata"),
            None,
            Some("message"),
            Some("response.completed")
        ]
    );
    let mut decoder = Decoder::new(UpstreamProtocol::Responses, &Limits::default());
    for frame in frames.drain(..4) {
        assert!(decoder.frame(frame).is_ok());
    }
    assert!(
        decoder.frame(frames.remove(0)).is_err(),
        "explicit named mismatch"
    );
    // A default event envelope is not permission to ignore ambiguous JSON.
    let malformed = r#"{"type":"response.completed","type":"response.metadata","metadata":{}}"#;
    assert!(decoder.frame(packet(malformed, "implicit")).is_err());
    assert!(!decoder.is_done());
    assert!(decoder.eof().is_err());
}
