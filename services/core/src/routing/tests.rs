use std::sync::{Arc, Barrier};
use std::thread;
use std::time::Instant;

use rand::{SeedableRng, rngs::StdRng};
use sqlx::PgPool;

use super::store::{PostgresRoutingStore, ReleaseDocument, StoreError};
use super::*;

#[path = "../../../../tests/channel_control/publish_tests.rs"]
mod publish_tests;

fn fixture(version: u64) -> (RoutingConfig, PriceConfig) {
    let speeds = vec![Speed::Standard, Speed::Fast, Speed::Ultrafast];
    let config = RoutingConfig {
        channel_overrides: Default::default(),
        global_model_policy: None,
        channel_affinity: None,
        routing_reliability: None,
        version,
        groups: vec![ModelGroup {
            name: "default".into(),
            enabled: true,
        }],
        upstreams: (1..=2)
            .map(|id| UpstreamConfig {
                id,
                endpoint: format!("https://upstream-{id}.invalid/v1")
                    .try_into()
                    .unwrap(),
                protocol: Protocol::OpenAiChat,
                credential: CredentialRef {
                    id: id * 100,
                    revision: 1,
                },
                enabled: true,
            })
            .collect(),
        routes: vec![ModelRoute {
            id: 1,
            model: "model-a".into(),
            group: "default".into(),
            enabled: true,
            speeds: speeds.clone(),
            targets: (1..=2)
                .map(|id| RouteTarget {
                    id,
                    upstream_id: id,
                    upstream_model: "model-a".into(),
                    enabled: true,
                    priority: 0,
                    weight: if id == 1 { 1 } else { 3 },
                    speeds: speeds.clone(),
                    client_protocols: None,
                    payload: PayloadPolicy::Adapt,
                    timeout_ms: 30_000,
                })
                .collect(),
            failover: FailoverPolicy {
                max_attempts: 2,
                retry_on: vec![
                    RetryCause::Connect,
                    RetryCause::Timeout,
                    RetryCause::RateLimited,
                    RetryCause::ServerError,
                ],
                allow_replay_after_send: false,
            },
        }],
        aliases: vec![ModelAlias {
            group: "default".into(),
            alias: "preferred".into(),
            model: "model-a".into(),
        }],
    };
    let prices = PriceConfig {
        version,
        rules: speeds
            .into_iter()
            .enumerate()
            .map(|(index, speed)| PriceRule {
                rounding: None,
                billing_mode: crate::routing::BillingMode::Tokens,
                tiered: None,
                id: index as u64 + 1,
                model: "model-a".into(),
                group: "default".into(),
                speed,
                rates: TokenRates {
                    input: 3_000_000,
                    output: 12_000_000,
                    cache_read: 300_000,
                    cache_write: 3_750_000,
                    request: 10,
                },
                group_multiplier_ppm: MULTIPLIER_ONE,
                speed_multiplier_ppm: MULTIPLIER_ONE * (index as u32 + 1),
            })
            .collect(),
    };
    (config, prices)
}

fn build(config: RoutingConfig, prices: PriceConfig) -> Router {
    Router::new(config, Arc::new(PriceSnapshot::compile(prices).unwrap())).unwrap()
}

#[test]
fn observed_output_limit_violation_is_scoped_and_rechecks_pinned_plans() {
    let (mut config, mut prices) = fixture(1);
    for upstream in &mut config.upstreams {
        upstream.protocol = Protocol::AnthropicMessages;
    }
    config.routes[0].targets[1].priority = 1;
    let mut other = config.routes[0].clone();
    other.id = 2;
    other.model = "other-model".into();
    for (index, target) in other.targets.iter_mut().enumerate() {
        target.id = index as u64 + 3;
        target.upstream_model.clone_from(&other.model);
    }
    for mut rule in prices.rules.clone() {
        rule.id += 3;
        rule.model.clone_from(&other.model);
        prices.rules.push(rule);
    }
    config.routes.push(other);
    let router = build(config.clone(), prices.clone());
    let request = |model| RouteRequest {
        model,
        group: "default",
        speed: None,
        protocol: Protocol::AnthropicMessages,
        replay: ReplayPermission::Denied,
    };
    let mut pending = router.route(request("model-a")).unwrap();
    let first = router.route(request("model-a")).unwrap().start().unwrap();
    assert_eq!(first.upstream_id(), 1);
    first.mark_output_limit_violated();
    assert!(!first.is_available());

    router
        .set_health(router.version().unwrap(), 1, HealthStatus::Healthy)
        .unwrap();
    assert_eq!(pending.start().unwrap().upstream_id(), 2);
    assert_eq!(
        router
            .route(request("model-a"))
            .unwrap()
            .start()
            .unwrap()
            .upstream_id(),
        2
    );
    assert_eq!(
        router
            .route(request("other-model"))
            .unwrap()
            .start()
            .unwrap()
            .upstream_id(),
        1
    );

    config.version += 1;
    router
        .publish(
            router.version().unwrap(),
            config.clone(),
            Arc::new(PriceSnapshot::compile(prices.clone()).unwrap()),
        )
        .unwrap();
    assert_eq!(
        router
            .route(request("model-a"))
            .unwrap()
            .start()
            .unwrap()
            .upstream_id(),
        2
    );

    config.version += 1;
    config.upstreams[0].credential.revision += 1;
    router
        .publish(
            router.version().unwrap(),
            config,
            Arc::new(PriceSnapshot::compile(prices).unwrap()),
        )
        .unwrap();
    assert_eq!(
        router
            .route(request("model-a"))
            .unwrap()
            .start()
            .unwrap()
            .upstream_id(),
        1
    );
}

#[test]
fn group_price_multiplier_requires_agreement_and_preserves_zero() {
    let (config, mut prices) = fixture(1);
    for rule in &mut prices.rules {
        rule.group_multiplier_ppm = 0;
    }
    let router = build(config.clone(), prices.clone());
    let groups = || vec!["default".into(), "unknown".into()];
    assert_eq!(
        router.group_price_multipliers(groups(), &[]).unwrap(),
        vec![("default".into(), Some(0.0))]
    );
    prices.rules[0].group_multiplier_ppm = 250_000;
    let router = build(config, prices);
    assert_eq!(
        router.group_price_multipliers(groups(), &[]).unwrap(),
        vec![("default".into(), None)]
    );
}

#[test]
fn group_price_multiplier_combines_image_and_text_tariffs() {
    use crate::billing::image_price::{ExactRatio, ImageCountBasis, ImageEndpoint, ImagePriceRule};

    let (mut config, prices) = fixture(1);
    config.groups.push(ModelGroup {
        name: "images".into(),
        enabled: true,
    });
    let router = build(config, prices);
    let groups = || vec!["default".into(), "images".into()];
    let image = ImagePriceRule {
        upstream_id: 1,
        vendor: "fixture".into(),
        billing_group: "images".into(),
        upstream_model: "image".into(),
        semantic_model: "image".into(),
        endpoint: ImageEndpoint::Generations,
        size: "1024x1024".into(),
        quality: "standard".into(),
        usd_micros_per_image: ExactRatio {
            numerator: 1,
            denominator: 1,
        },
        group_multiplier: ExactRatio {
            numerator: 1,
            denominator: 20,
        },
        max_n: 1,
        count_basis: ImageCountBasis::ReturnedPayloads,
        max_budget: crate::billing::Credits::try_from(100).unwrap(),
        source_revision: "fixture".into(),
    };
    let mut equivalent = image.clone();
    equivalent.group_multiplier = ExactRatio {
        numerator: 5,
        denominator: 100,
    };
    let mut text_conflict = image.clone();
    text_conflict.billing_group = "default".into();
    assert_eq!(
        router
            .group_price_multipliers(groups(), &[image, equivalent, text_conflict])
            .unwrap(),
        vec![("default".into(), None), ("images".into(), Some(0.05))]
    );
}

#[test]
fn unicode_group_routes_price_aliases_and_request_keys_are_byte_exact() {
    for group in ["国产", "官key", "国产[Kimi/Deepseek/GLM]", "é", "e\u{301}"] {
        let (mut config, mut prices) = fixture(1);
        config.groups[0].name = group.into();
        for route in &mut config.routes {
            route.group = group.into();
        }
        for alias in &mut config.aliases {
            alias.group = group.into();
        }
        for price in &mut prices.rules {
            price.group = group.into();
        }
        let router = build(config, prices);
        let catalog = router.catalog(group).unwrap();
        assert!(catalog.iter().any(|m| m.name == "preferred"));
        let plan = router
            .route(RouteRequest {
                group,
                model: "preferred",
                ..request()
            })
            .unwrap();
        assert_eq!(plan.canonical_model(), "model-a");
        let wrong = format!("{group} ");
        assert!(router.catalog(&wrong).is_err());
        if group == "é" {
            assert!(router.catalog("e\u{301}").is_err());
        }
        if group == "e\u{301}" {
            assert!(router.catalog("é").is_err());
        }
    }
    assert!(!super::config::valid_model("中文-model"));
}

fn request() -> RouteRequest<'static> {
    RouteRequest {
        model: "model-a",
        group: "default",
        speed: None,
        protocol: Protocol::OpenAiChat,
        replay: ReplayPermission::Denied,
    }
}

fn failure() -> Failure {
    Failure {
        kind: FailureKind::Connect,
        delivery: DeliveryState::NotSent,
    }
}

