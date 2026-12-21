//! Real PostgreSQL identity, selected routing, charging and ledger boundaries.
//! HTTPS contract tests stop before DNS or provider HTTP. Compatibility tests
//! use numeric-loopback HTTP with captured bodies and synthetic protocol replies.
//! Supplied usage is test evidence, not a live vendor receipt.
use super::{
    ChargePolicy, ExternalModelContext, ModelGateway, Operation, ProviderPolicy, UpstreamCredential,
};
use crate::{
    accounts::{Account, AccountKind},
    billing::{
        Credits,
        charging::{self, Charge},
        ledger::{Action, Ledger, Request as LedgerRequest},
    },
    funding::FundingPolicy,
    identity::IdentityStore,
    relay::{
        self, Billing, ClientProtocol, FinishReason, Limits, OutputCheckpoint, RelayError,
        RequestContext, Route, RouteProvider,
    },
    routing::{
        self, BillingMode, CredentialRef, Endpoint, MULTIPLIER_ONE, PriceConfig, PriceRule,
        PriceSnapshot, Protocol, RoutingConfig, Speed, TokenRates,
    },
};
use axum::http::{HeaderMap, HeaderValue, header};
use rand::Rng as _;
use rand::rngs::SysRng;
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use std::{collections::BTreeMap, sync::Arc, time::Duration};

const SMALL_INPUT: i64 = 65_536;
const GLOBAL_INPUT: i64 = 1_048_576;
const SMALL_OUTPUT: u32 = 128;
const GLOBAL_OUTPUT: u32 = 4096;
const EXTERNAL_BASE: &str = "https://selected-bound.example/v1";

