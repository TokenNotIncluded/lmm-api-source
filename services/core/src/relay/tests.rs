use super::{
    ClientProtocol, Event, Limits, RelayError, Request, Route, UpstreamProtocol, Usage,
    decode::Decoder, encode::Encoder, sse::Frame,
};
use serde_json::{Value, json};

#[test]
fn upstream_response_checks_media_encoding_and_stream_specific_limits() {
    use super::upstream_body_limit;
    use axum::http::{HeaderMap, HeaderValue, header};

    let limits = Limits {
        output_bytes: 32,
        upstream_bytes: 64,
        ..Limits::default()
    };
    for (stream, media, cap) in [
        (true, "Text/Event-Stream ; charset=utf-8", 64usize),
        (false, "Application/JSON; charset=utf-8", 32usize),
    ] {
        let mut headers = HeaderMap::new();
        assert!(upstream_body_limit(&headers, None, stream, &limits).is_err());
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(media));
        assert_eq!(
            upstream_body_limit(&headers, Some(cap as u64), stream, &limits).unwrap(),
            cap
        );
        assert!(matches!(
            upstream_body_limit(&headers, Some(cap as u64 + 1), stream, &limits),
            Err(RelayError::Limit(_))
        ));
        assert!(upstream_body_limit(&headers, None, !stream, &limits).is_err());
        headers.insert(
            header::CONTENT_ENCODING,
            HeaderValue::from_static("identity"),
        );
        assert!(upstream_body_limit(&headers, None, stream, &limits).is_ok());
        headers.append(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
        assert!(upstream_body_limit(&headers, None, stream, &limits).is_err());
        headers.remove(header::CONTENT_ENCODING);
        headers.append(header::CONTENT_TYPE, HeaderValue::from_static("text/plain"));
        assert!(upstream_body_limit(&headers, None, stream, &limits).is_err());
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static(if stream {
                "text/event-streaming"
            } else {
                "application/jsonp"
            }),
        );
        assert!(upstream_body_limit(&headers, None, stream, &limits).is_err());
    }
}

#[test]
fn generation_target_deadline_is_opt_in_and_bounded() {
    use std::time::Duration;

    let default = Duration::from_secs(120);
    let limit = Duration::from_secs(210);
    let mut limits = Limits {
        total_timeout: default,
        ..Limits::default()
    };
    assert_eq!(limits.generation_timeout(Some(210_000)), default);
    assert_eq!(limits.generation_default_timeout(), default);
    limits.generation_target_timeout_limit = Some(limit);
    assert!(limits.validate().is_ok());
    assert_eq!(limits.generation_timeout(None), default);
    assert_eq!(limits.generation_timeout(Some(120_000)), default);
    assert_eq!(
        limits.generation_timeout(Some(180_000)),
        Duration::from_secs(180)
    );
    assert_eq!(limits.generation_timeout(Some(u32::MAX)), limit);
    assert_eq!(limits.generation_default_timeout(), limit);
    limits.generation_target_default_timeout = Some(Duration::from_secs(180));
    assert!(limits.validate().is_ok());
    assert_eq!(
        limits.generation_default_timeout(),
        Duration::from_secs(180)
    );
    limits.generation_target_default_timeout = Some(Duration::from_secs(240));
    assert!(limits.validate().is_err());
}

fn input(client: ClientProtocol, stream: bool) -> Request {
    let body = match client {
        ClientProtocol::Chat => {
            json!({"model":"alias","messages":[{"role":"user","content":"hello"}],"stream":stream})
        }
        ClientProtocol::Responses => json!({"model":"alias","input":"hello","stream":stream}),

        ClientProtocol::Anthropic | ClientProtocol::Gemini => {
            unreachable!("native clients require native fixtures")
        }
    };
    Request::parse(
        client,
        &serde_json::to_vec(&body).unwrap(),
        &Limits::default(),
    )
    .unwrap()
}

#[test]
fn reasoning_modifiers_preserve_the_selected_openai_protocol_value() {
    for effort in ["none", "minimal", "low", "medium", "high", "xhigh", "max"] {
        for client in [ClientProtocol::Chat, ClientProtocol::Responses] {
            let body = match client {
                ClientProtocol::Chat => json!({
                    "model":"alias","messages":[{"role":"user","content":"hi"}],
                    "reasoning_effort":effort
                }),
                _ => json!({"model":"alias","input":"hi","reasoning":{"effort":effort}}),
            };
            let request = Request::parse(
                client,
                &serde_json::to_vec(&body).unwrap(),
                &Limits::default(),
            )
            .unwrap();
            for protocol in [UpstreamProtocol::Chat, UpstreamProtocol::Responses] {
                let route = Route::new(
                    "reasoning-test".into(),
                    protocol,
                    "https://provider.invalid/v1",
                    "selected-model".into(),
                    "synthetic",
                    1,
                )
                .unwrap();
                let wire = request.upstream(&route).unwrap();
                assert_eq!(wire["model"], "selected-model");
                assert_eq!(
                    if protocol == UpstreamProtocol::Chat {
                        &wire["reasoning_effort"]
                    } else {
                        &wire["reasoning"]["effort"]
                    },
                    effort
                );
            }
            for protocol in [UpstreamProtocol::Anthropic, UpstreamProtocol::Gemini] {
                assert!(request.upstream_to(protocol, "selected-model").is_err());
            }
        }
    }
    for value in [
        json!("maximum"),
        json!("MAX"),
        json!(""),
        json!(1),
        json!({}),
    ] {
        for (client, body) in [
            (
                ClientProtocol::Chat,
                json!({"model":"alias","messages":[{"role":"user","content":"hi"}],"reasoning_effort":value}),
            ),
            (
                ClientProtocol::Responses,
                json!({"model":"alias","input":"hi","reasoning":{"effort":value}}),
            ),
        ] {
            assert!(
                Request::parse(
                    client,
                    &serde_json::to_vec(&body).unwrap(),
                    &Limits::default()
                )
                .is_err()
            );
        }
    }
}

fn legacy_policy(flags: [bool; 5]) -> crate::routing::PayloadPolicy {
    crate::routing::PayloadPolicy::LegacyOpenai {
        allow_service_tier: flags[0],
        allow_inference_geo: flags[1],
        allow_speed: flags[2],
        allow_safety_identifier: flags[3],
        allow_include_obfuscation: flags[4],
    }
}

fn legacy_route(protocol: UpstreamProtocol, flags: [bool; 5]) -> Route {
    Route::new(
        "synthetic".into(),
        protocol,
        "https://provider.invalid/v1",
        "real".into(),
        "synthetic",
        1,
    )
    .unwrap()
    .with_payload_policy(legacy_policy(flags))
}

#[test]
fn legacy_openai_all_flags_preserve_or_remove_exact_payloads() {
    for (client, upstream) in [
        (ClientProtocol::Chat, UpstreamProtocol::Chat),
        (ClientProtocol::Responses, UpstreamProtocol::Responses),
    ] {
        for stream in [false, true] {
            let mut body = match client {
                ClientProtocol::Chat => {
                    json!({"model":"alias","messages":[{"role":"user","content":"hello"}],"stream":stream})
                }
                _ => json!({"model":"alias","input":"hello","stream":stream}),
            };
            let baseline = input(client, stream).upstream_to(upstream, "real").unwrap();
            // Each field is tested alone as well as together, so one flag cannot
            // accidentally authorize another field.
            for mask in 0..32_u8 {
                let flags = std::array::from_fn(|i| mask & (1 << i) != 0);
                for (name, value) in [
                    ("service_tier", json!("default")),
                    ("inference_geo", json!("us")),
                    ("speed", json!("standard")),
                    ("safety_identifier", json!("synthetic-user")),
                ] {
                    body[name] = value;
                }
                body["stream_options"] = json!({"include_obfuscation":false});
                let bytes = serde_json::to_vec(&body).unwrap();
                assert!(Request::parse(client, &bytes, &Limits::default()).is_err());
                let mut request =
                    Request::parse_deferred_openai(client, &bytes, &Limits::default()).unwrap();
                request.apply_service_tier_policy(true).unwrap();
                assert!(request.upstream_to(upstream, "real").is_err());
                let ordinary = Route::new(
                    "strict".into(),
                    upstream,
                    "https://provider.invalid/v1",
                    "real".into(),
                    "synthetic",
                    1,
                )
                .unwrap();
                assert_eq!(request.upstream(&ordinary).unwrap(), baseline);
                let encoded = request.upstream(&legacy_route(upstream, flags));
                if !stream && flags[4] {
                    assert!(encoded.is_err());
                    continue;
                }
                let mut expected = baseline.clone();
                for (i, name) in [
                    "service_tier",
                    "inference_geo",
                    "speed",
                    "safety_identifier",
                ]
                .into_iter()
                .enumerate()
                {
                    if flags[i] {
                        expected[name] = body[name].clone();
                    }
                }
                if flags[4] {
                    if expected.get("stream_options").is_none() {
                        expected["stream_options"] = json!({});
                    }
                    expected["stream_options"]["include_obfuscation"] = json!(false);
                }
                assert_eq!(
                    encoded.unwrap(),
                    expected,
                    "client={client:?}, stream={stream}, mask={mask}"
                );
            }
            // Absent request fields never get synthesized, even with all flags on.
            assert_eq!(
                input(client, stream)
                    .upstream(&legacy_route(upstream, [true; 5]))
                    .unwrap(),
                baseline
            );
        }
    }
}

