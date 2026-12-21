use super::*;

const PROTOCOLS: [Protocol; 4] = [
    Protocol::OpenAiChat,
    Protocol::OpenAiResponses,
    Protocol::AnthropicMessages,
    Protocol::Gemini,
];

pub(super) fn openai_stream(protocol: Protocol, reply: &Value) -> Response {
    let mut data = String::new();
    if protocol == Protocol::OpenAiChat {
        let frames = [
            json!({"id":reply["id"],"choices":[{"index":0,"delta":{"role":"assistant","content":"native answer"}}]}),
            json!({"id":reply["id"],"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}),
            json!({"id":reply["id"],"choices":[],"usage":reply["usage"]}),
        ];
        for frame in frames {
            data.push_str(&format!("data: {frame}\n\n"));
        }
        data.push_str("data: [DONE]\n\n");
    } else {
        let msg = &reply["output"][0];
        let item_id = &msg["id"];
        let part = &msg["content"][0];
        let frames = [
            json!({"type":"response.created","response":{"id":reply["id"],"status":"in_progress"}}),
            json!({"type":"response.output_item.added","output_index":0,"item":{"type":"message","id":item_id,"role":"assistant","content":[]}}),
            json!({"type":"response.content_part.added","item_id":item_id,"output_index":0,"content_index":0,"part":{"type":"output_text","text":"","annotations":[]}}),
            json!({"type":"response.output_text.delta","item_id":item_id,"output_index":0,"content_index":0,"delta":part["text"]}),
            json!({"type":"response.content_part.done","item_id":item_id,"output_index":0,"content_index":0,"part":part}),
            json!({"type":"response.output_item.done","output_index":0,"item":msg}),
            json!({"type":"response.completed","response":reply}),
        ];
        for frame in frames {
            data.push_str(&format!(
                "event: {}\ndata: {frame}\n\n",
                frame["type"].as_str().unwrap()
            ));
        }
    }
    ([("content-type", "text/event-stream")], data).into_response()
}

fn client_input(protocol: Protocol, stream: bool) -> (&'static str, Value, &'static str) {
    match protocol {
        Protocol::OpenAiChat => (
            "/v1/chat/completions",
            json!({"model":"native-model","messages":[{"role":"user","content":"hello"}],
                "max_tokens":20,"stream":stream}),
            "authorization",
        ),
        Protocol::OpenAiResponses => (
            "/v1/responses",
            json!({"model":"native-model","input":"hello","max_output_tokens":20,"stream":stream}),
            "authorization",
        ),
        Protocol::AnthropicMessages | Protocol::Gemini => input(protocol, stream),
        _ => unreachable!(),
    }
}

pub(super) fn assert_supplier_text(protocol: Protocol, request: &Value) {
    let text = match protocol {
        Protocol::OpenAiChat => {
            assert_eq!(request["messages"][0]["role"], "user");
            let content = &request["messages"][0]["content"];
            content
                .as_str()
                .unwrap_or_else(|| content[0]["text"].as_str().unwrap())
        }
        Protocol::OpenAiResponses => request["input"][0]["content"][0]["text"].as_str().unwrap(),
        Protocol::AnthropicMessages => request["messages"][0]["content"][0]["text"]
            .as_str()
            .unwrap(),
        Protocol::Gemini => request["contents"][0]["parts"][0]["text"].as_str().unwrap(),
        _ => unreachable!(),
    };
    assert_eq!(text, "hello");
}

fn ingress_name(protocol: Protocol) -> &'static str {
    match protocol {
        Protocol::OpenAiChat => "chat",
        Protocol::OpenAiResponses => "responses",
        Protocol::AnthropicMessages => "anthropic",
        Protocol::Gemini => "gemini",
        _ => unreachable!(),
    }
}

fn assert_answer(client: Protocol, stream: bool, body: &str) {
    if stream {
        let frames: Vec<_> = body
            .lines()
            .filter_map(|line| line.strip_prefix("data:"))
            .map(str::trim_start)
            .collect();
        let values: Vec<Value> = frames
            .iter()
            .filter(|frame| **frame != "[DONE]")
            .map(|frame| serde_json::from_str(frame).unwrap())
            .collect();
        let terminal = match client {
            Protocol::OpenAiChat => {
                assert_eq!(frames.last(), Some(&"[DONE]"));
                values
                    .iter()
                    .any(|v| v["choices"][0]["finish_reason"] == "stop")
            }
            Protocol::OpenAiResponses => values
                .last()
                .is_some_and(|v| v["type"] == "response.completed"),
            Protocol::AnthropicMessages => {
                values.last().is_some_and(|v| v["type"] == "message_stop")
            }
            Protocol::Gemini => {
                assert_eq!(frames.len(), values.len(), "unexpected Gemini sentinel");
                let mut answer = String::new();
                let (last, earlier) = values.split_last().expect("Gemini returned no frames");
                for frame in &values {
                    let candidate = &frame["candidates"][0];
                    assert_eq!(candidate["content"]["role"], "model");
                    let parts = candidate["content"]["parts"].as_array().unwrap();
                    assert!(!parts.is_empty());
                    for part in parts {
                        let text = part["text"].as_str().unwrap();
                        assert!(!text.is_empty(), "synthetic padding cannot carry a receipt");
                        answer.push_str(text);
                    }
                }
                assert_eq!(answer, "native answer");
                assert!(earlier.iter().all(|frame| {
                    frame["candidates"][0]["finishReason"].is_null()
                        && frame["usageMetadata"].is_null()
                }));
                assert_eq!(last["candidates"][0]["finishReason"], "STOP");
                assert_eq!(last["usageMetadata"]["promptTokenCount"], 10);
                assert_eq!(last["usageMetadata"]["totalTokenCount"], 30);
                return;
            }
            _ => unreachable!(),
        };
        assert!(terminal, "{body}");
        assert!(
            values
                .iter()
                .any(|v| v.to_string().contains("native answer")),
            "{body}"
        );
        return;
    }
    let reply: Value = serde_json::from_str(body).unwrap();
    let (text, finish, expected) = match client {
        Protocol::OpenAiChat => (
            &reply["choices"][0]["message"]["content"],
            &reply["choices"][0]["finish_reason"],
            "stop",
        ),
        Protocol::OpenAiResponses => (
            &reply["output"][0]["content"][0]["text"],
            &reply["status"],
            "completed",
        ),
        Protocol::AnthropicMessages => (
            &reply["content"][0]["text"],
            &reply["stop_reason"],
            "end_turn",
        ),
        Protocol::Gemini => (
            &reply["candidates"][0]["content"]["parts"][0]["text"],
            &reply["candidates"][0]["finishReason"],
            "STOP",
        ),
        _ => unreachable!(),
    };
    assert_eq!(text, "native answer");
    assert_eq!(finish, expected);
}

async fn assert_single_capture(pool: &PgPool, id: &str, amount: i64) {
    let captures: Vec<i64> = sqlx::query_scalar(
        "SELECT (command->'change'->>'amount')::bigint FROM core_charging.ledger_commands
         WHERE request_id=$1 AND command->'change'->>'operation'='settle'",
    )
    .bind(id)
    .fetch_all(pool)
    .await
    .unwrap();
    assert_eq!(captures, [amount], "expected one settlement for {id}");
}

fn with_request_extensions(protocol: Protocol, body: &mut Value, vision: bool) {
    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC";
    let marker = json!({"synthetic_extension":true});
    body["lmm_future_root"] = marker.clone();
    let url = format!("data:image/png;base64,{PNG}");
    match protocol {
        Protocol::OpenAiChat => {
            body["messages"][0]["lmm_future_message"] = marker.clone();
            let mut parts = vec![json!({"type":"text","text":"hello","lmm_future_part":marker})];
            if vision {
                parts.push(json!({"type":"image_url","image_url":{"url":url,"detail":null,"lmm_future_image":true},"lmm_future_part":42}));
            }
            body["messages"][0]["content"] = json!(parts);
        }
        Protocol::OpenAiResponses => {
            let mut parts =
                vec![json!({"type":"input_text","text":"hello","lmm_future_part":marker})];
            if vision {
                parts.push(json!({"type":"input_image","image_url":url,"file_id":null,"detail":null,"lmm_future_part":42}));
            }
            body["input"] = json!([{"role":"user","content":parts,"lmm_future_message":marker}]);
        }
        Protocol::AnthropicMessages => {
            body["messages"][0]["lmm_future_message"] = marker.clone();
            let mut parts = vec![json!({"type":"text","text":"hello","lmm_future_part":marker})];
            if vision {
                parts.push(json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":PNG,"lmm_future_image":true},"lmm_future_part":42}));
            }
            body["messages"][0]["content"] = json!(parts);
        }
        Protocol::Gemini => {
            body["contents"][0]["lmm_future_message"] = marker.clone();
            body["contents"][0]["parts"][0]["lmm_future_part"] = marker;
            body["generationConfig"]["lmm_future_config"] = true.into();
            let config = body
                .as_object_mut()
                .unwrap()
                .remove("generationConfig")
                .unwrap();
            body["generation_config"] = config;
            if vision {
                body["contents"][0]["parts"].as_array_mut().unwrap().push(json!({"inline_data":{"mime_type":"image/png","data":PNG,"lmm_future_image":true},"lmm_future_part":42}));
            }
        }
        _ => unreachable!(),
    }
}

fn assert_image_supplier_wire(protocol: Protocol, request: &Value) {
    let wire = request.to_string();
    let shape = match protocol {
        Protocol::OpenAiChat => "\"image_url\"",
        Protocol::OpenAiResponses => "\"input_image\"",
        Protocol::AnthropicMessages => "\"base64\"",
        Protocol::Gemini => "\"inlineData\"",
        _ => unreachable!(),
    };
    assert!(wire.contains(shape), "{protocol:?}: {wire}");
    assert!(wire.contains("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC"));
    assert!(!wire.contains("\"file_id\":null"));
}

#[sqlx::test(migrations = false)]
async fn public_four_by_four_text_json_and_sse(pool: PgPool) {
    public_four_by_four_with_extensions(pool, false).await;
}

#[sqlx::test(migrations = false)]
async fn public_four_by_four_image_json_and_sse(pool: PgPool) {
    public_four_by_four_with_extensions(pool, true).await;
}

async fn public_four_by_four_with_extensions(pool: PgPool, vision: bool) {
    let (_, ledger, _, key, key_id, account) = fixture(&pool, 10_000).await;
    let http = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(8))
        .build()
        .unwrap();
    let mut ids = HashSet::new();
    let mut settled = 0;
    for upstream in PROTOCOLS {
        let supplier = server(upstream, false).await;
        // Loopback fixtures explicitly charge input bytes plus framing; a PNG
        // needs more than the original text-only 100-byte bound. No production
        // reservation or price policy is changed.
        let input_ceiling = if vision { 512 } else { 100 };
        let app =
            configured_gateway(&pool, &supplier, upstream, key_id, false, input_ceiling).router();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let serving = tokio::spawn(async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
            )
            .await
            .unwrap();
        });
        for client in PROTOCOLS {
            for stream in [false, true] {
                let (path, mut body, header) = client_input(client, stream);
                with_request_extensions(client, &mut body, vision);
                let credential = if header == "authorization" {
                    format!("Bearer {key}")
                } else {
                    key.clone()
                };
                let mut request = http
                    .post(format!("{origin}{path}"))
                    .header(header, credential)
                    .header("content-type", "application/json")
                    .header(
                        "idempotency-key",
                        format!("portable-{upstream:?}-{client:?}-{stream}"),
                    );
                if client == Protocol::AnthropicMessages {
                    request = request.header("anthropic-version", "2023-06-01");
                }
                let previous = supplier.hits.load(Ordering::SeqCst);
                let response = request.json(&body).send().await.unwrap();
                let status = response.status();
                let headers = response.headers().clone();
                let body = response.text().await.unwrap();
                if client == Protocol::AnthropicMessages && upstream == Protocol::Gemini {
                    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
                    assert!(body.contains("Gemini usageMetadata does not report cache creation for Anthropic input_tokens"), "{body}");
                    assert_eq!(supplier.hits.load(Ordering::SeqCst), previous);
                    println!(
                        "portable_protocol_case client={client:?} supplier={upstream:?} stream={stream} rejection=unrepresentable_cache_usage supplier_hits=0"
                    );
                    continue;
                }
                assert_eq!(
                    status,
                    StatusCode::OK,
                    "{client:?} -> {upstream:?}, stream={stream}: {body}"
                );
                assert!(
                    headers["content-type"]
                        .to_str()
                        .unwrap()
                        .starts_with(if stream {
                            "text/event-stream"
                        } else {
                            "application/json"
                        })
                );
                assert_answer(client, stream, &body);
                assert_eq!(supplier.hits.load(Ordering::SeqCst), previous + 1);
                {
                    let requests = supplier.requests.lock().unwrap();
                    let wire = requests.last().unwrap();
                    assert_supplier_text(upstream, wire);
                    assert!(
                        !wire.to_string().contains("lmm_future_"),
                        "unrecognized field reached the supplier"
                    );
                    if vision {
                        assert_image_supplier_wire(upstream, wire);
                    }
                }
                let id = headers["x-request-id"].to_str().unwrap().to_owned();
                assert!(ids.insert(id.clone()));
                let proof: (String, i64, i64, i64, String) = sqlx::query_as(
                    "SELECT r.state,r.settled,r.input_tokens,r.output_tokens,e.detail->>'inbound_protocol' \
                     FROM core_charging.requests r JOIN core_charging.usage_events e \
                     ON e.request_id=r.id AND e.event_id='route-dispatch:1' WHERE r.id=$1",
                ).bind(&id).fetch_one(&pool).await.unwrap();
                assert_eq!(
                    proof,
                    ("settled".into(), 49, 10, 20, ingress_name(client).into())
                );
                official_publication::check_attempt(&pool, &id, 1, upstream).await;
                assert_single_capture(&pool, &id, 49).await;
                println!(
                    "portable_protocol_case client={client:?} supplier={upstream:?} stream={stream} request_id={id} settled_credits=49 captures=1"
                );
                settled += 49;
            }
        }
        serving.abort();
    }
    assert_eq!(ids.len(), 30);
    let balance = ledger.balance(account).await.unwrap();
    assert_eq!(balance.available_units, 10_000 - settled);
    assert_eq!(balance.reserved_units, 0);
}