#[test]
fn legacy_openai_policy_defaults_are_explicit_and_serde_remains_strict() {
    let disabled: PayloadPolicy = serde_json::from_str(r#"{"legacy_openai":{}}"#).unwrap();
    let expected = PayloadPolicy::LegacyOpenai {
        allow_service_tier: false,
        allow_inference_geo: false,
        allow_speed: false,
        allow_safety_identifier: false,
        allow_include_obfuscation: false,
    };
    assert_eq!(disabled, expected);
    for name in [
        "allow_service_tier",
        "allow_inference_geo",
        "allow_speed",
        "allow_safety_identifier",
        "allow_include_obfuscation",
    ] {
        let explicit_false = serde_json::json!({"legacy_openai":{name:false}});
        assert_eq!(
            serde_json::from_value::<PayloadPolicy>(explicit_false).unwrap(),
            expected
        );
        let explicit_true = serde_json::json!({"legacy_openai":{name:true}});
        let policy: PayloadPolicy = serde_json::from_value(explicit_true).unwrap();
        assert_eq!(
            serde_json::to_value(policy).unwrap()["legacy_openai"][name],
            true
        );
        assert_ne!(policy, disabled);
    }
    for invalid in [
        r#"{"legacy_openai":{"unknown":true}}"#,
        r#"{"legacy_openai":{"allow_speed":null}}"#,
        r#"{"legacy_openai":{"allow_speed":"true"}}"#,
        r#"{"legacy_openai":{"allow_speed":true,"allow_speed":false}}"#,
        r#""legacy_openai""#,
        r#"{"legacy_openai":null}"#,
    ] {
        assert!(
            serde_json::from_str::<PayloadPolicy>(invalid).is_err(),
            "{invalid}"
        );
    }
    assert_eq!(
        serde_json::to_string(&PayloadPolicy::Adapt).unwrap(),
        "\"adapt\""
    );
    assert_eq!(
        serde_json::to_string(&PayloadPolicy::Passthrough).unwrap(),
        "\"passthrough\""
    );
}

#[test]
fn legacy_openai_attempt_policy_is_frozen_across_publication_and_retry() {
    let disabled: PayloadPolicy = serde_json::from_str(r#"{"legacy_openai":{}}"#).unwrap();
    let enabled: PayloadPolicy =
        serde_json::from_str(r#"{"legacy_openai":{"allow_speed":true}}"#).unwrap();
    let (mut config, prices) = fixture(1);
    config.global_model_policy = Some(model_policy::GlobalModelPolicy {
        pass_through_request_enabled: false,
        honor_request_service_tier: true,
        thinking_model_blacklist: Vec::new(),
        chat_completions_to_responses_policy: Default::default(),
        ping_interval_enabled: false,
        ping_interval_seconds: 30,
    });
    config.routes[0].targets[0].priority = 0;
    config.routes[0].targets[0].payload = disabled;
    config.routes[0].targets[1].priority = 1;
    config.routes[0].targets[1].payload = enabled;
    let router = build(config, prices);
    let mut old = router.route(request()).unwrap();
    let first = old.start().unwrap();
    assert_eq!((first.target_id(), first.payload_policy()), (1, disabled));
    let (mut next, next_prices) = fixture(2);
    next.routes[0].targets[0].priority = 0;
    next.routes[0].targets[0].payload = enabled;
    next.routes[0].targets[1].priority = 1;
    next.routes[0].targets[1].payload = disabled;
    router
        .publish(
            router.version().unwrap(),
            next,
            Arc::new(PriceSnapshot::compile(next_prices).unwrap()),
        )
        .unwrap();
    assert_eq!(first.payload_policy(), disabled);
    let second = old.retry(failure()).unwrap();
    assert_eq!((second.target_id(), second.payload_policy()), (2, enabled));
    assert_eq!(second.version(), first.version());
    let mut new = router.route(request()).unwrap();
    let current = new.start().unwrap();
    assert_eq!(
        (current.target_id(), current.payload_policy()),
        (1, enabled)
    );
    assert_ne!(current.version(), first.version());

    let bytes =
        br#"{"model":"model-a","messages":[{"role":"user","content":"hello"}],"speed":"standard"}"#;
    let request = crate::relay::Request::parse_deferred_openai(
        crate::relay::ClientProtocol::Chat,
        bytes,
        &crate::relay::Limits::default(),
    )
    .unwrap();
    let mut admitted = request.clone();
    assert_eq!(
        admitted.apply_service_tier_policy(true).unwrap(),
        Some(Speed::Standard)
    );
    for (attempt, honors, allows_speed) in [
        (first, true, false),
        (second, true, true),
        (current, false, true),
    ] {
        let mut route = crate::relay::Route::new(
            "synthetic".into(),
            crate::relay::UpstreamProtocol::Chat,
            attempt.endpoint(),
            attempt.upstream_model().to_owned(),
            "synthetic",
            attempt.quote().version(),
        )
        .unwrap()
        .with_payload_policy(attempt.payload_policy());
        route.model_attempt = Some(Arc::new(attempt));
        assert!(request.upstream(&route).unwrap().get("speed").is_none());
        if honors {
            let payload = admitted.upstream(&route).unwrap();
            assert_eq!(
                payload.get("speed").cloned(),
                allows_speed.then(|| serde_json::json!("standard"))
            );
        } else {
            assert!(matches!(
                admitted.upstream(&route),
                Err(crate::relay::RelayError::RouteUnavailable)
            ));
        }
    }
}

#[test]
fn legacy_openai_native_targets_and_cross_protocol_adaptation_fail_closed() {
    let policy: PayloadPolicy = serde_json::from_str(r#"{"legacy_openai":{}}"#).unwrap();
    for protocol in [
        Protocol::AnthropicMessages,
        Protocol::Gemini,
        Protocol::SystemOne,
    ] {
        let (mut config, prices) = fixture(1);
        config.upstreams[0].protocol = protocol;
        config.routes[0].targets[0].payload = policy;
        assert!(Router::new(config, Arc::new(PriceSnapshot::compile(prices).unwrap())).is_err());
    }
    let (mut config, prices) = fixture(1);
    config.routes[0].targets.truncate(1);
    config.routes[0].targets[0].payload = policy;
    config.routes[0].targets[0].upstream_model = "mapped-provider-model".into();
    let router = build(config, prices);
    assert!(router.route(request()).is_ok());
    for protocol in [
        Protocol::OpenAiResponses,
        Protocol::AnthropicMessages,
        Protocol::Gemini,
        Protocol::SystemOne,
    ] {
        assert!(
            router
                .route(RouteRequest {
                    protocol,
                    ..request()
                })
                .is_err()
        );
    }
}

fn invalid(config: RoutingConfig, prices: PriceConfig) {
    let result =
        PriceSnapshot::compile(prices).and_then(|prices| Router::new(config, Arc::new(prices)));
    assert!(result.is_err());
}

#[test]
fn seeded_weights_match_configured_ratio_without_replacement() {
    let (config, prices) = fixture(1);
    let router = build(config, prices);
    let mut rng = StdRng::seed_from_u64(0x4c4d4d);
    let mut count = [0_u64; 2];
    for _ in 0..40_000 {
        let mut plan = router.route_with_rng(request(), &mut rng).unwrap();
        let first = plan.start().unwrap();
        count[first.upstream_id() as usize - 1] += 1;
        let second = plan.retry(failure()).unwrap();
        assert_ne!(first.upstream_id(), second.upstream_id());
        assert_eq!(first.quote(), second.quote());
        assert_eq!(first.version(), second.version());
        assert_eq!(second.canonical_model(), "model-a");
        assert_eq!(
            plan.retry(failure()).unwrap_err(),
            RoutingError::AttemptsExhausted
        );
    }
    // Fixed-seed algorithm regression, not a benchmark or a production SLA.
    assert!((9_400..=10_600).contains(&count[0]), "counts={count:?}");
}

#[test]
fn priorities_are_strict_and_failover_reaches_only_the_pinned_backup() {
    let (mut config, prices) = fixture(1);
    config.routes[0].targets[0].weight = 1;
    config.routes[0].targets[1].weight = u32::MAX;
    config.routes[0].targets[1].priority = 1;
    let router = build(config, prices);
    for _ in 0..100 {
        let mut plan = router.route(request()).unwrap();
        assert_eq!(plan.start().unwrap().upstream_id(), 1);
        assert_eq!(plan.retry(failure()).unwrap().upstream_id(), 2);
    }
}

#[test]
fn disabled_upstream_target_zero_weight_and_health_are_excluded() {
    for variant in 0..5 {
        let (mut config, prices) = fixture(1);
        match variant {
            0 => config.upstreams[0].enabled = false,
            1 => config.routes[0].targets[0].enabled = false,
            2 => config.routes[0].targets[0].weight = 0,
            _ => {}
        }
        let router = build(config, prices);
        let version = router.version().unwrap();
        if variant == 3 {
            router
                .set_health(version, 1, HealthStatus::Unhealthy)
                .unwrap();
        }
        if variant == 4 {
            router
                .set_health(version, 1, HealthStatus::Unknown)
                .unwrap();
        }
        for _ in 0..100 {
            assert_eq!(
                router
                    .route(request())
                    .unwrap()
                    .start()
                    .unwrap()
                    .upstream_id(),
                2
            );
        }
        router
            .set_health(version, 2, HealthStatus::Unhealthy)
            .unwrap();
        assert_eq!(
            router.route(request()).unwrap_err(),
            RoutingError::NoEligibleUpstream
        );
    }
}

#[test]
fn alias_group_and_speed_resolution_are_explicit() {
    let (mut config, prices) = fixture(1);
    config.routes[0].targets[0].speeds = vec![Speed::Standard, Speed::Fast];
    config.routes[0].targets[1].speeds = vec![Speed::Standard, Speed::Ultrafast];
    let router = build(config, prices);
    let fast = RouteRequest {
        model: "preferred/fast",
        ..request()
    };
    let mut plan = router.route(fast).unwrap();
    assert_eq!(plan.canonical_model(), "model-a");
    assert_eq!(plan.requested_model(), "preferred/fast");
    assert_eq!(plan.speed(), Speed::Fast);
    assert_eq!(plan.start().unwrap().upstream_id(), 1);
    assert_eq!(
        plan.quote().multipliers_ppm(),
        (MULTIPLIER_ONE, 2 * MULTIPLIER_ONE)
    );
    let mut ultra = router
        .route(RouteRequest {
            model: "model-a/ultrafast",
            ..request()
        })
        .unwrap();
    assert_eq!(ultra.start().unwrap().upstream_id(), 2);
    assert_eq!(
        router
            .route(RouteRequest {
                speed: Some(Speed::Ultrafast),
                ..fast
            })
            .unwrap_err(),
        RoutingError::ConflictingSpeed
    );
    assert_eq!(
        router
            .route(RouteRequest {
                group: "private",
                ..request()
            })
            .unwrap_err(),
        RoutingError::UnknownGroup
    );
    assert_eq!(
        router
            .route(RouteRequest {
                model: "other-model",
                ..request()
            })
            .unwrap_err(),
        RoutingError::UnknownModel
    );
}

#[test]
fn passthrough_never_silently_rewrites_model_or_protocol() {
    let (mut config, prices) = fixture(1);
    for target in &mut config.routes[0].targets {
        target.payload = PayloadPolicy::Passthrough;
    }
    let router = build(config, prices);
    let attempt = router
        .route(RouteRequest {
            speed: Some(Speed::Fast),
            ..request()
        })
        .unwrap()
        .start()
        .unwrap();
    assert_eq!(attempt.payload_policy(), PayloadPolicy::Passthrough);
    assert_eq!(attempt.upstream_model(), "model-a");
    assert_eq!(
        router.route_adapted(request()).unwrap_err(),
        RoutingError::NoEligibleUpstream
    );
    for req in [
        RouteRequest {
            model: "preferred",
            ..request()
        },
        RouteRequest {
            model: "model-a/fast",
            ..request()
        },
        RouteRequest {
            protocol: Protocol::AnthropicMessages,
            ..request()
        },
    ] {
        assert_eq!(
            router.route(req).unwrap_err(),
            RoutingError::NoEligibleUpstream
        );
    }
}

#[test]
fn adapted_routing_filters_passthrough_before_priority_selection() {
    // @context-fold begin adapted-routing-priority-test
    let (mut config, prices) = fixture(1);
    config.routes[0].targets[0].payload = PayloadPolicy::Passthrough;
    config.routes[0].targets[1].priority = 1;
    let router = build(config, prices);

    let passthrough = router.route(request()).unwrap().start().unwrap();
    assert_eq!(passthrough.target_id(), 1);
    assert_eq!(passthrough.payload_policy(), PayloadPolicy::Passthrough);

    let adapted = router.route_adapted(request()).unwrap().start().unwrap();
    assert_eq!(adapted.target_id(), 2);
    assert_eq!(adapted.payload_policy(), PayloadPolicy::Adapt);
    // @context-fold end adapted-routing-priority-test
}

#[test]
fn disabled_group_route_and_speed_fail_closed() {
    let (mut config, prices) = fixture(1);
    config.groups[0].enabled = false;
    assert_eq!(
        build(config, prices).route(request()).unwrap_err(),
        RoutingError::GroupDisabled
    );
    let (mut config, prices) = fixture(1);
    config.routes[0].enabled = false;
    let router = build(config, prices);
    assert_eq!(
        router.route(request()).unwrap_err(),
        RoutingError::RouteDisabled
    );
    assert!(router.catalog("default").unwrap().is_empty());
    let (mut config, prices) = fixture(1);
    config.routes[0].speeds = vec![Speed::Standard];
    for target in &mut config.routes[0].targets {
        target.speeds = vec![Speed::Standard];
    }
    assert_eq!(
        build(config, prices)
            .route(RouteRequest {
                speed: Some(Speed::Fast),
                ..request()
            })
            .unwrap_err(),
        RoutingError::SpeedDisabled
    );
}

#[test]
fn fixed_point_prices_sum_disjoint_usage_and_round_once() {
    let (_, prices) = fixture(1);
    let snapshot = PriceSnapshot::compile(prices).unwrap();
    let usage = Usage {
        input: 1_000_000,
        output: 10,
        cache_read: 100,
        cache_write: 4,
    };
    assert_eq!(
        snapshot
            .quote("model-a", "default", Speed::Standard)
            .unwrap()
            .charge(usage)
            .unwrap(),
        MicroUsd(3_000_175)
    );
    assert_eq!(
        snapshot
            .quote("model-a", "default", Speed::Fast)
            .unwrap()
            .charge(usage)
            .unwrap(),
        MicroUsd(6_000_350)
    );
    let (_, mut prices) = fixture(1);
    for rule in &mut prices.rules {
        rule.rates = TokenRates {
            input: 250_000,
            output: 250_000,
            cache_read: 0,
            cache_write: 0,
            request: 0,
        };
    }
    let snapshot = PriceSnapshot::compile(prices).unwrap();
    let quote = snapshot
        .quote("model-a", "default", Speed::Standard)
        .unwrap();
    assert_eq!(
        quote
            .charge(Usage {
                input: 1,
                output: 1,
                ..Usage::default()
            })
            .unwrap(),
        MicroUsd(1)
    );
    assert_eq!(quote.charge(Usage::default()).unwrap(), MicroUsd(0));
}

#[test]
fn price_overflow_is_an_error_never_a_saturated_or_negative_charge() {
    let (_, mut prices) = fixture(1);
    prices.rules[0].rates.input = i64::MAX as u64;
    prices.rules[0].group_multiplier_ppm = MAX_MULTIPLIER;
    prices.rules[0].speed_multiplier_ppm = MAX_MULTIPLIER;
    let snapshot = PriceSnapshot::compile(prices).unwrap();
    assert_eq!(
        snapshot
            .quote("model-a", "default", Speed::Standard)
            .unwrap()
            .charge(Usage {
                input: u64::MAX,
                ..Usage::default()
            }),
        Err(RoutingError::PriceOverflow)
    );
}

#[test]
fn publication_is_atomic_monotonic_and_does_not_change_in_flight_prices() {
    let (config, prices) = fixture(1);
    let router = build(config, prices.clone());
    let mut old = router.route(request()).unwrap();
    let first = old.start().unwrap();
    let expected = router.version().unwrap();
    let (config, mut next_prices) = fixture(2);
    next_prices.rules[0].rates.input = 9_000_000;
    router
        .publish(
            expected,
            config,
            Arc::new(PriceSnapshot::compile(next_prices).unwrap()),
        )
        .unwrap();
    let second = old.retry(failure()).unwrap();
    assert_eq!(first.quote(), second.quote());
    assert_eq!(old.quote().rates().input, 3_000_000);
    let current = router.route(request()).unwrap();
    assert_eq!(
        current.version(),
        ReleaseVersion {
            routing: 2,
            pricing: 2
        }
    );
    assert_eq!(current.quote().rates().input, 9_000_000);
    let (config, _) = fixture(3);
    assert_eq!(
        router.publish(
            expected,
            config,
            Arc::new(PriceSnapshot::compile(prices).unwrap())
        ),
        Err(RoutingError::VersionConflict)
    );
}

#[test]
fn invalid_publish_preserves_last_good_config_and_reused_price_versions_are_rejected() {
    let (config, prices) = fixture(1);
    let router = build(config, prices.clone());
    let version = router.version().unwrap();
    let (mut config, _) = fixture(2);
    let mut changed_prices = prices.clone();
    changed_prices.rules[0].rates.input += 1;
    assert_eq!(
        router.publish(
            version,
            config.clone(),
            Arc::new(PriceSnapshot::compile(changed_prices).unwrap())
        ),
        Err(RoutingError::PriceVersionConflict)
    );
    config.routes[0].targets[0].upstream_id = 999;
    assert!(
        router
            .publish(
                version,
                config,
                Arc::new(PriceSnapshot::compile(prices.clone()).unwrap())
            )
            .is_err()
    );
    assert_eq!(router.version().unwrap(), version);
    let (config, _) = fixture(2);
    router
        .publish(
            version,
            config,
            Arc::new(PriceSnapshot::compile(prices).unwrap()),
        )
        .unwrap();
    assert_eq!(
        router.version().unwrap(),
        ReleaseVersion {
            routing: 2,
            pricing: 1
        }
    );
}

#[test]
fn only_one_simultaneous_publisher_can_win() {
    let (config, prices) = fixture(1);
    let router = Arc::new(build(config, prices));
    let expected = router.version().unwrap();
    let barrier = Arc::new(Barrier::new(3));
    let handles: Vec<_> = (2..=3)
        .map(|version| {
            let router = Arc::clone(&router);
            let barrier = Arc::clone(&barrier);
            thread::spawn(move || {
                let (config, prices) = fixture(version);
                let prices = Arc::new(PriceSnapshot::compile(prices).unwrap());
                barrier.wait();
                router.publish(expected, config, prices)
            })
        })
        .collect();
    barrier.wait();
    let results: Vec<_> = handles
        .into_iter()
        .map(|handle| handle.join().unwrap())
        .collect();
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    assert_eq!(
        results
            .iter()
            .filter(|r| matches!(r, Err(RoutingError::VersionConflict)))
            .count(),
        1
    );
}

#[test]
fn concurrent_readers_never_observe_mixed_route_and_price_versions() {
    let (config, prices) = fixture(1);
    let router = Arc::new(build(config, prices));
    let barrier = Arc::new(Barrier::new(5));
    let readers: Vec<_> = (0..4)
        .map(|_| {
            let router = Arc::clone(&router);
            let barrier = Arc::clone(&barrier);
            thread::spawn(move || {
                barrier.wait();
                for _ in 0..5_000 {
                    let mut plan = router.route(request()).unwrap();
                    let version = plan.version();
                    assert_eq!(version.routing, version.pricing);
                    assert_eq!(plan.quote().version(), version.pricing);
                    assert_eq!(plan.start().unwrap().version(), version);
                    assert_eq!(plan.retry(failure()).unwrap().version(), version);
                }
            })
        })
        .collect();
    barrier.wait();
    for next in 2..=100 {
        let (config, prices) = fixture(next);
        router
            .publish(
                router.version().unwrap(),
                config,
                Arc::new(PriceSnapshot::compile(prices).unwrap()),
            )
            .unwrap();
    }
    for reader in readers {
        reader.join().unwrap();
    }
}

#[test]
fn unsafe_replay_partial_output_and_terminal_errors_cannot_be_bypassed() {
    let (config, prices) = fixture(1);
    let router = build(config, prices);
    for (report, expected) in [
        (
            Failure {
                kind: FailureKind::Timeout,
                delivery: DeliveryState::PossiblyAccepted,
            },
            RoutingError::UnsafeReplay,
        ),
        (
            Failure {
                kind: FailureKind::ServerError,
                delivery: DeliveryState::ResponseStarted,
            },
            RoutingError::ResponseAlreadyStarted,
        ),
        (
            Failure {
                kind: FailureKind::Authentication,
                delivery: DeliveryState::Rejected,
            },
            RoutingError::RetryDisallowed,
        ),
        (
            Failure {
                kind: FailureKind::ClientError,
                delivery: DeliveryState::Rejected,
            },
            RoutingError::RetryDisallowed,
        ),
        (
            Failure {
                kind: FailureKind::Cancelled,
                delivery: DeliveryState::NotSent,
            },
            RoutingError::RetryDisallowed,
        ),
        (
            Failure {
                kind: FailureKind::InvalidResponse,
                delivery: DeliveryState::PossiblyAccepted,
            },
            RoutingError::RetryDisallowed,
        ),
    ] {
        let mut plan = router.route(request()).unwrap();
        plan.start().unwrap();
        assert_eq!(plan.retry(report).unwrap_err(), expected);
        assert_eq!(
            plan.retry(failure()).unwrap_err(),
            RoutingError::InvalidTransition
        );
        assert_eq!(plan.start().unwrap_err(), RoutingError::InvalidTransition);
    }
}

#[test]
fn replay_after_send_needs_both_permissions_and_rejections_can_retry() {
    for (configured, requested, allowed) in [
        (false, false, false),
        (false, true, false),
        (true, false, false),
        (true, true, true),
    ] {
        let (mut config, prices) = fixture(1);
        config.routes[0].failover.allow_replay_after_send = configured;
        let router = build(config, prices);
        let mut plan = router
            .route(RouteRequest {
                replay: if requested {
                    ReplayPermission::ExplicitlyAllowed
                } else {
                    ReplayPermission::Denied
                },
                ..request()
            })
            .unwrap();
        plan.start().unwrap();
        assert_eq!(
            plan.allows_failure(
                Failure {
                    kind: FailureKind::Timeout,
                    delivery: DeliveryState::PossiblyAccepted,
                },
                None
            ),
            allowed
        );
        assert!(!plan.allows_failure(
            Failure {
                kind: FailureKind::Timeout,
                delivery: DeliveryState::ResponseStarted,
            },
            None
        ));
        assert_eq!(
            plan.retry(Failure {
                kind: FailureKind::Timeout,
                delivery: DeliveryState::PossiblyAccepted
            })
            .is_ok(),
            allowed
        );
        let mut plan = router.route(request()).unwrap();
        plan.start().unwrap();
        assert!(
            plan.retry(Failure {
                kind: FailureKind::RateLimited,
                delivery: DeliveryState::Rejected
            })
            .is_ok()
        );
    }
}

#[test]
fn default_policy_does_not_retry_and_plan_must_start_once() {
    let (mut config, prices) = fixture(1);
    config.routes[0].failover = FailoverPolicy::default();
    let mut plan = build(config, prices).route(request()).unwrap();
    assert_eq!(
        plan.retry(failure()).unwrap_err(),
        RoutingError::InvalidTransition
    );
    plan.start().unwrap();
    assert_eq!(plan.start().unwrap_err(), RoutingError::InvalidTransition);
    assert_eq!(
        plan.retry(failure()).unwrap_err(),
        RoutingError::RetryDisallowed
    );
}

#[test]
fn operational_stop_survives_health_reports_and_route_only_publication() {
    let (config, prices) = fixture(1);
    let router = build(config, prices.clone());
    let mut plan = router.route(request()).unwrap();
    let first = plan.start().unwrap();
    let other = if first.upstream_id() == 1 { 2 } else { 1 };
    let expected = router.version().unwrap();
    router
        .set_operational_enabled(expected, other, false)
        .unwrap();
    router
        .set_health(expected, other, HealthStatus::Healthy)
        .unwrap();
    let (config, _) = fixture(2);
    router
        .publish(
            expected,
            config,
            Arc::new(PriceSnapshot::compile(prices).unwrap()),
        )
        .unwrap();
    assert_eq!(
        plan.retry(failure()).unwrap_err(),
        RoutingError::AttemptsExhausted
    );
    assert_eq!(
        router.set_health(expected, other, HealthStatus::Healthy),
        Err(RoutingError::VersionConflict)
    );
    for _ in 0..50 {
        assert_eq!(
            router
                .route(request())
                .unwrap()
                .start()
                .unwrap()
                .upstream_id(),
            first.upstream_id()
        );
    }
}

#[test]
fn old_failures_do_not_poison_a_replaced_credential_or_endpoint() {
    let (config, prices) = fixture(1);
    let router = build(config, prices);
    let old = router.route(request()).unwrap().start().unwrap();
    let (mut config, prices) = fixture(2);
    for upstream in &mut config.upstreams {
        upstream.credential.revision = 2;
        upstream.endpoint = format!("https://replacement-{}.invalid", upstream.id)
            .try_into()
            .unwrap();
    }
    router
        .publish(
            router.version().unwrap(),
            config,
            Arc::new(PriceSnapshot::compile(prices).unwrap()),
        )
        .unwrap();
    old.mark_unhealthy();
    let new = router.route(request()).unwrap().start().unwrap();
    assert_eq!(new.credential_ref().revision, 2);
    assert_eq!(old.credential_ref().revision, 1);
    assert!(new.endpoint().contains("replacement"));
    assert!(!old.endpoint().contains("replacement"));
}

#[test]
fn malformed_duplicate_and_unpriced_configuration_is_rejected() {
    for variant in 0..11 {
        let (mut config, mut prices) = fixture(1);
        match variant {
            0 => config.routes.push(config.routes[0].clone()),
            1 => config.aliases[0].model = "preferred".into(),
            2 => config.aliases[0].alias = "model-a".into(),
            3 => config.routes[0].targets[0].upstream_id = 999,
            4 => config.routes[0].failover.max_attempts = 9,
            5 => config.upstreams[0].credential.revision = 0,
            6 => {
                prices.rules.pop();
            }
            7 => prices.rules.push(prices.rules[0].clone()),
            8 => prices.rules[0].speed_multiplier_ppm = 0,
            9 => config.routes[0].targets[1].upstream_id = 1,
            10 => config.routes[0].model = "model-a/fast".into(),
            _ => unreachable!(),
        }
        invalid(config, prices);
    }
}

#[test]
fn credential_values_and_endpoint_secrets_cannot_enter_logs_or_public_config() {
    for endpoint in [
        "https://user:sk-secret@example.invalid/v1",
        "https://example.invalid/v1?api_key=sk-secret",
        "https://example.invalid/v1#sk-secret",
        "http://example.invalid/v1",
        "https://example.invalid/\nsk-secret",
    ] {
        let error = Endpoint::try_from(endpoint.to_owned()).unwrap_err();
        assert!(!format!("{error:?}").contains("sk-secret"));
    }
    let (config, prices) = fixture(1);
    assert!(!format!("{config:?}").contains("upstream-1.invalid"));
    let router = build(config.clone(), prices.clone());
    let mut plan = router.route(request()).unwrap();
    let attempt = plan.start().unwrap();
    let debug = format!("{plan:?} {attempt:?} {:?}", attempt.credential_ref());
    let public = serde_json::to_string(&router.catalog("default").unwrap()).unwrap();
    for text in [&debug, &public] {
        assert!(!text.contains("upstream-1.invalid"));
        assert!(!text.contains("credential_id"));
        assert!(!text.contains("credential_revision"));
    }
    assert!(!public.contains("credential"));
    assert!(!public.contains("endpoint"));
    let document = ReleaseDocument {
        contract_version: CONTRACT_VERSION,
        routing: config,
        pricing: prices,
    };
    let mut value = serde_json::to_value(document).unwrap();
    value["routing"]["upstreams"][0]["api_key"] = "sk-secret".into();
    let error = ReleaseDocument::decode(&serde_json::to_vec(&value).unwrap()).unwrap_err();
    assert_eq!(error, StoreError::InvalidDocument);
    let error = StoreError::from(sqlx::Error::Protocol("sk-secret".into()));
    assert!(!format!("{error:?}").contains("sk-secret"));
}

#[test]
fn a_saved_release_recovers_without_go_or_any_live_control_plane() {
    let (config, prices) = fixture(1);
    let bytes = ReleaseDocument {
        contract_version: CONTRACT_VERSION,
        routing: config,
        pricing: prices,
    }
    .encode()
    .unwrap();
    let recovered = ReleaseDocument::decode(&bytes)
        .unwrap()
        .into_router()
        .unwrap();
    let mut plan = recovered.route(request()).unwrap();
    // Scripted upstream one returns a transport failure; the approved peer succeeds.
    let first = plan.start().unwrap();
    first.mark_unhealthy();
    let successful = plan.retry(failure()).unwrap();
    assert_ne!(first.upstream_id(), successful.upstream_id());
    assert_eq!(first.canonical_model(), successful.canonical_model());
    assert_eq!(successful.quote().version(), 1);
}

async fn database(pool: &PgPool) -> PostgresRoutingStore {
    sqlx::raw_sql(include_str!("../../schema/routing.sql"))
        .execute(pool)
        .await
        .unwrap();
    let store = PostgresRoutingStore::new(pool.clone());
    for id in [100, 200] {
        store
            .register_credential_reference(CredentialRef { id, revision: 1 })
            .await
            .unwrap();
    }
    store
}

#[sqlx::test]
async fn postgres_publish_recover_and_sealed_rows_are_immutable(pool: PgPool) {
    let store = database(&pool).await;
    assert_eq!(
        store.load_active().await.unwrap_err(),
        StoreError::NotConfigured
    );
    let (config, prices) = fixture(1);
    store.stage_prices(prices.clone()).await.unwrap();
    store.stage_prices(prices.clone()).await.unwrap();
    let published = store.publish(config, 1, None).await.unwrap();
    let recovered = store.load_active().await.unwrap();
    assert_eq!(published, recovered);
    let router = recovered.into_router().unwrap();
    assert!(router.route(request()).unwrap().start().is_ok());
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM routing_targets")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 2);
    for query in [
        "UPDATE routing_price_rules SET input_rate = 0 WHERE version = 1",
        "UPDATE routing_upstreams SET endpoint = 'https://changed.invalid' WHERE version = 1",
        "UPDATE routing_config_versions SET sealed = false WHERE version = 1",
        "UPDATE routing_price_versions SET document = '{}'::jsonb WHERE version = 1",
        "DELETE FROM routing_targets WHERE version = 1",
        "INSERT INTO routing_groups VALUES (1, 'late-group', true)",
        "UPDATE routing_active_release SET config_version = NULL WHERE singleton",
        "DELETE FROM routing_active_release",
    ] {
        assert!(
            sqlx::query(query).execute(&pool).await.is_err(),
            "mutation unexpectedly accepted"
        );
    }
    let mut changed = prices;
    changed.rules[0].rates.input += 1;
    assert_eq!(
        store.stage_prices(changed).await.unwrap_err(),
        StoreError::VersionAlreadyExists
    );
    assert_eq!(store.load_active().await.unwrap().routing.version, 1);
}

#[sqlx::test]
async fn postgres_legacy_openai_policies_survive_publish_reload_and_retry(pool: PgPool) {
    let store = database(&pool).await;
    let (mut config, prices) = fixture(1);
    config.routes[0].targets[0].payload = PayloadPolicy::Passthrough;
    store.stage_prices(prices).await.unwrap();
    store.publish(config, 1, None).await.unwrap();
    let projection: Vec<serde_json::Value> =
        sqlx::query_scalar("SELECT payload FROM routing_targets WHERE version=1 ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        projection,
        vec![serde_json::json!("passthrough"), serde_json::json!("adapt")]
    );

    let flags = [
        "allow_service_tier",
        "allow_inference_geo",
        "allow_speed",
        "allow_safety_identifier",
        "allow_include_obfuscation",
    ];
    // Exercise omitted defaults through the actual SQL publication boundary too.
    let (config, _) = fixture(2);
    let mut document = serde_json::to_value(config).unwrap();
    for target in document["routes"][0]["targets"].as_array_mut().unwrap() {
        target["payload"] = serde_json::json!({"legacy_openai": {}});
    }
    sqlx::query("SELECT routing_publish_config($1, 1, 1, 1)")
        .bind(document)
        .execute(&pool)
        .await
        .unwrap();
    let recovered = store.load_active().await.unwrap();
    let disabled = recovered.routing.routes[0].targets[0].payload;
    assert_eq!(
        serde_json::to_value(disabled).unwrap(),
        serde_json::json!({
            "legacy_openai": flags.into_iter().map(|name| (name.to_owned(), serde_json::Value::Bool(false)))
                .collect::<serde_json::Map<String, serde_json::Value>>()
        })
    );
    let router = recovered.into_router().unwrap();
    let mut old = router.route(request()).unwrap();
    let first = old.start().unwrap();

    for mask in 0..32_u64 {
        let version = mask + 3;
        let values = flags
            .into_iter()
            .enumerate()
            .map(|(bit, name)| {
                (
                    name.to_owned(),
                    serde_json::Value::Bool(mask & (1 << bit) != 0),
                )
            })
            .collect::<serde_json::Map<String, serde_json::Value>>();
        let policy: PayloadPolicy =
            serde_json::from_value(serde_json::json!({"legacy_openai": values})).unwrap();
        let (mut config, _) = fixture(version);
        for target in &mut config.routes[0].targets {
            target.payload = policy;
        }
        let published = store
            .publish(
                config,
                1,
                Some(ReleaseVersion {
                    routing: version - 1,
                    pricing: 1,
                }),
            )
            .await
            .unwrap();
        // New connections and a new store recover exclusively from durable state.
        let reopened = PgPool::connect_with(pool.connect_options().as_ref().clone())
            .await
            .unwrap();
        let loaded = PostgresRoutingStore::new(reopened.clone())
            .load_active()
            .await
            .unwrap();
        assert_eq!(loaded, published);
        let restarted = ReleaseDocument::decode(&loaded.encode().unwrap())
            .unwrap()
            .into_router()
            .unwrap();
        assert_eq!(
            restarted
                .route(request())
                .unwrap()
                .start()
                .unwrap()
                .payload_policy(),
            policy
        );
        let projection: Vec<serde_json::Value> =
            sqlx::query_scalar("SELECT payload FROM routing_targets WHERE version=$1 ORDER BY id")
                .bind(version as i64)
                .fetch_all(&reopened)
                .await
                .unwrap();
        assert_eq!(projection, vec![serde_json::to_value(policy).unwrap(); 2]);
        loaded.apply(&router).unwrap();
        assert_eq!(
            router
                .route(request())
                .unwrap()
                .start()
                .unwrap()
                .payload_policy(),
            policy
        );
        reopened.close().await;
    }
    assert_eq!(first.payload_policy(), disabled);
    let retry = old.retry(failure()).unwrap();
    assert_eq!(retry.payload_policy(), disabled);
    assert_eq!(retry.version(), first.version());
    assert!(
        sqlx::query("UPDATE routing_targets SET payload='\"adapt\"'::jsonb WHERE version=2")
            .execute(&pool)
            .await
            .is_err()
    );
}

#[sqlx::test]
async fn postgres_legacy_openai_invalid_policy_publication_is_atomic(pool: PgPool) {
    let store = database(&pool).await;
    let (config, prices) = fixture(1);
    store.stage_prices(prices).await.unwrap();
    let active = store.publish(config, 1, None).await.unwrap();
    let tables = [
        "routing_credential_refs",
        "routing_price_versions",
        "routing_config_versions",
        "routing_active_release",
        "routing_price_rules",
        "routing_groups",
        "routing_upstreams",
        "routing_routes",
        "routing_targets",
        "routing_aliases",
    ];
    let mut before = Vec::<serde_json::Value>::new();
    for table in tables {
        before.push(sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT coalesce(jsonb_agg(to_jsonb(t) ORDER BY to_jsonb(t)::text), '[]'::jsonb) FROM {table} t"
        ))).fetch_one(&pool).await.unwrap());
    }
    let mut invalid = vec![
        serde_json::json!(null),
        serde_json::json!(true),
        serde_json::json!([]),
        serde_json::json!("legacy_openai"),
        serde_json::json!("unknown"),
        serde_json::json!({}),
        serde_json::json!({"legacy_openai": null}),
        serde_json::json!({"legacy_openai": []}),
        serde_json::json!({"legacy_openai": true}),
        serde_json::json!({"legacy_openai": {}, "adapt": null}),
        serde_json::json!({"legacy_openai": {"unknown": true}}),
    ];
    for name in [
        "allow_service_tier",
        "allow_inference_geo",
        "allow_speed",
        "allow_safety_identifier",
        "allow_include_obfuscation",
    ] {
        for value in [
            serde_json::Value::Null,
            serde_json::json!("true"),
            serde_json::json!(1),
            serde_json::json!([]),
            serde_json::json!({}),
        ] {
            invalid.push(serde_json::json!({"legacy_openai": {name: value}}));
        }
    }
    for policy in invalid.into_iter().map(Some).chain(std::iter::once(None)) {
        let (config, _) = fixture(2);
        let mut document = serde_json::to_value(config).unwrap();
        // Reject after a valid first target has already been projected.
        if let Some(policy) = &policy {
            assert!(serde_json::from_value::<PayloadPolicy>(policy.clone()).is_err());
            document["routes"][0]["targets"][1]["payload"] = policy.clone();
        } else {
            document["routes"][0]["targets"][1]
                .as_object_mut()
                .unwrap()
                .remove("payload");
            assert!(serde_json::from_value::<RoutingConfig>(document.clone()).is_err());
        }
        let error = sqlx::query("SELECT routing_publish_config($1, 1, 1, 1)")
            .bind(document)
            .execute(&pool)
            .await
            .unwrap_err();
        assert_eq!(
            error.as_database_error().unwrap().code().as_deref(),
            Some(if policy.is_some() { "23514" } else { "23502" }),
            "{policy:?}"
        );
        assert_eq!(store.load_active().await.unwrap(), active);
        for (index, table) in tables.into_iter().enumerate() {
            let after: serde_json::Value = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT coalesce(jsonb_agg(to_jsonb(t) ORDER BY to_jsonb(t)::text), '[]'::jsonb) FROM {table} t"
            ))).fetch_one(&pool).await.unwrap();
            assert_eq!(
                after, before[index],
                "partial publication in {table}: {policy:?}"
            );
        }
    }
}