#[test]
fn legacy_openai_disabled_values_are_removed_but_enabled_values_are_validated() {
    for (client, upstream, base) in [
        (
            ClientProtocol::Chat,
            UpstreamProtocol::Chat,
            json!({"model":"alias","messages":[{"role":"user","content":"hello"}],"stream":true}),
        ),
        (
            ClientProtocol::Responses,
            UpstreamProtocol::Responses,
            json!({"model":"alias","input":"hello","stream":true}),
        ),
    ] {
        for (index, name) in [
            "service_tier",
            "inference_geo",
            "speed",
            "safety_identifier",
            "include_obfuscation",
        ]
        .into_iter()
        .enumerate()
        {
            let invalid = if index == 4 {
                vec![json!(null), json!("true"), json!(0), json!({})]
            } else {
                vec![
                    json!(null),
                    json!(true),
                    json!(0),
                    json!({}),
                    json!(""),
                    json!("bad\nvalue"),
                    json!("x".repeat(if index == 3 { 129 } else { 257 })),
                ]
            };
            for value in invalid {
                if value.is_null() && matches!(name, "service_tier" | "safety_identifier") {
                    continue;
                }
                let mut body = base.clone();
                if index == 4 {
                    body["stream_options"] = json!({name:value});
                } else {
                    body[name] = value;
                }
                let mut request = Request::parse_deferred_openai(
                    client,
                    &serde_json::to_vec(&body).unwrap(),
                    &Limits::default(),
                )
                .unwrap();
                assert_eq!(
                    request
                        .upstream(&legacy_route(upstream, [false; 5]))
                        .unwrap(),
                    input(client, true).upstream_to(upstream, "real").unwrap()
                );
                if matches!(name, "speed" | "service_tier") {
                    assert!(request.apply_service_tier_policy(true).is_err(), "{name}");
                    continue;
                }
                let mut flags = [false; 5];
                flags[index] = true;
                assert!(
                    request.upstream(&legacy_route(upstream, flags)).is_err(),
                    "{name}"
                );
            }
        }
        let mut body = base.clone();
        body["service_tier"] = json!("unreviewed-tier");
        let mut request = Request::parse_deferred_openai(
            client,
            &serde_json::to_vec(&body).unwrap(),
            &Limits::default(),
        )
        .unwrap();
        assert!(request.apply_service_tier_policy(true).is_err());
        body.as_object_mut().unwrap().remove("service_tier");
        body["safety_identifier"] = json!("界".repeat(128));
        body["stream_options"] = json!({"include_obfuscation":true});
        let request = Request::parse_deferred_openai(
            client,
            &serde_json::to_vec(&body).unwrap(),
            &Limits::default(),
        )
        .unwrap();
        let payload = request
            .upstream(&legacy_route(upstream, [true; 5]))
            .unwrap();
        assert_eq!(payload["safety_identifier"], body["safety_identifier"]);
        assert_eq!(payload["stream_options"]["include_obfuscation"], true);
    }
}

#[test]
fn legacy_openai_preserves_nullable_fields_and_protocol_specific_tiers() {
    for (client, upstream) in [
        (ClientProtocol::Chat, UpstreamProtocol::Chat),
        (ClientProtocol::Responses, UpstreamProtocol::Responses),
    ] {
        let mut body = match client {
            ClientProtocol::Chat => {
                json!({"model":"alias","messages":[{"role":"user","content":"hello"}]})
            }
            _ => json!({"model":"alias","input":"hello"}),
        };
        body["service_tier"] = Value::Null;
        body["safety_identifier"] = Value::Null;
        let mut request = Request::parse_deferred_openai(
            client,
            &serde_json::to_vec(&body).unwrap(),
            &Limits::default(),
        )
        .unwrap();
        request.apply_service_tier_policy(true).unwrap();
        let mut expected = input(client, false).upstream_to(upstream, "real").unwrap();
        expected["service_tier"] = Value::Null;
        // Responses SDK normalization treats a null safety_identifier as omission.
        // The legacy Chat policy still forwards an explicitly permitted null.
        if client == ClientProtocol::Chat {
            expected["safety_identifier"] = Value::Null;
        }
        assert_eq!(
            request
                .upstream(&legacy_route(upstream, [true; 5]))
                .unwrap(),
            expected
        );
        assert_eq!(
            request
                .upstream(&legacy_route(upstream, [false; 5]))
                .unwrap(),
            input(client, false).upstream_to(upstream, "real").unwrap()
        );
        body["service_tier"] = json!("ultrafast");
        let mut request = Request::parse_deferred_openai(
            client,
            &serde_json::to_vec(&body).unwrap(),
            &Limits::default(),
        )
        .unwrap();
        if client == ClientProtocol::Responses {
            assert_eq!(
                request.apply_service_tier_policy(true).unwrap(),
                Some(crate::routing::Speed::Ultrafast)
            );
            assert!(
                request
                    .upstream(&legacy_route(upstream, [true; 5]))
                    .is_err()
            );
        } else {
            assert!(request.apply_service_tier_policy(true).is_err());
        }
    }
}

#[test]
fn legacy_openai_admission_rejects_conflicting_duplicates_and_control_keys_before_filtering() {
    for (client, base) in [
        (
            ClientProtocol::Chat,
            r#""model":"alias","messages":[{"role":"user","content":"hello"}]"#,
        ),
        (
            ClientProtocol::Responses,
            r#""model":"alias","input":"hello""#,
        ),
    ] {
        for extra in [
            r#""service_tier":0,"service_tier":1"#,
            r#""service_tier":0,"SERVICE_TIER":1"#,
            r#""stream_options":{"include_obfuscation":false,"include_obfuscation":true}"#,
            r#""stream_options":{"include_obfuscation":false,"Include_Obfuscation":true}"#,
            r#""stream_options":{"include_usage":true,"INCLUDE_USAGE":false,"include_obfuscation":false}"#,
            r#""stream_options":[],"speed":"fast""#,
            r#""payload_policy":{"legacy_openai":{}},"speed":"fast""#,
            r#""allow_speed":true,"speed":"fast""#,
            r#""upstream_id":7,"speed":"fast""#,
            r#""SERVICE_TIER":"priority""#,
        ] {
            let body = format!("{{{base},{extra}}}");
            assert!(
                Request::parse_deferred_openai(client, body.as_bytes(), &Limits::default())
                    .is_err(),
                "{body}"
            );
        }
        let body = format!("{{{base},\"speed\":\"fast\"}}");
        let limits = Limits {
            request_bytes: body.len() - 1,
            ..Limits::default()
        };
        assert!(Request::parse_deferred_openai(client, body.as_bytes(), &limits).is_err());
    }
}