// Reordered schema properties are not identical wire instructions. All four
// public endpoints must reject before creating a reservation or supplier hit.
#[sqlx::test(migrations = false)]
async fn conflicting_duplicate_schema_order_never_dispatches_or_reserves(pool: PgPool) {
    let (_, ledger, _, key, key_id, account) = fixture(&pool, 10_000).await;
    let initial_requests: i64 = sqlx::query_scalar("SELECT count(*) FROM core_charging.requests")
        .fetch_one(&pool)
        .await
        .unwrap();
    let http = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(8))
        .build()
        .unwrap();
    let a = r#"{"type":"object","properties":{"z":{"type":"string"},"a":{"type":"number"}}}"#;
    let b = r#"{"type":"object","properties":{"a":{"type":"number"},"z":{"type":"string"}}}"#;
    for client in PROTOCOLS {
        let supplier = server(client, false).await;
        let app = configured_gateway(&pool, &supplier, client, key_id, false, 512).router();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let serving = tokio::spawn(async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
            )
            .await
            .unwrap();
        });
        let tools = |schema: &str| match client {
            Protocol::OpenAiChat => format!(
                r#"[{{"type":"function","function":{{"name":"f","parameters":{schema}}}}}]"#
            ),
            Protocol::OpenAiResponses => {
                format!(r#"[{{"type":"function","name":"f","parameters":{schema}}}]"#)
            }
            Protocol::AnthropicMessages => format!(r#"[{{"name":"f","input_schema":{schema}}}]"#),
            Protocol::Gemini => format!(
                r#"[{{"functionDeclarations":[{{"name":"f","parametersJsonSchema":{schema}}}]}}]"#
            ),
            _ => unreachable!(),
        };
        for stream in [false, true] {
            let (path, input, header) = client_input(client, stream);
            let body = input.to_string();
            let body = format!(
                r#"{prefix},"tools":{left},"tools":{right}}}"#,
                prefix = body.strip_suffix('}').unwrap(),
                left = tools(a),
                right = tools(b)
            );
            let credential = if header == "authorization" {
                format!("Bearer {key}")
            } else {
                key.clone()
            };
            let mut request = http
                .post(format!("{origin}{path}"))
                .header(header, credential)
                .header("content-type", "application/json")
                .header(
                    "idempotency-key",
                    format!("schema-conflict-{client:?}-{stream}"),
                );
            if client == Protocol::AnthropicMessages {
                request = request.header("anthropic-version", "2023-06-01");
            }
            let response = request.body(body).send().await.unwrap();
            let status = response.status();
            let body = response.text().await.unwrap();
            assert_eq!(
                status,
                StatusCode::BAD_REQUEST,
                "{client:?}, stream={stream}: {body}"
            );
            assert_eq!(supplier.hits.load(Ordering::SeqCst), 0);
        }
        serving.abort();
    }
    let requests: i64 = sqlx::query_scalar("SELECT count(*) FROM core_charging.requests")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(requests, initial_requests);
    let balance = ledger.balance(account).await.unwrap();
    assert_eq!(
        (balance.available_units, balance.reserved_units),
        (10_000, 0)
    );
}