#[sqlx::test]
async fn postgres_independent_price_staging_and_compare_and_swap(pool: PgPool) {
    let store = database(&pool).await;
    let (config, prices) = fixture(1);
    store.stage_prices(prices).await.unwrap();
    store.publish(config, 1, None).await.unwrap();
    let (config2, prices2) = fixture(2);
    let (config3, _) = fixture(3);
    store.stage_prices(prices2).await.unwrap();
    assert_eq!(store.load_active().await.unwrap().pricing.version, 1);
    let expected = Some(ReleaseVersion {
        routing: 1,
        pricing: 1,
    });
    let (a, b) = tokio::join!(
        store.publish(config2, 2, expected),
        store.publish(config3, 2, expected)
    );
    assert_eq!(usize::from(a.is_ok()) + usize::from(b.is_ok()), 1);
    assert!(
        matches!(a, Err(StoreError::VersionConflict))
            || matches!(b, Err(StoreError::VersionConflict))
    );
    let active = store.load_active().await.unwrap();
    assert_eq!(active.pricing.version, 2);
    let active_version = ReleaseVersion {
        routing: active.routing.version,
        pricing: active.pricing.version,
    };
    let (mut bad, _) = fixture(active_version.routing + 1);
    bad.upstreams[0].credential.revision = 999;
    assert_eq!(
        store
            .publish(bad, 2, Some(active_version))
            .await
            .unwrap_err(),
        StoreError::Database
    );
    let current = store.load_active().await.unwrap();
    assert_eq!(current, active);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM routing_config_versions")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 2, "failed publication left a partial snapshot");
}