#[test]
fn openai_request_parsing_bounds_nested_stream_options_and_values() {
    let limits = Limits::default();
    for (client, base) in [
        (
            ClientProtocol::Chat,
            r#""model":"alias","messages":[{"role":"user","content":"hello"}]"#,
        ),
        (
            ClientProtocol::Responses,
            r#""model":"alias","input":"hello""#,
        ),
    ] {
        // An unrecognized shallow SDK extension is harmless; excessive nesting
        // must be rejected even if the entire extension would be discarded.
        let neutral = format!(r#"{{{base},"stream_options":{{"stream_options":null}}}}"#);
        assert!(Request::parse(client, neutral.as_bytes(), &limits).is_ok());
        assert!(Request::parse_deferred_openai(client, neutral.as_bytes(), &limits).is_ok());
        for depth in [256, 4096] {
            let nested = format!(
                "{}null{}",
                "{\"stream_options\":".repeat(depth),
                "}".repeat(depth)
            );
            let body = format!("{{{base},\"stream_options\":{nested}}}");
            assert!(body.len() < limits.request_bytes);
            for result in [
                Request::parse(client, body.as_bytes(), &limits),
                Request::parse_deferred_openai(client, body.as_bytes(), &limits),
            ] {
                assert!(matches!(
                    result,
                    Err(RelayError::Invalid("invalid or ambiguous JSON body"))
                ));
            }
        }
        let deep = format!("{}null{}", "[".repeat(256), "]".repeat(256));
        for extra in [
            format!("\"stream_options\":{{\"include_obfuscation\":{deep}}}"),
            format!("\"stream_options\":{{\"include_usage\":{deep}}}"),
            format!("\"service_tier\":{deep}"),
            r#""stream_options":{"include_usage":true,"include_usage":false}"#.into(),
            r#""stream_options":{"include_usage":true,"INCLUDE_USAGE":false}"#.into(),
            r#""stream_options":{"include_obfuscation":true,"include_obfuscation":false}"#.into(),
            r#""stream_options":{"include_obfuscation":true,"INCLUDE_OBFUSCATION":false}"#.into(),
        ] {
            let body = format!("{{{base},{extra}}}");
            for result in [
                Request::parse(client, body.as_bytes(), &limits),
                Request::parse_deferred_openai(client, body.as_bytes(), &limits),
            ] {
                assert!(matches!(
                    result,
                    Err(RelayError::Invalid("invalid or ambiguous JSON body"))
                ));
            }
        }
    }
}

#[test]
fn legacy_openai_empty_stream_options_match_omitted_options() {
    for (client, upstream, base) in [
        (
            ClientProtocol::Chat,
            UpstreamProtocol::Chat,
            json!({"model":"alias","messages":[{"role":"user","content":"hello"}]}),
        ),
        (
            ClientProtocol::Responses,
            UpstreamProtocol::Responses,
            json!({"model":"alias","input":"hello"}),
        ),
    ] {
        for stream in [false, true] {
            let mut body = base.clone();
            body["stream"] = json!(stream);
            body["stream_options"] = json!({});
            let request = Request::parse_deferred_openai(
                client,
                &serde_json::to_vec(&body).unwrap(),
                &Limits::default(),
            )
            .unwrap();
            assert_eq!(
                request.upstream_to(upstream, "real").unwrap(),
                input(client, stream).upstream_to(upstream, "real").unwrap()
            );
        }
    }
}

#[test]
fn legacy_openai_never_authorizes_cross_protocol_or_passthrough_encoding() {
    let bytes =
        br#"{"model":"alias","messages":[{"role":"user","content":"hello"}],"speed":"fast"}"#;
    let request =
        Request::parse_deferred_openai(ClientProtocol::Chat, bytes, &Limits::default()).unwrap();
    for protocol in [
        UpstreamProtocol::Responses,
        UpstreamProtocol::Anthropic,
        UpstreamProtocol::Gemini,
    ] {
        assert!(
            request
                .upstream(&legacy_route(protocol, [false; 5]))
                .is_err()
        );
        assert!(
            input(ClientProtocol::Chat, false)
                .upstream(&legacy_route(protocol, [false; 5]))
                .is_err()
        );
    }
    let passthrough = legacy_route(UpstreamProtocol::Chat, [false; 5])
        .with_payload_policy(crate::routing::PayloadPolicy::Passthrough);
    assert!(request.upstream_body(&passthrough).is_err());
}

fn frame(decoder: &mut Decoder, v: Value) -> Result<Vec<Event>, RelayError> {
    decoder.frame(Frame {
        event: v["type"].as_str().map(str::to_owned),
        data: v.to_string(),
    })
}
fn chat_request(body: Value) -> Request {
    Request::parse(
        ClientProtocol::Chat,
        &serde_json::to_vec(&body).unwrap(),
        &Limits::default(),
    )
    .unwrap()
}

#[test]
fn chat_gemini_image_config_preserves_bounded_top_level_value() {
    let body = json!({
        "model":"gemini-3.1-flash-image-preview",
        "messages":[{"role":"user","content":"draw"}],
        "imageConfig":{"imageSize":"4K","aspectRatio":"16:9"}
    });
    let upstream = chat_request(body)
        .upstream_to(UpstreamProtocol::Gemini, "image-model")
        .unwrap();
    assert_eq!(
        upstream["generationConfig"]["imageConfig"],
        json!({"imageSize":"4K","aspectRatio":"16:9"})
    );
    assert!(upstream.get("imageConfig").is_none());

    let empty = chat_request(json!({
        "model":"gemini-3.1-flash-image-preview",
        "messages":[{"role":"user","content":"draw"}],
        "imageConfig":{}
    }))
    .upstream_to(UpstreamProtocol::Gemini, "image-model")
    .unwrap();
    assert!(empty["generationConfig"].get("imageConfig").is_none());
}

#[test]
fn chat_image_config_rejects_known_incompatible_fields_and_non_gemini_routes() {
    let mut invalid = json!({"model":"image-model","messages":[{"role":"user","content":"draw"}]});
    invalid["imageConfig"] = json!({"image_size":"value"});
    assert!(matches!(
        Request::parse(
            ClientProtocol::Chat,
            &serde_json::to_vec(&invalid).unwrap(),
            &Limits::default(),
        ),
        Err(RelayError::UnsupportedField(field)) if field == "image_size"
    ));

    for value in ["", " 4K", "4K\n"] {
        let invalid = json!({
            "model":"image-model",
            "messages":[{"role":"user","content":"draw"}],
            "imageConfig":{"imageSize":value}
        });
        assert!(matches!(
            Request::parse(
                ClientProtocol::Chat,
                &serde_json::to_vec(&invalid).unwrap(),
                &Limits::default(),
            ),
            Err(RelayError::Invalid(_))
        ));
    }
    let invalid = json!({
        "model":"image-model",
        "messages":[{"role":"user","content":"draw"}],
        "imageConfig":{"imageSize":"x".repeat(33)}
    });
    assert!(matches!(
        Request::parse(
            ClientProtocol::Chat,
            &serde_json::to_vec(&invalid).unwrap(),
            &Limits::default(),
        ),
        Err(RelayError::Invalid(_))
    ));

    let request = chat_request(json!({
        "model":"gemini-3.1-flash-image-preview",
        "messages":[{"role":"user","content":"draw"}],
        "imageConfig":{"imageSize":"4K"}
    }));
    assert!(matches!(
        request.upstream_to(UpstreamProtocol::Chat, "chat-model"),
        Err(RelayError::Unsupported(_))
    ));
}

#[test]
fn deferred_openai_image_config_survives_reencoding_and_selected_route_checks() {
    let mut body = json!({
        "model":"image-model",
        "messages":[{"role":"user","content":"draw"}],
        "imageConfig":{"imageSize":"4K","aspectRatio":"16:9"}
    });
    let parse = |body: &Value| {
        Request::parse_deferred_openai(
            ClientProtocol::Chat,
            &serde_json::to_vec(body).unwrap(),
            &Limits::default(),
        )
        .unwrap()
    };
    let request = parse(&body);
    let gemini = Route::new(
        "gemini".into(),
        UpstreamProtocol::Gemini,
        "https://provider.invalid/v1",
        "image-model".into(),
        "synthetic",
        1,
    )
    .unwrap();
    assert_eq!(
        request.upstream(&gemini).unwrap()["generationConfig"]["imageConfig"],
        body["imageConfig"]
    );
    for protocol in [
        UpstreamProtocol::Chat,
        UpstreamProtocol::Responses,
        UpstreamProtocol::Anthropic,
    ] {
        let route = Route::new(
            "other".into(),
            protocol,
            "https://provider.invalid/v1",
            "real".into(),
            "synthetic",
            1,
        )
        .unwrap();
        assert!(matches!(
            request.upstream(&route),
            Err(RelayError::Unsupported(_))
        ));
    }
    body["speed"] = json!("fast");
    let request = parse(&body);
    for flags in [[false; 5], [true; 5]] {
        assert!(matches!(
            request.upstream(&legacy_route(UpstreamProtocol::Chat, flags)),
            Err(RelayError::Unsupported(_))
        ));
    }
    let payload = request.upstream(&gemini).unwrap();
    assert_eq!(
        payload["generationConfig"]["imageConfig"],
        body["imageConfig"]
    );
    assert!(payload.get("speed").is_none());
}

#[test]
fn responses_cache_lifetime_is_bounded_and_not_silently_lost_in_conversion() {
    for ttl in ["30m", "12h"] {
        let options = json!({"mode":"implicit", "ttl":ttl});
        let request = Request::parse(
            ClientProtocol::Responses,
            &serde_json::to_vec(&json!({
                "model":"alias", "input":"hello", "prompt_cache_options": options
            }))
            .unwrap(),
            &Limits::default(),
        )
        .unwrap();
        assert_eq!(
            request
                .upstream_to(UpstreamProtocol::Responses, "real")
                .unwrap()["prompt_cache_options"],
            options
        );
        for protocol in [
            UpstreamProtocol::Chat,
            UpstreamProtocol::Anthropic,
            UpstreamProtocol::Gemini,
        ] {
            assert!(matches!(
                request.upstream_to(protocol, "real"),
                Err(RelayError::Unsupported(_))
            ));
        }
    }
    let neutral = Request::parse(
        ClientProtocol::Responses,
        br#"{"model":"alias","input":"hello","prompt_cache_options":{"ttl":"12h","sdk_extension":true}}"#,
        &Limits::default(),
    ).unwrap();
    assert_eq!(
        neutral
            .upstream_to(UpstreamProtocol::Responses, "real")
            .unwrap()["prompt_cache_options"],
        json!({"ttl":"12h"})
    );
    for options in [
        json!({}),
        json!([]),
        json!({"ttl":"1h"}),
        json!({"ttl":12}),
        json!({"ttl":"12h","mode":"explicit"}),
        json!({"ttl":"12h","price":0}),
        json!({"ttl":"12h","prewarm":true}),
    ] {
        assert!(
            Request::parse(
                ClientProtocol::Responses,
                &serde_json::to_vec(&json!({
                    "model":"alias", "input":"hello", "prompt_cache_options":options
                }))
                .unwrap(),
                &Limits::default()
            )
            .is_err()
        );
    }
    assert!(
        Request::parse(
            ClientProtocol::Chat,
            &serde_json::to_vec(&json!({
                "model":"alias", "messages":[{"role":"user","content":"hello"}],
                "prompt_cache_options":{"ttl":"12h"}
            }))
            .unwrap(),
            &Limits::default()
        )
        .is_err()
    );
}

#[test]
fn chat_raw_reasoning_survives_responses_json_and_stream_lifecycle() {
    let reasoning = json!([{"type":"reasoning_text","text":"think carefully"}]);
    for finish in ["stop", "length"] {
        for stream in [false, true] {
            let limits = Limits::default();
            let mut decoder = Decoder::new(UpstreamProtocol::Chat, &limits);
            let events = if stream {
                let mut events = Vec::new();
                for delta in [
                    json!({"reasoning_content":"think "}),
                    json!({"reasoning_content":"carefully"}),
                    json!({"content":"answer"}),
                ] {
                    events.extend(
                        frame(
                            &mut decoder,
                            json!({"id":"chat_1","choices":[{"index":0,"delta":delta}]}),
                        )
                        .unwrap(),
                    );
                }
                events.extend(frame(&mut decoder, json!({"id":"chat_1","choices":[{"index":0,"delta":{},"finish_reason":finish}]})).unwrap());
                events.extend(
                    decoder
                        .frame(Frame {
                            event: None,
                            data: "[DONE]".into(),
                        })
                        .unwrap(),
                );
                events
            } else {
                decoder.json(&json!({"id":"chat_1","choices":[{"index":0,"message":{"role":"assistant","reasoning_content":"think carefully","content":"answer"},"finish_reason":finish}]})).unwrap()
            };
            let mut encoder = Encoder::new(
                &input(ClientProtocol::Responses, stream),
                "raw_reasoning",
                &limits,
            );
            let mut bytes = Vec::new();
            for event in events {
                for packet in encoder.consume(event).unwrap() {
                    bytes.extend(packet);
                }
            }
            for packet in encoder.terminal().unwrap() {
                bytes.extend(packet);
            }
            let body = String::from_utf8(bytes).unwrap();
            let packets: Vec<Value> = if stream {
                body.lines()
                    .filter_map(|line| line.strip_prefix("data: "))
                    .map(|line| serde_json::from_str(line).unwrap())
                    .collect()
            } else {
                vec![serde_json::from_str(&body).unwrap()]
            };
            let response = if stream {
                &packets.last().unwrap()["response"]
            } else {
                &packets[0]
            };
            let item = &response["output"][0];
            assert_eq!(item["type"], "reasoning");
            assert_eq!(item["summary"], json!([]));
            assert_eq!(item["content"], reasoning);
            assert_eq!(response["output"][1]["content"][0]["text"], "answer");
            assert_eq!(
                response["status"],
                if finish == "length" {
                    "incomplete"
                } else {
                    "completed"
                }
            );
            if stream {
                let lifecycle: Vec<_> = packets
                    .iter()
                    .filter(|p| {
                        p["output_index"] == 0
                            && (p["item"]["type"] == "reasoning"
                                || p["type"].as_str().is_some_and(|kind| {
                                    kind.starts_with("response.reasoning_text.")
                                        || kind.starts_with("response.content_part.")
                                }))
                    })
                    .collect();
                assert_eq!(
                    lifecycle
                        .iter()
                        .map(|p| p["type"].as_str().unwrap())
                        .collect::<Vec<_>>(),
                    [
                        "response.output_item.added",
                        "response.content_part.added",
                        "response.reasoning_text.delta",
                        "response.reasoning_text.delta",
                        "response.reasoning_text.done",
                        "response.content_part.done",
                        "response.output_item.done",
                    ]
                );
                assert_eq!(lifecycle[0]["item"]["summary"], json!([]));
                assert_eq!(lifecycle[0]["item"]["id"], item["id"]);
                assert_eq!(lifecycle[0]["item"]["content"], json!([]));
                for event in &lifecycle {
                    assert_eq!(event["output_index"], 0);
                    if event.get("item_id").is_some() {
                        assert_eq!(event["item_id"], item["id"]);
                        assert_eq!(event["content_index"], 0);
                    }
                }
                assert_eq!(
                    lifecycle[1]["part"],
                    json!({"type":"reasoning_text","text":""})
                );
                assert_eq!(lifecycle[2]["delta"], "think ");
                assert_eq!(lifecycle[3]["delta"], "carefully");
                assert_eq!(lifecycle[4]["text"], "think carefully");
                assert_eq!(lifecycle[5]["part"], reasoning[0]);
                assert_eq!(&lifecycle[6]["item"], item);
            }
        }
    }
}

#[test]
fn extra_tool_result_fields_are_not_silently_discarded() {
    for field in ["reasoning_content", "refusal", "provider_metadata"] {
        let mut body = json!({"model":"alias","messages":[
            {"role":"assistant","tool_calls":[{"type":"function","id":"old_call","function":{"name":"weather","arguments":"{}"}}]},
            {"role":"tool","tool_call_id":"old_call","content":"result"}]});
        body["messages"][1][field] = json!("must not disappear");
        assert!(matches!(
            Request::parse(
                ClientProtocol::Chat,
                &serde_json::to_vec(&body).unwrap(),
                &Limits::default()
            ),
            Err(RelayError::UnsupportedField(actual)) if actual == field
        ));
    }
}
#[test]
fn a_tool_call_id_is_only_valid_on_a_tool_message() {
    let body = json!({"model":"alias","messages":[{"role":"user","content":"hello","tool_call_id":"unexpected"}]});
    assert!(matches!(
        Request::parse(
            ClientProtocol::Chat,
            &serde_json::to_vec(&body).unwrap(),
            &Limits::default()
        ),
        Err(RelayError::Invalid(_))
    ));
}
#[test]
fn responses_input_type_must_be_a_string_when_present() {
    for kind in [Value::Null, json!(17), json!(true)] {
        let body = json!({"model":"alias","input":[{"type":kind,"role":"user","content":"hello"}]});
        assert!(matches!(
            Request::parse(
                ClientProtocol::Responses,
                &serde_json::to_vec(&body).unwrap(),
                &Limits::default()
            ),
            Err(RelayError::Invalid(_))
        ));
    }
}
#[test]
fn signatures_cannot_be_dropped_from_anthropic_tool_history_or_cross_providers() {
    let body = json!({"model":"alias","messages":[{"role":"assistant","tool_calls":[
        {"type":"function","id":"old_call","function":{"name":"weather","arguments":"{}"},"provider_metadata":{"protocol":"anthropic","signature":"opaque"}}]}]});
    let request = Request::parse(
        ClientProtocol::Chat,
        &serde_json::to_vec(&body).unwrap(),
        &Limits::default(),
    )
    .unwrap();
    for provider in [UpstreamProtocol::Anthropic, UpstreamProtocol::Gemini] {
        let route = Route::new(
            "r".into(),
            provider,
            "https://example.test/operation",
            "real".into(),
            "test-only",
            1,
        )
        .unwrap();
        assert!(matches!(
            request.upstream(&route),
            Err(RelayError::Unsupported(_))
        ));
    }
}
#[test]
fn gemini_plain_text_signatures_survive_both_client_formats_and_output_modes() {
    for client in [ClientProtocol::Chat, ClientProtocol::Responses] {
        for stream in [false, true] {
            let source = json!({"responseId":"g_1","candidates":[{"index":0,"content":{"parts":[{"text":"answer","thoughtSignature":"opaque_signature"}]},"finishReason":"STOP"}],
            "usageMetadata":{"promptTokenCount":2,"candidatesTokenCount":3}});
            let mut decoder = Decoder::new(UpstreamProtocol::Gemini, &Limits::default());
            let events = if stream {
                let mut events = frame(&mut decoder, source).unwrap();
                events.extend(decoder.eof().unwrap());
                events
            } else {
                decoder.json(&source).unwrap()
            };
            let mut encoder =
                Encoder::new(&input(client, stream), "signed_text", &Limits::default());
            let mut bytes = Vec::new();
            for event in events {
                for packet in encoder.consume(event).unwrap() {
                    bytes.extend(packet);
                }
            }
            for packet in encoder.terminal().unwrap() {
                bytes.extend(packet);
            }
            let body = String::from_utf8(bytes).unwrap();
            assert!(body.contains("opaque_signature"));
            assert!(!body.contains("reasoning_content"));
            let packets: Vec<Value> = if stream {
                body.lines()
                    .filter_map(|l| l.strip_prefix("data: "))
                    .filter(|s| *s != "[DONE]")
                    .map(|s| serde_json::from_str(s).unwrap())
                    .collect()
            } else {
                vec![serde_json::from_str(&body).unwrap()]
            };
            match client {
                ClientProtocol::Chat if stream => assert!(packets.iter().any(|p| p["choices"][0]
                    ["delta"]["content_details"][0]["signature"]
                    == "opaque_signature")),
                ClientProtocol::Chat => assert_eq!(
                    packets[0]["choices"][0]["message"]["content_details"][0]["signature"],
                    "opaque_signature"
                ),
                ClientProtocol::Responses => {
                    let response = if stream {
                        &packets.last().unwrap()["response"]
                    } else {
                        &packets[0]
                    };
                    assert_eq!(
                        response["output"][0]["provider_metadata"]["signature"],
                        "opaque_signature"
                    );
                    assert_eq!(
                        response["output"][0]["provider_metadata"]["protocol"],
                        "gemini"
                    );
                }

                ClientProtocol::Anthropic | ClientProtocol::Gemini => {
                    unreachable!("native clients require native fixtures")
                }
            }
        }
    }
}

fn gemini_client(stream: bool) -> Request {
    let mut request = super::native_gemini::parse(
        "gemini-test",
        stream,
        br#"{"contents":[{"parts":[{"text":"hello"}]}]}"#,
        &Limits::default(),
    )
    .unwrap();
    request.client = ClientProtocol::Gemini;
    request.stream = stream;
    request
}

fn render_gemini(client: ClientProtocol, stream: bool, events: Vec<Event>) -> String {
    let request = if client == ClientProtocol::Gemini {
        gemini_client(stream)
    } else {
        input(client, stream)
    };
    let mut encoder = Encoder::new(&request, "long_decode", &Limits::default());
    let mut bytes = Vec::new();
    for event in events {
        for packet in encoder.consume(event).unwrap() {
            bytes.extend(packet);
        }
    }
    for packet in encoder.terminal().unwrap() {
        bytes.extend(packet);
    }
    String::from_utf8(bytes).unwrap()
}

fn json_packets(stream: bool, body: &str) -> Vec<Value> {
    if stream {
        body.lines()
            .filter_map(|line| line.strip_prefix("data: "))
            .filter(|data| *data != "[DONE]")
            .map(|data| serde_json::from_str(data).unwrap())
            .collect()
    } else {
        vec![serde_json::from_str(body).unwrap()]
    }
}

fn gemini_upstream(reason: &str, token: Option<&str>) -> Value {
    let mut candidate = json!({
        "index": 0,
        "content": {"role": "model", "parts": [{"text": "partial"}]},
        "finishReason": reason
    });
    if let Some(token) = token {
        candidate["continuationToken"] = json!(token);
    }
    json!({
        "responseId": "g_1",
        "candidates": [candidate],
        "usageMetadata": {"promptTokenCount": 10, "candidatesTokenCount": 4}
    })
}

fn decode_gemini(stream: bool, frames: &[Value]) -> Vec<Event> {
    let mut decoder = Decoder::new(UpstreamProtocol::Gemini, &Limits::default());
    if stream {
        let mut events = Vec::new();
        for frame_value in frames {
            events.extend(frame(&mut decoder, frame_value.clone()).unwrap());
        }
        events.extend(decoder.eof().unwrap());
        events
    } else {
        decoder.json(&frames[0]).unwrap()
    }
}

#[test]
fn gemini_long_decode_keeps_continuation_token_and_maps_finish_reasons() {
    let token = "CiQ4ZmQ3-token";
    let source = gemini_upstream("CONTINUATION", Some(token));
    for (stream, chunks) in [
        (false, &["partial"][..]),
        (true, &["partial"][..]),
        (true, &["partial", "tail"][..]),
    ] {
        let frames = if stream {
            let mut frames: Vec<_> = chunks
                .iter()
                .map(|text| json!({"responseId":"g_1","candidates":[{"index":0,"content":{"role":"model","parts":[{"text":text}]}}]}))
                .collect();
            frames.push(json!({"responseId":"g_1","candidates":[{"index":0,"finishReason":"CONTINUATION","continuationToken":token}],"usageMetadata":{"promptTokenCount":10,"candidatesTokenCount":4}}));
            frames
        } else {
            vec![source.clone()]
        };
        let events = decode_gemini(stream, &frames);
        let native = render_gemini(ClientProtocol::Gemini, stream, events.clone());
        let native_packets = json_packets(stream, &native);
        assert_eq!(native_packets.len(), chunks.len());
        for (packet, text) in native_packets.iter().zip(chunks) {
            let candidate = &packet["candidates"][0];
            assert_eq!(candidate["content"]["parts"], json!([{"text": text}]));
        }
        let (terminal, earlier) = native_packets.split_last().unwrap();
        for packet in earlier {
            let candidate = &packet["candidates"][0];
            assert!(candidate.get("finishReason").is_none());
            assert!(candidate.get("continuationToken").is_none());
        }
        assert_eq!(terminal["candidates"][0]["finishReason"], "CONTINUATION");
        assert_eq!(terminal["candidates"][0]["continuationToken"], token);
        let chat = render_gemini(ClientProtocol::Chat, stream, events);
        let finish = json_packets(stream, &chat)
            .into_iter()
            .rev()
            .find_map(|packet| {
                packet["choices"][0]["finish_reason"]
                    .as_str()
                    .map(str::to_owned)
            })
            .unwrap();
        assert_eq!(finish, "length");
        assert!(!chat.contains("continuationToken"));
        assert!(!chat.contains("CONTINUATION"));
    }

    for token in [None, Some("")] {
        let events = decode_gemini(false, &[gemini_upstream("CONTINUATION", token)]);
        let native = render_gemini(ClientProtocol::Gemini, false, events);
        let body: Value = serde_json::from_str(&native).unwrap();
        assert_eq!(body["candidates"][0]["finishReason"], "CONTINUATION");
        assert!(body["candidates"][0].get("continuationToken").is_none());
        assert!(!native.contains("continuationToken"));
    }

    let safety = decode_gemini(false, &[gemini_upstream("SAFETY", None)]);
    let chat = render_gemini(ClientProtocol::Chat, false, safety.clone());
    let chat_body: Value = serde_json::from_str(&chat).unwrap();
    assert_eq!(chat_body["choices"][0]["finish_reason"], "content_filter");
    let native = render_gemini(ClientProtocol::Gemini, false, safety);
    let native_body: Value = serde_json::from_str(&native).unwrap();
    assert_eq!(native_body["candidates"][0]["finishReason"], "SAFETY");
    assert!(
        native_body["candidates"][0]
            .get("continuationToken")
            .is_none()
    );

    let limited = decode_gemini(false, &[gemini_upstream("MAX_TOKENS", None)]);
    let chat = render_gemini(ClientProtocol::Chat, false, limited.clone());
    let chat_body: Value = serde_json::from_str(&chat).unwrap();
    assert_eq!(chat_body["choices"][0]["finish_reason"], "length");
    let native = render_gemini(ClientProtocol::Gemini, false, limited);
    let native_body: Value = serde_json::from_str(&native).unwrap();
    assert_eq!(native_body["candidates"][0]["finishReason"], "MAX_TOKENS");
    assert!(
        native_body["candidates"][0]
            .get("continuationToken")
            .is_none()
    );
}
#[test]
fn annotated_responses_fail_instead_of_losing_citations() {
    let part = json!({"type":"output_text","text":"answer","annotations":[{"type":"url_citation","url":"https://example.test/"}]});
    let mut decoder = Decoder::new(UpstreamProtocol::Responses, &Limits::default());
    assert!(matches!(decoder.json(&json!({"id":"r_1","status":"completed","output":[{"id":"m_1","type":"message","content":[part.clone()]}]})),Err(RelayError::Protocol(_))));
    let mut decoder = Decoder::new(UpstreamProtocol::Responses, &Limits::default());
    frame(
        &mut decoder,
        json!({"type":"response.created","response":{"id":"r_1"}}),
    )
    .unwrap();
    assert!(matches!(
        frame(
            &mut decoder,
            json!({"type":"response.content_part.added","output_index":0,"content_index":0,"part":part})
        ),
        Err(RelayError::Protocol(_))
    ));
}
#[test]
fn anthropic_stream_start_forwards_observed_usage() {
    let limits = Limits::default();
    let mut decoder = Decoder::new(UpstreamProtocol::Anthropic, &limits);
    let events = frame(
        &mut decoder,
        json!({"type":"message_start","message":{"id":"claude_test","content":[],
            "usage":{"input_tokens":12,"output_tokens":0}}}),
    )
    .unwrap();
    let request = Request::parse(
        ClientProtocol::Anthropic,
        &serde_json::to_vec(&json!({"model":"test","stream":true,"max_tokens":100,
            "messages":[{"role":"user","content":"hello"}]}))
        .unwrap(),
        &limits,
    )
    .unwrap();
    let mut encoder = super::encode::Encoder::new(&request, "early_usage", &limits);
    encoder.prepare_frame(&events).unwrap();
    let packets = encoder.consume(events.into_iter().next().unwrap()).unwrap();
    let wire = String::from_utf8(packets.concat()).unwrap();
    let data = wire
        .lines()
        .find_map(|line| line.strip_prefix("data: "))
        .unwrap();
    let value: serde_json::Value = serde_json::from_str(data).unwrap();
    assert_eq!(value["message"]["usage"]["input_tokens"], 12);
    assert_eq!(value["message"]["usage"]["output_tokens"], 0);
}

#[test]
fn complete_native_terminal_usage_can_correct_the_provisional_input() {
    let limits = Limits::default();
    let request = Request::parse(
        ClientProtocol::Anthropic,
        br#"{"model":"test","stream":true,"max_tokens":100,"messages":[{"role":"user","content":"hello"}]}"#,
        &limits,
    )
    .unwrap();
    for complete in [false, true] {
        let mut decoder = Decoder::new(UpstreamProtocol::Anthropic, &limits);
        let mut encoder = Encoder::new(&request, "corrected_usage", &limits);
        let start = frame(
            &mut decoder,
            json!({"type":"message_start","message":{"id":"claude_test","content":[],
                "usage":{"input_tokens":45,"output_tokens":0,
                    "cache_read_input_tokens":0,"cache_creation_input_tokens":0}}}),
        )
        .unwrap();
        encoder.prepare_frame(&start).unwrap();
        for event in start {
            encoder.consume(event).unwrap();
        }
        let mut usage = json!({"input_tokens":15,"output_tokens":6,
            "cache_creation_input_tokens":0});
        if complete {
            usage["cache_read_input_tokens"] = json!(0);
        }
        let terminal = frame(
            &mut decoder,
            json!({"type":"message_delta",
            "delta":{"stop_reason":"end_turn"}, "usage":usage}),
        )
        .unwrap();
        encoder.prepare_frame(&terminal).unwrap();
        let result = terminal
            .into_iter()
            .try_for_each(|event| encoder.consume(event).map(|_| ()));
        if complete {
            result.unwrap();
            for event in frame(&mut decoder, json!({"type":"message_stop"})).unwrap() {
                encoder.consume(event).unwrap();
            }
            let bytes = encoder.terminal().unwrap().concat();
            let wire = String::from_utf8(bytes).unwrap();
            let terminal = wire
                .lines()
                .filter_map(|line| line.strip_prefix("data: "))
                .map(|data| serde_json::from_str::<Value>(data).unwrap())
                .find(|event| event["type"] == "message_delta")
                .unwrap();
            assert_eq!(terminal["usage"]["input_tokens"], 15);
            assert_eq!(encoder.usage().input_tokens, Some(15));
            assert_eq!(encoder.usage().output_tokens, Some(6));
        } else {
            assert!(matches!(
                result,
                Err(RelayError::Protocol("decreasing native input usage"))
            ));
        }
    }
}

#[test]
fn anthropic_thinking_usage_preserves_the_terminal_receipt() {
    let mut decoder = Decoder::new(UpstreamProtocol::Anthropic, &Limits::default());
    frame(
        &mut decoder,
        json!({"type":"message_start","message":{"id":"claude_test","content":[],
            "usage":{"input_tokens":12,"output_tokens":0,"output_tokens_details":null}}}),
    )
    .unwrap();
    let events = frame(
        &mut decoder,
        json!({"type":"message_delta","delta":{"stop_reason":"end_turn","stop_details":null},
            "usage":{"output_tokens":30,"output_tokens_details":{"thinking_tokens":28},
                "credit_unit":"credit","credit_unit_plural":"credits","credit_usage":0.01145}}),
    )
    .unwrap();
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::Usage(usage)
        if usage.output_tokens == Some(30) && usage.reasoning_output_tokens == Some(28)))
    );
    frame(&mut decoder, json!({"type":"message_stop"})).unwrap();
    assert!(decoder.eof().is_ok());
    assert!(
        super::decode::usage(
            UpstreamProtocol::Anthropic,
            &json!({
                "output_tokens":30,"output_tokens_details":{"thinking_tokens":31}
            })
        )
        .is_err()
    );
}

