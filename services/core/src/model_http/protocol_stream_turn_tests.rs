//! Synthetic, real HTTP bridge checks for portable function calls across the two APIs.
use super::*;
use crate::{routing::Protocol, test_runtime::RuntimeRole};
use axum::{body::to_bytes, http::Request as HttpRequest};
use serde_json::Value;
use std::sync::Mutex;
use tokio::{net::TcpListener, task::JoinHandle};
use tower::ServiceExt;

const MODEL: &str = "turn-fixture";
const NAMES: [&str; 2] = ["find_weather", "find_timezone"];
const ANTHROPIC_IDS: [&str; 2] = ["toolu_weather", "toolu_timezone"];
const RESPONSES_IDS: [&str; 2] = ["call_weather", "call_timezone"];
const ARGUMENTS: [&str; 2] = [r#"{"place":"Zürich"}"#, r#"{"city":"東京"}"#];
const OUTPUTS: [&str; 2] = ["clear", "UTC+09:00"];

#[derive(Clone, Copy, Debug)]
enum Wire {
    Responses,
    Messages,
}

impl Wire {
    fn path(self) -> &'static str {
        match self {
            Self::Responses => "/v1/responses",
            Self::Messages => "/v1/messages",
        }
    }
    fn opposite(self) -> Self {
        match self {
            Self::Responses => Self::Messages,
            Self::Messages => Self::Responses,
        }
    }
    fn protocol(self) -> Protocol {
        match self {
            Self::Responses => Protocol::OpenAiResponses,
            Self::Messages => Protocol::AnthropicMessages,
        }
    }
    fn ids(self) -> [&'static str; 2] {
        match self {
            Self::Responses => RESPONSES_IDS,
            Self::Messages => ANTHROPIC_IDS,
        }
    }
    fn done(self) -> &'static str {
        match self {
            Self::Responses => "response.completed",
            Self::Messages => "message_stop",
        }
    }
}
fn args(index: usize) -> Value {
    serde_json::from_str(ARGUMENTS[index]).unwrap()
}
fn schema(index: usize) -> Value {
    let key = ["place", "city"][index];
    json!({"type":"object","properties":{(key):{"type":"string"}},"required":[key],"additionalProperties":false})
}

fn first(wire: Wire) -> Value {
    let tools = (0..2)
        .map(|i| match wire {
            Wire::Responses => {
                json!({"type":"function","name":NAMES[i],"parameters":schema(i),"strict":false})
            }
            Wire::Messages => json!({"name":NAMES[i],"input_schema":schema(i)}),
        })
        .collect::<Vec<_>>();
    match wire {
        Wire::Responses => {
            json!({"model":MODEL,"instructions":"Use the tools", "input":"Check both.",
            "stream":true,"max_output_tokens":180,"parallel_tool_calls":true,
            "tools":tools,"tool_choice":"auto"})
        }
        Wire::Messages => {
            json!({"model":MODEL,"system":"Use the tools","messages":[{"role":"user","content":"Check both."}],
            "stream":true,"max_tokens":180,"tools":tools,"tool_choice":{"type":"auto"}})
        }
    }
}