/// Reproducible, opt-in ROUTING-ONLY benchmark. No HTTP, database, or billing claims.
#[test]
#[ignore = "run explicitly with --release and --nocapture; see routing/README.md"]
fn routing_benchmark() {
    // Keep this runtime guard so debug builds can still compile the ignored benchmark.
    assert!(
        !std::hint::black_box(cfg!(debug_assertions)),
        "benchmark requires --release"
    );
    fn parameter(name: &str, default: usize, max: usize) -> usize {
        let value = std::env::var(name)
            .ok()
            .map(|s| s.parse::<usize>().expect("integer parameter"))
            .unwrap_or(default);
        assert!((1..=max).contains(&value), "invalid benchmark parameter");
        value
    }
    let requests = parameter("ROUTING_BENCH_REQUESTS", 1_000_000, 100_000_000);
    let threads = parameter("ROUTING_BENCH_THREADS", 4, 256).min(requests);
    let models = parameter("ROUTING_BENCH_MODELS", 1_000, 100_000);
    let (mut config, mut prices) = fixture(1);
    let template = config.routes[0].clone();
    let price_template = prices.rules.clone();
    config.aliases.clear();
    config.routes.clear();
    prices.rules.clear();
    let names: Arc<Vec<String>> =
        Arc::new((0..models).map(|index| format!("model-{index}")).collect());
    for (index, name) in names.iter().enumerate() {
        let mut route = template.clone();
        route.id = index as u64 + 1;
        route.model = name.clone();
        for (offset, target) in route.targets.iter_mut().enumerate() {
            target.id = (index * 2 + offset + 1) as u64;
            target.upstream_model = name.clone();
        }
        config.routes.push(route);
        for (offset, template) in price_template.iter().enumerate() {
            let mut price = template.clone();
            price.id = (index * 3 + offset + 1) as u64;
            price.model = name.clone();
            prices.rules.push(price);
        }
    }
    let router = Arc::new(build(config, prices));
    let barrier = Arc::new(Barrier::new(threads + 1));
    let ready = Arc::new(Barrier::new(threads + 1));
    let handles: Vec<_> = (0..threads)
        .map(|worker| {
            let router = Arc::clone(&router);
            let barrier = Arc::clone(&barrier);
            let names = Arc::clone(&names);
            let ready = Arc::clone(&ready);
            let count = requests / threads + usize::from(worker < requests % threads);
            thread::spawn(move || {
                // Warm up the thread-local RNG and instruction/data paths outside timing.
                for index in 0..1_000 {
                    std::hint::black_box(
                        router
                            .route(RouteRequest {
                                model: &names[index % models],
                                ..request()
                            })
                            .unwrap()
                            .start()
                            .unwrap(),
                    );
                }
                let mut samples = Vec::with_capacity(count / 100 + 1);
                ready.wait();
                barrier.wait();
                for index in 0..count {
                    let sampled = index % 100 == 0;
                    let started = sampled.then(Instant::now);
                    let mut plan = router
                        .route(RouteRequest {
                            model: &names[(index + worker) % models],
                            ..request()
                        })
                        .unwrap();
                    std::hint::black_box(plan.start().unwrap());
                    if let Some(started) = started {
                        samples.push(started.elapsed().as_nanos());
                    }
                }
                samples
            })
        })
        .collect();
    ready.wait();
    let start = Instant::now();
    barrier.wait();
    let mut samples = Vec::new();
    for handle in handles {
        samples.extend(handle.join().unwrap());
    }
    let elapsed = start.elapsed();
    samples.sort_unstable();
    let percentile = |p: usize| samples[(samples.len() - 1) * p / 100];
    println!(
        "routing-only; os={}; arch={}; threads={threads}; models={models}; targets=2; requests={requests}; elapsed_s={:.6}; requests_per_s={:.0}; sampled_p50_ns={}; sampled_p95_ns={}; sampled_p99_ns={}; samples={}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        elapsed.as_secs_f64(),
        requests as f64 / elapsed.as_secs_f64(),
        percentile(50),
        percentile(95),
        percentile(99),
        samples.len()
    );
}