#[test]
fn opaque_reasoning_does_not_interrupt_responses_usage() {
    let mut decoder = Decoder::new(UpstreamProtocol::Responses, &Limits::default());
    let reasoning = json!({
        "type":"reasoning", "id":"rs_1", "summary":[], "encrypted_content":"opaque"
    });
    frame(
        &mut decoder,
        json!({"type":"response.created","response":{"id":"r_1","status":"in_progress"}}),
    )
    .unwrap();
    for kind in ["response.output_item.added", "response.output_item.done"] {
        frame(
            &mut decoder,
            json!({"type":kind,"output_index":0,"item":reasoning.clone()}),
        )
        .unwrap();
    }
    let events = frame(
        &mut decoder,
        json!({"type":"response.completed","response":{
            "id":"r_1","status":"completed","output":[reasoning],
            "usage":{"input_tokens":12,"output_tokens":4,"total_tokens":16}
        }}),
    )
    .unwrap();
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::Usage(usage)
        if usage.input_tokens == Some(12) && usage.output_tokens == Some(4)))
    );
    assert!(decoder.eof().is_ok());
}

#[test]
fn encrypted_content_on_non_reasoning_items_is_rejected() {
    let item = json!({"type":"message","id":"msg_1","content":[],"encrypted_content":"opaque"});
    for kind in [
        "response.output_item.added",
        "response.output_item.done",
        "response.completed",
    ] {
        let mut decoder = Decoder::new(UpstreamProtocol::Responses, &Limits::default());
        frame(
            &mut decoder,
            json!({"type":"response.created","response":{"id":"r_1"}}),
        )
        .unwrap();
        let event = if kind == "response.completed" {
            json!({"type":kind,"response":{"id":"r_1","status":"completed","output":[item.clone()]}})
        } else {
            json!({"type":kind,"output_index":0,"item":item.clone()})
        };
        assert!(matches!(
            frame(&mut decoder, event),
            Err(RelayError::Protocol(_))
        ));
    }
}
#[test]
fn huge_sparse_tool_indexes_cannot_allocate_unbounded_output_blocks() {
    let limits = Limits {
        max_blocks: 1,
        ..Limits::default()
    };
    let mut decoder = Decoder::new(UpstreamProtocol::Chat, &limits);
    let event = json!({"id":"r_1","choices":[{"index":0,"delta":{"tool_calls":[
        {"index":0,"id":"call_1","type":"function","function":{"name":"weather","arguments":"{}"}},
        {"index":u64::MAX,"id":"call_2","type":"function","function":{"name":"weather","arguments":"{}"}}]}}]});
    assert!(matches!(
        frame(&mut decoder, event),
        Err(RelayError::Limit(_))
    ));
}
#[test]
fn cumulative_usage_cannot_decrease_or_overflow() {
    let mut usage = Usage {
        input_tokens: Some(7),
        output_tokens: Some(3),
        ..Usage::default()
    };
    // 92789d0 clamps decreasing usage counters to monotonic max.
    usage
        .merge(Usage {
            input_tokens: Some(6),
            ..Usage::default()
        })
        .unwrap();
    assert_eq!(usage.input_tokens, Some(7));
    let mut usage = Usage {
        input_tokens: Some(u64::MAX),
        ..Usage::default()
    };
    assert!(
        usage
            .merge(Usage {
                output_tokens: Some(1),
                ..Usage::default()
            })
            .is_err()
    );
}

