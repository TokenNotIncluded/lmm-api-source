//! Real gateway routing with a disposable wallet and loopback supplier.
use super::*;
use crate::{routing::Protocol, test_runtime::RuntimeRole};
use axum::{body::to_bytes, extract::OriginalUri, http::Request as HttpRequest};
use serde_json::Value;
use std::sync::{Arc, Mutex};
use tokio::{net::TcpListener, task::JoinHandle};
use tower::ServiceExt;

const MODEL: &str = "interop-fixture";
const MARKER: &str = "loopback-interop-answer";
const PROMPT: &str = "synthetic-interop-question";
const WIRES: [Wire; 4] = [Wire::Responses, Wire::Messages, Wire::Chat, Wire::Gemini];

#[derive(Clone, Copy, Debug)]
enum Wire {
    Responses,
    Messages,
    Chat,
    Gemini,
}
impl Wire {
    fn target(self) -> Protocol {
        match self {
            Self::Responses => Protocol::OpenAiResponses,
            Self::Messages => Protocol::AnthropicMessages,
            Self::Chat => Protocol::OpenAiChat,
            Self::Gemini => Protocol::Gemini,
        }
    }
    fn path(self) -> &'static str {
        match self {
            Self::Responses => "/v1/responses",
            Self::Messages => "/v1/messages",
            Self::Chat => "/v1/chat/completions",
            Self::Gemini => "/v1beta/models/interop-fixture:generateContent",
        }
    }
    fn body(self) -> Value {
        match self {
            Self::Responses => json!({"model":MODEL,"input":PROMPT,"max_output_tokens":64}),
            Self::Messages | Self::Chat => {
                json!({"model":MODEL,"max_tokens":64,"messages":[{"role":"user","content":PROMPT}]})
            }
            Self::Gemini => {
                json!({"contents":[{"role":"user","parts":[{"text":PROMPT}]}],"generationConfig":{"maxOutputTokens":64}})
            }
        }
    }
    fn cap(self, body: &Value) -> &Value {
        match self {
            Self::Responses => &body["max_output_tokens"],
            Self::Messages => &body["max_tokens"],
            Self::Chat => body
                .get("max_completion_tokens")
                .unwrap_or(&body["max_tokens"]),
            Self::Gemini => &body["generationConfig"]["maxOutputTokens"],
        }
    }
    fn reply(self) -> Value {
        match self {
            Self::Responses => {
                json!({"id":"resp_interop","object":"response","model":MODEL,"status":"completed","output":[{"id":"msg_interop","type":"message","role":"assistant","status":"completed","content":[{"type":"output_text","text":MARKER,"annotations":[]}]}],"usage":{"input_tokens":17,"output_tokens":3,"total_tokens":20,"input_tokens_details":{"cached_tokens":0},"output_tokens_details":{"reasoning_tokens":0}}})
            }
            Self::Messages => {
                json!({"id":"msg_interop","type":"message","model":MODEL,"role":"assistant","stop_reason":"end_turn","content":[{"type":"text","text":MARKER}],"usage":{"input_tokens":17,"output_tokens":3,"cache_read_input_tokens":0,"cache_creation_input_tokens":0,"output_tokens_details":{"thinking_tokens":0}}})
            }
            Self::Chat => {
                json!({"id":"chatcmpl-interop","object":"chat.completion","model":MODEL,"choices":[{"index":0,"message":{"role":"assistant","content":MARKER},"finish_reason":"stop"}],"usage":{"prompt_tokens":17,"completion_tokens":3,"total_tokens":20,"prompt_tokens_details":{"cached_tokens":0},"completion_tokens_details":{"reasoning_tokens":0}}})
            }
            Self::Gemini => {
                json!({"responseId":"gemini-interop","modelVersion":MODEL,"candidates":[{"index":0,"content":{"role":"model","parts":[{"text":MARKER}]},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":17,"candidatesTokenCount":3,"totalTokenCount":20,"cachedContentTokenCount":0,"thoughtsTokenCount":0}})
            }
        }
    }
    fn assert_reply(self, body: &Value, target: Wire) {
        let pointers = match self {
            Self::Responses => [
                "/output/0/content/0/text",
                "/status",
                "/usage/input_tokens",
                "/usage/output_tokens",
            ],
            Self::Messages => [
                "/content/0/text",
                "/stop_reason",
                "/usage/input_tokens",
                "/usage/output_tokens",
            ],
            Self::Chat => [
                "/choices/0/message/content",
                "/choices/0/finish_reason",
                "/usage/prompt_tokens",
                "/usage/completion_tokens",
            ],
            Self::Gemini => [
                "/candidates/0/content/parts/0/text",
                "/candidates/0/finishReason",
                "/usageMetadata/promptTokenCount",
                "/usageMetadata/candidatesTokenCount",
            ],
        };
        let terminal = match self {
            Self::Responses => "completed",
            Self::Messages => "end_turn",
            Self::Chat => "stop",
            Self::Gemini => "STOP",
        };
        for (pointer, expected) in
            pointers
                .into_iter()
                .zip([json!(MARKER), json!(terminal), json!(17), json!(3)])
        {
            assert_eq!(
                body.pointer(pointer),
                Some(&expected),
                "{self:?}->{target:?} {pointer}: {body}"
            );
        }
    }
}

#[derive(Clone)]
struct Observed {
    target: Wire,
    hits: Arc<Mutex<Vec<(String, Value)>>>,
}
struct Supplier {
    base: String,
    state: Observed,
    task: JoinHandle<()>,
}
impl Drop for Supplier {
    fn drop(&mut self) {
        self.task.abort();
    }
}
async fn reply(
    State(state): State<Observed>,
    OriginalUri(uri): OriginalUri,
    Json(body): Json<Value>,
) -> Json<Value> {
    state
        .hits
        .lock()
        .unwrap()
        .push((uri.path().to_owned(), body));
    Json(state.target.reply())
}
impl Supplier {
    async fn start(target: Wire) -> Self {
        let state = Observed {
            target,
            hits: Arc::default(),
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let version = if matches!(target, Wire::Gemini) {
            "v1beta"
        } else {
            "v1"
        };
        let base = format!("http://{}/{version}", listener.local_addr().unwrap());
        let app = Router::new()
            .route(target.path(), post(reply))
            .with_state(state.clone());
        let task = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        Self { base, state, task }
    }
}

async fn call(
    gateway: &ModelGateway,
    wire: Wire,
    secret: &str,
    id: &str,
    body: impl Into<Body>,
) -> (StatusCode, Value, Option<String>) {
    let request = HttpRequest::builder()
        .method("POST")
        .uri(wire.path())
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, format!("Bearer {secret}"))
        .header("idempotency-key", id)
        .body(body.into())
        .unwrap();
    let response = gateway.router().oneshot(request).await.unwrap();
    let status = response.status();
    let request_id = response
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let payload = serde_json::from_slice(&bytes).unwrap_or_else(|err| {
        panic!(
            "{wire:?} {status}: {err}: {}",
            String::from_utf8_lossy(&bytes)
        )
    });
    tokio::time::timeout(Duration::from_secs(4), async {
        while !gateway.bridge.active.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("relay did not finalize");
    (status, payload, request_id)
}

#[sqlx::test(migrations = false)]
async fn protocol_interop_pg_real_json_ingress_egress_matrix(pool: PgPool) {
    let f = native_http::test_support::fixture(pool, 100_000, &[MODEL]).await;
    let role = RuntimeRole::create(&f.pool).await;
    role.optional("core_charging").await;
    role.optional("core_model").await;
    let (mut passed, mut deliberate_denials) = (0, 0);
    for (target_idx, target) in WIRES.into_iter().enumerate() {
        let supplier = Supplier::start(target).await;
        let gateway = text_request_tests::gateway(
            &role.pool,
            &supplier.base,
            target.target(),
            &[MODEL],
            1,
            false,
        );
        let mut supplier_hits = 0;
        for (source_idx, source) in WIRES.into_iter().enumerate() {
            let mut input = source.body();
            match source {
                Wire::Responses => input["client_metadata"] = json!({"originator":"codex_exec"}),
                Wire::Gemini => input["model"] = json!(MODEL),
                _ => {}
            }
            let (status, output, request_id) = call(
                &gateway,
                source,
                &f.key,
                &format!("interop-{target_idx}-{source_idx}"),
                input.to_string(),
            )
            .await;
            if matches!((source, target), (Wire::Messages, Wire::Gemini)) {
                // Intentional product boundary in routing::text_upstream_protocol:
                // native Gemini cannot round-trip the Anthropic cache-write partition.
                assert_eq!(status, StatusCode::BAD_REQUEST, "{output}");
                assert_eq!(output["error"]["type"], "invalid_request_error");
                assert!(
                    output["error"]["message"].as_str().unwrap().contains(
                        "Gemini usageMetadata does not report cache creation for Anthropic input_tokens"
                    ),
                    "{output}"
                );
                assert_eq!(supplier.state.hits.lock().unwrap().len(), supplier_hits);
                deliberate_denials += 1;
                continue;
            }
            assert_eq!(status, StatusCode::OK, "{source:?}->{target:?}: {output}");
            source.assert_reply(&output, target);
            let receipt = gateway
                .bridge
                .charging
                .resolve(&request_id.unwrap())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                (
                    receipt.state.as_str(),
                    receipt.settled,
                    receipt.usage.input,
                    receipt.usage.output
                ),
                ("settled", 375, 17, 3),
                "{source:?}->{target:?}"
            );
            let hits = supplier.state.hits.lock().unwrap();
            if !matches!(target, Wire::Messages) {
                assert!(
                    receipt.usage.cache_creation.is_none(),
                    "{source:?}->{target:?}: projection must not forge a metered cache-write receipt"
                );
            }
            assert_eq!(hits.len(), supplier_hits + 1, "{source:?}->{target:?}");
            let (path, body) = &hits[supplier_hits];
            supplier_hits += 1;
            passed += 1;
            assert!(
                !body.to_string().contains("codex_exec"),
                "{source:?}->{target:?}: {body}"
            );
            assert_eq!(path, target.path(), "{source:?}->{target:?}");
            assert_eq!(
                target.cap(body).as_u64(),
                Some(64),
                "{source:?}->{target:?}: {body}"
            );
            assert!(
                body.to_string().contains(PROMPT),
                "{source:?}->{target:?}: {body}"
            );
            if !matches!(target, Wire::Gemini) {
                assert_eq!(body["model"], MODEL);
            }
        }
    }
    assert_eq!((passed, deliberate_denials), (15, 1));
}

#[sqlx::test(migrations = false)]
async fn protocol_interop_pg_rejects_real_semantic_controls_before_egress(pool: PgPool) {
    let f = native_http::test_support::fixture(pool, 100_000, &[MODEL]).await;
    let role = RuntimeRole::create(&f.pool).await;
    role.optional("core_charging").await;
    role.optional("core_model").await;
    let supplier = Supplier::start(Wire::Messages).await;
    let gateway = text_request_tests::gateway(
        &role.pool,
        &supplier.base,
        Protocol::AnthropicMessages,
        &[MODEL],
        1,
        false,
    );
    for (tag, field, value) in [
        ("effort", "reasoning", json!({"effort":"high"})),
        (
            "strict",
            "tools",
            json!([{"type":"function","name":"fixture","parameters":{"type":"object","properties":{}},"strict":true}]),
        ),
        ("unknown", "unsupported_fixture", json!(true)),
    ] {
        let mut body = Wire::Responses.body();
        body[field] = value;
        let (status, output, _) =
            call(&gateway, Wire::Responses, &f.key, tag, body.to_string()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{tag}: {output}");
        assert_eq!(
            output["error"]["code"], "unsupported_feature",
            "{tag}: {output}"
        );
        assert!(supplier.state.hits.lock().unwrap().is_empty(), "{tag}");
    }
    let duplicate = r#"{"model":"interop-fixture","input":"fixture","max_output_tokens":64,"reasoning":{"effort":"high","effort":"low"}}"#;
    let (status, output, _) = call(&gateway, Wire::Responses, &f.key, "duplicate", duplicate).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{output}");
    assert!(supplier.state.hits.lock().unwrap().is_empty());
}

#[sqlx::test(migrations = false)]
async fn protocol_interop_pg_preserves_media_and_rejects_cross_wire_options(pool: PgPool) {
    // Small deterministic fixture tokens: projection proves bytes and MIME, not image decoding.
    const DATA: &str = "AQID";
    let f = native_http::test_support::fixture(pool, 100_000, &[MODEL]).await;
    let role = RuntimeRole::create(&f.pool).await;
    role.optional("core_charging").await;
    role.optional("core_model").await;
    let messages = Supplier::start(Wire::Messages).await;
    let anth = text_request_tests::gateway(
        &role.pool,
        &messages.base,
        Wire::Messages.target(),
        &[MODEL],
        1,
        false,
    );
    let mut chat = Wire::Chat.body();
    chat["messages"][0]["content"] = json!([{"type":"text","text":PROMPT},{"type":"image_url","image_url":{"url":format!("data:image/png;base64,{DATA}")}}]);
    let (status, payload, _) = call(
        &anth,
        Wire::Chat,
        &f.key,
        "media-chat-messages",
        chat.to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{payload}");
    let forwarded = messages.state.hits.lock().unwrap()[0].1["messages"][0]["content"][1].clone();
    assert_eq!(forwarded["type"], "image");
    assert_eq!(forwarded["source"]["media_type"], "image/png");
    assert_eq!(forwarded["source"]["data"], DATA);

    let gemini = Supplier::start(Wire::Gemini).await;
    let gem = text_request_tests::gateway(
        &role.pool,
        &gemini.base,
        Wire::Gemini.target(),
        &[MODEL],
        1,
        false,
    );
    let mut responses = Wire::Responses.body();
    responses["input"] = json!([{"role":"user","content":[{"type":"input_text","text":PROMPT},{"type":"input_image","image_url":format!("data:image/png;base64,{DATA}")}]}]);
    let (status, payload, _) = call(
        &gem,
        Wire::Responses,
        &f.key,
        "media-responses-gemini",
        responses.to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{payload}");
    let forwarded =
        gemini.state.hits.lock().unwrap()[0].1["contents"][0]["parts"][1]["inlineData"].clone();
    assert_eq!(forwarded["mimeType"], "image/png");
    assert_eq!(forwarded["data"], DATA);

    // No desired semantics can be lost: reject conflicting/global bounds and
    // Gemini's inability to ensure serial execution before touching the supplier.
    for (name, cap, expected) in [
        ("over-cap", 1001, "invalid output token limit"),
        ("under-min", 15, "max_output_tokens must be at least 16"),
    ] {
        let mut response = Wire::Responses.body();
        response["max_output_tokens"] = json!(cap);
        let (status, payload, _) =
            call(&gem, Wire::Responses, &f.key, name, response.to_string()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{name}: {payload}");
        assert!(
            payload["error"]["message"]
                .as_str()
                .unwrap()
                .contains(expected),
            "{payload}"
        );
    }
    let mut chat = Wire::Chat.body();
    chat["max_completion_tokens"] = json!(64);
    let (status, payload, _) = call(
        &gem,
        Wire::Chat,
        &f.key,
        "conflicting-output-caps",
        chat.to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{payload}");
    assert!(
        payload["error"]["message"]
            .as_str()
            .unwrap()
            .contains("conflicting output limits")
    );
    chat.as_object_mut()
        .unwrap()
        .remove("max_completion_tokens");
    chat["parallel_tool_calls"] = json!(false);
    chat["tools"] = json!([{"type":"function","function":{"name":"fixture","parameters":{"type":"object","properties":{}}}}]);
    let (status, payload, _) = call(
        &gem,
        Wire::Chat,
        &f.key,
        "gemini-serial-tools",
        chat.to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{payload}");
    assert!(
        payload["error"]["message"]
            .as_str()
            .unwrap()
            .contains("Gemini cannot enforce serial tool calls")
    );
    assert_eq!(gemini.state.hits.lock().unwrap().len(), 1);
    assert_eq!(messages.state.hits.lock().unwrap().len(), 1);
}