#[test]
fn route_edit_order_is_canonical_after_recovery() {
    let (mut config, prices) = fixture(1);
    let mut disabled = config.routes[0].clone();
    disabled.id = 2;
    disabled.model = "disabled".into();
    disabled.enabled = false;
    disabled.targets.clear();
    config.routes.push(disabled);
    // A targeted edit removes its old entry and appends the replacement.
    config.routes.rotate_left(1);
    let router = build(config.clone(), prices);
    let published = router.catalog_document().unwrap();
    assert_ne!(published.routing, config);
    config.sort_document_order();
    assert_eq!(published.routing, config);
    assert_eq!(router.catalog_document().unwrap().routing, config);
}

#[test]
fn catalog_document_keeps_exact_routing_price_snapshot_across_publication() {
    let (config, prices) = fixture(1);
    let router = build(config.clone(), prices.clone());
    let first = router.catalog_document().unwrap();
    assert_eq!(first.contract_version, CONTRACT_VERSION);
    assert_eq!(
        serde_json::to_value(&first.routing).unwrap(),
        serde_json::to_value(&config).unwrap()
    );
    assert_eq!(
        serde_json::to_value(&first.pricing).unwrap(),
        serde_json::to_value(&prices).unwrap()
    );
    let mut next_config = config;
    let mut next_prices = prices;
    next_config.version = 2;
    next_config.routes[0].targets[0].timeout_ms = 31_000;
    next_prices.version = 3;
    next_prices.rules[0].rates.input = 7_000_000;
    let version = router
        .publish(
            router.version().unwrap(),
            next_config.clone(),
            Arc::new(PriceSnapshot::compile(next_prices.clone()).unwrap()),
        )
        .unwrap();
    let after = router.catalog_document().unwrap();
    assert_eq!(
        (after.routing.version, after.pricing.version),
        (version.routing, version.pricing)
    );
    assert_eq!(
        serde_json::to_value(&after.routing).unwrap(),
        serde_json::to_value(&next_config).unwrap()
    );
    assert_eq!(
        serde_json::to_value(&after.pricing).unwrap(),
        serde_json::to_value(&next_prices).unwrap()
    );
    // A previously projected document remains the old complete pair.
    assert_eq!((first.routing.version, first.pricing.version), (1, 1));
    assert_eq!(first.routing.routes[0].targets[0].timeout_ms, 30_000);
    assert_eq!(first.pricing.rules[0].rates.input, 3_000_000);
}