#[test]
fn invalid_usage_does_not_partially_replace_the_last_valid_snapshot() {
    let before = Usage {
        input_tokens: Some(7),
        output_tokens: Some(3),
        ..Usage::default()
    };
    let mut current = before.clone();
    // 92789d0 clamps decreasing output_tokens to monotonic max while accepting input_tokens growth.
    current
        .merge(Usage {
            input_tokens: Some(8),
            output_tokens: Some(2),
            ..Usage::default()
        })
        .unwrap();
    assert_eq!(current.input_tokens, Some(8));
    assert_eq!(current.output_tokens, before.output_tokens);
    let before = Usage {
        input_tokens: Some(u64::MAX),
        ..Usage::default()
    };
    let mut current = before.clone();
    assert!(
        current
            .merge(Usage {
                output_tokens: Some(1),
                ..Usage::default()
            })
            .is_err()
    );
    assert_eq!(current, before);
}

#[test]
fn anthropic_merges_adjacent_assistant_tool_history_in_order() {
    let body = json!({
        "model": "alias",
        "messages": [
            {
                "role": "assistant",
                "content": "first",
                "tool_calls": [{
                    "id": "call_1",
                    "type": "function",
                    "function": {"name": "first_tool", "arguments": "{}"}
                }]
            },
            {
                "role": "assistant",
                "content": "second",
                "tool_calls": [{
                    "id": "call_2",
                    "type": "function",
                    "function": {"name": "second_tool", "arguments": "{}"}
                }]
            },
            {
                "role": "tool",
                "tool_call_id": "call_1",
                "content": "first result"
            },
            {
                "role": "tool",
                "tool_call_id": "call_2",
                "content": "second result"
            }
        ]
    });
    let body = match serde_json::to_vec(&body) {
        Ok(body) => body,
        Err(error) => panic!("test request serializes: {error}"),
    };
    let request = match Request::parse(ClientProtocol::Chat, &body, &Limits::default()) {
        Ok(request) => request,
        Err(error) => panic!("test request parses: {error}"),
    };
    let route = match Route::new(
        "anthropic".into(),
        UpstreamProtocol::Anthropic,
        "https://example.test/messages",
        "claude".into(),
        "test-only",
        1,
    ) {
        Ok(route) => route,
        Err(error) => panic!("test route is valid: {error}"),
    };
    let payload = match request.upstream(&route) {
        Ok(payload) => payload,
        Err(error) => panic!("test request converts: {error}"),
    };
    let messages = payload["messages"].as_array();
    assert_eq!(messages.map(Vec::len), Some(2));
    assert_eq!(
        messages
            .and_then(|messages| messages.first())
            .and_then(|message| message["role"].as_str()),
        Some("assistant")
    );
    let content = messages
        .and_then(|messages| messages.first())
        .and_then(|message| message["content"].as_array());
    assert_eq!(content.map(Vec::len), Some(4));
    assert_eq!(
        content
            .and_then(|content| content.first())
            .and_then(|item| item["text"].as_str()),
        Some("first")
    );
    assert_eq!(
        content
            .and_then(|content| content.get(1))
            .and_then(|item| item["id"].as_str()),
        Some("call_1")
    );
    assert_eq!(
        content
            .and_then(|content| content.get(2))
            .and_then(|item| item["text"].as_str()),
        Some("second")
    );
    assert_eq!(
        content
            .and_then(|content| content.get(3))
            .and_then(|item| item["id"].as_str()),
        Some("call_2")
    );
    let tool_results = messages
        .and_then(|messages| messages.get(1))
        .and_then(|message| message["content"].as_array());
    assert_eq!(
        messages
            .and_then(|messages| messages.get(1))
            .and_then(|message| message["role"].as_str()),
        Some("user")
    );
    assert_eq!(tool_results.map(Vec::len), Some(2));
    assert_eq!(
        tool_results
            .and_then(|items| items.first())
            .and_then(|item| item["tool_use_id"].as_str()),
        Some("call_1")
    );
    assert_eq!(
        tool_results
            .and_then(|items| items.get(1))
            .and_then(|item| item["tool_use_id"].as_str()),
        Some("call_2")
    );
}