// The Web tests check that the real cURL, JS and Python examples emit this
// exact path/body and a single Bearer credential. Exercise those same bytes
// through Core, every adapted supplier wire and the synthetic ledger.
#[sqlx::test(migrations = false)]
async fn developer_guide_four_by_four_json_and_settlement(pool: PgPool) {
    let guide: Value =
        serde_json::from_str(include_str!("../fixtures/developer_request_examples.json")).unwrap();
    let model = guide["model"].as_str().unwrap();
    let limit = guide["max_output_tokens"].as_u64().unwrap();
    let cases = guide["cases"].as_array().unwrap();
    assert_eq!(cases.len(), PROTOCOLS.len());
    // Enough for the explicit 512-token example and every measured receipt,
    // but not the 4096-token default reservation if a cap is accidentally lost.
    let initial_funds = 2_000;
    let (_, ledger, _, key, key_id, account) = fixture(&pool, initial_funds).await;
    let mut ids = HashSet::new();
    for upstream in PROTOCOLS {
        let supplier = server(upstream, false).await;
        let gateway = scoped_gateway(
            &pool,
            &supplier,
            upstream,
            key_id,
            false,
            CliRoute {
                model,
                group: "allowed",
                input: 100,
                output: 4096,
            },
        );
        for client in PROTOCOLS {
            let shape = match client {
                Protocol::OpenAiChat => "openai",
                Protocol::OpenAiResponses => "responses",
                Protocol::AnthropicMessages => "anthropic",
                Protocol::Gemini => "gemini",
                _ => unreachable!(),
            };
            let case = cases.iter().find(|case| case["shape"] == shape).unwrap();
            let previous = supplier.hits.load(Ordering::SeqCst);
            let response = gateway
                .router()
                .oneshot(
                    Request::post(case["path"].as_str().unwrap())
                        .header("authorization", format!("Bearer {key}"))
                        .header("content-type", "application/json")
                        .header("idempotency-key", format!("guide-{upstream:?}-{client:?}"))
                        .body(Body::from(serde_json::to_vec(&case["body"]).unwrap()))
                        .unwrap(),
                )
                .await
                .unwrap();
            let status = response.status();
            let headers = response.headers().clone();
            let body = String::from_utf8(
                to_bytes(response.into_body(), 1_000_000)
                    .await
                    .unwrap()
                    .to_vec(),
            )
            .unwrap();
            if client == Protocol::AnthropicMessages && upstream == Protocol::Gemini {
                assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
                assert!(body.contains("Gemini usageMetadata does not report cache creation for Anthropic input_tokens"), "{body}");
                assert_eq!(supplier.hits.load(Ordering::SeqCst), previous);
                continue;
            }
            assert_eq!(status, StatusCode::OK, "{client:?} -> {upstream:?}: {body}");
            assert_answer(client, false, &body);
            assert_eq!(supplier.hits.load(Ordering::SeqCst), previous + 1);
            {
                let requests = supplier.requests.lock().unwrap();
                let request = requests.last().unwrap();
                assert_supplier_text(upstream, request);
                let sent_limit = match upstream {
                    Protocol::OpenAiChat => &request["max_completion_tokens"],
                    Protocol::OpenAiResponses => &request["max_output_tokens"],
                    Protocol::AnthropicMessages => &request["max_tokens"],
                    Protocol::Gemini => &request["generationConfig"]["maxOutputTokens"],
                    _ => unreachable!(),
                };
                assert_eq!(
                    sent_limit.as_u64(),
                    Some(limit),
                    "{client:?} -> {upstream:?}"
                );
            }
            let id = headers["x-request-id"].to_str().unwrap().to_owned();
            assert!(ids.insert(id.clone()));
            let proof: (String, i64, i64, i64) = sqlx::query_as(
                "SELECT state,settled,input_tokens,output_tokens FROM core_charging.requests WHERE id=$1",
            )
            .bind(&id)
            .fetch_one(&pool)
            .await
            .unwrap();
            assert_eq!(proof, ("settled".into(), 49, 10, 20));
            official_publication::check_attempt(&pool, &id, 1, upstream).await;
            assert_single_capture(&pool, &id, 49).await;
            let balance = ledger.balance(account).await.unwrap();
            assert_eq!(
                balance.available_units,
                initial_funds - 49 * ids.len() as i64
            );
            assert_eq!(balance.reserved_units, 0);
        }
    }
    assert_eq!(ids.len(), 15);
}