#[test]
fn responses_websocket_selects_native_target_before_priority_and_keeps_pin() {
    let (mut config, prices) = fixture(1);
    config.upstreams[1].protocol = Protocol::OpenAiResponses;
    config.routes[0].targets[0].priority = 0;
    config.routes[0].targets[1].priority = 1;
    config.routes[0].failover.max_attempts = 1;
    let router = build(config, prices);
    let groups = ["default".to_owned()];
    for pinned in [
        None,
        Some((
            2,
            CredentialRef {
                id: 200,
                revision: 1,
            },
        )),
    ] {
        let mut plans = router
            .route_responses_ws_groups("model-a", &groups, Some([5; 32]), pinned)
            .unwrap();
        let selected = plans[0].start().unwrap();
        assert_eq!(selected.target_id(), 2);
        assert_eq!(selected.protocol(), Protocol::OpenAiResponses);
    }
    assert!(
        router
            .route_responses_ws_groups(
                "model-a",
                &groups,
                None,
                Some((
                    1,
                    CredentialRef {
                        id: 100,
                        revision: 1
                    }
                ))
            )
            .unwrap()
            .is_empty()
    );
}

#[test]
fn client_protocols_restrict_before_priority_and_retry() {
    for payload in [PayloadPolicy::Adapt, PayloadPolicy::Passthrough] {
        let (mut config, prices) = fixture(1);
        config.routes[0].targets[0].priority = 0;
        config.routes[0].targets[0].payload = payload;
        config.routes[0].targets[0].client_protocols = Some(vec![Protocol::AnthropicMessages]);
        config.routes[0].targets[1].priority = 1;
        let router = build(config, prices);
        // The generic passthrough path must honor the restriction too.
        let mut generic = router.route(request()).unwrap();
        assert_eq!(generic.start().unwrap().target_id(), 2);
        assert!(generic.retry(failure()).is_err());
        let mut adapted = router.route_adapted(request()).unwrap();
        assert_eq!(adapted.start().unwrap().target_id(), 2);
        assert!(adapted.retry(failure()).is_err());
        for affinity in [None, Some([7; 32])] {
            let mut groups = router
                .route_adapted_groups(
                    "model-a",
                    &["default".into()],
                    Protocol::OpenAiChat,
                    affinity,
                )
                .unwrap();
            assert_eq!(groups.len(), 1);
            assert_eq!(groups[0].start().unwrap().target_id(), 2);
        }
        if payload == PayloadPolicy::Adapt {
            let mut allowed = router
                .route_adapted(RouteRequest {
                    protocol: Protocol::AnthropicMessages,
                    ..request()
                })
                .unwrap();
            assert_eq!(allowed.start().unwrap().target_id(), 1);
        }
    }
}

#[test]
fn client_protocols_do_not_restrict_other_models() {
    let (mut config, mut prices) = fixture(1);
    let mut other = config.routes[0].clone();
    other.id = 2;
    other.model = "model-b".into();
    for target in &mut other.targets {
        target.id += 2;
        target.upstream_model = "model-b".into();
    }
    config.routes.push(other);
    let other_prices: Vec<_> = prices
        .rules
        .iter()
        .cloned()
        .map(|mut price| {
            price.id += 3;
            price.model = "model-b".into();
            price
        })
        .collect();
    prices.rules.extend(other_prices);
    for target in &mut config.routes[0].targets {
        target.client_protocols = Some(vec![Protocol::AnthropicMessages]);
    }
    let router = build(config, prices);
    assert!(matches!(
        router.route_adapted(request()),
        Err(RoutingError::NoEligibleUpstream)
    ));
    let mut other = router
        .route_adapted(RouteRequest {
            model: "model-b",
            ..request()
        })
        .unwrap();
    assert!(matches!(other.start().unwrap().target_id(), 3 | 4));
}