#[test]
fn anthropic_merging_preserves_system_and_empty_role_boundaries() {
    let body = json!({"model":"alias","messages":[
        {"role":"system","content":"first instruction"},
        {"role":"developer","content":"second instruction"},
        {"role":"user","content":"first"},
        {"role":"user","content":"second"},
        {"role":"assistant","content":null},
        {"role":"user","content":"third"}
    ]});
    let request = Request::parse(
        ClientProtocol::Chat,
        &serde_json::to_vec(&body).expect("system and role-boundary fixture serializes"),
        &Limits::default(),
    )
    .expect("system and role-boundary fixture parses");
    let payload = request
        .upstream_to(UpstreamProtocol::Anthropic, "claude")
        .expect("system and role-boundary fixture converts");
    assert_eq!(
        payload["system"],
        json!([
            {"type":"text","text":"first instruction"},
            {"type":"text","text":"second instruction"}
        ])
    );
    assert_eq!(
        payload["messages"],
        json!([
            {"role":"user","content":[{"type":"text","text":"first"},{"type":"text","text":"second"}]},
            {"role":"assistant","content":[]},
            {"role":"user","content":[{"type":"text","text":"third"}]}
        ])
    );
    for role in ["system", "developer"] {
        let body = json!({"model":"alias","messages":[
            {"role":"assistant","content":null},
            {"role":role,"content":"late instruction"}
        ]});
        let request = Request::parse(
            ClientProtocol::Chat,
            &serde_json::to_vec(&body).expect("late system fixture serializes"),
            &Limits::default(),
        )
        .expect("late system fixture parses");
        assert!(matches!(
            request.upstream_to(UpstreamProtocol::Anthropic, "claude"),
            Err(RelayError::Unsupported(_))
        ));
    }
}

