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
                json!({"id":"resp_interop","object":"response","model":MODEL,"status":"completed","output":[{"id":"msg_interop","type":"message","role":"assistant","status":"completed","content":[{"type":"output_text","text":MARKER,"annotations":[]}]}],"usage":{"input_tokens":17,"output_tokens":3,"total_tokens":20,"input_tokens_details":{"cached_tokens":0}}})
            }
            Self::Messages => {
                json!({"id":"msg_interop","type":"message","model":MODEL,"role":"assistant","stop_reason":"end_turn","content":[{"type":"text","text":MARKER}],"usage":{"input_tokens":17,"output_tokens":3,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}})
            }
            Self::Chat => {
                json!({"id":"chatcmpl-interop","object":"chat.completion","model":MODEL,"choices":[{"index":0,"message":{"role":"assistant","content":MARKER},"finish_reason":"stop"}],"usage":{"prompt_tokens":17,"completion_tokens":3,"total_tokens":20,"prompt_tokens_details":{"cached_tokens":0}}})
            }
            Self::Gemini => {
                json!({"responseId":"gemini-interop","modelVersion":MODEL,"candidates":[{"index":0,"content":{"role":"model","parts":[{"text":MARKER}]},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":17,"candidatesTokenCount":3,"totalTokenCount":20,"cachedContentTokenCount":0}})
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
) -> (StatusCode, Value) {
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
    (status, payload)
}

#[sqlx::test(migrations = false)]
async fn protocol_interop_pg_real_json_ingress_egress_matrix(pool: PgPool) {
    let f = native_http::test_support::fixture(pool, 100_000, &[MODEL]).await;
    let role = RuntimeRole::create(&f.pool).await;
    role.optional("core_charging").await;
    role.optional("core_model").await;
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
        for (source_idx, source) in WIRES.into_iter().enumerate() {
            let mut input = source.body();
            match source {
                Wire::Responses => input["client_metadata"] = json!({"originator":"codex_exec"}),
                Wire::Gemini => input["model"] = json!(MODEL),
                _ => {}
            }
            let (status, output) = call(
                &gateway,
                source,
                &f.key,
                &format!("interop-{target_idx}-{source_idx}"),
                input.to_string(),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{source:?}->{target:?}: {output}");
            source.assert_reply(&output, target);
            let hits = supplier.state.hits.lock().unwrap();
            assert_eq!(hits.len(), source_idx + 1, "{source:?}->{target:?}");
            let (path, body) = &hits[source_idx];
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
        let (status, output) = call(&gateway, Wire::Responses, &f.key, tag, body.to_string()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{tag}: {output}");
        assert_eq!(
            output["error"]["code"], "unsupported_feature",
            "{tag}: {output}"
        );
        assert!(supplier.state.hits.lock().unwrap().is_empty(), "{tag}");
    }
    let duplicate = r#"{"model":"interop-fixture","input":"fixture","max_output_tokens":64,"reasoning":{"effort":"high","effort":"low"}}"#;
    let (status, output) = call(&gateway, Wire::Responses, &f.key, "duplicate", duplicate).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{output}");
    assert!(supplier.state.hits.lock().unwrap().is_empty());
}