#[test]
fn client_protocols_empty_and_duplicate_lists_are_invalid() {
    for invalid in [
        vec![],
        vec![Protocol::AnthropicMessages, Protocol::AnthropicMessages],
    ] {
        let (mut config, prices) = fixture(1);
        config.routes[0].targets[0].client_protocols = Some(invalid);
        assert!(matches!(
            Router::new(config, Arc::new(PriceSnapshot::compile(prices).unwrap())),
            Err(RoutingError::InvalidConfig("route target"))
        ));
    }
}

#[test]
fn client_protocols_none_preserves_old_release_bytes_and_snapshot_retry() {
    let (mut config, prices) = fixture(1);
    config.routes[0].targets[0].priority = 0;
    config.routes[0].targets[1].priority = 1;
    let old = ReleaseDocument {
        contract_version: 1,
        routing: config,
        pricing: prices,
    }
    .encode()
    .unwrap();
    assert!(
        !std::str::from_utf8(&old)
            .unwrap()
            .contains("client_protocols")
    );
    let recovered = ReleaseDocument::decode(&old).unwrap();
    assert_eq!(recovered.encode().unwrap(), old);
    let router = recovered.into_router().unwrap();
    let mut pinned = router.route_adapted(request()).unwrap();
    let first = pinned.start().unwrap();
    assert_eq!(first.target_id(), 1);

    let (mut next, next_prices) = fixture(2);
    for target in &mut next.routes[0].targets {
        target.client_protocols = Some(vec![Protocol::AnthropicMessages]);
    }
    let restricted_bytes = ReleaseDocument {
        contract_version: 1,
        routing: next,
        pricing: next_prices,
    }
    .encode()
    .unwrap();
    let restricted = ReleaseDocument::decode(&restricted_bytes).unwrap();
    assert_eq!(restricted.encode().unwrap(), restricted_bytes);
    router
        .publish(
            router.version().unwrap(),
            restricted.routing,
            Arc::new(PriceSnapshot::compile(restricted.pricing).unwrap()),
        )
        .unwrap();
    assert!(matches!(
        router.route_adapted(request()),
        Err(RoutingError::NoEligibleUpstream)
    ));
    let retry = pinned.retry(failure()).unwrap();
    assert_eq!(retry.target_id(), 2);
    assert_eq!(retry.version(), first.version());
}

#[test]
fn legacy_haiku_payload_requires_anthropic_upstream_and_strict_config() {
    let policy = PayloadPolicy::LegacyAnthropicHaikuSystemCacheV1;
    assert_eq!(
        serde_json::to_value(policy).unwrap(),
        serde_json::json!("legacy_anthropic_haiku_system_cache_v1")
    );
    assert!(
        serde_json::from_str::<PayloadPolicy>(
            r#"{"legacy_anthropic_haiku_system_cache_v1":{"extra":true}}"#
        )
        .is_err()
    );
    for protocol in [
        Protocol::OpenAiChat,
        Protocol::OpenAiResponses,
        Protocol::Gemini,
        Protocol::AnthropicMessages,
    ] {
        let (mut config, prices) = fixture(1);
        config.routes[0].targets[0].payload = policy;
        config.upstreams[0].protocol = protocol;
        let result = Router::new(config, Arc::new(PriceSnapshot::compile(prices).unwrap()));
        assert_eq!(result.is_ok(), protocol == Protocol::AnthropicMessages);
    }
}

#[path = "key_pool_tests.rs"]
mod key_pool_tests;

#[test]
fn reliability_global_budget_status_and_pinned_key_candidates() {
    let (mut config, prices) = fixture(1);
    config.routes[0].targets.truncate(1);
    let mut policy: RoutingReliability = serde_json::from_value(serde_json::json!({
        "retry_times":10,"retry_status_codes":"401, 500-505,504-507",
        "auto_disable":true,"disable_status_codes":"401","disable_keywords":["invalid key"],
        "disable_threshold_seconds":5,"probe_enabled":true,"probe_mode":"passive_recovery",
        "probe_interval_seconds":30,"auto_recover":true
    }))
    .unwrap();
    assert_eq!(
        serde_json::to_value(&policy).unwrap()["retry_status_codes"],
        "401,500-507"
    );
    assert!(serde_json::from_str::<StatusRanges>("\"401-400\"").is_err());
    let error = Failure {
        kind: FailureKind::Authentication,
        delivery: DeliveryState::Rejected,
    };
    let primary = config.upstreams[0].credential;
    let mut keys = vec![primary];
    keys.extend((1..=12).map(|i| CredentialRef {
        id: primary.id + i,
        revision: 1,
    }));
    config.routing_reliability = Some(policy.clone());
    let router = build(config.clone(), prices.clone());
    router
        .install_credential_pools(
            router.version().unwrap(),
            &std::collections::BTreeMap::from([(1, keys)]),
        )
        .unwrap();
    let mut filtered = router.route(request()).unwrap();
    assert_eq!(filtered.planned_len(), 11);
    let last = filtered.attempts_iter().last().unwrap();
    let last_key = last.route_key();
    assert!(last_key.ends_with("-a10"));
    filtered
        .retain_dispatches(&[last_key.clone()].into())
        .unwrap();
    assert_eq!(filtered.planned_len(), 1);
    let selected = filtered.start().unwrap();
    assert_eq!(selected.route_key(), last_key);
    assert_eq!(selected.credential_ref(), last.credential_ref());
    assert!(filtered.retain_dispatches(&Default::default()).is_err());
    let mut plan = router.route(request()).unwrap();
    let mut attempts = vec![plan.start().unwrap()];
    assert!(!plan.allows_failure(error, Some(403)));
    assert!(!plan.allows_failure(
        Failure {
            delivery: DeliveryState::ResponseStarted,
            ..error
        },
        Some(401)
    ));
    for _ in 0..10 {
        attempts.push(plan.retry_http(error, Some(401)).unwrap());
    }
    assert_eq!(
        attempts
            .iter()
            .map(Attempt::route_key)
            .collect::<std::collections::HashSet<_>>()
            .len(),
        11
    );
    assert_eq!(
        attempts
            .iter()
            .map(Attempt::credential_ref)
            .collect::<std::collections::HashSet<_>>()
            .len(),
        11
    );
    assert!(plan.retry_http(error, Some(401)).is_err());
    policy.retry_times = 0;
    config.routing_reliability = Some(policy);
    let router = build(config, prices);
    let mut plan = router.route(request()).unwrap();
    plan.start().unwrap();
    assert!(plan.retry_http(error, Some(401)).is_err());
}

#[test]
fn global_model_policy_preserves_exact_kimi_exceptions_and_channel_override() {
    let (mut config, prices) = fixture(1);
    let policy: super::model_policy::GlobalModelPolicy = serde_json::from_value(serde_json::json!({
        "pass_through_request_enabled":true,
        "thinking_model_blacklist":["moonshotai/kimi-k2-thinking","kimi-k2-thinking"],
        "chat_completions_to_responses_policy":{"enabled":true,"all_channels":true,"model_patterns":["^gpt-"],"overrides":{"2":false}},
        "ping_interval_enabled":false,"ping_interval_seconds":30
    })).unwrap();
    let compiled = policy.clone().compile(&config.upstreams).unwrap();
    assert!(compiled.preserve_suffix("moonshotai/kimi-k2-thinking"));
    assert!(compiled.preserve_suffix("kimi-k2-thinking"));
    assert!(!compiled.preserve_suffix("other/kimi-k2-thinking"));
    assert!(compiled.upgrade_chat(1, "gpt-5"));
    assert!(!compiled.upgrade_chat(2, "gpt-5"));
    assert!(!compiled.upgrade_chat(1, "foo-gpt-5"));
    config.global_model_policy = Some(policy);
    let router = Router::new(config, Arc::new(PriceSnapshot::compile(prices).unwrap())).unwrap();
    let plan = router
        .route(RouteRequest {
            model: "model-a-thinking",
            ..request()
        })
        .unwrap();
    assert_eq!(plan.canonical_model(), "model-a");
    assert_eq!(
        plan.global_policy().unwrap().config.ping_interval_seconds,
        30
    );
    assert_eq!(
        router
            .catalog_document()
            .unwrap()
            .routing
            .global_model_policy
            .unwrap(),
        compiled.config
    );
}

#[test]
fn channel_overrides_validate_only_reviewed_request_fields_and_error_codes() {
    let (mut config, prices) = fixture(1);
    for (value, allowed) in [
        (
            serde_json::json!({"parameters":{"temperature":0.25,"top_p":0.9},"headers":{"x-client-version":"2026.11"},"status_codes":{"401":502}}),
            true,
        ),
        (
            serde_json::json!({"headers":{"authorization":"secret"}}),
            false,
        ),
        (serde_json::json!({"parameters":{"max_tokens":1}}), false),
        (serde_json::json!({"parameters":{"stream":1}}), false),
        (serde_json::json!({"status_codes":{"401":200}}), false),
    ] {
        config
            .channel_overrides
            .insert(1, serde_json::from_value(value).unwrap());
        assert_eq!(
            Router::new(
                config.clone(),
                Arc::new(PriceSnapshot::compile(prices.clone()).unwrap())
            )
            .is_ok(),
            allowed
        );
    }
}