#[test]
fn anthropic_merging_preserves_signed_thinking_and_empty_same_role_messages() {
    let body = json!({"model":"alias","messages":[
        {"role":"assistant","content":null},
        {"role":"assistant","reasoning_content":"first thought","provider_metadata":{"protocol":"anthropic","signature":"first_signature"},"content":"first answer"},
        {"role":"assistant","content":[]},
        {"role":"assistant","reasoning_content":"second thought","provider_metadata":{"protocol":"anthropic","signature":"second_signature"},"content":"second answer"}
    ]});
    let request = Request::parse(
        ClientProtocol::Chat,
        &serde_json::to_vec(&body).expect("signed thinking fixture serializes"),
        &Limits::default(),
    )
    .expect("signed thinking fixture parses");
    let payload = request
        .upstream_to(UpstreamProtocol::Anthropic, "claude")
        .expect("signed thinking fixture converts");
    assert_eq!(
        payload["messages"],
        json!([{"role":"assistant","content":[
            {"type":"thinking","thinking":"first thought","signature":"first_signature"},
            {"type":"text","text":"first answer"},
            {"type":"thinking","thinking":"second thought","signature":"second_signature"},
            {"type":"text","text":"second answer"}
        ]}])
    );
}

#[test]
fn raw_route_strips_only_ignored_top_level_tiers_from_validated_bytes() {
    let raw: &'static [u8] = br#"{ "model":"real", "speed":"fast", "input":"hi","max_output_tokens":16,"text":{"format":{"type":"json_schema","name":"schema","schema":{"type":"object","properties":{"z":{"type":"string"},"speed":{"type":"string"},"a":{"type":"number"}}}}}, "service_tier":"auto" }"#;
    let mut request =
        Request::parse_deferred_openai(ClientProtocol::Responses, raw, &Limits::default()).unwrap();
    assert_eq!(request.apply_service_tier_policy(false).unwrap(), None);
    let route = legacy_route(UpstreamProtocol::Responses, [false; 5])
        .with_payload_policy(crate::routing::PayloadPolicy::Passthrough);
    // Assigning original bytes alone can never bypass the tier projection.
    request.original_http_body = Some(raw.into());
    assert!(request.upstream_body(&route).is_err());
    request.set_http_passthrough_body(raw.into()).unwrap();
    let wire = request.upstream_body(&route).unwrap();
    let value: Value = serde_json::from_slice(&wire).unwrap();
    assert!(value.get("speed").is_none() && value.get("service_tier").is_none());
    assert!(std::str::from_utf8(&wire).unwrap().contains(
        r#""properties":{"z":{"type":"string"},"speed":{"type":"string"},"a":{"type":"number"}}"#
    ));
    assert_eq!(request.legacy_precharge_body.as_deref(), Some(raw));
}

#[test]
fn responses_originator_is_local_metadata_for_adapt_and_raw_routes() {
    use crate::routing::PayloadPolicy;
    let raw: &'static [u8] = br#"{"model":"real","input":"hello","max_output_tokens":16,"originator":"codex_cli_rs","context":{"private":true},"metadata":{"originator":"nested retained","z":"ordered"}}"#;
    let clean: &'static [u8] = br#"{"model":"real","input":"hello","max_output_tokens":16,"metadata":{"originator":"nested retained","z":"ordered"}}"#;
    let limits = Limits::default();
    let baseline = Request::parse(ClientProtocol::Responses, clean, &limits).unwrap();
    for mut request in [
        Request::parse(ClientProtocol::Responses, raw, &limits).unwrap(),
        Request::parse_deferred_openai(ClientProtocol::Responses, raw, &limits).unwrap(),
        Request::parse_responses_ws(raw, &limits, false, None).unwrap(),
    ] {
        let responses = legacy_route(UpstreamProtocol::Responses, [false; 5]);
        for protocol in [UpstreamProtocol::Chat, UpstreamProtocol::Responses] {
            assert_eq!(
                request
                    .upstream_body_to(protocol, "upstream-fixture")
                    .unwrap(),
                baseline
                    .upstream_body_to(protocol, "upstream-fixture")
                    .unwrap()
            );
        }
        request.set_http_passthrough_body(raw.into()).unwrap();
        let raw_route = responses.with_payload_policy(PayloadPolicy::Passthrough);
        assert_eq!(request.upstream_body(&raw_route).unwrap(), clean);
        assert_eq!(request.legacy_precharge_body.as_deref(), Some(raw));
    }
}

#[test]
fn responses_nested_originator_is_local_and_preserves_unrelated_wire_fields() {
    use crate::routing::PayloadPolicy;
    let raw: &'static [u8] = br#"{"model":"real","stream":true,"max_output_tokens":16,"input":[{"type":"message","role":"user","id":null,"content":[{"type":"input_text","text":"fixture"}]}],"client_metadata":{"x-codex-window-id":"z","originator":"codex_exec","turn_id":"a","x-codex-turn-metadata":"{}"},"tools":[{"type":"function","name":"fixture","description":"fixture","parameters":{"type":"object","properties":{"originator":{"type":"string"},"z":{"type":"number"}}},"strict":false}]}"#;
    let clean: &'static [u8] = br#"{"model":"real","stream":true,"max_output_tokens":16,"input":[{"type":"message","role":"user","id":null,"content":[{"type":"input_text","text":"fixture"}]}],"client_metadata":{"x-codex-window-id":"z","turn_id":"a","x-codex-turn-metadata":"{}"},"tools":[{"type":"function","name":"fixture","description":"fixture","parameters":{"type":"object","properties":{"originator":{"type":"string"},"z":{"type":"number"}}},"strict":false}]}"#;
    let limits = Limits::default();
    let baseline = Request::parse(ClientProtocol::Responses, clean, &limits).unwrap();
    for mut request in [
        Request::parse(ClientProtocol::Responses, raw, &limits).unwrap(),
        Request::parse_deferred_openai(ClientProtocol::Responses, raw, &limits).unwrap(),
        Request::parse_responses_ws(raw, &limits, false, None).unwrap(),
    ] {
        let responses = legacy_route(UpstreamProtocol::Responses, [false; 5]);
        for protocol in [UpstreamProtocol::Chat, UpstreamProtocol::Responses] {
            assert_eq!(
                request
                    .upstream_body_to(protocol, "upstream-fixture")
                    .unwrap(),
                baseline
                    .upstream_body_to(protocol, "upstream-fixture")
                    .unwrap()
            );
        }
        request.set_http_passthrough_body(raw.into()).unwrap();
        let passthrough = responses.with_payload_policy(PayloadPolicy::Passthrough);
        assert_eq!(request.upstream_body(&passthrough).unwrap(), clean);
        assert_eq!(request.legacy_precharge_body.as_deref(), Some(raw));
    }
}

#[test]
fn responses_originator_does_not_relax_other_request_validation() {
    let limits = Limits::default();
    for raw in [
        br#"{"model":"real","input":"hello","originator":"codex_cli_rs","ORIGINATOR":"duplicate"}"#.as_slice(),
        br#"{"model":"real","input":"hello","originator":{"role":"developer"}}"#,
        br#"{"model":"real","input":"hello","originator":"line\nbreak"}"#,
        br#"{"model":"real","input":"hello","originator":""}"#,
        br#"{"model":"real","input":"hello","client_metadata":{"originator":{"role":"developer"}}}"#,
        br#"{"model":"real","input":"hello","client_metadata":{"originator":"a","originator":"b"}}"#,
    ] {
        assert!(Request::parse(ClientProtocol::Responses, raw, &limits).is_err());
        assert!(Request::parse_deferred_openai(ClientProtocol::Responses, raw, &limits).is_err());
        assert!(Request::parse_responses_ws(raw, &limits, false, None).is_err());
    }
    for raw in [
        br#"{"model":"real","input":"hello","originator":"codex_cli_rs","unrelated":true}"#
            .as_slice(),
        br#"{"model":"real","input":"hello","client_metadata":{"originator":"a","unrelated":"b"}}"#,
        br#"{"model":"real","input":"hello","input_extra":{"originator":"a"}}"#,
    ] {
        for request in [
            Request::parse(ClientProtocol::Responses, raw, &limits).unwrap(),
            Request::parse_deferred_openai(ClientProtocol::Responses, raw, &limits).unwrap(),
            Request::parse_responses_ws(raw, &limits, false, None).unwrap(),
        ] {
            let wire = request
                .upstream_to(UpstreamProtocol::Responses, "real")
                .unwrap();
            assert!(wire.get("unrelated").is_none());
            assert!(wire.get("input_extra").is_none());
            assert!(wire.get("originator").is_none());
            assert!(
                wire.get("client_metadata")
                    .and_then(|v| v.get("unrelated"))
                    .is_none()
            );
        }
    }
    assert!(Request::parse_deferred_openai(
        ClientProtocol::Chat,
        br#"{"model":"real","messages":[{"role":"user","content":"hello"}],"originator":"not a Chat field"}"#,
        &limits,
    ).is_err());
}