#[sqlx::test(migrations = false)]
#[ignore = "requires the checksum-pinned official Google Gen AI SDK"]
async fn genuine_gemini_chat_keeps_history_after_core_settlement(pool: PgPool) {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };

    const TURNS: usize = 8;
    let initial = 20_000;
    let (_, ledger, _, key, key_id, account) = fixture(&pool, initial).await;
    let supplier = server(Protocol::OpenAiChat, false).await;
    let app =
        configured_gateway(&pool, &supplier, Protocol::OpenAiChat, key_id, false, 4096).router();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let serving = tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await
        .unwrap();
    });
    let status = tokio::task::spawn_blocking(move || {
        let driver = std::env::var("LMM_GOOGLE_CHAT_DRIVER").unwrap();
        let mut node = Command::new("node")
            .arg(driver)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        node.stdin
            .take()
            .unwrap()
            .write_all(&serde_json::to_vec(&json!({"origin": origin, "key": key})).unwrap())
            .unwrap();
        node.wait().unwrap()
    })
    .await
    .unwrap();
    serving.abort();
    assert!(status.success());
    assert_eq!(supplier.hits.load(Ordering::SeqCst), TURNS);
    {
        let requests = supplier.requests.lock().unwrap();
        assert_eq!(requests.len(), TURNS);
        for (turn, request) in requests.iter().enumerate() {
            assert_eq!(request["stream"] == true, turn % 2 == 0);
            let mut dialogue: Vec<(String, String)> = Vec::new();
            for message in request["messages"].as_array().unwrap() {
                let content = &message["content"];
                let text = if let Some(text) = content.as_str() {
                    text.to_owned()
                } else {
                    content
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter_map(|part| part["text"].as_str())
                        .collect::<String>()
                };
                match message["role"].as_str().unwrap() {
                    "user" => dialogue.push((text, String::new())),
                    "assistant" => dialogue.last_mut().unwrap().1.push_str(&text),
                    role => panic!("unexpected SDK history role {role}"),
                }
            }
            assert_eq!(dialogue.len(), turn + 1);
            for (i, (user, answer)) in dialogue.iter().enumerate() {
                let expected = if i == 0 {
                    "hello".to_owned()
                } else {
                    format!("sdk-turn-{i} 继续处理代码与上下文🚀")
                };
                assert_eq!(user, &expected);
                assert_eq!(answer, if i < turn { "native answer" } else { "" });
            }
        }
    }
    let rows: Vec<(String, String, i64, i64, i64)> = sqlx::query_as(
        "SELECT id,state,settled,input_tokens,output_tokens FROM core_charging.requests WHERE key_id=$1",
    ).bind(key_id).fetch_all(&pool).await.unwrap();
    assert_eq!(rows.len(), TURNS);
    let mut ids = HashSet::new();
    for (id, state, charge, input, output) in &rows {
        assert!(ids.insert(id));
        assert_eq!(
            (state.as_str(), *charge, *input, *output),
            ("settled", 49, 10, 20)
        );
        assert_single_capture(&pool, id, 49).await;
    }
    let balance = ledger.balance(account).await.unwrap();
    assert_eq!(
        (balance.available_units, balance.reserved_units),
        (initial - 49 * TURNS as i64, 0)
    );
    println!(
        "genuine_gemini_chat turns={TURNS} curated_history=true captures={} final_reserved=0",
        ids.len()
    );
}