#[test]
fn reliability_manual_stops_and_revision_fenced_key_health() {
    use std::collections::{BTreeMap, HashMap};
    let (mut cfg, prices) = fixture(1);
    cfg.routes[0].targets.truncate(1);
    cfg.routing_reliability=Some(serde_json::from_value(serde_json::json!({
        "retry_times":1,"retry_status_codes":"401","auto_disable":true,"disable_status_codes":"401",
        "disable_keywords":[],"disable_threshold_seconds":5,"probe_enabled":true,"probe_mode":"scheduled_all",
        "probe_interval_seconds":30,"auto_recover":true
    })).unwrap());
    let primary = cfg.upstreams[0].credential;
    let other = CredentialRef {
        id: 99,
        revision: 1,
    };
    let router = build(cfg.clone(), prices.clone());
    let v = router.version().unwrap();
    let pools = BTreeMap::from([(1, vec![primary, other])]);
    router.install_credential_pools(v, &pools).unwrap();
    let failing = HashMap::from([(1, HashMap::from([(primary, false)]))]);
    router.install_health(v, &failing).unwrap();
    assert_eq!(
        router
            .route(request())
            .unwrap()
            .start()
            .unwrap()
            .credential_ref(),
        other
    );
    router.set_operational_enabled(v, 1, false).unwrap();
    router.install_health(v, &HashMap::new()).unwrap();
    assert!(router.route(request()).is_err());
    let (_, _, probes) = router.reliability_probes().unwrap().unwrap();
    assert!(probes.iter().all(|u| u.id != 1));
    cfg.version += 1;
    cfg.upstreams[0].credential.revision += 1;
    let changed = cfg.upstreams[0].credential;
    router
        .publish(v, cfg, Arc::new(PriceSnapshot::compile(prices).unwrap()))
        .unwrap();
    assert_eq!(
        router.install_health(v, &failing),
        Err(RoutingError::VersionConflict)
    );
    assert_eq!(
        router
            .route(request())
            .unwrap()
            .start()
            .unwrap()
            .credential_ref(),
        changed
    );
}

#[test]
fn prompt_cache_affinity_experiment_counts_second_turn_same_supplier_opportunities() {
    use rand::{SeedableRng, rngs::StdRng};
    use sha2::{Digest, Sha256};

    let (mut config, prices) = fixture(1);
    for target in &mut config.routes[0].targets {
        target.weight = 1;
    }
    let router = build(config, prices);
    let mut baseline = StdRng::seed_from_u64(0x4c4d4d);
    let groups = vec!["default".to_owned()];
    let mut before = 0;
    let mut after = 0;
    let mut distribution = [0; 2];
    let conversations = 2048;
    for conversation in 0_u64..conversations {
        // Baseline: independent weighted draws for two requests with one
        // reusable prefix. Only the fixture's RNG is fixed for reproducibility.
        let mut independent = || {
            router
                .route_with_rng(request(), &mut baseline)
                .unwrap()
                .start()
                .unwrap()
                .upstream_id()
        };
        before += u64::from(independent() == independent());

        // Each conversation gets its own synthetic scope and both turns share it.
        let scope = Sha256::digest(conversation.to_be_bytes()).into();
        let first_target = || {
            router
                .route_adapted_groups("model-a", &groups, Protocol::OpenAiChat, Some(scope))
                .unwrap()[0]
                .planned_attempts()[0]
                .upstream_id()
        };
        let first = first_target();
        distribution[(first - 1) as usize] += 1;
        after += u64::from(first == first_target());
    }
    println!(
        "same_supplier_on_second_turn before={before}/{conversations} after={after}/{conversations} first_turn_distribution={distribution:?}"
    );
    assert!((900..=1150).contains(&before));
    assert_eq!(after, conversations);
    assert!(
        distribution
            .into_iter()
            .all(|count| (900..=1150).contains(&count))
    );
}

fn mixed_official_release(version: u64, write: u64) -> (RoutingConfig, PriceConfig) {
    let (mut config, mut pricing) = fixture(version);
    config.upstreams[0].protocol = Protocol::AnthropicMessages;
    config.upstreams[1].protocol = Protocol::OpenAiResponses;
    let mut gemini = config.upstreams[0].clone();
    gemini.id = 3;
    gemini.credential.id = 300;
    gemini.protocol = Protocol::Gemini;
    config.upstreams.push(gemini);
    let route = &mut config.routes[0];
    let mut target = route.targets[0].clone();
    target.id = 3;
    target.upstream_id = 3;
    route.targets.push(target);
    for target in &mut route.targets {
        target.priority = target.id as u16;
    }
    route.failover.max_attempts = 3;
    let digest = format!("{version:064x}");
    let rate = |n| DecimalRate {
        numerator: n,
        denominator: 1_000_000,
    };
    for rule in &mut pricing.rules {
        rule.billing_mode = BillingMode::OfficialFlat;
        rule.rates = TokenRates {
            input: 0,
            output: 0,
            cache_read: 0,
            cache_write: 0,
            request: 0,
        };
        rule.tiered = Some(TieredTariff {
            revision: 2,
            source_digest: digest.clone(),
            uses_cache_read: true,
            uses_cache_write: true,
            uses_cache_write_1h: true,
            uses_cache_write_12h: false,
            calendar: None,
            tiers: vec![TokenTier {
                up_to_input_tokens: None,
                rates: TieredRates {
                    input: rate(20),
                    output: rate(30),
                    cache_read: rate(4),
                    cache_write: rate(write),
                    cache_write_1h: Some(rate(write)),
                    cache_write_12h: None,
                },
            }],
        });
    }
    (config, pricing)
}

#[test]
fn mixed_official_attempts_preserve_the_target_meter_through_reorder_retry_and_repricing() {
    let (routing, prices) = mixed_official_release(1, 8);
    let router = build(routing, prices);
    let mut plan = router.route(request()).unwrap();
    let template = plan.quote();
    assert_eq!(template.billing_mode(), BillingMode::OfficialFlat);
    assert!(template.tiered().is_none());
    assert!(!template.is_bound_official_flat());
    assert!(template.charge(Usage::default()).is_err());
    let unbound = template.with_credit_rate(CreditRate::new(1, 500_000).unwrap());
    assert!(unbound.charge(Usage::default()).is_err());
    assert!(unbound.reservation_ceiling(1, 0).is_err());
    assert!(
        unbound
            .charge_tiered_usage(TieredUsage::default(), InputSemantics::Inclusive)
            .is_err()
    );
    let versions = |a: &Attempt| (a.upstream_id(), a.quote().tiered().unwrap().revision());
    assert_eq!(
        plan.planned_attempts()
            .iter()
            .map(versions)
            .collect::<Vec<_>>(),
        [(1, 2), (2, 4), (3, 1)]
    );
    plan.prefer_channel(2);
    assert_eq!(
        plan.candidate_attempts()
            .iter()
            .map(versions)
            .collect::<Vec<_>>(),
        [(2, 4), (1, 2), (3, 1)]
    );
    let openai = plan.start().unwrap();
    let saved = openai
        .quote()
        .freeze_for_price_test(openai.canonical_model(), openai.group())
        .unwrap();
    let original = serde_json::to_vec(&saved).unwrap();
    let (routing, prices) = mixed_official_release(2, 40);
    router
        .publish(
            plan.version(),
            routing,
            Arc::new(PriceSnapshot::compile(prices).unwrap()),
        )
        .unwrap();
    let anthropic = plan.retry(failure()).unwrap();
    let gemini = plan.retry(failure()).unwrap();
    assert_eq!(
        [versions(&openai), versions(&anthropic), versions(&gemini)],
        [(2, 4), (1, 2), (3, 1)]
    );
    assert!(plan.retry(failure()).is_err());
    for candidate in [&openai, &anthropic, &gemini] {
        let quote = candidate.quote();
        assert_eq!(quote.version(), 1);
        assert!(quote.is_bound_official_flat());
        let stored = quote.tiered().unwrap().tariff();
        assert_eq!(stored.source_digest, format!("{:064x}", 1));
        assert_eq!(
            stored.tiers[0].rates.cache_write.numerator,
            if candidate.protocol() == Protocol::Gemini {
                0
            } else {
                8
            }
        );
    }
    let paid = crate::billing::charging::Usage {
        input: 1_000_000,
        cache_creation: Some(crate::billing::charging::CacheCreationUsage {
            total: 1_000_000,
            twelve_hour: Some(250_000),
            five_minute: None,
            one_hour: None,
            cache_creation_mode: None,
            reported_total: None,
        }),
        ..Default::default()
    };
    let restored: crate::billing::charging::Price = serde_json::from_slice(&original).unwrap();
    assert_eq!(restored.cost(paid).unwrap(), 4);
    let mut next = router.route(request()).unwrap();
    next.prefer_channel(2);
    let fresh = next.start().unwrap();
    assert_eq!(fresh.quote().version(), 2);
    assert_eq!(
        fresh
            .quote()
            .freeze_for_price_test(fresh.canonical_model(), fresh.group())
            .unwrap()
            .cost(paid)
            .unwrap(),
        20
    );
    assert_eq!(restored.cost(paid).unwrap(), 4);
}

#[test]
fn mixed_official_template_rejects_nonflat_sources_and_incompatible_payloads() {
    let (mut config, prices) = mixed_official_release(1, 0);
    let flat = PriceSnapshot::compile(prices.clone())
        .unwrap()
        .template("model-a", "default", Speed::Standard)
        .unwrap();
    for (protocol, revision) in [
        (Protocol::OpenAiChat, 4),
        (Protocol::OpenAiResponses, 4),
        (Protocol::AnthropicMessages, 2),
        (Protocol::Gemini, 1),
    ] {
        let quote = flat.for_target(protocol, PayloadPolicy::Adapt).unwrap();
        let t = quote.tiered().unwrap().tariff();
        assert_eq!(t.revision, revision);
        assert_eq!(t.tiers[0].rates.cache_write.numerator, 0);
        assert_eq!(t.uses_cache_write, revision != 1);
        assert_eq!(quote.billing_mode(), BillingMode::TieredDecimal);
    }
    config.upstreams[0].protocol = Protocol::OpenAiChat;
    config.routes[0].targets[0].payload = PayloadPolicy::LegacyOpenRouterChatUsageV1;
    assert!(
        Router::new(
            config,
            Arc::new(PriceSnapshot::compile(prices.clone()).unwrap())
        )
        .is_err()
    );
    for variant in 0..5 {
        let mut malformed = prices.clone();
        let t = malformed.rules[0].tiered.as_mut().unwrap();
        match variant {
            0 => t.revision = 1,
            1 => t.tiers[0].rates.cache_write_1h.as_mut().unwrap().numerator = 3,
            2 => t.tiers[0].rates.input.denominator = 3,
            3 => t.tiers[0].up_to_input_tokens = Some(10),
            _ => malformed.rules[0].rates.request = 1,
        }
        assert!(PriceSnapshot::compile(malformed).is_err());
    }
}