#[test]
fn native_passthrough_preserves_bytes_with_a_billable_output_limit() {
    let bytes =
        br#"{ "model":"real", "messages":[{"role":"user","content":"hi"}], "max_tokens":4 }"#;
    let mut request =
        Request::parse_deferred_openai(ClientProtocol::Chat, bytes, &Limits::default()).unwrap();
    request.original_http_body = Some(axum::body::Bytes::from_static(bytes));
    let mut route = legacy_route(UpstreamProtocol::Chat, [false; 5])
        .with_payload_policy(crate::routing::PayloadPolicy::Passthrough);
    assert_eq!(request.upstream_body(&route).unwrap(), bytes.as_slice());
    route.model = "other".into();
    assert!(request.upstream_body(&route).is_err());
    route.model = "real".into();
    route.protocol = UpstreamProtocol::Responses;
    assert!(request.upstream_body(&route).is_err());
    route.protocol = UpstreamProtocol::Chat;
    route.payload_policy = crate::routing::PayloadPolicy::Adapt;
    route.overrides =
        Some(serde_json::from_value(json!({"parameters":{"temperature":0.25}})).unwrap());
    let payload: Value = serde_json::from_slice(&request.upstream_body(&route).unwrap()).unwrap();
    assert_eq!(payload["temperature"], json!(0.25));
    assert_eq!(payload["model"], "real");
}

#[test]
fn native_tier_controls_are_removed_before_passthrough_in_both_stream_modes() {
    use crate::routing::{PayloadPolicy, Speed};
    use axum::body::Bytes;

    for (client, upstream) in [
        (ClientProtocol::Anthropic, UpstreamProtocol::Anthropic),
        (ClientProtocol::Gemini, UpstreamProtocol::Gemini),
    ] {
        let route =
            legacy_route(upstream, [false; 5]).with_payload_policy(PayloadPolicy::Passthrough);
        for stream in [false, true] {
            let schema = json!({"type":"object","properties":{
                "speed":{"type":"string"},"service_tier":{"type":"string"},"serviceTier":{"type":"string"}
            }});
            let base = if client == ClientProtocol::Anthropic {
                json!({
                    "model":"real","stream":stream,"max_tokens":32,
                    "messages":[{"role":"user","content":"hello"}],
                    "tools":[{"name":"inspect","input_schema":schema}]
                })
            } else {
                json!({
                    "contents":[{"role":"user","parts":[{"text":"hello"}]}],
                    "generationConfig":{"maxOutputTokens":32},
                    "tools":[{"functionDeclarations":[{"name":"inspect","parametersJsonSchema":schema}]}]
                })
            };
            let parse = |payload: &Value| {
                let bytes = Bytes::from(serde_json::to_vec_pretty(payload).unwrap());
                let request = if client == ClientProtocol::Anthropic {
                    Request::parse(client, &bytes, &Limits::default())
                } else {
                    super::native_gemini::parse("real", stream, &bytes, &Limits::default())
                }
                .unwrap();
                assert_eq!(request.stream, stream);
                (request, bytes)
            };
            let (mut plain, original) = parse(&base);
            assert_eq!(plain.apply_service_tier_policy(false).unwrap(), None);
            plain.set_http_passthrough_body(original.clone()).unwrap();
            assert_eq!(
                plain.upstream_body(&route).unwrap().as_slice(),
                original.as_ref()
            );

            let mut payload = base.clone();
            let service_key = if client == ClientProtocol::Gemini {
                "serviceTier"
            } else {
                "service_tier"
            };
            payload[service_key] = json!("not-a-tier");
            payload["speed"] = json!("fast");
            let (mut ignored, original) = parse(&payload);
            assert_eq!(ignored.apply_service_tier_policy(false).unwrap(), None);
            ignored.set_http_passthrough_body(original).unwrap();
            let forwarded: Value =
                serde_json::from_slice(&ignored.upstream_body(&route).unwrap()).unwrap();
            assert_eq!(forwarded, base, "{client:?}, stream={stream}");
            let (mut invalid, _) = parse(&payload);
            assert!(invalid.apply_service_tier_policy(true).is_err());

            if client == ClientProtocol::Gemini {
                let mut snake_case = base.clone();
                snake_case["service_tier"] = json!("unsupported-fixture-tier");
                let (mut request, bytes) = parse(&snake_case);
                assert_eq!(request.apply_service_tier_policy(false).unwrap(), None);
                request.set_http_passthrough_body(bytes).unwrap();
                let wire: Value =
                    serde_json::from_slice(&request.upstream_body(&route).unwrap()).unwrap();
                assert_eq!(wire, base);
            }
            payload[service_key] = json!("default");
            let (mut conflict, _) = parse(&payload);
            assert!(conflict.apply_service_tier_policy(true).is_err());

            payload.as_object_mut().unwrap().remove(service_key);
            let (mut accepted, _) = parse(&payload);
            assert_eq!(
                accepted.apply_service_tier_policy(true).unwrap(),
                Some(Speed::Fast)
            );
            // A client hint cannot qualify an unpriced passthrough route.
            assert!(accepted.upstream_body(&route).is_err());
        }
    }
}

#[test]
fn responses_ws_frames_follow_the_priced_attempt_for_aliases_and_fallbacks() {
    use super::responses_ws::Create;
    use crate::routing::{DeliveryState, Failure, FailureKind, Speed, store::ReleaseDocument};

    let speeds = ["standard", "fast", "ultrafast"];
    let targets: Vec<_> = ["primary", "legacy"]
        .into_iter()
        .enumerate()
        .map(|(i, name)| {
            let payload = if i == 0 {
                json!("adapt")
            } else {
                json!({"legacy_openai":{"allow_speed":true}})
            };
            json!({"id":i+1,"upstream_id":i+1,"upstream_model":name,"enabled":true,
            "priority":i,"weight":1,"timeout_ms":30000,"speeds":speeds,"payload":payload})
        })
        .collect();
    let upstreams: Vec<_> = (1..=2)
        .map(|id| {
            json!({
                "id":id,"enabled":true,"protocol":"openai_responses",
                "endpoint":format!("https://provider-{id}.invalid/v1"),
                "credential":{"id":id,"revision":1}
            })
        })
        .collect();
    let rules: Vec<_> = speeds
        .iter()
        .enumerate()
        .map(|(i, speed)| {
            json!({
                "id":i+1,"model":"public","group":"default","speed":speed,
                "rates":{"input":1,"output":1,"cache_read":0,"cache_write":0,"request":0},
                "group_multiplier_ppm":1000000,"speed_multiplier_ppm":(i+1)*1000000
            })
        })
        .collect();
    let doc: ReleaseDocument = serde_json::from_value(json!({
        "contract_version":1,
        "routing":{"version":1,"groups":[{"name":"default","enabled":true}],
            "global_model_policy":{"honor_request_service_tier":true,"pass_through_request_enabled":true,
                "thinking_model_blacklist":[],"chat_completions_to_responses_policy":{},
                "ping_interval_enabled":false,"ping_interval_seconds":30},
            "upstreams":upstreams,"aliases":[{"alias":"alias","model":"public","group":"default"}],
            "routes":[{"id":1,"model":"public","group":"default","enabled":true,"speeds":speeds,
                "targets":targets,"failover":{"max_attempts":2,"retry_on":["connect"],"allow_replay_after_send":false}}]},
        "pricing":{"version":1,"rules":rules}
    })).unwrap();
    let router = doc.into_router().unwrap();
    let limits = Limits::default();
    for (model, body_tier, honor, effective) in [
        ("alias", Some("priority"), false, Speed::Standard),
        ("alias", Some("priority"), true, Speed::Fast),
        ("alias/ultrafast", None, true, Speed::Ultrafast),
    ] {
        let mut body = json!({
            "type":"response.create","event_id":"client-id","stream_id":"stream-1",
            "previous_response_id":"resp-previous","model":model,"input":"hello",
            "client_metadata":{"turn_id":"keep-this-id"},"max_output_tokens":16
        });
        if let Some(tier) = body_tier {
            body["service_tier"] = json!(tier);
        }
        let create =
            Create::parse(&serde_json::to_vec(&body).unwrap(), limits.request_bytes).unwrap();
        let mut request =
            Request::parse_responses_ws(&create.request_json, &limits, true, None).unwrap();
        let speed = request.apply_service_tier_policy(honor).unwrap();
        let mut plans = router
            .snapshot()
            .unwrap()
            .ws_model_groups(model, &["default".into()], None, None, speed)
            .unwrap();
        let plan = &mut plans[0];
        assert_eq!(plan.speed(), effective);
        let first = plan.start().unwrap();
        let fallback = plan
            .retry(Failure {
                kind: FailureKind::Connect,
                delivery: DeliveryState::NotSent,
            })
            .unwrap();
        for (is_legacy, attempt) in [(false, first), (true, fallback)] {
            let mut route = Route::new(
                attempt.route_key(),
                UpstreamProtocol::Responses,
                attempt.endpoint(),
                attempt.upstream_model().to_owned(),
                "synthetic",
                attempt.quote().version(),
            )
            .unwrap()
            .with_payload_policy(attempt.payload_policy());
            route.model_attempt = Some(std::sync::Arc::new(attempt));
            let prepared = create.prepare_selected(&request, &route, &limits).unwrap();
            let frame: Value = serde_json::from_slice(&prepared.wire_bytes).unwrap();
            assert_eq!(frame["model"], if is_legacy { "legacy" } else { "primary" });
            assert_eq!(frame["type"], "response.create");
            assert_eq!(frame["previous_response_id"], "resp-previous");
            assert_eq!(frame["stream_id"], "stream-1");
            assert!(frame.get("event_id").is_none());
            assert_eq!(frame["client_metadata"]["turn_id"], "keep-this-id");
            match (effective, is_legacy) {
                (Speed::Standard, _) => {
                    assert!(frame.get("service_tier").is_none());
                    assert!(frame.get("speed").is_none());
                }
                (speed, true) => assert_eq!(frame["speed"], json!(speed)),
                (Speed::Fast, false) => assert_eq!(frame["service_tier"], "priority"),
                (Speed::Ultrafast, false) => assert_eq!(frame["service_tier"], "ultrafast"),
            }
        }
    }
}