#[sqlx::test(migrations = false)]
async fn unsupported_gemini_operations_fields_and_grounding_do_not_dispatch(pool: PgPool) {
    let (_, ledger, _, key, key_id, account) = fixture(&pool, 1000).await;
    let supplier = server(Protocol::OpenAiChat, false).await;
    let app = gateway(&pool, &supplier, Protocol::OpenAiChat, key_id).router();
    let (path, good, _) = input(Protocol::Gemini, false);
    let mut unknown = good.clone();
    unknown["safetySettings"] = json!([]);
    let mut grounding = good.clone();
    grounding["tools"] = json!([{"googleSearch":{}}]);
    let cases = [
        (
            "/v1beta/models/native-model:embedContent",
            good.clone(),
            "unsupported Gemini model operation",
        ),
        (
            "/v1beta/models/native-model:generateContent?alt=sse",
            good,
            "invalid Gemini model operation or query",
        ),
        (path, unknown, "unsupported Gemini field"),
        (path, grounding, "Google Search requires native Gemini"),
    ];
    for (path, body, reason) in cases {
        let response = app
            .clone()
            .oneshot(
                Request::post(path)
                    .header("x-goog-api-key", &key)
                    .header("content-type", "application/json")
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let err: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 8192).await.unwrap()).unwrap();
        assert_eq!(err["error"]["status"], "INVALID_ARGUMENT");
        assert!(
            err["error"]["message"].as_str().unwrap().contains(reason),
            "{err}"
        );
        assert_eq!(supplier.hits.load(Ordering::SeqCst), 0);
    }
    let balance = ledger.balance(account).await.unwrap();
    assert_eq!((balance.available_units, balance.reserved_units), (1000, 0));
}