fn second(wire: Wire, ids: &[String]) -> Value {
    let mut value = first(wire);
    match wire {
        Wire::Responses => {
            let mut input =
                vec![json!({"role":"user","content":[{"type":"input_text","text":"Check both."}]})];
            for i in 0..2 {
                input.push(json!({"type":"function_call","call_id":ids[i],"name":NAMES[i],"arguments":ARGUMENTS[i]}));
            }
            for i in 0..2 {
                input.push(
                    json!({"type":"function_call_output","call_id":ids[i],"output":OUTPUTS[i]}),
                );
            }
            value["input"] = json!(input);
        }
        Wire::Messages => {
            let calls = (0..2)
                .map(|i| json!({"type":"tool_use","id":ids[i],"name":NAMES[i],"input":args(i)}))
                .collect::<Vec<_>>();
            let results = (0..2)
                .map(|i| json!({"type":"tool_result","tool_use_id":ids[i],"content":OUTPUTS[i]}))
                .collect::<Vec<_>>();
            value["messages"] = json!([
                {"role":"user","content":"Check both."},{"role":"assistant","content":calls},
                {"role":"user","content":results}
            ]);
        }
    }
    value
}
fn completed_item(i: usize) -> Value {
    json!({"type":"function_call","id":format!("fc_fixture_{i}"),"call_id":RESPONSES_IDS[i],
        "name":NAMES[i],"arguments":ARGUMENTS[i],"status":"completed"})
}
fn reply(wire: Wire, second: bool, interrupted: bool) -> Vec<Value> {
    match wire {
        Wire::Messages => {
            let mut events = vec![
                json!({"type":"message_start","message":{"id":"msg_fixture","type":"message",
                "role":"assistant","model":MODEL,"content":[],
                "usage":{"input_tokens":23,"output_tokens":0,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}}),
            ];
            if second {
                events.extend([
                    json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
                    json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Both tools completed."}}),
                    json!({"type":"content_block_stop","index":0}),
                ]);
            } else {
                for i in 0..2 {
                    events.push(
                        json!({"type":"content_block_start","index":i,"content_block":{
                        "type":"tool_use","id":ANTHROPIC_IDS[i],"name":NAMES[i],"input":{}}}),
                    );
                    for part in [&ARGUMENTS[i][..5], &ARGUMENTS[i][5..]] {
                        events.push(json!({"type":"content_block_delta","index":i,"delta":{
                            "type":"input_json_delta","partial_json":part}}));
                        if interrupted {
                            return events;
                        }
                    }
                    events.push(json!({"type":"content_block_stop","index":i}));
                }
            }
            events.extend([
                json!({"type":"message_delta","delta":{"stop_reason":if second {"end_turn"} else {"tool_use"},"stop_sequence":null},
                    "usage":{"input_tokens":23,"output_tokens":12,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}),
                json!({"type":"message_stop"}),
            ]);
            events
        }
        Wire::Responses => {
            let mut events = vec![json!({"type":"response.created","response":{
                "id":"resp_fixture","object":"response","model":MODEL,"status":"in_progress","output":[]}})];
            let output = if second {
                let item = json!({"type":"message","id":"msg_fixture","role":"assistant","status":"completed",
                    "content":[{"type":"output_text","text":"Both tools completed.","annotations":[]}]});
                events.extend([
                    json!({"type":"response.output_item.added","output_index":0,
                        "item":{"type":"message","id":"msg_fixture","role":"assistant","status":"in_progress","content":[]}}),
                    json!({"type":"response.content_part.added","item_id":"msg_fixture","output_index":0,"content_index":0,
                        "part":{"type":"output_text","text":"","annotations":[]}}),
                    json!({"type":"response.output_text.delta","item_id":"msg_fixture","output_index":0,"content_index":0,
                        "delta":"Both tools completed."}),
                    json!({"type":"response.output_item.done","output_index":0,"item":item}),
                ]);
                vec![item]
            } else {
                let output = (0..2).map(completed_item).collect::<Vec<_>>();
                for i in 0..2 {
                    let mut item = output[i].clone();
                    item["arguments"] = json!("");
                    item["status"] = json!("in_progress");
                    events.push(
                        json!({"type":"response.output_item.added","output_index":i,"item":item}),
                    );
                    for part in [&ARGUMENTS[i][..5], &ARGUMENTS[i][5..]] {
                        events.push(
                            json!({"type":"response.function_call_arguments.delta","output_index":i,
                            "item_id":format!("fc_fixture_{i}"),"delta":part}),
                        );
                        if interrupted {
                            return events;
                        }
                    }
                    events.push(json!({"type":"response.output_item.done","output_index":i,"item":output[i]}));
                }
                output
            };
            events.push(json!({"type":"response.completed","response":{
                "id":"resp_fixture","object":"response","model":MODEL,"status":"completed","output":output,
                "usage":{"input_tokens":23,"output_tokens":12,"total_tokens":35,
                    "input_tokens_details":{"cached_tokens":0},"output_tokens_details":{"reasoning_tokens":0}}}}));
            events
        }
    }
}
#[derive(Clone)]
struct Upstream {
    wire: Wire,
    interrupted: bool,
    seen: Arc<Mutex<Vec<Value>>>,
}

struct Server {
    base: String,
    state: Upstream,
    task: JoinHandle<()>,
}
impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn serve(State(state): State<Upstream>, Json(body): Json<Value>) -> Response {
    let second = {
        let mut seen = state.seen.lock().unwrap();
        seen.push(body);
        seen.len() > 1
    };
    let contents = reply(state.wire, second, state.interrupted)
        .into_iter()
        .map(|event| {
            format!(
                "event: {}\ndata: {event}\n\n",
                event["type"].as_str().unwrap()
            )
        })
        .collect::<String>();
    // Shard arbitrary byte offsets, including SSE metadata and UTF-8 code points.
    let chunks = contents
        .as_bytes()
        .chunks(11)
        .map(axum::body::Bytes::copy_from_slice)
        .map(Ok::<_, std::io::Error>)
        .collect::<Vec<_>>();
    (
        [(header::CONTENT_TYPE, "text/event-stream")],
        Body::from_stream(futures_util::stream::iter(chunks)),
    )
        .into_response()
}
impl Server {
    async fn start(wire: Wire, interrupted: bool) -> Self {
        let state = Upstream {
            wire,
            interrupted,
            seen: Arc::default(),
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let app = Router::new()
            .route(wire.path(), post(serve))
            .with_state(state.clone());
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Self { base, state, task }
    }
}
async fn call(
    g: &ModelGateway,
    wire: Wire,
    secret: &str,
    turn: &str,
    body: Value,
) -> (String, Vec<Value>) {
    let response = g
        .router()
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri(wire.path())
                .header(header::AUTHORIZATION, format!("Bearer {secret}"))
                .header("anthropic-version", "2023-06-01")
                .header("idempotency-key", turn)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let (parts, body) = response.into_parts();
    let bytes = to_bytes(body, 1 << 20).await.unwrap();
    let content = std::str::from_utf8(&bytes).unwrap();
    assert_eq!(parts.status, StatusCode::OK, "{wire:?} {turn}: {content}");
    assert!(
        parts.headers[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/event-stream")
    );
    let events = content
        .lines()
        .filter_map(|line| line.strip_prefix("data: "))
        .filter(|line| *line != "[DONE]")
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    tokio::time::timeout(Duration::from_secs(4), async {
        while !g.bridge.active.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    (
        parts.headers["x-request-id"].to_str().unwrap().into(),
        events,
    )
}

fn visible_calls(wire: Wire, events: &[Value]) -> Vec<(String, String, Value)> {
    match wire {
        Wire::Responses => events.last().unwrap()["response"]["output"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["type"] == "function_call")
            .map(|item| {
                (
                    item["call_id"].as_str().unwrap().into(),
                    item["name"].as_str().unwrap().into(),
                    serde_json::from_str(item["arguments"].as_str().unwrap()).unwrap(),
                )
            })
            .collect(),
        Wire::Messages => events
            .iter()
            .filter(|event| {
                event["type"] == "content_block_start"
                    && event["content_block"]["type"] == "tool_use"
            })
            .map(|event| {
                let item = &event["content_block"];
                let delta = events
                    .iter()
                    .filter(|candidate| {
                        candidate["index"] == event["index"]
                            && candidate["type"] == "content_block_delta"
                            && candidate["delta"]["type"] == "input_json_delta"
                    })
                    .map(|candidate| candidate["delta"]["partial_json"].as_str().unwrap())
                    .collect::<String>();
                (
                    item["id"].as_str().unwrap().into(),
                    item["name"].as_str().unwrap().into(),
                    serde_json::from_str(&delta).unwrap(),
                )
            })
            .collect(),
    }
}

fn verify_forwarded(wire: Wire, body: &Value, ids: &[String]) {
    let (calls, results) = match wire {
        Wire::Responses => {
            let input = body["input"].as_array().unwrap();
            (
                input
                    .iter()
                    .filter(|item| item["type"] == "function_call")
                    .collect::<Vec<_>>(),
                input
                    .iter()
                    .filter(|item| item["type"] == "function_call_output")
                    .collect::<Vec<_>>(),
            )
        }
        Wire::Messages => {
            let blocks = body["messages"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|message| message["content"].as_array())
                .flatten();
            (
                blocks
                    .clone()
                    .filter(|item| item["type"] == "tool_use")
                    .collect::<Vec<_>>(),
                blocks
                    .filter(|item| item["type"] == "tool_result")
                    .collect::<Vec<_>>(),
            )
        }
    };
    assert_eq!((calls.len(), results.len()), (2, 2), "{body}");
    for i in 0..2 {
        assert_eq!(calls[i]["name"], NAMES[i]);
        match wire {
            Wire::Responses => {
                assert_eq!(calls[i]["call_id"], ids[i]);
                assert_eq!(results[i]["call_id"], ids[i]);
                assert_eq!(
                    serde_json::from_str::<Value>(calls[i]["arguments"].as_str().unwrap()).unwrap(),
                    args(i)
                );
                assert_eq!(results[i]["output"], OUTPUTS[i]);
            }
            Wire::Messages => {
                assert_eq!(calls[i]["id"], ids[i]);
                assert_eq!(results[i]["tool_use_id"], ids[i]);
                assert_eq!(calls[i]["input"], args(i));
                assert!(
                    results[i]["content"] == OUTPUTS[i]
                        || results[i]["content"] == json!([{"type":"text","text":OUTPUTS[i]}]),
                    "{}",
                    results[i]
                );
            }
        }
    }
}

#[sqlx::test(migrations = false)]
async fn protocol_stream_turn_pg_parallel_calls_and_results_across_both_wires(pool: PgPool) {
    let fixture = native_http::test_support::fixture(pool, 10000, &[MODEL]).await;
    let role = RuntimeRole::create(&fixture.pool).await;
    role.optional("core_charging").await;
    role.optional("core_model").await;
    for (n, wire) in [Wire::Responses, Wire::Messages].into_iter().enumerate() {
        let upstream = Server::start(wire.opposite(), false).await;
        let gateway = text_request_tests::gateway(
            &role.pool,
            &upstream.base,
            upstream.state.wire.protocol(),
            &[MODEL],
            1,
            false,
        );
        let (first_id, events) = call(
            &gateway,
            wire,
            &fixture.key,
            &format!("portable-{n}-first"),
            first(wire),
        )
        .await;
        assert_eq!(
            events.last().unwrap()["type"],
            wire.done(),
            "{wire:?}: {events:?}"
        );
        let calls = visible_calls(wire, &events);
        assert_eq!(calls.len(), 2);
        let ids = calls
            .iter()
            .map(|(id, _, _)| id.clone())
            .collect::<Vec<_>>();
        for (i, (id, name, argument)) in calls.iter().enumerate() {
            assert_eq!(id, upstream.state.wire.ids()[i]);
            assert_eq!(name, NAMES[i]);
            assert_eq!(argument, &args(i));
        }
        let (second_id, tail) = call(
            &gateway,
            wire,
            &fixture.key,
            &format!("portable-{n}-second"),
            second(wire, &ids),
        )
        .await;
        assert_eq!(
            tail.last().unwrap()["type"],
            wire.done(),
            "{wire:?}: {tail:?}"
        );
        assert!(
            tail.iter()
                .any(|event| event["delta"] == "Both tools completed."
                    || event["delta"]["text"] == "Both tools completed."),
            "{tail:?}"
        );
        let seen = upstream.state.seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0]["stream"], true);
        assert_eq!(seen[0]["model"], MODEL);
        assert_eq!(
            seen[0][match wire.opposite() {
                Wire::Responses => "max_output_tokens",
                Wire::Messages => "max_tokens",
            }],
            180
        );
        verify_forwarded(wire.opposite(), &seen[1], &ids);
        drop(seen);
        for id in [first_id, second_id] {
            let charge = gateway.bridge.charging.resolve(&id).await.unwrap().unwrap();
            assert_eq!(charge.state, "settled", "{wire:?} {id}");
            if matches!(upstream.state.wire, Wire::Responses) {
                assert!(
                    charge.usage.cache_creation.is_none(),
                    "Responses provider did not report cache writes"
                );
            }
        }
    }
    role.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn protocol_stream_turn_pg_interrupted_tool_has_no_success_terminal_or_settlement(
    pool: PgPool,
) {
    let fixture = native_http::test_support::fixture(pool, 10000, &[MODEL]).await;
    let role = RuntimeRole::create(&fixture.pool).await;
    role.optional("core_charging").await;
    role.optional("core_model").await;
    for (n, wire) in [Wire::Responses, Wire::Messages].into_iter().enumerate() {
        let upstream = Server::start(wire.opposite(), true).await;
        let gateway = text_request_tests::gateway(
            &role.pool,
            &upstream.base,
            upstream.state.wire.protocol(),
            &[MODEL],
            1,
            false,
        );
        let (id, events) = call(
            &gateway,
            wire,
            &fixture.key,
            &format!("portable-broken-{n}"),
            first(wire),
        )
        .await;
        assert!(
            events.iter().any(|event| event["type"]
                == match wire {
                    Wire::Responses => "response.output_item.added",
                    Wire::Messages => "content_block_start",
                }),
            "{events:?}"
        );
        assert!(
            events.iter().all(|event| event["type"] != wire.done()),
            "{events:?}"
        );
        let charge = gateway.bridge.charging.resolve(&id).await.unwrap().unwrap();
        assert_eq!((charge.state.as_str(), charge.settled), ("reconcile", 0));
        assert_eq!(upstream.state.seen.lock().unwrap().len(), 1);
    }
    role.cleanup().await;
}