struct CompatibilityProvider {
    endpoint: String,
    bodies: Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for CompatibilityProvider {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl CompatibilityProvider {
    async fn start() -> Self {
        Self::start_with_usage(2, 3, 0).await
    }

    async fn start_with_usage(input: u64, output: u64, cached: u64) -> Self {
        use axum::{Json, Router, extract::State, response::IntoResponse, routing::post};
        type StateData = (Arc<std::sync::Mutex<Vec<serde_json::Value>>>, u64, u64, u64);
        async fn reply(
            State((bodies, input, output, cached)): State<StateData>,
            Json(body): Json<serde_json::Value>,
        ) -> axum::response::Response {
            bodies.lock().unwrap().push(body.clone());
            let chat = body.get("messages").is_some();
            let full = if chat {
                json!({"id":"synthetic-chat","object":"chat.completion","choices":[{"index":0,"message":{"role":"assistant","content":"synthetic answer"},"finish_reason":"stop"}],"usage":{"prompt_tokens":input,"completion_tokens":output,"prompt_tokens_details":{"cached_tokens":cached}}})
            } else {
                json!({"id":"synthetic-resp","object":"response","status":"completed","output":[{"id":"item1","type":"message","role":"assistant","status":"completed","content":[{"type":"output_text","text":"synthetic answer","annotations":[]}]}],"usage":{"input_tokens":input,"output_tokens":output,"input_tokens_details":{"cached_tokens":cached}}})
            };
            if body["stream"] != true {
                let mut full = full;
                if chat && body["model"] == "compat-4" {
                    full["usage"]["prompt_tokens_details"]["cache_write_tokens"] = json!(0);
                }
                return Json(full).into_response();
            }
            if chat && body["model"] == "compat-4" && body["tools"].is_array() {
                let wire =
                    include_str!("../../tests/fixtures/openrouter/fragmented-tool-usage-tail.sse");
                return ([("content-type", "text/event-stream")], wire).into_response();
            }
            let events = if chat && body["model"] == "compat-4" {
                let usage = json!({
                    "prompt_tokens": input,
                    "completion_tokens": output,
                    "total_tokens": input + output,
                    "cost": 0,
                    "is_byok": false,
                    "cost_details": {"upstream_inference_cost": null},
                    "prompt_tokens_details": {
                        "cached_tokens": cached,
                        "cache_write_tokens": 0,
                        "audio_tokens": 0,
                        "video_tokens": 0
                    },
                    "completion_tokens_details": {
                        "reasoning_tokens": 0,
                        "audio_tokens": 0,
                        "accepted_prediction_tokens": null
                    }
                });
                vec![
                    json!({"id":"synthetic-chat","provider":"Synthetic","openrouter_metadata":{"strategy":"default"},"error":null,"choices":[{"index":0,"delta":{"role":"assistant","content":"synthetic answer","reasoning_details":[],"audio":null},"finish_reason":null}]}),
                    json!({"id":"synthetic-chat","provider":"Synthetic","choices":[{"index":0,"delta":{},"finish_reason":"stop","native_finish_reason":"stop"}]}),
                    json!({"id":"synthetic-chat","provider":"Synthetic","choices":[{"index":0,"delta":{"content":""},"finish_reason":"stop","native_finish_reason":"stop"}],"usage":usage}),
                ]
            } else if chat {
                vec![
                    json!({"id":"synthetic-chat","choices":[{"index":0,"delta":{"role":"assistant","content":"synthetic answer"},"finish_reason":null}]}),
                    json!({"id":"synthetic-chat","choices":[{"index":0,"delta":{},"finish_reason":"stop"}],"usage":full["usage"]}),
                ]
            } else {
                vec![
                    json!({"type":"response.created","response":{"id":"synthetic-resp","status":"in_progress","output":[]}}),
                    json!({"type":"response.output_item.added","output_index":0,"item":{"id":"item1","type":"message","role":"assistant","content":[]}}),
                    json!({"type":"response.content_part.added","output_index":0,"content_index":0,"part":{"type":"output_text","text":"","annotations":[]}}),
                    json!({"type":"response.output_text.delta","output_index":0,"content_index":0,"delta":"synthetic answer"}),
                    json!({"type":"response.content_part.done","output_index":0,"content_index":0}),
                    json!({"type":"response.output_item.done","output_index":0,"item":full["output"][0]}),
                    json!({"type":"response.completed","response":full}),
                ]
            };
            let mut wire = String::new();
            for event in events {
                if !chat {
                    wire.push_str(&format!("event: {}\n", event["type"].as_str().unwrap()));
                }
                wire.push_str(&format!("data: {event}\n\n"));
            }
            if chat {
                wire.push_str("data: [DONE]\n\n");
            }
            ([("content-type", "text/event-stream")], wire).into_response()
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/v1", listener.local_addr().unwrap());
        let bodies = Arc::new(std::sync::Mutex::new(Vec::new()));
        let app = Router::new()
            .route("/v1/chat/completions", post(reply))
            .route("/v1/responses", post(reply))
            .with_state((bodies.clone(), input, output, cached));
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Self {
            endpoint,
            bodies,
            task,
        }
    }
}

fn compatibility_gateway(f: &Fixture, base: &str, protocol: Protocol) -> ModelGateway {
    compatibility_gateway_with_tiers(f, base, protocol, None)
}

fn compatibility_gateway_with_tiers(
    f: &Fixture,
    base: &str,
    protocol: Protocol,
    honor_body_tier: Option<bool>,
) -> ModelGateway {
    compatibility_gateway_with_output_limit(f, base, protocol, honor_body_tier, GLOBAL_OUTPUT)
}

fn compatibility_gateway_with_output_limit(
    f: &Fixture,
    base: &str,
    protocol: Protocol,
    honor_body_tier: Option<bool>,
    max_output_tokens: u32,
) -> ModelGateway {
    let original = gateway(f, base, vec![]);
    let mut limits = original.limits.clone();
    limits.max_output_tokens = max_output_tokens;
    let mut document = original.bridge.routing.catalog_document().unwrap();
    document.routing.global_model_policy = honor_body_tier.map(|enabled| {
        serde_json::from_value(json!({
            "honor_request_service_tier": enabled,
            "pass_through_request_enabled": true,
            "thinking_model_blacklist": [],
            "chat_completions_to_responses_policy": {},
            "ping_interval_enabled": false,
            "ping_interval_seconds": 30
        }))
        .unwrap()
    });
    document.routing.upstreams[0].protocol = protocol;
    let mut policies: Vec<routing::PayloadPolicy> = vec![
        serde_json::from_value(json!({"legacy_openai":{}})).unwrap(),
        serde_json::from_value(json!({"legacy_openai":{
            "allow_service_tier":true,"allow_inference_geo":true,"allow_speed":true,
            "allow_safety_identifier":true,"allow_include_obfuscation":true
        }}))
        .unwrap(),
        routing::PayloadPolicy::Adapt,
        routing::PayloadPolicy::Passthrough,
    ];
    if protocol == Protocol::OpenAiChat {
        policies.push(routing::PayloadPolicy::OpenRouter);
    }
    let route = document.routing.routes[0].clone();
    let price = document.pricing.rules[0].clone();
    document.routing.routes.clear();
    document.pricing.rules.clear();
    for (index, policy) in policies.into_iter().enumerate() {
        let id = index as u64 + 1;
        let name = format!("compat-{index}");
        let mut route = route.clone();
        route.id = id;
        route.model = name.clone();
        route.targets[0].id = id;
        route.targets[0].upstream_model = name.clone();
        route.targets[0].payload = policy;
        if index == 1 {
            route.speeds.extend([Speed::Fast, Speed::Ultrafast]);
            route.targets[0].speeds = route.speeds.clone();
        }
        document.routing.routes.push(route);
        let mut price = price.clone();
        price.id = id;
        price.model = name;
        if index == 1 {
            for (rule_id, speed, multiplier) in [
                (11, Speed::Fast, 2_000_000),
                (12, Speed::Ultrafast, 3_000_000),
            ] {
                let mut accelerated = price.clone();
                accelerated.id = rule_id;
                accelerated.speed = speed;
                accelerated.speed_multiplier_ppm = multiplier;
                document.pricing.rules.push(accelerated);
            }
        }
        document.pricing.rules.push(price);
    }
    ModelGateway::new_with_provider_policy(
        f.pool.clone(),
        Arc::new(
            routing::Router::new(
                document.routing,
                Arc::new(PriceSnapshot::compile(document.pricing).unwrap()),
            )
            .unwrap(),
        ),
        vec![UpstreamCredential {
            reference: CredentialRef { id: 7, revision: 1 },
            secret: "synthetic-compatibility-key".into(),
        }],
        BTreeMap::from([(f.key_id, "allowed".into())]),
        limits,
        original.bridge.policy,
        ProviderPolicy::new(vec![], GLOBAL_INPUT).unwrap(),
    )
    .unwrap()
    .with_local_streaming()
}

fn compatibility_body(chat: bool, stream: bool, model: &str) -> serde_json::Value {
    let mut body = if chat {
        json!({"model":model,"messages":[{"role":"user","content":"hello"}],"max_completion_tokens":16,"stream":stream})
    } else {
        json!({"model":model,"input":"hello","max_output_tokens":16,"stream":stream})
    };
    body["service_tier"] = json!("default");
    body["inference_geo"] = json!("synthetic-region");
    body["speed"] = json!("standard");
    body["safety_identifier"] = json!("synthetic-user");
    if stream {
        body["stream_options"] = json!({"include_obfuscation":false});
    }
    body
}

async fn compatibility_call(
    g: &ModelGateway,
    f: &Fixture,
    chat: bool,
    id: &str,
    body: String,
) -> (u16, String, String) {
    let path = if chat {
        "/v1/chat/completions"
    } else {
        "/v1/responses"
    };
    compatibility_call_path(g, f, path, id, body).await
}

async fn compatibility_call_path(
    g: &ModelGateway,
    f: &Fixture,
    path: &str,
    id: &str,
    body: String,
) -> (u16, String, String) {
    use tower::ServiceExt;
    let response = g
        .router()
        .oneshot(
            axum::http::Request::builder()
                .method("POST")
                .uri(path)
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {}", f.key))
                .header("x-request-id", id)
                .body(axum::body::Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status().as_u16();
    let request_id = response
        .headers()
        .get("x-request-id")
        .map(|value| value.to_str().unwrap().to_owned())
        .unwrap_or_default();
    let bytes = axum::body::to_bytes(response.into_body(), 1_048_576)
        .await
        .unwrap();
    // Body closure precedes the host's completion receiver removing the operation.
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if !g.bridge.active.lock().unwrap().contains_key(&request_id) {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    (
        status,
        String::from_utf8(bytes.to_vec()).unwrap(),
        request_id,
    )
}

#[sqlx::test(migrations = false)]
async fn responses_implicit_output_limit_delivers_and_settles_long_stream(pool: PgPool) {
    let f = fixture(pool, 10_000_000).await;
    let provider = CompatibilityProvider::start_with_usage(2, 9_525, 0).await;
    let gateway = compatibility_gateway_with_output_limit(
        &f,
        &provider.endpoint,
        Protocol::OpenAiResponses,
        None,
        16_384,
    );
    for (index, explicit, expected) in [(0, None, 16_384), (1, Some(10_000), 10_000)] {
        let mut body = json!({"model":"compat-2","input":"hello","stream":true});
        if let Some(limit) = explicit {
            body["max_output_tokens"] = json!(limit);
        }
        let (status, response, request_id) = compatibility_call(
            &gateway,
            &f,
            false,
            &format!("responses-output-{index}"),
            body.to_string(),
        )
        .await;
        assert_eq!(status, 200, "{response}");
        assert!(response.contains("response.completed"), "{response}");
        assert_eq!(
            provider.bodies.lock().unwrap()[index]["max_output_tokens"],
            expected
        );
        let charge: (String, Option<String>, i64) = sqlx::query_as(
            "SELECT state,outcome,output_tokens FROM core_charging.requests WHERE id=$1",
        )
        .bind(&request_id)
        .fetch_one(&f.pool)
        .await
        .unwrap();
        assert_eq!(charge, ("settled".into(), Some("completed".into()), 9_525));
    }
    assert_balance(&f, 10_000_000 - 4, 0).await;
}

// Exercise the actual native HTTP wire and ledger with the caps observed in
// production. A synthetic provider deliberately reports 38 tokens for a
// request capped at 32; the gateway must not expand the requested budget.
#[sqlx::test(migrations = false)]
async fn responses_explicit_output_caps_and_overshoot_are_not_rewritten(pool: PgPool) {
    let f = fixture(pool, 10_000_000).await;
    let provider = CompatibilityProvider::start_with_usage(2, 38, 0).await;
    let gateway = compatibility_gateway(&f, &provider.endpoint, Protocol::OpenAiResponses);
    let mut completed = 0;
    let mut calls = 0;
    for stream in [false, true] {
        for cap in [32, 128, 4096] {
            let body =
                json!({"model":"compat-2","input":"hello","stream":stream,"max_output_tokens":cap});
            let (status, response, request_id) = compatibility_call(
                &gateway,
                &f,
                false,
                &format!("explicit-cap-{stream}-{cap}"),
                body.to_string(),
            )
            .await;
            assert!(!request_id.is_empty());
            {
                let sent = provider.bodies.lock().unwrap();
                assert_eq!(sent.len(), calls + 1);
                assert_eq!(sent[calls]["max_output_tokens"], cap);
                assert_eq!(sent[calls]["stream"], stream);
            }
            calls += 1;
            let charge: (String, i64) =
                sqlx::query_as("SELECT state,settled FROM core_charging.requests WHERE id=$1")
                    .bind(&request_id)
                    .fetch_one(&f.pool)
                    .await
                    .unwrap();
            if cap == 32 {
                assert_eq!(charge.1, 0, "over-cap usage cannot be captured");
                assert!(!response.contains("response.completed"), "{response}");
                if !stream {
                    assert_ne!(status, 200, "{response}");
                }
            } else {
                assert_eq!(status, 200, "{response}");
                assert!(response.contains("synthetic answer"), "{response}");
                assert_eq!(charge, ("settled".into(), 2));
                if stream {
                    assert_eq!(response.matches("event: response.completed").count(), 1);
                }
                completed += 1;
            }
        }
    }
    assert_eq!(completed, 4);
    assert_eq!(requests(&f.pool).await, 6);
    assert_eq!(provider.bodies.lock().unwrap().len(), 6);
}

#[sqlx::test(migrations = false)]
async fn openrouter_stream_usage_tail_settles_once_through_chat_gateway(pool: PgPool) {
    let f = fixture(pool, 10_000_000).await;
    let provider = CompatibilityProvider::start().await;
    let gateway = compatibility_gateway(&f, &provider.endpoint, Protocol::OpenAiChat);
    let body = json!({
        "model":"compat-4","messages":[{"role":"user","content":"hello"}],
        "max_tokens":16,"stream":true,"stream_options":{"include_usage":true}
    });
    let (status, response, request_id) = compatibility_call(
        &gateway,
        &f,
        true,
        "openrouter-usage-tail",
        body.to_string(),
    )
    .await;

    assert_eq!(status, 200, "{response}");
    assert!(response.contains("synthetic answer"), "{response}");
    assert_eq!(response.matches("[DONE]").count(), 1);
    assert_eq!(response.matches("\"finish_reason\":\"stop\"").count(), 1);
    assert!(
        response.contains("\"prompt_tokens\":2") && response.contains("\"completion_tokens\":3")
    );
    assert_eq!(provider.bodies.lock().unwrap().len(), 1);

    let charge: (String, Option<String>, i64, i64, i64) = sqlx::query_as(
        "SELECT state,outcome,settled,input_tokens,output_tokens FROM core_charging.requests WHERE id=$1",
    ).bind(&request_id).fetch_one(&f.pool).await.unwrap();
    assert_eq!(
        charge,
        ("settled".into(), Some("completed".into()), 2, 2, 3)
    );
    let final_events: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM core_charging.usage_events WHERE request_id=$1 AND event_id='final'",
    )
    .bind(&request_id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(final_events, 1);
    // Chat has more than one terminal wire packet. Each checkpoint must
    // carry the same evidence, while the accounting event remains unique.
    let terminal_usage_matches: bool = sqlx::query_scalar(
        "SELECT COALESCE(bool_and(provider_usage @> '{\"input_tokens\":2,\"output_tokens\":3}'::jsonb),false)
         FROM core_model.output_checkpoints WHERE request_id=$1 AND terminal_observed",
    ).bind(&request_id).fetch_one(&f.pool).await.unwrap();
    assert!(terminal_usage_matches);
    assert_balance(&f, 9_999_998, 0).await;
}

#[sqlx::test(migrations = false)]
async fn openrouter_converts_portable_native_requests_and_settles_once(pool: PgPool) {
    let f = fixture(pool, 10_000_000).await;
    let provider = CompatibilityProvider::start_with_usage(2, 3, 1).await;
    let gateway = compatibility_gateway(&f, &provider.endpoint, Protocol::OpenAiChat);
    for stream in [false, true] {
        for client in [
            ClientProtocol::Responses,
            ClientProtocol::Anthropic,
            ClientProtocol::Gemini,
        ] {
            let (path, body, terminal) = match client {
                ClientProtocol::Responses => (
                    "/v1/responses",
                    json!({"model":"compat-4","input":"hello","max_output_tokens":16,"stream":stream}),
                    "response.completed",
                ),
                ClientProtocol::Anthropic => (
                    "/v1/messages",
                    json!({"model":"compat-4","messages":[{"role":"user","content":"hello"}],"max_tokens":16,"stream":stream}),
                    "message_stop",
                ),
                ClientProtocol::Gemini => (
                    if stream {
                        "/v1beta/models/compat-4:streamGenerateContent?alt=sse"
                    } else {
                        "/v1beta/models/compat-4:generateContent"
                    },
                    json!({"contents":[{"role":"user","parts":[{"text":"hello"}]}],"generationConfig":{"maxOutputTokens":16}}),
                    "finishReason",
                ),
                _ => unreachable!(),
            };
            let id = format!("openrouter-convert-{client:?}-{stream}");
            let (status, response, request_id) =
                compatibility_call_path(&gateway, &f, path, &id, body.to_string()).await;
            assert_eq!(status, 200, "{client:?}: {response}");
            assert!(
                response.contains("synthetic answer"),
                "{client:?}: {response}"
            );
            if stream {
                assert!(response.contains(terminal), "{client:?}: {response}");
            }
            if client == ClientProtocol::Anthropic {
                assert!(response.contains("\"input_tokens\":1"), "{response}");
                assert!(response.contains("\"output_tokens\":3"), "{response}");
            }
            {
                let calls = provider.bodies.lock().unwrap();
                let wire = calls.last().unwrap();
                assert_eq!(wire["model"], "compat-4");
                assert_eq!(wire["messages"][0]["role"], "user");
                assert_eq!(wire["usage"]["include"], true);
                assert!(wire.get("input").is_none() && wire.get("contents").is_none());
            }
            let receipt: (String, i64, i64, i64) = sqlx::query_as(
                "SELECT state,input_tokens,output_tokens,
                 (SELECT count(*) FROM core_charging.ledger_commands WHERE request_id=r.id AND command->'change'->>'operation'='settle')
                 FROM core_charging.requests r WHERE id=$1",
            ).bind(&request_id).fetch_one(&f.pool).await.unwrap();
            assert_eq!(receipt, ("settled".into(), 2, 3, 1), "{client:?}");
        }
    }
    assert_eq!(provider.bodies.lock().unwrap().len(), 6);
}

#[sqlx::test(migrations = false)]
async fn openrouter_fragmented_tool_and_repeated_finish_capture_once(pool: PgPool) {
    let f = fixture(pool, 10_000_000).await;
    let provider = CompatibilityProvider::start().await;
    let gateway = compatibility_gateway(&f, &provider.endpoint, Protocol::OpenAiChat);
    let body = json!({
        "model":"compat-4","messages":[{"role":"user","content":"Use the sample tool."}],
        "tools":[{"type":"function","function":{"name":"lookup_day","parameters":{
            "type":"object","properties":{"day":{"type":"string"}},"required":["day"]
        }}}],
        "max_tokens":64,"stream":true,"stream_options":{"include_usage":true}
    });
    let (status, response, request_id) = compatibility_call(
        &gateway,
        &f,
        true,
        "openrouter-fragmented-tool",
        body.to_string(),
    )
    .await;
    assert_eq!(status, 200, "{response}");
    let mut arguments = String::new();
    let mut tool_index = None;
    let mut tool_ids = Vec::new();
    let mut tool_names = Vec::new();
    let mut finishes = Vec::new();
    let mut usages = Vec::new();
    let mut packets = response
        .lines()
        .filter_map(|line| line.strip_prefix("data: "))
        .peekable();
    let mut done = 0;
    while let Some(packet) = packets.next() {
        if packet == "[DONE]" {
            done += 1;
            assert!(packets.peek().is_none(), "data after [DONE]");
            continue;
        }
        let value: serde_json::Value = serde_json::from_str(packet).unwrap();
        if let Some(usage) = value.get("usage").filter(|usage| !usage.is_null()) {
            usages.push(usage.clone());
        }
        if let Some(choice) = value["choices"]
            .as_array()
            .and_then(|choices| choices.first())
        {
            if let Some(reason) = choice["finish_reason"].as_str() {
                finishes.push(reason.to_owned());
            }
            if let Some(calls) = choice["delta"]["tool_calls"].as_array() {
                for call in calls {
                    let index = call["index"].as_u64().unwrap();
                    assert_eq!(*tool_index.get_or_insert(index), index);
                    if let Some(id) = call["id"].as_str() {
                        tool_ids.push(id.to_owned());
                    }
                    if let Some(name) = call["function"]["name"].as_str() {
                        tool_names.push(name.to_owned());
                    }
                    if let Some(fragment) = call["function"]["arguments"].as_str() {
                        arguments.push_str(fragment);
                    }
                }
            }
        }
    }
    assert_eq!(tool_ids, ["call_synthetic_lookup"]);
    assert_eq!(tool_names, ["lookup_day"]);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&arguments).unwrap(),
        json!({"day":"Monday"})
    );
    assert_eq!(finishes, ["tool_calls"]);
    assert_eq!(done, 1);
    assert_eq!(usages.len(), 1);
    assert_eq!(usages[0]["prompt_tokens"], 2);
    assert_eq!(usages[0]["completion_tokens"], 3);
    assert_eq!(provider.bodies.lock().unwrap().len(), 1);
    let charge: (String, Option<String>, i64, i64, i64) = sqlx::query_as(
        "SELECT state,outcome,settled,input_tokens,output_tokens FROM core_charging.requests WHERE id=$1",
    ).bind(&request_id).fetch_one(&f.pool).await.unwrap();
    assert_eq!(
        charge,
        ("settled".into(), Some("completed".into()), 2, 2, 3)
    );
    let counts: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM core_charging.usage_events WHERE request_id=$1 AND event_id='final'),
                (SELECT count(*) FROM core_charging.ledger_commands WHERE request_id=$1 AND command->'change'->>'operation'='settle'),
                (SELECT count(*) FROM core_charging.refunds WHERE request_id=$1)",
    ).bind(&request_id).fetch_one(&f.pool).await.unwrap();
    assert_eq!(counts, (1, 1, 0));
    assert_balance(&f, 9_999_998, 0).await;
}

#[sqlx::test(migrations = false)]
async fn legacy_openai_gateway_forwards_selected_policy_and_settles(pool: PgPool) {
    let f = fixture(pool, 10_000_000).await;
    let provider = CompatibilityProvider::start().await;
    let mut completed = 0;
    for chat in [true, false] {
        let protocol = if chat {
            Protocol::OpenAiChat
        } else {
            Protocol::OpenAiResponses
        };
        let g = compatibility_gateway_with_tiers(&f, &provider.endpoint, protocol, Some(true));
        for stream in [false, true] {
            for (model, allowed) in [("compat-0", false), ("compat-1", true), ("compat-2", false)] {
                let id = format!("compat-success-{chat}-{stream}-{model}");
                let body = compatibility_body(chat, stream, model);
                // SDKs sometimes serialize exactly the same field twice. Both
                // protocols must preserve the frozen policy and settle once.
                let duplicate = body.to_string().replace(
                    "\"service_tier\":\"default\"",
                    "\"service_tier\":\"default\",\"service_tier\":\"default\"",
                );
                assert_eq!(duplicate.matches("\"service_tier\"").count(), 2);
                let (status, response, request_id) =
                    compatibility_call(&g, &f, chat, &id, duplicate).await;
                assert_eq!(status, 200, "{response}");
                assert!(!request_id.is_empty());
                assert!(response.contains("synthetic answer"), "{response}");
                if stream {
                    assert!(response.contains(if chat { "[DONE]" } else { "response.completed" }));
                }
                let mut expected = if chat {
                    json!({"model":model,"messages":[{"role":"user","content":"hello"}],"max_completion_tokens":16,"stream":stream,"store":false})
                } else {
                    json!({"model":model,"input":[{"role":"user","content":[{"type":"input_text","text":"hello"}]}],"max_output_tokens":16,"stream":stream,"store":false})
                };
                if chat && stream {
                    expected["stream_options"] = json!({"include_usage":true});
                }
                if allowed {
                    for name in [
                        "service_tier",
                        "inference_geo",
                        "speed",
                        "safety_identifier",
                    ] {
                        expected[name] = body[name].clone();
                    }
                    if stream {
                        if expected.get("stream_options").is_none() {
                            expected["stream_options"] = json!({});
                        }
                        expected["stream_options"]["include_obfuscation"] = json!(false);
                    }
                }
                assert_eq!(provider.bodies.lock().unwrap()[completed], expected);
                let charge: (String, i64, i64, i64) = sqlx::query_as("SELECT state,settled,input_tokens,output_tokens FROM core_charging.requests WHERE id=$1")
                    .bind(&request_id).fetch_one(&f.pool).await.unwrap();
                assert_eq!(charge, ("settled".into(), 2, 2, 3));
                assert!(checkpoint_rows(&f.pool, &request_id).await > 0);
                completed += 1;
                assert_balance(&f, 10_000_000 - 2 * completed as i64, 0).await;
            }
        }
    }
    assert_eq!(completed, 12);
    assert_eq!(provider.bodies.lock().unwrap().len(), completed);
    assert_eq!(requests(&f.pool).await, completed as i64);
}

#[sqlx::test(migrations = false)]
async fn requested_speed_binds_provider_reservation_and_receipt(pool: PgPool) {
    let f = fixture(pool, 10_000_000).await;
    let provider = CompatibilityProvider::start().await;
    for (chat, protocol) in [
        (true, Protocol::OpenAiChat),
        (false, Protocol::OpenAiResponses),
    ] {
        for (policy, hint, expected_speed, multiplier) in [
            (None, None, None, 1_i64),
            (None, Some("fast"), None, 1),
            (Some(false), Some("ultrafast"), None, 1),
            (Some(true), Some("fast"), Some("fast"), 2),
            (Some(true), Some("ultrafast"), Some("ultrafast"), 3),
        ] {
            let g = compatibility_gateway_with_tiers(&f, &provider.endpoint, protocol, policy);
            let mut body = if chat {
                json!({"model":"compat-1","messages":[{"role":"user","content":"hello"}],"max_completion_tokens":16})
            } else {
                json!({"model":"compat-1","input":"hello","max_output_tokens":16})
            };
            if let Some(hint) = hint {
                body["speed"] = json!(hint);
                if policy != Some(true) {
                    body["service_tier"] = json!("priority");
                }
            }
            let (status, response, id) =
                compatibility_call(&g, &f, chat, "tier-contract", body.to_string()).await;
            assert_eq!(status, 200, "{response}");
            let wire = provider.bodies.lock().unwrap().last().unwrap().clone();
            assert_eq!(wire.get("speed").and_then(|v| v.as_str()), expected_speed);
            assert!(wire.get("service_tier").is_none());
            let charge = receipt(&g, &id).await;
            assert_eq!(charge.reserved, GLOBAL_INPUT * multiplier);
            assert_eq!(charge.price.input_per_million, 1_000_000 * multiplier);
            assert_eq!(charge.settled, 2 * multiplier);
        }
    }
}

#[sqlx::test(migrations = false)]
async fn legacy_openai_gateway_rejects_before_reserve_or_provider(pool: PgPool) {
    let f = fixture(pool, 10_000_000).await;
    let provider = CompatibilityProvider::start().await;
    for chat in [true, false] {
        let protocol = if chat {
            Protocol::OpenAiChat
        } else {
            Protocol::OpenAiResponses
        };
        let g = compatibility_gateway_with_tiers(&f, &provider.endpoint, protocol, Some(true));
        let mut cases = Vec::new();
        for name in [
            "service_tier",
            "inference_geo",
            "speed",
            "safety_identifier",
        ] {
            let mut body = compatibility_body(chat, true, "compat-1");
            body[name] = json!({"invalid":true});
            cases.push((body.to_string(), 400));
        }
        let mut body = compatibility_body(chat, true, "compat-1");
        body["stream_options"]["include_obfuscation"] = json!("false");
        cases.push((body.to_string(), 400));
        let mut body = compatibility_body(chat, false, "compat-1");
        body["stream_options"] = json!({"include_obfuscation":true});
        cases.push((body.to_string(), 400));
        for model in ["compat-0", "compat-2", "compat-3"] {
            let body = compatibility_body(chat, true, model).to_string();
            if model == "compat-3" {
                cases.push((body.clone(), 503));
            }
            cases.push((
                body.replace(
                    "\"include_obfuscation\":false",
                    "\"include_obfuscation\":false,\"INCLUDE_OBFUSCATION\":true",
                ),
                400,
            ));
            let duplicate_service_tier = body.replace(
                "\"service_tier\":\"default\"",
                "\"service_tier\":\"default\",\"service_tier\":\"priority\"",
            );
            assert_eq!(
                duplicate_service_tier.matches("\"service_tier\"").count(),
                2
            );
            cases.push((duplicate_service_tier, 400));
            let mut body = compatibility_body(chat, true, model);
            body["payload_policy"] = json!({"legacy_openai":{}});
            cases.push((body.to_string(), 400));
        }
        for (index, (body, expected_status)) in cases.into_iter().enumerate() {
            let id = format!("compat-reject-{chat}-{index}");
            let (status, response, _) = compatibility_call(&g, &f, chat, &id, body).await;
            assert_eq!(status, expected_status, "{id}: {response}");
            assert_eq!(requests(&f.pool).await, 0, "{id}");
            assert!(provider.bodies.lock().unwrap().is_empty(), "{id}");
            assert_balance(&f, 10_000_000, 0).await;
        }
    }
}

struct Fixture {
    pool: PgPool,
    ledger: Ledger,
    session: String,
    key: String,
    key_id: i64,
    account: i64,
}

async fn fixture(pool: PgPool, amount: i64) -> Fixture {
    crate::core_schema::init(&pool).await.unwrap();
    crate::core_schema::check(&pool).await.unwrap();
    let identity = IdentityStore::from_pool(pool.clone());
    let session = identity.bootstrap_user(7, 1).await.unwrap();
    let principal = identity.authorize(&session.secret).await.unwrap();
    sqlx::query("INSERT INTO core_identity.user_routing_groups(user_id,group_name,enabled,source_reference) VALUES(7,'allowed',TRUE,'synthetic-selected-bound-pg')")
        .execute(&pool)
        .await
        .unwrap();
    let key = identity
        .issue_key(
            &session.secret,
            Account {
                kind: AccountKind::Personal,
                id: 7,
            },
            FundingPolicy::new_personal_key(),
            3600,
        )
        .await
        .unwrap();
    let ledger = Ledger::from_pool(pool.clone());
    ledger
        .open_wallet(principal.owner_account_id)
        .await
        .unwrap();
    if amount != 0 {
        ledger
            .execute(&LedgerRequest {
                scope: "selected-bound-pg".into(),
                operation_key: "synthetic-funds".into(),
                actor_user_id: Some(7),
                reason: "Synthetic funds in disposable selected-bound PostgreSQL".into(),
                action: Action::Credit {
                    account_id: principal.owner_account_id,
                    amount_units: Credits::try_from(amount).unwrap(),
                    payment_reference: "synthetic:selected-bound".into(),
                },
            })
            .await
            .unwrap();
    }
    Fixture {
        pool,
        ledger,
        session: session.secret,
        key: key.secret,
        key_id: key.id,
        account: principal.owner_account_id,
    }
}

fn contexts(small_input: i64) -> Vec<ExternalModelContext> {
    [
        ("small-provider", small_input, SMALL_OUTPUT),
        ("large-provider", GLOBAL_INPUT, GLOBAL_OUTPUT),
    ]
    .into_iter()
    .map(|(model, input, output)| ExternalModelContext {
        metadata: None,
        responses_compaction: false,
        responses_continuity: None,
        pre_acceptance_rejection_statuses: Vec::new(),
        grounding: None,

        reservation: Default::default(),
        missing_cache_creation_tokens_is_zero: false,
        upstream_id: 1,
        upstream_model: model.into(),
        protocol: Protocol::OpenAiChat,
        endpoint: EXTERNAL_BASE.into(),
        max_input_tokens: u32::try_from(input).unwrap(),
        max_output_tokens: output,
        enforces_output_token_limit: None,
        contract_revision: "synthetic-selected-bound-v1".into(),
        missing_cached_tokens_is_zero: false,
    })
    .collect()
}

fn gateway(f: &Fixture, base: &str, contexts: Vec<ExternalModelContext>) -> ModelGateway {
    gateway_with_output_rate(f, base, contexts, 0)
}

fn gateway_with_output_rate(
    f: &Fixture,
    base: &str,
    contexts: Vec<ExternalModelContext>,
    output_rate: u64,
) -> ModelGateway {
    let mut config: RoutingConfig = serde_json::from_value(json!({
        "version":1,
        "groups":[{"name":"allowed","enabled":true}],
        "upstreams":[{"id":1,"endpoint":EXTERNAL_BASE,"protocol":"openai_chat","credential":{"id":7,"revision":1},"enabled":true}],
        "routes":[
            {"id":1,"model":"small-model","group":"allowed","enabled":true,"speeds":["standard"],
             "targets":[{"id":1,"upstream_id":1,"upstream_model":"small-provider","enabled":true,"priority":0,"weight":1,"speeds":["standard"],"payload":"adapt","timeout_ms":5000}],
             "failover":{"max_attempts":1,"retry_on":[],"allow_replay_after_send":false}},
            {"id":2,"model":"large-model","group":"allowed","enabled":true,"speeds":["standard"],
             "targets":[{"id":2,"upstream_id":1,"upstream_model":"large-provider","enabled":true,"priority":0,"weight":1,"speeds":["standard"],"payload":"adapt","timeout_ms":5000}],
             "failover":{"max_attempts":1,"retry_on":[],"allow_replay_after_send":false}}
        ],
        "aliases":[]
    }))
    .unwrap();
    config.upstreams[0].endpoint = if base.starts_with("https:") {
        base.to_owned().try_into().unwrap()
    } else {
        Endpoint::local_loopback(base.to_owned()).unwrap()
    };
    let prices = PriceSnapshot::compile(PriceConfig {
        version: 1,
        rules: ["small-model", "large-model"]
            .into_iter()
            .enumerate()
            .map(|(index, model)| PriceRule {
                rounding: None,
                billing_mode: BillingMode::Tokens,
                tiered: None,
                id: index as u64 + 1,
                model: model.into(),
                group: "allowed".into(),
                speed: Speed::Standard,
                // Exactly one Credit per input token, cached or uncached.
                rates: TokenRates {
                    input: 2_000_000,
                    output: output_rate,
                    cache_read: 2_000_000,
                    cache_write: 0,
                    request: 0,
                },
                group_multiplier_ppm: MULTIPLIER_ONE,
                speed_multiplier_ppm: MULTIPLIER_ONE,
            })
            .collect(),
    })
    .unwrap();
    let policy = ProviderPolicy::new(contexts, GLOBAL_INPUT).unwrap();
    ModelGateway::new_with_provider_policy(
        f.pool.clone(),
        Arc::new(routing::Router::new(config, Arc::new(prices)).unwrap()),
        vec![UpstreamCredential {
            reference: CredentialRef { id: 7, revision: 1 },
            secret: "synthetic-selected-bound-provider-key".into(),
        }],
        BTreeMap::from([(f.key_id, "allowed".into())]),
        Limits {
            max_output_tokens: GLOBAL_OUTPUT,
            total_timeout: Duration::from_secs(2),
            hook_timeout: Duration::from_secs(2),
            ..Limits::default()
        },
        ChargePolicy {
            input_token_ceiling: GLOBAL_INPUT,
            lease_seconds: 30,
        },
        policy,
    )
    .unwrap()
}

/// Reuse real authentication and authorization, then stage the same private
/// host operation that HTTP admission normally supplies to select/reserve.
async fn admit(
    g: &ModelGateway,
    f: &Fixture,
    id: &str,
    model: &str,
    output: u32,
) -> (RequestContext, relay::Request) {
    let body = serde_json::to_vec(&json!({
        "model":model,"messages":[{"role":"user","content":"hello"}],
        "max_tokens":output
    }))
    .unwrap();
    let request = relay::Request::parse(ClientProtocol::Chat, &body, &g.limits).unwrap();
    let mut headers = HeaderMap::new();
    headers.insert(
        header::AUTHORIZATION,
        HeaderValue::from_str(&format!("Bearer {}", f.key)).unwrap(),
    );
    let (principal, secret, groups) = g.authenticate(&headers).await.unwrap();
    assert_eq!(groups, ["allowed"]);
    g.authorize_request(&principal, &secret, model, "allowed", None)
        .await
        .unwrap();
    let context = RequestContext {
        request_id: id.into(),
        actor_user_id: principal.user_id(),
        key_id: principal.key_id(),
        oauth_source: principal.oauth_source().cloned(),
    };
    let mut worker = [0; 32];
    rand::rand_core::UnwrapErr(SysRng).fill_bytes(&mut worker);
    assert!(
        g.bridge
            .active
            .lock()
            .unwrap()
            .insert(
                id.into(),
                Operation {
                    route_plan: None,
                    secret,
                    group: "allowed".into(),
                    worker,
                    fingerprint: Sha256::digest(body).into(),
                    selected: None,
                    output_token_ceiling: output,
                    peer: None,
                    oauth_issuer: None,
                },
            )
            .is_none()
    );
    (context, request)
}

fn selected_bound(g: &ModelGateway, id: &str) -> i64 {
    g.bridge.active.lock().unwrap()[id]
        .selected
        .as_ref()
        .unwrap()
        .input_token_ceiling
}

async fn receipt(g: &ModelGateway, id: &str) -> Charge {
    g.bridge.charging.resolve(id).await.unwrap().unwrap()
}

async fn requests(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM core_charging.requests")
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn checkpoint_rows(pool: &PgPool, id: &str) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM core_model.output_checkpoints WHERE request_id=$1")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn assert_balance(f: &Fixture, available: i64, reserved: i64) {
    let balance = f.ledger.balance(f.account).await.unwrap();
    assert_eq!(
        (balance.available_units, balance.reserved_units),
        (available, reserved)
    );
    let unbalanced: i64 = sqlx::query_scalar("SELECT count(*) FROM (SELECT journal_id FROM core_billing.ledger_entries GROUP BY journal_id HAVING sum(delta_units)<>0) entries")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert_eq!(unbalanced, 0);
}

fn usage(input: u64) -> relay::Usage {
    relay::Usage {
        input_tokens: Some(input),
        output_tokens: Some(1),
        cached_input_tokens: Some(0),
        ..relay::Usage::default()
    }
}

fn terminal(id: &str, route: &Route, usage: relay::Usage) -> relay::Report {
    relay::Report {
        timings: Default::default(),
        request_id: id.into(),
        is_stream: true,
        route_id: Some(route.id.clone()),
        price_version: Some(route.price_version),
        outcome: relay::Outcome::Completed,
        usage,
        finish_reason: Some(FinishReason::Stop),
        provider_complete: true,
        upstream_attempted: true,
        delivery: crate::routing::DeliveryState::PossiblyAccepted,
        stream_frame: None,
        rejection_receipt_sha256: None,
        attempts: 1,
        upstream_status: Some(200),
        upstream_request_id: None,
        upstream_bytes: 128,
        emitted_bytes: 0,
    }
}

#[sqlx::test(migrations = false)]
async fn websocket_gateway_settles_each_turn_before_exposing_terminal(pool: PgPool) {
    use axum::{
        Router,
        extract::ws::{Message, WebSocketUpgrade},
        routing::get,
    };
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::{Message as ClientMessage, client::IntoClientRequest};
    use tower::ServiceExt;

    let f = fixture(pool, 2_000_000).await;
    let upstream = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream_base = format!("http://{}/v1", upstream.local_addr().unwrap());
    let supplier = Router::new().route("/v1/responses", get(|ws: WebSocketUpgrade| async move {
        ws.on_upgrade(|mut socket| async move {
            for index in 1..=2 {
                let Some(Ok(Message::Text(raw))) = socket.recv().await else { panic!("missing create"); };
                let create: serde_json::Value = serde_json::from_str(raw.as_str()).unwrap();
                assert_eq!(create["model"], "compat-2");
                if index == 2 { assert_eq!(create["previous_response_id"], "resp_1"); }
                let id = format!("resp_{index}");
                for event in [
                    json!({"type":"response.created","response":{"id":id,"status":"in_progress"}}),
                    json!({"type":"response.completed","response":{"id":id,"status":"completed","usage":{"input_tokens":2,"output_tokens":1,"input_tokens_details":{"cached_tokens":0}}}}),
                ] {
                    socket.send(Message::Text(event.to_string().into())).await.unwrap();
                }
            }
        })
    }));
    let supplier_task = tokio::spawn(async move { axum::serve(upstream, supplier).await.unwrap() });
    let g = compatibility_gateway(&f, &upstream_base, Protocol::OpenAiResponses);
    let disabled = g
        .router()
        .oneshot(
            axum::http::Request::get("/v1/responses")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        disabled.status(),
        axum::http::StatusCode::METHOD_NOT_ALLOWED
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let endpoint = format!("ws://{address}/v1/responses");
    let app = g.clone().with_responses_websocket().router();
    let gateway_task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut request = endpoint.into_client_request().unwrap();
    request.headers_mut().insert(
        header::AUTHORIZATION,
        HeaderValue::from_str(&format!("Bearer {}", f.key)).unwrap(),
    );
    let stream = tokio::net::TcpStream::connect(address).await.unwrap();
    let (mut client, _) = tokio_tungstenite::client_async(request, stream)
        .await
        .unwrap();
    for index in 1..=2 {
        let mut create = json!({"type":"response.create","model":"compat-2","input":"hello","max_output_tokens":16});
        if index == 2 {
            create["previous_response_id"] = json!("resp_1");
        }
        client
            .send(ClientMessage::Text(create.to_string().into()))
            .await
            .unwrap();
        for expected in ["response.created", "response.completed"] {
            let raw = tokio::time::timeout(Duration::from_secs(5), client.next())
                .await
                .unwrap()
                .unwrap()
                .unwrap()
                .into_text()
                .unwrap();
            let event: serde_json::Value = serde_json::from_str(raw.as_str()).unwrap();
            assert_eq!(event["type"], expected, "{event}");
        }
        assert_balance(&f, 2_000_000 - index * 2, 0).await;
    }
    let rotated = CredentialRef { id: 7, revision: 2 };
    g.bridge
        .credentials
        .append(vec![UpstreamCredential {
            reference: rotated,
            secret: "synthetic-rotated-compatibility-key".into(),
        }])
        .unwrap();
    let mut release = g.bridge.routing.catalog_document().unwrap();
    release.routing.version += 1;
    release.routing.upstreams[0].credential = rotated;
    g.bridge
        .routing
        .publish(
            g.bridge.routing.version().unwrap(),
            release.routing,
            Arc::new(PriceSnapshot::compile(release.pricing).unwrap()),
        )
        .unwrap();
    client
        .send(ClientMessage::Text(
            json!({
                "type":"response.create","model":"compat-2","input":"continue",
                "previous_response_id":"resp_2","max_output_tokens":16
            })
            .to_string()
            .into(),
        ))
        .await
        .unwrap();
    let raw = tokio::time::timeout(Duration::from_secs(5), client.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap()
        .into_text()
        .unwrap();
    let event: serde_json::Value = serde_json::from_str(raw.as_str()).unwrap();
    assert_eq!(event["error"]["code"], RelayError::RouteUnavailable.code());
    assert_balance(&f, 1_999_996, 0).await;
    drop(client);
    assert_eq!(requests(&f.pool).await, 2);
    gateway_task.abort();
    supplier_task.abort();
}

#[sqlx::test(migrations = false)]
async fn websocket_gateway_disconnect_settles_only_a_confirmed_provider_terminal(pool: PgPool) {
    use axum::{
        Router,
        extract::ws::{Message, WebSocketUpgrade},
        routing::get,
    };
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::{Message as ClientMessage, client::IntoClientRequest};

    let f = fixture(pool, 3_000_000).await;
    let upstream = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream_base = format!("http://{}/v1", upstream.local_addr().unwrap());
    let disconnected = Arc::new(tokio::sync::Semaphore::new(0));
    let provider = Router::new().route("/v1/responses", get({
        let disconnected = disconnected.clone();
        move |ws: WebSocketUpgrade| async move {
            ws.on_upgrade(move |mut socket| async move {
                let Some(Ok(Message::Text(raw))) = socket.recv().await else { panic!("missing create"); };
                let create: serde_json::Value = serde_json::from_str(raw.as_str()).unwrap();
                let event = json!({"type":"response.created","response":{"id":"resp_disconnect","status":"in_progress"}});
                socket.send(Message::Text(event.to_string().into())).await.unwrap();
                disconnected.acquire().await.unwrap().forget();
                if create["input"][0]["content"][0]["text"] == "complete" {
                    let terminal = json!({"type":"response.completed","response":{"id":"resp_disconnect","status":"completed","usage":{"input_tokens":2,"output_tokens":1,"input_tokens_details":{"cached_tokens":0}}}});
                    socket.send(Message::Text(terminal.to_string().into())).await.unwrap();
                }
            })
        }
    }));
    let supplier_task = tokio::spawn(async move { axum::serve(upstream, provider).await.unwrap() });
    let g = compatibility_gateway(&f, &upstream_base, Protocol::OpenAiResponses);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = g.with_responses_websocket().router();
    let gateway_task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    for (input, expected) in [("complete", "settled"), ("unknown", "reconcile")] {
        let mut upgrade = format!("ws://{address}/v1/responses")
            .into_client_request()
            .unwrap();
        upgrade.headers_mut().insert(
            header::AUTHORIZATION,
            HeaderValue::from_str(&format!("Bearer {}", f.key)).unwrap(),
        );
        let stream = tokio::net::TcpStream::connect(address).await.unwrap();
        let (mut client, _) = tokio_tungstenite::client_async(upgrade, stream)
            .await
            .unwrap();
        let create = json!({"type":"response.create","model":"compat-2","input":input,"max_output_tokens":16});
        client
            .send(ClientMessage::Text(create.to_string().into()))
            .await
            .unwrap();
        let created = tokio::time::timeout(Duration::from_secs(5), client.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap()
            .into_text()
            .unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(created.as_str()).unwrap()["type"],
            "response.created"
        );
        let id: String =
            sqlx::query_scalar("SELECT id FROM core_charging.requests WHERE state='streaming'")
                .fetch_one(&f.pool)
                .await
                .unwrap();
        drop(client);
        disconnected.add_permits(1);
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let state: String =
                    sqlx::query_scalar("SELECT state FROM core_charging.requests WHERE id=$1")
                        .bind(&id)
                        .fetch_one(&f.pool)
                        .await
                        .unwrap();
                if state == expected {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
    }
    let retained: i64 = sqlx::query_scalar(
        "SELECT reserved FROM core_charging.requests WHERE state='reconcile' AND settled=0",
    )
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert!(retained > 0);
    assert_balance(&f, 2_999_998 - retained, retained).await;
    gateway_task.abort();
    supplier_task.abort();
}

#[sqlx::test(migrations = false)]
async fn websocket_turn_authorization_rechecks_credentials_and_previous_response(pool: PgPool) {
    use super::responses_websocket::Turn;
    use relay::responses_ws::Create;

    let f = fixture(pool, 2_000_000).await;
    let g = compatibility_gateway(&f, "http://127.0.0.1:9/v1", Protocol::OpenAiResponses);
    let create = Create::parse(
        br#"{"type":"response.create","model":"compat-2","input":"hello","max_output_tokens":16,"event_id":"first"}"#,
        g.limits.request_bytes,
    ).unwrap();
    let session = [9; 32];
    let mut headers = HeaderMap::new();
    assert!(matches!(
        Turn::prepare(
            &g,
            &headers,
            None,
            super::responses_websocket::SessionTurn {
                session: &session,
                sequence: 1
            },
            &create,
            None,
            None
        )
        .await,
        Err(RelayError::Unauthorized)
    ));
    headers.insert(
        header::AUTHORIZATION,
        HeaderValue::from_str(&format!("Bearer {}", f.key)).unwrap(),
    );
    let turn = Turn::prepare(
        &g,
        &headers,
        None,
        super::responses_websocket::SessionTurn {
            session: &session,
            sequence: 1,
        },
        &create,
        None,
        None,
    )
    .await
    .unwrap();
    let target = (turn.target_id, turn.credential_ref);
    let reservation = turn.reserve(&create, &g.limits).await.unwrap();
    turn.record_dispatch().await.unwrap();
    turn.finalize(
        &reservation,
        &terminal(&reservation.id, &turn.route, usage(2)),
    )
    .await
    .unwrap();
    drop(turn);
    assert!(g.bridge.active.lock().unwrap().is_empty());
    assert!(matches!(
        Turn::prepare(
            &g,
            &headers,
            None,
            super::responses_websocket::SessionTurn {
                session: &session,
                sequence: 2
            },
            &create,
            Some(target),
            None
        )
        .await,
        Err(RelayError::Conflict)
    ));

    let continuation = Create::parse(
        br#"{"type":"response.create","model":"compat-2","input":[],"previous_response_id":"resp_first"}"#,
        g.limits.request_bytes,
    ).unwrap();
    assert!(matches!(
        Turn::prepare(
            &g,
            &headers,
            None,
            super::responses_websocket::SessionTurn {
                session: &session,
                sequence: 2
            },
            &continuation,
            Some(target),
            Some("other")
        )
        .await,
        Err(RelayError::Forbidden)
    ));
    let continued = Turn::prepare(
        &g,
        &headers,
        None,
        super::responses_websocket::SessionTurn {
            session: &session,
            sequence: 2,
        },
        &continuation,
        Some(target),
        Some("resp_first"),
    )
    .await
    .unwrap();
    assert_eq!((continued.target_id, continued.credential_ref), target);
    drop(continued);
    assert_eq!(requests(&f.pool).await, 1);
    assert_balance(&f, 1_999_998, 0).await;
}

#[sqlx::test(migrations = false)]
async fn websocket_turn_reservation_binds_the_actual_frame(pool: PgPool) {
    use relay::responses_ws::Create;

    let f = fixture(pool, 2_000_000).await;
    let g = compatibility_gateway(&f, "http://127.0.0.1:9/v1", Protocol::OpenAiResponses);
    let (context, _) = admit(&g, &f, "ws-selected-wire", "compat-2", 16).await;
    let create = Create::parse(
        br#"{"type":"response.create","model":"compat-2","input":"hello","max_output_tokens":16,"stream_id":"s1"}"#,
        g.limits.request_bytes,
    )
    .unwrap();
    let request =
        relay::Request::parse_responses_ws(&create.request_json, &g.limits, false, None).unwrap();
    let plans = g
        .bridge
        .routing
        .route_responses_ws_groups(&request.model, &["allowed".into()], None, None)
        .unwrap();
    g.bridge
        .active
        .lock()
        .unwrap()
        .get_mut(&context.request_id)
        .unwrap()
        .route_plan = Some(super::routing::Pending::Planned(plans));
    let route = g.bridge.select(&context, &request).await.unwrap();
    let frame = create
        .prepare_selected(&request, &route, &g.limits)
        .unwrap();
    let other = Create::parse(
        br#"{"type":"response.create","model":"compat-2","input":"hello","max_output_tokens":16,"stream_id":"s2"}"#,
        g.limits.request_bytes,
    )
    .unwrap();
    assert!(matches!(
        g.bridge
            .reserve_responses_ws(&context, &route, &request, &other, &frame, &g.limits)
            .await,
        Err(RelayError::Conflict)
    ));
    assert_eq!(requests(&f.pool).await, 0);
    let reserved = g
        .bridge
        .reserve_responses_ws(&context, &route, &request, &create, &frame, &g.limits)
        .await
        .unwrap();
    let proof: serde_json::Value = sqlx::query_scalar(
        "SELECT detail FROM core_charging.usage_events WHERE request_id=$1 AND event_id=$2",
    )
    .bind(&reserved.id)
    .bind(charging::contract::EVENT_ID)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(
        proof["wire_sha256"],
        charging::contract::hex_digest(frame.wire_sha256)
    );
    assert_eq!(
        proof["binding"]["projection_revision"],
        "responses-ws-context-max-v1"
    );
    let other_frame = other.prepare_selected(&request, &route, &g.limits).unwrap();
    assert!(matches!(
        g.bridge
            .dispatching(&context, &route, &other_frame.wire_bytes)
            .await,
        Err(RelayError::Conflict)
    ));
    for _ in 0..2 {
        g.bridge
            .dispatching(&context, &route, &frame.wire_bytes)
            .await
            .unwrap();
    }
    let dispatches: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM core_charging.usage_events WHERE request_id=$1 AND event_id LIKE 'route-dispatch:%'",
    )
    .bind(&reserved.id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(dispatches, 1);
    g.bridge
        .finalize(&reserved, &terminal(&reserved.id, &route, usage(2)))
        .await
        .unwrap();
    assert_eq!(receipt(&g, &reserved.id).await.settled, 2);
    assert_balance(&f, 1_999_998, 0).await;
}

#[sqlx::test(migrations = false)]
async fn selected_bound_mixed_external_models_reserve_their_own_caps(pool: PgPool) {
    let f = fixture(pool, 2_000_000).await;
    let g = gateway(&f, EXTERNAL_BASE, contexts(SMALL_INPUT));
    let (small_context, small_request) =
        admit(&g, &f, "selected-small", "small-model", SMALL_OUTPUT).await;
    let small_route = g
        .bridge
        .select(&small_context, &small_request)
        .await
        .unwrap();
    assert_eq!(selected_bound(&g, "selected-small"), SMALL_INPUT);
    let small = g
        .bridge
        .reserve(&small_context, &small_route, &small_request)
        .await
        .unwrap();
    assert_eq!(receipt(&g, &small.id).await.reserved, SMALL_INPUT);
    assert_balance(&f, 2_000_000 - SMALL_INPUT, SMALL_INPUT).await;

    let (large_context, large_request) =
        admit(&g, &f, "selected-large", "large-model", GLOBAL_OUTPUT).await;
    let large_route = g
        .bridge
        .select(&large_context, &large_request)
        .await
        .unwrap();
    assert_eq!(selected_bound(&g, "selected-large"), GLOBAL_INPUT);
    let large = g
        .bridge
        .reserve(&large_context, &large_route, &large_request)
        .await
        .unwrap();
    assert_eq!(receipt(&g, &large.id).await.reserved, GLOBAL_INPUT);
    assert_balance(
        &f,
        2_000_000 - SMALL_INPUT - GLOBAL_INPUT,
        SMALL_INPUT + GLOBAL_INPUT,
    )
    .await;

    g.bridge
        .finalize(&small, &terminal(&small.id, &small_route, usage(100)))
        .await
        .unwrap();
    g.bridge
        .finalize(&large, &terminal(&large.id, &large_route, usage(1000)))
        .await
        .unwrap();
    assert_eq!(receipt(&g, &small.id).await.settled, 100);
    assert_eq!(receipt(&g, &large.id).await.settled, 1000);
    assert_balance(&f, 2_000_000 - 1100, 0).await;
}

#[sqlx::test(migrations = false)]
async fn selected_bound_small_external_model_is_fundable_without_global_hold(pool: PgPool) {
    let f = fixture(pool, 70_000).await;
    let g = gateway(&f, EXTERNAL_BASE, contexts(SMALL_INPUT));
    let (context, request) = admit(&g, &f, "fundable-small", "small-model", 1).await;
    let route = g.bridge.select(&context, &request).await.unwrap();
    let reservation = g.bridge.reserve(&context, &route, &request).await.unwrap();
    assert_eq!(receipt(&g, &reservation.id).await.reserved, SMALL_INPUT);
    assert_balance(&f, 70_000 - SMALL_INPUT, SMALL_INPUT).await;

    let (context, request) = admit(&g, &f, "unfunded-large", "large-model", 1).await;
    let route = g.bridge.select(&context, &request).await.unwrap();
    assert!(matches!(
        g.bridge.reserve(&context, &route, &request).await,
        Err(RelayError::NoFunds)
    ));
    assert!(
        g.bridge
            .charging
            .resolve("unfunded-large")
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(requests(&f.pool).await, 1);
    assert_balance(&f, 70_000 - SMALL_INPUT, SMALL_INPUT).await;
}

fn request_aware_gateway(f: &Fixture, max_attempts: u8, output_caps: [u32; 3]) -> ModelGateway {
    let original = gateway(f, EXTERNAL_BASE, contexts(SMALL_INPUT));
    let mut document = original.bridge.routing.catalog_document().unwrap();
    let mut contracts = contexts(SMALL_INPUT);
    contracts[0].max_output_tokens = output_caps[0];
    document.routing.routes[0].failover.max_attempts = max_attempts;
    document.routing.routes[0].failover.retry_on = vec![routing::RetryCause::Connect];
    for (index, output_cap) in output_caps.into_iter().enumerate().skip(1) {
        let mut upstream = document.routing.upstreams[0].clone();
        upstream.id = index as u64 + 1;
        document.routing.upstreams.push(upstream);
        let mut target = document.routing.routes[0].targets[0].clone();
        target.id = index as u64 + 2;
        target.upstream_id = index as u64 + 1;
        target.upstream_model = "large-provider".into();
        target.priority = index as u16;
        document.routing.routes[0].targets.push(target);
        let mut contract = contracts[1].clone();
        contract.upstream_id = index as u64 + 1;
        contract.max_output_tokens = output_cap;
        contracts.push(contract);
    }
    ModelGateway::new_with_provider_policy(
        f.pool.clone(),
        Arc::new(
            routing::Router::new(
                document.routing,
                Arc::new(PriceSnapshot::compile(document.pricing).unwrap()),
            )
            .unwrap(),
        ),
        vec![UpstreamCredential {
            reference: CredentialRef { id: 7, revision: 1 },
            secret: "synthetic-selected-bound-provider-key".into(),
        }],
        BTreeMap::from([(f.key_id, "allowed".into())]),
        original.limits.clone(),
        original.bridge.policy,
        ProviderPolicy::new(contracts, GLOBAL_INPUT).unwrap(),
    )
    .unwrap()
}

#[sqlx::test(migrations = false)]
async fn selected_bound_request_aware_selection_precedes_attempt_limit(pool: PgPool) {
    let f = fixture(pool, 2_000_000).await;
    for (index, (limit, output, expected_route, bound, fallback_count)) in [
        (1, SMALL_OUTPUT, "r1-t1-u1", SMALL_INPUT, 0),
        (1, SMALL_OUTPUT + 1, "r1-t3-u2", GLOBAL_INPUT, 0),
        (2, SMALL_OUTPUT + 1, "r1-t3-u2", GLOBAL_INPUT, 1),
    ]
    .into_iter()
    .enumerate()
    {
        let g = request_aware_gateway(&f, limit, [SMALL_OUTPUT, GLOBAL_OUTPUT, GLOBAL_OUTPUT]);
        let id = format!("request-aware-selection-{index}");
        let (context, request) = admit(&g, &f, &id, "small-model", output).await;
        let route = g.bridge.select(&context, &request).await.unwrap();
        assert_eq!(route.id, expected_route);
        assert_eq!(selected_bound(&g, &id), bound);
        assert_eq!(requests(&f.pool).await, index as i64);

        let reservation = g.bridge.reserve(&context, &route, &request).await.unwrap();
        let charge = receipt(&g, &id).await;
        assert_eq!(charge.reserved, bound);
        assert_eq!(charge.price.model, "small-model");
        let contract: serde_json::Value = sqlx::query_scalar(
            "SELECT detail FROM core_charging.usage_events WHERE request_id=$1 AND event_id='reservation-contract:v1'",
        )
        .bind(&id)
        .fetch_one(&f.pool)
        .await
        .unwrap();
        assert_eq!(contract["binding"]["route_id"], expected_route);
        if fallback_count == 0 {
            assert!(contract.get("fallbacks").is_none());
        } else {
            let fallbacks = contract["fallbacks"].as_array().unwrap();
            assert_eq!(fallbacks.len(), fallback_count);
            assert_eq!(fallbacks[0]["binding"]["route_id"], "r1-t4-u3");
        }
        g.bridge
            .finalize(&reservation, &terminal(&id, &route, usage(2)))
            .await
            .unwrap();
        assert_balance(&f, 2_000_000 - 2 * (index as i64 + 1), 0).await;
    }
}

#[sqlx::test(migrations = false)]
async fn selected_bound_request_aware_retry_keeps_one_reservation(pool: PgPool) {
    let f = fixture(pool, 2_000_000).await;
    let g = request_aware_gateway(&f, 2, [SMALL_OUTPUT, GLOBAL_OUTPUT, GLOBAL_OUTPUT]);
    let (context, request) = admit(
        &g,
        &f,
        "request-aware-retry",
        "small-model",
        SMALL_OUTPUT + 1,
    )
    .await;
    let route = g.bridge.select(&context, &request).await.unwrap();
    assert_eq!(route.id, "r1-t3-u2");
    let reservation = g.bridge.reserve(&context, &route, &request).await.unwrap();
    g.bridge
        .dispatching(&context, &route, &request.upstream_body(&route).unwrap())
        .await
        .unwrap();
    let next = g
        .bridge
        .failed(
            &context,
            &request,
            &route,
            relay::AttemptFailure {
                failure: routing::Failure {
                    kind: routing::FailureKind::Connect,
                    delivery: routing::DeliveryState::NotSent,
                },
                http_status: None,
                response_sha256: None,
            },
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(next.id, "r1-t4-u3");
    g.bridge
        .dispatching(&context, &next, &request.upstream_body(&next).unwrap())
        .await
        .unwrap();
    let mut report = terminal(&reservation.id, &next, usage(2));
    report.attempts = 2;
    g.bridge.finalize(&reservation, &report).await.unwrap();
    assert_eq!(requests(&f.pool).await, 1);
    let dispatches: Vec<serde_json::Value> = sqlx::query_scalar(
        "SELECT detail FROM core_charging.usage_events WHERE request_id=$1 AND event_id LIKE 'route-dispatch:%' ORDER BY event_id",
    )
    .bind(&reservation.id)
    .fetch_all(&f.pool)
    .await
    .unwrap();
    assert_eq!(dispatches.len(), 2);
    assert_eq!(dispatches[0]["number"], 1);
    assert_eq!(dispatches[0]["route_id"], "r1-t3-u2");
    assert_eq!(dispatches[1]["number"], 2);
    assert_eq!(dispatches[1]["route_id"], "r1-t4-u3");
    assert_eq!(receipt(&g, &reservation.id).await.settled, 2);
    assert_balance(&f, 1_999_998, 0).await;
}

#[sqlx::test(migrations = false)]
async fn selected_bound_request_aware_rejects_all_incompatible_without_hold(pool: PgPool) {
    let f = fixture(pool, 2_000_000).await;
    let g = request_aware_gateway(&f, 2, [SMALL_OUTPUT; 3]);
    let (context, request) = admit(
        &g,
        &f,
        "request-aware-no-route",
        "small-model",
        SMALL_OUTPUT + 1,
    )
    .await;
    assert!(matches!(
        g.bridge.select(&context, &request).await,
        Err(RelayError::RouteUnavailable)
    ));
    assert_eq!(requests(&f.pool).await, 0);
    assert_balance(&f, 2_000_000, 0).await;
}

#[sqlx::test(migrations = false)]
async fn selected_bound_output_over_model_cap_is_rejected_before_any_hold(pool: PgPool) {
    let f = fixture(pool, 70_000).await;
    let g = gateway(&f, EXTERNAL_BASE, contexts(SMALL_INPUT));
    let (context, request) = admit(
        &g,
        &f,
        "excess-small-output",
        "small-model",
        SMALL_OUTPUT + 1,
    )
    .await;
    assert!(matches!(
        g.bridge.select(&context, &request).await,
        Err(RelayError::RouteUnavailable)
    ));
    assert_eq!(requests(&f.pool).await, 0);
    assert_balance(&f, 70_000, 0).await;
    // A larger request remains selectable for the other model in this gateway.
    let (context, request) =
        admit(&g, &f, "valid-large-output", "large-model", GLOBAL_OUTPUT).await;
    assert!(g.bridge.select(&context, &request).await.is_ok());
    assert_eq!(requests(&f.pool).await, 0);
}

#[sqlx::test(migrations = false)]
async fn selected_bound_external_contract_must_match_every_binding_field(pool: PgPool) {
    let f = fixture(pool, 70_000).await;
    for index in 0..5 {
        let mut contracts = contexts(SMALL_INPUT);
        match index {
            0 => contracts.clear(),
            1 => contracts[0].upstream_id = 2,
            2 => contracts[0].upstream_model = "different-provider-model".into(),
            3 => contracts[0].protocol = Protocol::OpenAiResponses,
            4 => contracts[0].endpoint = "https://different-bound.example/v1".into(),
            _ => unreachable!(),
        }
        let g = gateway(&f, EXTERNAL_BASE, contracts);
        let (context, request) = admit(
            &g,
            &f,
            &format!("invalid-binding-{index}"),
            "small-model",
            1,
        )
        .await;
        assert!(matches!(
            g.bridge.select(&context, &request).await,
            Err(RelayError::Unsupported(_) | RelayError::RouteUnavailable)
        ));
        assert_eq!(requests(&f.pool).await, 0);
        assert_balance(&f, 70_000, 0).await;
    }
}

#[sqlx::test(migrations = false)]
async fn verified_anthropic_output_limit_violation_blocks_future_dispatch_only_for_that_model(
    pool: PgPool,
) {
    let f = fixture(pool, 300_000).await;
    let mut provider_contexts = contexts(SMALL_INPUT);
    let g = gateway(&f, EXTERNAL_BASE, provider_contexts.clone());
    let mut document = g.bridge.routing.catalog_document().unwrap();
    document.routing.version += 1;
    document.routing.upstreams[0].protocol = Protocol::AnthropicMessages;
    for context in &mut provider_contexts {
        context.protocol = Protocol::AnthropicMessages;
    }
    g.bridge
        .provider_policy
        .publish_contexts(document.routing.version, provider_contexts, GLOBAL_INPUT)
        .unwrap();
    g.bridge
        .routing
        .publish(
            g.bridge.routing.version().unwrap(),
            document.routing,
            Arc::new(PriceSnapshot::compile(document.pricing).unwrap()),
        )
        .unwrap();

    let (context, request) = admit(&g, &f, "violating-output-limit", "small-model", 1).await;
    let route = g.bridge.select(&context, &request).await.unwrap();
    let reservation = g.bridge.reserve(&context, &route, &request).await.unwrap();
    let raw_usage = relay::Usage {
        output_tokens: Some(2),
        ..usage(2)
    };
    let checkpoint = OutputCheckpoint {
        sequence: 1,
        packet_sha256: [3; 32],
        packet_bytes: 128,
        usage: raw_usage.clone(),
        terminal_observed: true,
    };
    assert_eq!(
        g.bridge.persist_output(&reservation, &checkpoint).await,
        Err(RelayError::SettlementPending)
    );
    let observed: serde_json::Value = sqlx::query_scalar(
        "SELECT detail FROM core_charging.usage_events WHERE request_id=$1 AND event_id='provider-observation:terminal'",
    )
    .bind(&reservation.id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(
        observed["raw_usage"],
        serde_json::to_value(raw_usage).unwrap()
    );
    assert_eq!(receipt(&g, &reservation.id).await.settled, 0);

    let (next, request) = admit(&g, &f, "repeat-output-limit", "small-model", 1).await;
    assert!(matches!(
        g.bridge.select(&next, &request).await,
        Err(RelayError::RouteUnavailable)
    ));
    let (other, request) = admit(&g, &f, "other-output-limit", "large-model", 1).await;
    assert!(g.bridge.select(&other, &request).await.is_ok());
    assert_eq!(requests(&f.pool).await, 1);
}

#[sqlx::test(migrations = false)]
async fn selected_bound_bad_terminal_and_unknown_usage_keep_original_hold(pool: PgPool) {
    // @context-fold begin selected-bound-observation-is-audit-only
    let f = fixture(pool, 300_000).await;
    let g = gateway(&f, EXTERNAL_BASE, contexts(SMALL_INPUT));
    let invalid = [
        relay::Usage {
            upstream_cost_atto_usd: Some(123),
            ..usage(SMALL_INPUT as u64 + 1)
        },
        relay::Usage {
            input_tokens: Some(37),
            output_tokens: Some(40),
            cached_input_tokens: Some(0),
            reasoning_output_tokens: Some(30),
            ..relay::Usage::default()
        },
        relay::Usage {
            input_tokens: Some(1),
            output_tokens: Some(1),
            ..relay::Usage::default()
        },
        relay::Usage::default(),
    ];
    let cases = invalid.len() as i64;
    for (index, observed) in invalid.into_iter().enumerate() {
        let id = format!("unknown-selected-{index}");
        let (context, request) = admit(&g, &f, &id, "small-model", 1).await;
        let route = g.bridge.select(&context, &request).await.unwrap();
        let reservation = g.bridge.reserve(&context, &route, &request).await.unwrap();
        let original = receipt(&g, &id).await;
        assert_eq!((original.reserved, original.settled), (SMALL_INPUT, 0));
        let worker = g.bridge.active.lock().unwrap().get(&id).unwrap().worker;
        let raw_usage = serde_json::to_value(&observed).unwrap();
        let finalize_only = observed == relay::Usage::default();
        let checkpoint = OutputCheckpoint {
            sequence: 1,
            packet_sha256: [3; 32],
            packet_bytes: 128,
            usage: observed,
            terminal_observed: true,
        };
        for _ in 0..2 {
            let result = if finalize_only {
                g.bridge
                    .finalize(
                        &reservation,
                        &terminal(&id, &route, checkpoint.usage.clone()),
                    )
                    .await
            } else {
                g.bridge.persist_output(&reservation, &checkpoint).await
            };
            assert!(matches!(result, Err(RelayError::SettlementPending)));
        }
        let observation: serde_json::Value = sqlx::query_scalar(
            "SELECT detail FROM core_charging.usage_events WHERE request_id=$1 AND event_id='provider-observation:terminal'",
        )
        .bind(&id)
        .fetch_one(&f.pool)
        .await
        .unwrap();
        assert_eq!(
            observation,
            json!({
                "kind": "provider_observation",
                "provider_complete": true,
                "settlement_eligible": false,
                "route_id": route.id,
                "raw_usage": raw_usage,
                "input_token_ceiling": SMALL_INPUT,
                "output_token_ceiling": request.max_output_tokens,
            })
        );
        let audited = receipt(&g, &id).await;
        if finalize_only {
            assert_eq!(audited.state, "reconcile");
        } else {
            assert_eq!(audited.state, original.state);
            assert_eq!(audited.revision, original.revision);
        }
        assert_eq!(audited.reserved, original.reserved);
        assert_eq!(audited.settled, original.settled);
        assert_eq!(audited.usage, original.usage);
        let mut stale_worker = worker;
        stale_worker[0] ^= 1;
        assert_eq!(
            g.bridge
                .charging
                .record_provider_observation(
                    &id,
                    &stale_worker,
                    &route.id,
                    &raw_usage,
                    SMALL_INPUT,
                    request.max_output_tokens,
                )
                .await,
            Err(charging::Error::StaleWorker)
        );
        let mut changed_usage = raw_usage.clone();
        changed_usage["input_tokens"] = json!(0);
        assert_eq!(
            g.bridge
                .charging
                .record_provider_observation(
                    &id,
                    &worker,
                    &route.id,
                    &changed_usage,
                    SMALL_INPUT,
                    request.max_output_tokens,
                )
                .await,
            Err(charging::Error::Conflict)
        );
        assert_eq!(checkpoint_rows(&f.pool, &id).await, 0);
        assert!(matches!(
            g.bridge
                .finalize(&reservation, &terminal(&id, &route, checkpoint.usage))
                .await,
            Err(RelayError::SettlementPending)
        ));
        let after = receipt(&g, &id).await;
        assert_eq!(
            (after.state.as_str(), after.reserved, after.settled),
            ("reconcile", SMALL_INPUT, 0)
        );
        assert_eq!(after.price, original.price);
        assert_eq!(after.usage, original.usage);
        let observation_count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM core_charging.usage_events WHERE request_id=$1 AND event_id='provider-observation:terminal'",
        )
        .bind(&id)
        .fetch_one(&f.pool)
        .await
        .unwrap();
        assert_eq!(observation_count, 1);
        let recorded: serde_json::Value = sqlx::query_scalar(
            "SELECT detail FROM core_charging.usage_events WHERE request_id=$1 AND event_id='provider-observation:terminal'",
        )
        .bind(&id)
        .fetch_one(&f.pool)
        .await
        .unwrap();
        assert_eq!(recorded, observation);
        assert!(matches!(
            g.bridge.reserve(&context, &route, &request).await,
            Err(RelayError::Conflict)
        ));
        assert_eq!(requests(&f.pool).await, index as i64 + 1);
        assert_balance(
            &f,
            300_000 - SMALL_INPUT * (index as i64 + 1),
            SMALL_INPUT * (index as i64 + 1),
        )
        .await;
    }
    assert_eq!(
        g.reconcile_completed_streams_page(10, None)
            .await
            .map(|page| (page.settled, page.next))
            .unwrap(),
        (0, None)
    );
    let accepted_events: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM core_charging.usage_events WHERE event_id='final' OR event_id LIKE 'usage:%'",
    )
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(accepted_events, 0);
    let open_holds: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM core_charging.ledger_holds WHERE NOT closed AND captured=0 AND refunded=0",
    )
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(open_holds, cases);
    assert_balance(&f, 300_000 - cases * SMALL_INPUT, cases * SMALL_INPUT).await;
    // @context-fold end selected-bound-observation-is-audit-only
}

#[sqlx::test(migrations = false)]
async fn selected_bound_loopback_keeps_global_synthetic_reservation(pool: PgPool) {
    let f = fixture(pool, 2_000_000).await;
    let g = gateway(&f, "http://127.0.0.1:1/v1", vec![]);
    let (context, request) = admit(&g, &f, "synthetic-global", "small-model", 1).await;
    let route = g.bridge.select(&context, &request).await.unwrap();
    assert_eq!(selected_bound(&g, &context.request_id), GLOBAL_INPUT);
    let reservation = g.bridge.reserve(&context, &route, &request).await.unwrap();
    assert_eq!(receipt(&g, &reservation.id).await.reserved, GLOBAL_INPUT);
    assert_balance(&f, 2_000_000 - GLOBAL_INPUT, GLOBAL_INPUT).await;
}

#[sqlx::test(migrations = false)]
async fn selected_bound_recovery_uses_old_terminal_price_after_contract_change(pool: PgPool) {
    let f = fixture(pool, 70_000).await;
    let g = gateway(&f, EXTERNAL_BASE, contexts(SMALL_INPUT));
    let (context, request) = admit(&g, &f, "frozen-selected", "small-model", 1).await;
    let route = g.bridge.select(&context, &request).await.unwrap();
    let reservation = g.bridge.reserve(&context, &route, &request).await.unwrap();
    let original = receipt(&g, &reservation.id).await;
    g.bridge
        .persist_output(
            &reservation,
            &OutputCheckpoint {
                sequence: 1,
                packet_sha256: [4; 32],
                packet_bytes: 128,
                usage: usage(60_000),
                terminal_observed: true,
            },
        )
        .await
        .unwrap();
    let worker = g.bridge.active.lock().unwrap()[&reservation.id].worker;
    g.bridge
        .charging
        .mark_unknown(&reservation.id, &worker)
        .await
        .unwrap();
    let restarted = gateway(&f, EXTERNAL_BASE, contexts(32_768));
    assert_eq!(
        restarted
            .reconcile_completed_streams_page(10, None)
            .await
            .map(|page| (page.settled, page.next))
            .unwrap(),
        (1, None)
    );
    let settled = receipt(&restarted, &reservation.id).await;
    assert_eq!(
        (settled.state.as_str(), settled.reserved, settled.settled),
        ("settled", SMALL_INPUT, 60_000)
    );
    assert_eq!(settled.price, original.price);
    assert_eq!(requests(&f.pool).await, 1);
    assert_balance(&f, 10_000, 0).await;
}

#[sqlx::test(migrations = false)]
async fn legacy_wallet_gateway_uses_estimate_then_settles_authorized_debt(pool: PgPool) {
    legacy_wallet_gateway_debt(pool, false).await;
}

#[sqlx::test(migrations = false)]
async fn legacy_wallet_gateway_derives_native_bound_then_settles_authorized_debt(pool: PgPool) {
    legacy_wallet_gateway_debt(pool, true).await;
}

async fn legacy_wallet_gateway_debt(pool: PgPool, derive_native_reservation: bool) {
    let f = fixture(pool, 6000).await;
    let original = gateway(&f, EXTERNAL_BASE, contexts(SMALL_INPUT));
    let mut document = original.bridge.routing.catalog_document().unwrap();
    document.routing.routes.truncate(1);
    document.pricing.rules.truncate(1);
    document.pricing.rules[0].rounding = Some(routing::TokenRounding::LegacyGoRatioV1);
    let source = serde_json::from_value(json!({
        "source_revision": charging::legacy_precharge::SOURCE_REVISION,
        "upstream_id": 1, "upstream_model": "small-provider", "model": "small-model",
        "preconsumed_tokens": 5000, "count_token": true, "get_media_token": true,
        "get_media_token_not_stream": false, "source_free_model": false,
        "operator_max_billable": if derive_native_reservation { 0 } else { 100000 },
        "derive_native_reservation": derive_native_reservation
    }))
    .unwrap();
    let g = ModelGateway::new_with_provider_policy(
        f.pool.clone(),
        Arc::new(
            routing::Router::new(
                document.routing,
                Arc::new(PriceSnapshot::compile(document.pricing).unwrap()),
            )
            .unwrap(),
        ),
        vec![UpstreamCredential {
            reference: CredentialRef { id: 7, revision: 1 },
            secret: "synthetic-legacy-precharge-key".into(),
        }],
        BTreeMap::from([(f.key_id, "allowed".into())]),
        original.limits.clone(),
        original.bridge.policy,
        ProviderPolicy::new(contexts(SMALL_INPUT), GLOBAL_INPUT).unwrap(),
    )
    .unwrap()
    .with_legacy_precharge(vec![source])
    .unwrap();
    let (context, request) = admit(&g, &f, "legacy-gateway-debt", "small-model", 1).await;
    let route = g.bridge.select(&context, &request).await.unwrap();
    let reservation = g.bridge.reserve(&context, &route, &request).await.unwrap();
    let held = receipt(&g, &reservation.id).await;
    let (_, proof) = g
        .bridge
        .charging
        .reservation_contract(&reservation.id)
        .await
        .unwrap();
    let authorization = proof.legacy_precharge().unwrap();
    assert_eq!(
        authorization.derives_native_reservation(),
        derive_native_reservation
    );
    let expected_cap = if derive_native_reservation {
        held.price
            .reservation_ceiling(charging::ReservationBasis::Tokens {
                input: SMALL_INPUT as u64,
                output: 1,
            })
            .unwrap()
    } else {
        100000
    };
    assert_eq!(authorization.max_billable(), expected_cap);
    assert_eq!(held.reserved, 5001);
    assert_balance(&f, 999, 5001).await;
    g.bridge
        .dispatching(&context, &route, &request.upstream_body(&route).unwrap())
        .await
        .unwrap();
    g.bridge
        .finalize(
            &reservation,
            &terminal(&reservation.id, &route, usage(7000)),
        )
        .await
        .unwrap();
    let settled = receipt(&g, &reservation.id).await;
    assert_eq!(settled.state, "settled");
    assert_eq!(settled.settled, 7000);
    let balance = f.ledger.balance(f.account).await.unwrap();
    assert_eq!(
        (
            balance.available_units,
            balance.debt_units,
            balance.reserved_units
        ),
        (-1000, -1000, 0)
    );
    assert_balance(&f, -1000, 0).await;
}

#[sqlx::test(migrations = false)]
async fn derived_legacy_free_gateway_keeps_native_zero_reservation(pool: PgPool) {
    let f = fixture(pool, 0).await;
    let original = gateway(&f, EXTERNAL_BASE, contexts(SMALL_INPUT));
    let mut document = original.bridge.routing.catalog_document().unwrap();
    document.routing.routes.truncate(1);
    document.pricing.rules.truncate(1);
    document.pricing.rules[0].rates = TokenRates {
        input: 0,
        output: 0,
        cache_read: 0,
        cache_write: 0,
        request: 0,
    };
    document.pricing.rules[0].rounding = Some(routing::TokenRounding::LegacyGoRatioV1);
    let source = serde_json::from_value(json!({
        "source_revision": charging::legacy_precharge::SOURCE_REVISION,
        "upstream_id": 1, "upstream_model": "small-provider", "model": "small-model",
        "preconsumed_tokens": 5000, "count_token": true, "get_media_token": true,
        "get_media_token_not_stream": false, "source_free_model": true,
        "operator_max_billable": 0,
        "derive_native_reservation": true
    }))
    .unwrap();
    let g = ModelGateway::new_with_provider_policy(
        f.pool.clone(),
        Arc::new(
            routing::Router::new(
                document.routing,
                Arc::new(PriceSnapshot::compile(document.pricing).unwrap()),
            )
            .unwrap(),
        ),
        vec![UpstreamCredential {
            reference: CredentialRef { id: 7, revision: 1 },
            secret: "synthetic-legacy-precharge-key".into(),
        }],
        BTreeMap::from([(f.key_id, "allowed".into())]),
        original.limits.clone(),
        original.bridge.policy,
        ProviderPolicy::new(contexts(SMALL_INPUT), GLOBAL_INPUT).unwrap(),
    )
    .unwrap()
    .with_legacy_precharge(vec![source])
    .unwrap();
    let (context, request) = admit(&g, &f, "legacy-derived-free", "small-model", 1).await;
    let route = g.bridge.select(&context, &request).await.unwrap();
    let reservation = g.bridge.reserve(&context, &route, &request).await.unwrap();
    let (held, proof) = g
        .bridge
        .charging
        .reservation_contract(&reservation.id)
        .await
        .unwrap();
    assert_eq!(held.reserved, 0);
    assert!(proof.legacy_precharge().is_none());
    assert_balance(&f, 0, 0).await;
}

#[sqlx::test(migrations = false)]
async fn upstream_cost_gateway_finalizes_reconcile_without_extra_hold(pool: PgPool) {
    let f = fixture(pool, 1_000_000).await;
    // Numeric-loopback synthetic billing is the supported fixture contract.
    // External cost billing still requires a supplier-enforced budget.
    let original = gateway(&f, "http://127.0.0.1:1/v1", vec![]);
    let mut document = original.bridge.routing.catalog_document().unwrap();
    document.routing.routes.truncate(1);
    document.routing.routes[0].model = "openrouter/fusion".into();
    document.routing.routes[0].targets[0].upstream_model = "openrouter/fusion".into();
    document.pricing.rules.truncate(1);
    document.pricing.rules[0].model = "openrouter/fusion".into();
    document.pricing.rules[0].billing_mode = BillingMode::UpstreamCost;
    document.pricing.rules[0].rates = TokenRates {
        input: 0,
        output: 0,
        cache_read: 0,
        cache_write: 0,
        request: 0,
    };
    let g = ModelGateway::new_with_provider_policy(
        f.pool.clone(),
        Arc::new(
            routing::Router::new(
                document.routing,
                Arc::new(PriceSnapshot::compile(document.pricing).unwrap()),
            )
            .unwrap(),
        ),
        vec![UpstreamCredential {
            reference: CredentialRef { id: 7, revision: 1 },
            secret: "synthetic-measured-cost-provider-key".into(),
        }],
        BTreeMap::from([(f.key_id, "allowed".into())]),
        original.limits.clone(),
        original.bridge.policy,
        ProviderPolicy::new(vec![], GLOBAL_INPUT).unwrap(),
    )
    .unwrap();
    let (context, request) =
        admit(&g, &f, "measured-gateway-reconcile", "openrouter/fusion", 1).await;
    let route = g.bridge.select(&context, &request).await.unwrap();
    let reservation = g.bridge.reserve(&context, &route, &request).await.unwrap();
    g.bridge
        .dispatching(&context, &route, &request.upstream_body(&route).unwrap())
        .await
        .unwrap();
    let worker = g.bridge.active.lock().unwrap()[&reservation.id].worker;
    g.bridge
        .charging
        .mark_unknown(&reservation.id, &worker)
        .await
        .unwrap();
    let mut observed = usage(7);
    observed.upstream_cost_atto_usd = crate::upstream_cost::parse_usd("0.000040");
    g.bridge
        .finalize(&reservation, &terminal(&reservation.id, &route, observed))
        .await
        .unwrap();
    let settled = receipt(&g, &reservation.id).await;
    assert_eq!(settled.state, "settled");
    assert_eq!(settled.settled, 20);
    assert_balance(&f, 999_980, 0).await;
    let receipt_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM core_charging.usage_events WHERE request_id=$1 AND event_id='model-provider-terminal:v1'",
    ).bind(&reservation.id).fetch_one(&f.pool).await.unwrap();
    assert_eq!(receipt_count, 1);
}

#[sqlx::test(migrations = false)]
async fn selected_bound_http_recovery_requires_matching_terminal_and_checkpoint(pool: PgPool) {
    let f = fixture(pool, 400_000).await;
    let g = gateway(&f, EXTERNAL_BASE, contexts(SMALL_INPUT));
    let mut ids = Vec::new();
    for (name, checkpoint_tokens, matching_route) in [
        ("http-terminal-matched", Some(17), true),
        ("http-terminal-before-funding", None, true),
        ("http-terminal-audit-only", None, true),
        ("http-terminal-mismatch", Some(18), true),
        ("http-terminal-wrong-route", Some(17), false),
    ] {
        let (context, request) = admit(&g, &f, name, "small-model", 1).await;
        let route = g.bridge.select(&context, &request).await.unwrap();
        let reservation = g.bridge.reserve(&context, &route, &request).await.unwrap();
        let id = reservation.id;
        g.bridge
            .dispatching(&context, &route, &request.upstream_body(&route).unwrap())
            .await
            .unwrap();
        let worker = g.bridge.active.lock().unwrap()[&id].worker;
        g.bridge
            .persist_provider_observation(
                &id,
                &worker,
                if matching_route {
                    &route.id
                } else {
                    "other-route"
                },
                usage(17),
                SMALL_INPUT,
                1,
            )
            .await
            .unwrap();
        if name == "http-terminal-before-funding" {
            let (charge, proof) = g.bridge.charging.reservation_contract(&id).await.unwrap();
            let normalized =
                super::billing::frozen_priced_usage(&proof, &charge, usage(17)).unwrap();
            for _ in 0..2 {
                g.bridge
                    .charging
                    .record_model_terminal(&id, &worker, &route.id, normalized)
                    .await
                    .unwrap();
            }
        } else if let Some(tokens) = checkpoint_tokens {
            let (charge, proof) = g.bridge.charging.reservation_contract(&id).await.unwrap();
            let normalized =
                super::billing::frozen_priced_usage(&proof, &charge, usage(tokens)).unwrap();
            g.bridge
                .charging
                .checkpoint(&id, &worker, "provider-final", normalized)
                .await
                .unwrap();
        }
        g.bridge.charging.mark_unknown(&id, &worker).await.unwrap();
        assert_eq!(checkpoint_rows(&f.pool, &id).await, 0);
        ids.push(id);
    }
    let restarted = gateway(&f, EXTERNAL_BASE, contexts(32_768));
    assert_eq!(
        restarted
            .reconcile_completed_streams_page(10, None)
            .await
            .map(|page| (page.settled, page.next))
            .unwrap(),
        (2, None)
    );
    for id in &ids[..2] {
        let settled = receipt(&restarted, id).await;
        assert_eq!((settled.state.as_str(), settled.settled), ("settled", 17));
    }
    for id in &ids[2..] {
        let pending = receipt(&restarted, id).await;
        assert_eq!(
            (pending.state.as_str(), pending.reserved, pending.settled),
            ("reconcile", SMALL_INPUT, 0)
        );
    }
    assert_eq!(
        restarted
            .reconcile_completed_streams_page(10, None)
            .await
            .map(|page| (page.settled, page.next))
            .unwrap(),
        (0, None)
    );
    assert_balance(&f, 400_000 - 34 - 3 * SMALL_INPUT, 3 * SMALL_INPUT).await;
}

// @context-fold begin prepared-reservation-pg-tests
#[sqlx::test(migrations = false)]
async fn prepared_contract_is_durable_and_binds_wire_before_another_hold(pool: PgPool) {
    let f = fixture(pool, 2_000_000).await;
    let g = gateway(&f, EXTERNAL_BASE, contexts(SMALL_INPUT));
    let (context, request) = admit(&g, &f, "prepared-wire", "small-model", SMALL_OUTPUT).await;
    let route = g.bridge.select(&context, &request).await.unwrap();
    let body = request.upstream_body(&route).unwrap();
    let reservation = g
        .bridge
        .reserve_prepared(&context, &route, &request, &body, None)
        .await
        .unwrap();
    let charge = receipt(&g, &reservation.id).await;
    let detail: serde_json::Value = sqlx::query_scalar(
        "SELECT detail FROM core_charging.usage_events WHERE request_id=$1 AND event_id='reservation-contract:v1'",
    ).bind(&charge.id).fetch_one(&f.pool).await.unwrap();
    assert_eq!(detail["kind"], "model_reservation_contract");
    assert_eq!(detail["mode"], "context_max");
    assert_eq!(detail["bounds"]["input"], SMALL_INPUT);
    assert_eq!(detail["bounds"]["requested_output"], SMALL_OUTPUT);
    assert!(detail.get("usage").is_none());
    assert!(detail.get("counter").unwrap().is_null());
    let (frozen, _) = g
        .bridge
        .charging
        .reservation_contract(&charge.id)
        .await
        .unwrap();
    assert_eq!(frozen.price, charge.price);
    let mut changed = body.clone();
    changed.push(b' ');
    assert!(
        g.bridge
            .reserve_prepared(&context, &route, &request, &changed, None)
            .await
            .is_err()
    );
    assert_eq!(requests(&f.pool).await, 1);
    assert_balance(&f, 2_000_000 - SMALL_INPUT, SMALL_INPUT).await;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM core_charging.usage_events WHERE request_id=$1 AND event_id='reservation-contract:v1'")
        .bind(&charge.id).fetch_one(&f.pool).await.unwrap();
    assert_eq!(count, 1);
    // The output is free in this fixture. An amount-only limit would allow it.
    let worker = g.bridge.active.lock().unwrap()[&reservation.id].worker;
    let invalid = charging::Usage {
        output: i64::from(SMALL_OUTPUT) + 1,
        ..Default::default()
    };
    assert!(
        g.bridge
            .charging
            .checkpoint(&charge.id, &worker, "bound-test", invalid)
            .await
            .is_err()
    );
    assert!(
        g.bridge
            .charging
            .settle(&charge.id, &worker, invalid, charging::Outcome::Completed)
            .await
            .is_err()
    );
    assert_balance(&f, 2_000_000 - SMALL_INPUT, SMALL_INPUT).await;
    f.pool.close().await;
}

#[sqlx::test(migrations = false)]
async fn prepared_contract_insert_failure_rolls_back_request_budget_and_hold(pool: PgPool) {
    let f = fixture(pool, 2_000_000).await;
    let mut setup = f.pool.begin().await.unwrap();
    sqlx::query("SET TRANSACTION ISOLATION LEVEL SERIALIZABLE")
        .execute(&mut *setup)
        .await
        .unwrap();
    sqlx::query("INSERT INTO core_charging.budgets(scope,account_id,issuer_user_id,period,limit_credits) VALUES('account',$1,7,'day',2000000)")
        .bind(f.account).execute(&mut *setup).await.unwrap();
    setup.commit().await.unwrap();
    sqlx::raw_sql("CREATE FUNCTION public.reject_reservation_contract() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN IF NEW.event_id='reservation-contract:v1' THEN RAISE EXCEPTION 'synthetic contract failure'; END IF; RETURN NEW; END $$; CREATE TRIGGER reject_reservation_contract BEFORE INSERT ON core_charging.usage_events FOR EACH ROW EXECUTE FUNCTION public.reject_reservation_contract();")
        .execute(&f.pool).await.unwrap();
    let g = gateway(&f, EXTERNAL_BASE, contexts(SMALL_INPUT));
    let (context, request) = admit(&g, &f, "prepared-rollback", "small-model", SMALL_OUTPUT).await;
    let route = g.bridge.select(&context, &request).await.unwrap();
    assert!(g.bridge.reserve(&context, &route, &request).await.is_err());
    assert_eq!(requests(&f.pool).await, 0);
    let events: i64 = sqlx::query_scalar("SELECT count(*) FROM core_charging.usage_events")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert_eq!(events, 0);
    let budget_checks: i64 = sqlx::query_scalar("SELECT count(*) FROM core_charging.budget_checks")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert_eq!(budget_checks, 0);
    assert_balance(&f, 2_000_000, 0).await;
    f.pool.close().await;
}
#[sqlx::test(migrations = false)]
async fn prepared_contract_concurrent_admission_preserves_prior_hold(pool: PgPool) {
    let f = Arc::new(fixture(pool, 160).await);
    let old = gateway(&f, EXTERNAL_BASE, contexts(64));
    let (context, request) = admit(&old, &f, "old-unresolved-hold", "small-model", 8).await;
    old.bridge.select(&context, &request).await.unwrap();
    let (worker, spec) = {
        let active = old.bridge.active.lock().unwrap();
        let operation = &active[&context.request_id];
        let selected = operation.selected.as_ref().unwrap();
        (
            operation.worker,
            charging::Request {
                id: context.request_id.clone(),
                fingerprint: operation.fingerprint,
                price: selected.price.clone(),
                reserve: 64,
                lease_seconds: 30,
                maximum_seconds: 30,
            },
        )
    };
    // Exercise the actual historical path. Never delete a newly created proof
    // and pretend that the resulting row is a pre-R1 liability.
    old.bridge
        .charging
        .reserve_model_with_context(
            &f.key,
            &spec,
            &worker,
            None,
            charging::ReservationBasis::Tokens {
                input: 64,
                output: 8,
            },
        )
        .await
        .unwrap();
    assert!(old.bridge.charging.start(&spec.id, &worker).await.unwrap());
    let reservation = relay::Reservation { id: spec.id };
    old.bridge
        .charging
        .mark_unknown(&reservation.id, &worker)
        .await
        .unwrap();
    let before: serde_json::Value =
        sqlx::query_scalar("SELECT to_jsonb(r) FROM core_charging.requests r WHERE id=$1")
            .bind(&reservation.id)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    let original_evidence =
        prepared_financial_tests::liability_snapshot(&f.pool, &reservation.id).await;
    let legacy_proofs: i64 = sqlx::query_scalar("SELECT count(*) FROM core_charging.usage_events WHERE request_id=$1 AND event_id='reservation-contract:v1'")
        .bind(&reservation.id).fetch_one(&f.pool).await.unwrap();
    assert_eq!(legacy_proofs, 0);
    assert_balance(&f, 96, 64).await;

    let g = Arc::new(gateway_with_output_rate(
        &f,
        EXTERNAL_BASE,
        contexts(24),
        2_000_000,
    ));
    let mut attempts = tokio::task::JoinSet::new();
    for index in 0..8 {
        let g = g.clone();
        let f = f.clone();
        attempts.spawn(async move {
            let id = format!("prepared-concurrent-{index}");
            let (context, request) = admit(&g, &f, &id, "small-model", 8).await;
            let route = g.bridge.select(&context, &request).await.unwrap();
            g.bridge.reserve(&context, &route, &request).await
        });
    }
    let mut successful = 0;
    while let Some(result) = attempts.join_next().await {
        let result = result.unwrap();
        match result {
            Ok(reservation) => {
                successful += 1;
                assert_eq!(receipt(&g, &reservation.id).await.reserved, 32);
            }
            Err(error) => assert_eq!(error, RelayError::NoFunds),
        }
    }
    assert_eq!(successful, 3);
    let (context, request) = admit(&g, &f, "prepared-capacity-exhausted", "small-model", 8).await;
    let route = g.bridge.select(&context, &request).await.unwrap();
    assert!(matches!(
        g.bridge.reserve(&context, &route, &request).await,
        Err(RelayError::NoFunds)
    ));
    assert_eq!(requests(&f.pool).await, 4);
    let proofs: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM core_charging.usage_events WHERE event_id='reservation-contract:v1' AND request_id LIKE 'prepared-concurrent-%'",
    ).fetch_one(&f.pool).await.unwrap();
    assert_eq!(proofs, 3);
    let after: serde_json::Value =
        sqlx::query_scalar("SELECT to_jsonb(r) FROM core_charging.requests r WHERE id=$1")
            .bind(&reservation.id)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(after, before);
    assert_eq!(
        prepared_financial_tests::liability_snapshot(&f.pool, &reservation.id).await,
        original_evidence
    );
    assert_balance(&f, 0, 160).await;
    f.pool.close().await;
}

#[sqlx::test(migrations = false)]
async fn prepared_contract_resolve_waits_for_original_transaction(pool: PgPool) {
    use charging::contract::PreparedReservation;
    let f = fixture(pool, 2_000_000).await;
    let g = gateway(&f, EXTERNAL_BASE, contexts(SMALL_INPUT));
    let (context, request) =
        admit(&g, &f, "prepared-wait-commit", "small-model", SMALL_OUTPUT).await;
    let route = g.bridge.select(&context, &request).await.unwrap();
    let reservation = g.bridge.reserve(&context, &route, &request).await.unwrap();
    let charge = receipt(&g, &reservation.id).await;
    let (worker, fingerprint) = {
        let active = g.bridge.active.lock().unwrap();
        let operation = &active[&reservation.id];
        (operation.worker, operation.fingerprint)
    };
    let detail: serde_json::Value = sqlx::query_scalar(
        "SELECT detail FROM core_charging.usage_events WHERE request_id=$1 AND event_id='reservation-contract:v1'",
    ).bind(&reservation.id).fetch_one(&f.pool).await.unwrap();
    let prepared = PreparedReservation::context_max(
        detail["request_fingerprint"].as_str().unwrap().into(),
        serde_json::from_value(detail["binding"].clone()).unwrap(),
        detail["wire_sha256"].as_str().unwrap().into(),
        serde_json::from_value(detail["bounds"].clone()).unwrap(),
        serde_json::from_value(detail["semantics"].clone()).unwrap(),
    )
    .unwrap();
    let spec = charging::Request {
        id: reservation.id.clone(),
        fingerprint,
        price: charge.price.clone(),
        reserve: charge.reserved,
        lease_seconds: 30,
        maximum_seconds: 30,
    };
    let mut writer = f.pool.begin().await.unwrap();
    sqlx::query("SET TRANSACTION ISOLATION LEVEL SERIALIZABLE")
        .execute(&mut *writer)
        .await
        .unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('core_charging:' || $1,0))")
        .bind(&reservation.id)
        .execute(&mut *writer)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE core_charging.requests SET state='reconcile',revision=revision+1 WHERE id=$1",
    )
    .bind(&reservation.id)
    .execute(&mut *writer)
    .await
    .unwrap();
    let resolving = g.bridge.charging.resolve_prepared_model(
        &spec,
        &worker,
        charging::ReservationBasis::Tokens {
            input: SMALL_INPUT as u64,
            output: u64::from(SMALL_OUTPUT),
        },
        &prepared,
    );
    tokio::pin!(resolving);
    tokio::select! {
        result = &mut resolving => panic!("resolved before original writer committed: {result:?}"),
        _ = tokio::time::sleep(Duration::from_millis(50)) => {}
    }
    writer.commit().await.unwrap();
    let resolved = tokio::time::timeout(Duration::from_secs(3), &mut resolving)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(resolved.state, "reconcile");
    assert_eq!(resolved.revision, charge.revision + 1);
    assert_balance(&f, 2_000_000 - SMALL_INPUT, SMALL_INPUT).await;
    f.pool.close().await;
}
// @context-fold end prepared-reservation-pg-tests

#[path = "model_visibility_tests.rs"]
mod model_visibility_tests;

#[path = "prepared_financial_tests.rs"]
mod prepared_financial_tests;
#[path = "route_failover_tests.rs"]
mod route_failover_tests;

#[path = "legacy_recovery_tests.rs"]
mod legacy_recovery_tests;

#[path = "checkpoint_timeout_tests.rs"]
mod checkpoint_timeout_tests;

#[path = "anthropic_tier_tests.rs"]
mod anthropic_tier_tests;
