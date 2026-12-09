//! Synthetic protocol fixtures; no provider requests or user payloads.
use super::{Event, Limits, RelayError, UpstreamProtocol, decode::Decoder, sse::Frame};
use serde_json::{Value, json};

fn frame(body: Value) -> Frame {
    Frame {
        event: body["type"].as_str().map(str::to_owned),
        data: body.to_string(),
    }
}

fn start() -> Value {
    json!({
        "type": "message_start", "message": {
            "id": "msg_synthetic", "type": "message", "role": "assistant",
            "content": [], "model": "synthetic", "stop_reason": null,
            "stop_sequence": null, "usage": {
                "input_tokens": 13, "output_tokens": 0,
                "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0,
                "service_tier": "standard", "inference_geo": "not_available"
            }
        }
    })
}

#[test]
fn inactive_message_metadata_preserves_the_complete_usage_receipt() {
    // Official Message and BetaMessage fields with no active feature.
    for (name, value) in [
        ("container", Value::Null),
        ("diagnostics", Value::Null),
        ("context_management", Value::Null),
        ("input_transformations", json!([])),
        ("input_transformations", Value::Null),
    ] {
        let mut decoder = Decoder::new(UpstreamProtocol::Anthropic, &Limits::default());
        let mut body = start();
        body["message"][name] = value;
        let events = decoder.frame(frame(body)).unwrap();
        assert!(
            events
                .iter()
                .any(|event| matches!(event, Event::Usage(usage)
            if usage.input_tokens == Some(13) && usage.output_tokens == Some(0)))
        );
        let events = decoder
            .frame(frame(json!({
                "type": "message_delta",
                "delta": {"stop_reason": "end_turn", "stop_details": null},
                "usage": {"input_tokens": 13, "output_tokens": 6,
                    "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0,
                    "output_tokens_details": {"thinking_tokens": 2}}
            })))
            .unwrap();
        assert!(
            events
                .iter()
                .any(|event| matches!(event, Event::Usage(usage)
            if usage.input_tokens == Some(13) && usage.output_tokens == Some(6)
                && usage.reasoning_output_tokens == Some(2)))
        );
        decoder
            .frame(frame(json!({"type": "message_stop"})))
            .unwrap();
        assert!(decoder.is_done());
    }
}

#[test]
fn active_unknown_or_malformed_message_metadata_is_not_discarded() {
    for (name, value) in [
        ("container", json!({"id": "active-container"})),
        (
            "diagnostics",
            json!({"cache_miss_reason": {"type": "synthetic"}}),
        ),
        ("context_management", json!({"applied_edits": []})),
        ("input_transformations", json!([{"type": "synthetic"}])),
        ("input_transformations", json!({})),
        ("input_transformations", json!("")),
        ("input_transformations", json!(false)),
        ("container", json!([])),
        ("diagnostics", json!("")),
        ("unknown_metadata", Value::Null),
        (
            "content",
            json!([{"type": "text", "text": "unexpected first content"}]),
        ),
    ] {
        let mut decoder = Decoder::new(UpstreamProtocol::Anthropic, &Limits::default());
        let mut body = start();
        body["message"][name] = value;
        assert!(decoder.frame(frame(body)).is_err(), "{name}");
        assert!(!decoder.is_done());
    }
}

#[test]
fn typed_error_is_an_upstream_failure_before_or_after_output() {
    for partial in [false, true] {
        let mut decoder = Decoder::new(UpstreamProtocol::Anthropic, &Limits::default());
        if partial {
            decoder.frame(frame(start())).unwrap();
            decoder
                .frame(frame(json!({
                    "type": "content_block_start", "index": 0,
                    "content_block": {"type": "text", "text": ""}
                })))
                .unwrap();
            decoder
                .frame(frame(json!({
                    "type": "content_block_delta", "index": 0,
                    "delta": {"type": "text_delta", "text": "partial synthetic output"}
                })))
                .unwrap();
        }
        for event in [None, Some("message"), Some("error")] {
            let error = decoder
                .frame(Frame {
                    event: event.map(str::to_owned),
                    data: json!({"type": "error", "error": {
                        "type": "overloaded_error", "message": "synthetic private detail"
                    }})
                    .to_string(),
                })
                .unwrap_err();
            assert_eq!(error, RelayError::UpstreamStreamFailed);
            assert!(!error.to_string().contains("synthetic private detail"));
            assert!(!decoder.is_done());
        }
        assert_eq!(decoder.eof().unwrap_err(), RelayError::Truncated);
    }
}