// Drive growing histories through the actual public TCP listener and PG ledger.
// The synthetic provider returns a stable answer; each verified answer becomes
// the assistant message on the next request. The caller deliberately replaces
// older messages with a summary midway (not a provider-side compact operation).
#[sqlx::test(migrations = false)]
async fn public_multiturn_vision_client_summary_and_settlement(pool: PgPool) {
    const TURNS: usize = 12;
    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC";
    let png_url = format!("data:image/png;base64,{PNG}");
    let scenarios = [
        "客户提交工单，记录 Windows 环境",
        "Explain C:\\workspace\\project and src/main.rs\n```rust\nfn main() {}\n```",
        "Compare JSON: {\"customer_defined_property\":true,\"city\":\"台北\"}",
        "Inspect the screenshot and preserve evidence",
        "Continue the code review; do not lose prior context",
        "Summarize the open issues and decisions",
        "Client summary: retain the design and the screenshot findings",
        "Resume editing after context replacement",
        "Inspect a new image and compare the designs",
        "Review Unicode café 🚀 and escaped JSON",
        "Check the remaining errors and proposed changes",
        "Produce the final verification report with the latest screenshot",
    ];
    let initial = 200_000;
    let (_, ledger, _, key, key_id, account) = fixture(&pool, initial).await;
    let http = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(15))
        .build()
        .unwrap();
    let mut ids = HashSet::new();
    for upstream in PROTOCOLS {
        let supplier = server(upstream, false).await;
        let app = configured_gateway(&pool, &supplier, upstream, key_id, false, 8192).router();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let serving = tokio::spawn(async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
            )
            .await
            .unwrap();
        });
        let mut supplier_expected = 0;
        for client in PROTOCOLS {
            // The separate public text/image matrix verifies why this direction
            // must reject before dispatch (Gemini lacks cache creation evidence).
            if client == Protocol::AnthropicMessages && upstream == Protocol::Gemini {
                continue;
            }
            let mut history: Vec<(String, bool, &'static str)> = Vec::new();
            for (turn, scenario) in scenarios.iter().enumerate() {
                if turn == 6 {
                    history.clear();
                }
                let stream = turn % 2 == 1;
                let vision = matches!(turn, 3 | 8 | 11);
                let text = format!("journey-turn-{turn:02} {scenario}");
                let (path, mut body, header) = client_input(client, stream);
                let mut messages = Vec::new();
                let items = history
                    .iter()
                    .map(|(t, v, a)| (t.as_str(), *v, Some(*a)))
                    .chain(std::iter::once((text.as_str(), vision, None)));
                for (user_text, has_image, answer) in items {
                    let mut parts = match client {
                        Protocol::OpenAiChat | Protocol::AnthropicMessages => {
                            vec![json!({"type":"text","text":user_text,"lmm_future_part":true})]
                        }
                        Protocol::OpenAiResponses => vec![
                            json!({"type":"input_text","text":user_text,"lmm_future_part":true}),
                        ],
                        Protocol::Gemini => vec![json!({"text":user_text,"lmm_future_part":true})],
                        _ => unreachable!(),
                    };
                    if has_image {
                        parts.push(match client {
                            Protocol::OpenAiChat => json!({"type":"image_url","image_url":{"url":png_url,"detail":null}}),
                            Protocol::OpenAiResponses => json!({"type":"input_image","image_url":png_url,"file_id":null,"detail":null}),
                            Protocol::AnthropicMessages => json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":PNG}}),
                            Protocol::Gemini => json!({"inlineData":{"mimeType":"image/png","data":PNG}}),
                            _ => unreachable!(),
                        });
                    }
                    let (part_key, assistant_role) = if client == Protocol::Gemini {
                        ("parts", "model")
                    } else {
                        ("content", "assistant")
                    };
                    let mut user_message =
                        json!({"role":"user","lmm_future_message":{"ignored":1}});
                    user_message[part_key] = json!(parts);
                    messages.push(user_message);
                    if let Some(answer) = answer {
                        let mut assistant = json!({"role":assistant_role});
                        assistant[part_key] = match client {
                            Protocol::OpenAiResponses => {
                                json!([{"type":"output_text","text":answer}])
                            }
                            Protocol::Gemini => json!([{"text":answer}]),
                            Protocol::AnthropicMessages => json!([{"type":"text","text":answer}]),
                            _ => json!(answer),
                        };
                        messages.push(assistant);
                    }
                }
                let message_key = match client {
                    Protocol::OpenAiResponses => "input",
                    Protocol::Gemini => "contents",
                    _ => "messages",
                };
                body[message_key] = json!(messages);
                body["lmm_future_root"] = json!({"nullable":null,"array":[true,42,{"more":"值"}]});
                let credential = if header == "authorization" {
                    format!("Bearer {key}")
                } else {
                    key.clone()
                };
                let mut request = http
                    .post(format!("{origin}{path}"))
                    .header(header, credential)
                    .header(
                        "idempotency-key",
                        format!("journey-{upstream:?}-{client:?}-{turn}"),
                    );
                if client == Protocol::AnthropicMessages {
                    request = request.header("anthropic-version", "2023-06-01");
                }
                let response = request.json(&body).send().await.unwrap();
                let status = response.status();
                let headers = response.headers().clone();
                let output = response.text().await.unwrap();
                assert_eq!(
                    status,
                    StatusCode::OK,
                    "{client:?} -> {upstream:?} turn {turn}: {output}"
                );
                assert!(
                    headers["content-type"]
                        .to_str()
                        .unwrap()
                        .starts_with(if stream {
                            "text/event-stream"
                        } else {
                            "application/json"
                        })
                );
                assert_answer(client, stream, &output);
                supplier_expected += 1;
                assert_eq!(supplier.hits.load(Ordering::SeqCst), supplier_expected);
                {
                    let requests = supplier.requests.lock().unwrap();
                    let payload = requests.last().unwrap();
                    let wire = payload.to_string();
                    assert!(!wire.contains("lmm_future_"));
                    let first = if turn >= 6 { 6 } else { 0 };
                    let mut cursor = 0;
                    for i in first..=turn {
                        let marker = format!("journey-turn-{i:02}");
                        assert_eq!(wire.matches(&marker).count(), 1);
                        cursor += wire[cursor..].find(&marker).expect("history order changed")
                            + marker.len();
                    }
                    if first == 6 {
                        for i in 0..6 {
                            assert!(!wire.contains(&format!("journey-turn-{i:02}")));
                        }
                    }
                    assert_eq!(wire.matches("native answer").count(), history.len());
                    let image_count =
                        history.iter().filter(|(_, v, _)| *v).count() + usize::from(vision);
                    assert_eq!(wire.matches(PNG).count(), image_count);
                    if image_count > 0 {
                        assert_image_supplier_wire(upstream, payload);
                    }
                    if (first..=turn).contains(&2) {
                        assert!(wire.contains("customer_defined_property"));
                    }
                }
                let id = headers["x-request-id"].to_str().unwrap().to_owned();
                assert!(ids.insert(id.clone()));
                let proof: (String, i64, i64, i64) = sqlx::query_as(
                    "SELECT state,settled,input_tokens,output_tokens FROM core_charging.requests WHERE id=$1",
                ).bind(&id).fetch_one(&pool).await.unwrap();
                assert_eq!(proof, ("settled".into(), 49, 10, 20));
                assert_single_capture(&pool, &id, 49).await;
                let balance = ledger.balance(account).await.unwrap();
                assert_eq!(
                    (balance.available_units, balance.reserved_units),
                    (initial - 49 * ids.len() as i64, 0)
                );
                // assert_answer independently verifies this literal in JSON or
                // streamed output, so only verified answers re-enter history.
                history.push((text, vision, "native answer"));
            }
        }
        serving.abort();
    }
    assert_eq!(ids.len(), 15 * TURNS);
    println!(
        "multiturn_journey calls={} protocol_pairs=15 turns={} captures={} final_reserved=0",
        ids.len(),
        TURNS,
        ids.len()
    );
}