#[test]
fn malformed_or_mismatched_errors_are_rejected() {
    for body in [
        json!({"type": "error", "error": "private detail"}),
        json!({"type": "error", "error": {"type": "overloaded_error"}}),
        json!({"type": "error", "error": {"type": "overloaded_error", "message": 3}}),
        json!({"type": "error", "error": {"message": "private detail"}}),
        json!({"type": "error", "error": {"type": "", "message": "private detail"}}),
        json!({"type": "error", "error": {"type": "overloaded_error", "message": "private"},
            "usage": {"input_tokens": 1, "output_tokens": 1}}),
        json!({"type": "error", "error": {"type": "overloaded_error", "message": "private"},
            "request_id": 7}),
    ] {
        let mut decoder = Decoder::new(UpstreamProtocol::Anthropic, &Limits::default());
        assert!(matches!(
            decoder.frame(frame(body)),
            Err(RelayError::Protocol(_))
        ));
    }
    let mut decoder = Decoder::new(UpstreamProtocol::Anthropic, &Limits::default());
    let mismatched = Frame {
        event: Some("content_block_delta".into()),
        data: r#"{"type":"error","error":{"type":"overloaded_error","message":"private"}}"#.into(),
    };
    assert!(matches!(
        decoder.frame(mismatched),
        Err(RelayError::Protocol(_))
    ));

    let mut decoder = Decoder::new(UpstreamProtocol::Anthropic, &Limits::default());
    let duplicate = Frame {
        event: Some("error".into()),
        data: r#"{"type":"error","error":{"type":"overloaded_error","message":"one"},"error":{"type":"overloaded_error","message":"two"}}"#.into(),
    };
    // Raw duplicate fields may fill the bounded token tape before the final
    // duplicate-key scan. Either rejection must precede a provider Failure.
    let error = decoder.frame(duplicate).unwrap_err();
    assert!(
        matches!(
            error,
            RelayError::Protocol(_) | RelayError::Limit("output block count")
        ),
        "{error:?}"
    );
    assert!(!decoder.is_done());
}

#[test]
fn terminal_metadata_accepts_only_documented_inactive_shapes() {
    for (nested, key, value, accepted) in [
        (false, "context_management", Value::Null, true),
        (false, "input_transformations", Value::Null, true),
        (false, "input_transformations", json!([]), true),
        (true, "container", Value::Null, true),
        (
            false,
            "context_management",
            json!({"applied_edits": []}),
            false,
        ),
        (
            false,
            "input_transformations",
            json!([{"type": "synthetic"}]),
            false,
        ),
        (false, "input_transformations", json!({}), false),
        (true, "container", json!({"id": "active"}), false),
        (false, "diagnostics", Value::Null, false),
        (true, "input_transformations", Value::Null, false),
    ] {
        let mut decoder = Decoder::new(UpstreamProtocol::Anthropic, &Limits::default());
        decoder.frame(frame(start())).unwrap();
        let mut body = json!({
            "type": "message_delta",
            "delta": {"stop_reason": "end_turn", "stop_details": null},
            "usage": {"input_tokens": 13, "output_tokens": 6,
                "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0}
        });
        if nested {
            body["delta"][key] = value;
        } else {
            body[key] = value;
        }
        let result = decoder.frame(frame(body));
        if accepted {
            let events = result.unwrap();
            assert!(
                events
                    .iter()
                    .any(|event| matches!(event, Event::Usage(usage)
                if usage.input_tokens == Some(13) && usage.output_tokens == Some(6)))
            );
            decoder
                .frame(frame(json!({"type": "message_stop"})))
                .unwrap();
            assert!(decoder.is_done());
        } else {
            assert!(result.is_err(), "{key}");
            assert!(!decoder.is_done());
        }
    }
}