// Synthetic completed tool history from real client wire formats. The supplier
// returns a normal terminal answer; no tool is executed and no vendor is used.
fn parallel_tool_history(
    client: Protocol,
    stream: bool,
    orphan: bool,
) -> (&'static str, Value, &'static str) {
    let (path, mut body, header) = client_input(client, stream);
    let args_a = json!({"path":"C:\\workspace\\alpha.rs","line":12});
    let args_b = json!({"path":"C:\\workspace\\beta.rs","line":34});
    let result_a = json!({"output":"alpha_result_中文"});
    let result_b = json!({"output":"beta_result_🚀"});
    let id_b = if orphan {
        "call_win_orphan"
    } else {
        "call_win_b"
    };
    match client {
        Protocol::OpenAiChat => {
            body["messages"] = json!([
                {"role":"user","content":"Inspect both files"},
                {"role":"assistant","content":null,"tool_calls":[
                    {"type":"function","id":"call_win_a","function":{"name":"inspect_file","arguments":args_a.to_string()}},
                    {"type":"function","id":"call_win_b","function":{"name":"inspect_file","arguments":args_b.to_string()}}]},
                {"role":"tool","tool_call_id":"call_win_a","content":result_a.to_string()},
                {"role":"tool","tool_call_id":id_b,"content":result_b.to_string()}
            ]);
        }
        Protocol::OpenAiResponses => {
            body["input"] = json!([
                {"role":"user","content":[{"type":"input_text","text":"Inspect both files"}]},
                {"type":"function_call","id":"fc_win_a","call_id":"call_win_a","name":"inspect_file","arguments":args_a.to_string(),"status":"completed"},
                {"type":"function_call","id":"fc_win_b","call_id":"call_win_b","name":"inspect_file","arguments":args_b.to_string(),"status":"completed"},
                {"type":"function_call_output","id":"out_win_a","call_id":"call_win_a","output":result_a.to_string(),"originator":"fixture_agent","status":"completed"},
                {"type":"function_call_output","id":"out_win_b","call_id":id_b,"output":result_b.to_string(),"model":"fixture_model","status":"completed"}
            ]);
        }
        Protocol::AnthropicMessages => {
            body["messages"] = json!([
                {"role":"user","content":[{"type":"text","text":"Inspect both files"}]},
                {"role":"assistant","content":[
                    {"type":"tool_use","id":"call_win_a","name":"inspect_file","input":args_a},
                    {"type":"tool_use","id":"call_win_b","name":"inspect_file","input":args_b}]},
                {"role":"user","content":[
                    {"type":"tool_result","tool_use_id":"call_win_a","content":result_a.to_string()},
                    {"type":"tool_result","tool_use_id":id_b,"content":result_b.to_string()}]}
            ]);
        }
        Protocol::Gemini => {
            body["contents"] = json!([
                {"role":"user","parts":[{"text":"Inspect both files"}]},
                {"role":"model","parts":[
                    {"functionCall":{"id":"call_win_a","name":"inspect_file","args":args_a}},
                    {"functionCall":{"id":"call_win_b","name":"inspect_file","args":args_b}}]},
                {"role":"user","parts":[
                    {"functionResponse":{"id":"call_win_a","name":"inspect_file","response":result_a}},
                    {"functionResponse":{"id":id_b,"name":"inspect_file","response":result_b}}]}
            ]);
        }
        _ => unreachable!(),
    }
    (path, body, header)
}

fn assert_parallel_tool_wire(upstream: Protocol, request: &Value) {
    fn walk<'a>(v: &'a Value, out: &mut Vec<&'a Value>) {
        match v {
            Value::Object(o) => {
                out.push(v);
                for child in o.values() {
                    walk(child, out);
                }
            }
            Value::Array(a) => {
                for child in a {
                    walk(child, out);
                }
            }
            _ => {}
        }
    }
    fn json_content(v: &Value) -> Value {
        if let Some(s) = v.as_str() {
            serde_json::from_str(s).unwrap()
        } else if v.is_array() {
            let s = v
                .as_array()
                .unwrap()
                .iter()
                .map(|p| p["text"].as_str().unwrap())
                .collect::<String>();
            serde_json::from_str(&s).unwrap()
        } else {
            v.clone()
        }
    }
    let mut nodes = Vec::new();
    walk(request, &mut nodes);
    let mut calls = BTreeMap::new();
    let mut results = BTreeMap::new();
    for v in nodes {
        let call = match upstream {
            Protocol::OpenAiChat if v["type"] == "function" && v["id"].is_string() => Some((
                &v["id"],
                &v["function"]["name"],
                &v["function"]["arguments"],
            )),
            Protocol::OpenAiResponses if v["type"] == "function_call" => {
                Some((&v["call_id"], &v["name"], &v["arguments"]))
            }
            Protocol::AnthropicMessages if v["type"] == "tool_use" => {
                Some((&v["id"], &v["name"], &v["input"]))
            }
            Protocol::Gemini if v["functionCall"].is_object() => {
                let c = &v["functionCall"];
                Some((&c["id"], &c["name"], &c["args"]))
            }
            _ => None,
        };
        if let Some((id, name, args)) = call {
            assert_eq!(name, "inspect_file");
            assert!(
                calls
                    .insert(id.as_str().unwrap(), json_content(args))
                    .is_none()
            );
        }
        let result = match upstream {
            Protocol::OpenAiChat if v["role"] == "tool" => {
                Some((&v["tool_call_id"], &v["content"]))
            }
            Protocol::OpenAiResponses if v["type"] == "function_call_output" => {
                Some((&v["call_id"], &v["output"]))
            }
            Protocol::AnthropicMessages if v["type"] == "tool_result" => {
                Some((&v["tool_use_id"], &v["content"]))
            }
            Protocol::Gemini if v["functionResponse"].is_object() => {
                let r = &v["functionResponse"];
                assert_eq!(r["name"], "inspect_file");
                Some((&r["id"], &r["response"]))
            }
            _ => None,
        };
        if let Some((id, value)) = result {
            assert!(
                results
                    .insert(id.as_str().unwrap(), json_content(value))
                    .is_none()
            );
        }
    }
    assert_eq!(
        calls,
        BTreeMap::from([
            (
                "call_win_a",
                json!({"path":"C:\\workspace\\alpha.rs","line":12})
            ),
            (
                "call_win_b",
                json!({"path":"C:\\workspace\\beta.rs","line":34})
            ),
        ]),
        "{upstream:?}"
    );
    assert_eq!(
        results,
        BTreeMap::from([
            ("call_win_a", json!({"output":"alpha_result_中文"})),
            ("call_win_b", json!({"output":"beta_result_🚀"})),
        ]),
        "{upstream:?}"
    );
}

#[sqlx::test(migrations = false)]
async fn public_parallel_tool_history_json_sse_and_bad_pairing_settlement(pool: PgPool) {
    let initial = 50_000;
    let (_, ledger, _, key, key_id, account) = fixture(&pool, initial).await;
    let http = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(15))
        .build()
        .unwrap();
    let mut ids = HashSet::new();
    let mut rejected = 0;
    for upstream in PROTOCOLS {
        let supplier = server(upstream, false).await;
        let app = configured_gateway(&pool, &supplier, upstream, key_id, false, 2048).router();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let serving = tokio::spawn(async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
            )
            .await
            .unwrap();
        });
        for client in PROTOCOLS {
            // This unrepresentable billing direction is already tested in the
            // public text and vision matrix; do not mislabel it a tool failure.
            if client == Protocol::AnthropicMessages && upstream == Protocol::Gemini {
                continue;
            }
            for (stream, orphan) in [(false, false), (true, false), (false, true)] {
                let (path, body, header) = parallel_tool_history(client, stream, orphan);
                let credential = if header == "authorization" {
                    format!("Bearer {key}")
                } else {
                    key.clone()
                };
                let mut request = http
                    .post(format!("{origin}{path}"))
                    .header(header, credential)
                    .header(
                        "idempotency-key",
                        format!("tool-history-{upstream:?}-{client:?}-{stream}-{orphan}"),
                    );
                if client == Protocol::AnthropicMessages {
                    request = request.header("anthropic-version", "2023-06-01");
                }
                let hits = supplier.hits.load(Ordering::SeqCst);
                let result = request.json(&body).send().await.unwrap();
                let status = result.status();
                let headers = result.headers().clone();
                let body = result.text().await.unwrap();
                if orphan {
                    assert_eq!(
                        status,
                        StatusCode::BAD_REQUEST,
                        "{client:?} -> {upstream:?}: {body}"
                    );
                    assert_eq!(supplier.hits.load(Ordering::SeqCst), hits);
                    rejected += 1;
                    println!(
                        "parallel_tool_case client={client:?} supplier={upstream:?} rejected=orphan supplier_hits=0"
                    );
                } else {
                    assert_eq!(status, StatusCode::OK, "{client:?} -> {upstream:?}: {body}");
                    assert_answer(client, stream, &body);
                    assert_eq!(supplier.hits.load(Ordering::SeqCst), hits + 1);
                    {
                        let requests = supplier.requests.lock().unwrap();
                        assert_parallel_tool_wire(upstream, requests.last().unwrap());
                    }
                    let id = headers["x-request-id"].to_str().unwrap().to_owned();
                    assert!(ids.insert(id.clone()));
                    let charge: (String, i64) = sqlx::query_as(
                        "SELECT state,settled FROM core_charging.requests WHERE id=$1",
                    )
                    .bind(&id)
                    .fetch_one(&pool)
                    .await
                    .unwrap();
                    assert_eq!(charge, ("settled".into(), 49));
                    assert_single_capture(&pool, &id, 49).await;
                    println!(
                        "parallel_tool_case client={client:?} supplier={upstream:?} stream={stream} request_id={id} settled_credits=49 captures=1"
                    );
                }
                let balance = ledger.balance(account).await.unwrap();
                assert_eq!(
                    (balance.available_units, balance.reserved_units),
                    (initial - 49 * ids.len() as i64, 0)
                );
            }
        }
        serving.abort();
    }
    assert_eq!(ids.len(), 30);
    assert_eq!(rejected, 15);
    println!(
        "parallel_tool_history accepted={} invalid_pairings={} captures={} final_reserved=0",
        ids.len(),
        rejected,
        ids.len()
    );
}
