//! Real ledger tests for the frozen legacy wallet transaction. Terminal facts
//! are owner-seeded here, while gateway tests cover their supplier provenance.
use super::*;
use crate::billing::{
    Credits,
    charging::contract::{
        self, LegacyOrdinaryEstimate, LegacyPrechargeAuthorization, PreparedReservation,
        ReservationBinding, ReservationBounds, ReservationSemantics,
    },
    ledger::{Action, Ledger as WalletLedger, Outcome as WalletOutcome, Request as WalletRequest},
    transactional_ledger::TransactionalLedger,
};

fn prepared_legacy(id: &str, max: i64) -> (Request, ReservationBasis, PreparedReservation) {
    let mut spec = request(id, 120);
    spec.price.rounding = Some(crate::routing::TokenRounding::LegacyGoRatioV1);
    let estimate = LegacyOrdinaryEstimate {
        options: super::super::legacy_precharge::SourceOptions {
            preconsumed_tokens: 5,
            count_token: true,
            get_media_token: true,
            get_media_token_not_stream: false,
        },
        prompt_tokens: 5,
        explicit_max_tokens: None,
        input_rate: 2_000_000,
        group_ppm: 1_000_000,
        model_ratio_bits: 1.0_f64.to_bits(),
        group_ratio_bits: 1.0_f64.to_bits(),
        source_free_model: false,
        trust: None,
        source_tariff: None,
    };
    let proof = PreparedReservation::context_max(
        contract::hex_digest(spec.fingerprint),
        ReservationBinding {
            route_id: "legacy-route".into(),
            target_id: 1,
            upstream_id: 1,
            protocol: "responses".into(),
            model_snapshot: spec.price.model.clone(),
            generation_url: "https://example.test/v1/responses".into(),
            credential_ref: crate::routing::CredentialRef { id: 1, revision: 1 },
            credential_selection: None,
            payload_policy_sha256: "02".repeat(32),
            provider_contract_revision: "responses-v1".into(),
            projection_revision: "responses-v1".into(),
            quote_version: 1,
        },
        "03".repeat(32),
        ReservationBounds {
            model_input_max: 100,
            input: 100,
            requested_output: 20,
            output: 20,
        },
        ReservationSemantics {
            input: "inclusive".into(),
            output: "includes_reasoning".into(),
            missing_cached_tokens_is_zero: true,
            missing_cache_creation_tokens_is_zero: false,
        },
    )
    .unwrap()
    .with_legacy_precharge(LegacyPrechargeAuthorization::Cc52OrdinaryWalletV1 {
        source_contract_sha256: "04".repeat(32),
        estimate_sha256: contract::typed_digest(&estimate).unwrap(),
        estimated_hold: 5,
        operator_max_billable: max,
        derive_native_reservation: false,
        estimate,
    })
    .unwrap();
    (
        spec,
        ReservationBasis::Tokens {
            input: 100,
            output: 20,
        },
        proof,
    )
}

async fn credit_wallet(wallet: &WalletLedger, key: &str, amount: i64) {
    let posted = wallet
        .execute(&WalletRequest {
            scope: "legacy-wallet-test".into(),
            operation_key: key.into(),
            actor_user_id: Some(2),
            reason: "Isolated legacy wallet test".into(),
            action: Action::Credit {
                account_id: 102,
                amount_units: Credits::try_from(amount).unwrap(),
                payment_reference: format!("synthetic:legacy:{key}"),
            },
        })
        .await
        .unwrap();
    assert!(matches!(posted, WalletOutcome::Posted { .. }));
}

async fn terminal(pool: &PgPool, spec: &Request, usage: Usage) {
    if spec.price.tiered.is_some() {
        let observed = crate::relay::Usage {
            input_tokens: Some(usage.input.try_into().unwrap()),
            cached_input_tokens: Some(usage.cached.try_into().unwrap()),
            output_tokens: Some(usage.output.try_into().unwrap()),
            ..Default::default()
        };
        owner_seed_query(pool, sqlx::query("INSERT INTO core_charging.usage_events(request_id,event_id,detail) VALUES($1,'provider-observation:terminal',$2)")
            .bind(&spec.id).bind(serde_json::json!({"kind":"provider_observation","provider_complete":true,"route_id":"legacy-route","raw_usage":observed}))).await.unwrap();
    }
    owner_seed_query(pool, sqlx::query(
        "INSERT INTO core_charging.usage_events(request_id,event_id,detail) VALUES ($1,'model-provider-terminal:v1',$2)"
    ).bind(&spec.id).bind(serde_json::json!({
        "kind": "model_provider_terminal", "normalized_usage": usage,
        "price_sha256": contract::typed_digest(&spec.price).unwrap(),
    }))).await.unwrap();
}

#[sqlx::test(migrations = false)]
async fn legacy_wallet_debt_replay_refund_and_topup(pool: PgPool) {
    fixture(&pool).await;
    let wallet = WalletLedger::from_pool(pool.clone());
    wallet.open_wallet(102).await.unwrap();
    credit_wallet(&wallet, "initial", 8).await;
    let engine = Charging::new(pool.clone(), Arc::new(TransactionalLedger));
    let (spec, basis, proof) = prepared_legacy("legacy-debt", 20);
    let reserve = engine
        .reserve_prepared_model_with_context(PERSONAL, &spec, &WORKER, None, None, basis, &proof)
        .await
        .unwrap();
    assert_eq!(reserve.reserved, 5); // context ceiling is 120, wallet has only 8
    assert_eq!(reserve.source, Source::Wallet);
    engine.start(&spec.id, &WORKER).await.unwrap();
    let usage = Usage {
        input: 10,
        output: 5,
        ..Usage::default()
    };
    assert_eq!(
        engine
            .settle_legacy_wallet_terminal(&spec.id, &WORKER, usage, Outcome::Completed)
            .await,
        Err(Error::Conflict)
    );
    terminal(&pool, &spec, usage).await;
    // Terminal authority spends the original payer despite key revocation.
    owner_seed_query(
        &pool,
        sqlx::query(
            "UPDATE core_identity.credentials SET revoked_at=clock_timestamp() WHERE id=11",
        ),
    )
    .await
    .unwrap();
    let settled = engine
        .settle_legacy_wallet_terminal(&spec.id, &WORKER, usage, Outcome::Completed)
        .await
        .unwrap();
    assert_eq!(settled.settled, 15);
    let balance = wallet.balance(102).await.unwrap();
    assert_eq!((balance.spendable_units, balance.debt_units), (0, -7));
    assert_eq!(
        engine
            .settle_legacy_wallet_terminal(&spec.id, &WORKER, usage, Outcome::Completed)
            .await
            .unwrap(),
        settled
    );
    assert_eq!(wallet.balance(102).await.unwrap(), balance);
    engine
        .refund(&spec.id, "first", 4, "synthetic compensation")
        .await
        .unwrap();
    let balance = wallet.balance(102).await.unwrap();
    assert_eq!((balance.spendable_units, balance.debt_units), (0, -3));
    credit_wallet(&wallet, "repayment", 5).await;
    let balance = wallet.balance(102).await.unwrap();
    assert_eq!((balance.spendable_units, balance.debt_units), (2, 0));
    engine
        .refund(&spec.id, "rest", 11, "synthetic remaining compensation")
        .await
        .unwrap();
    let balance = wallet.balance(102).await.unwrap();
    assert_eq!((balance.spendable_units, balance.debt_units), (13, 0));
}

#[sqlx::test(migrations = false)]
async fn legacy_wallet_operator_cap_and_budget_failure_keep_hold(pool: PgPool) {
    let (engine, recorder) = fixture(&pool).await;
    let (spec, basis, proof) = prepared_legacy("legacy-cap", 10);
    engine
        .reserve_prepared_model_with_context(PERSONAL, &spec, &WORKER, None, None, basis, &proof)
        .await
        .unwrap();
    engine.start(&spec.id, &WORKER).await.unwrap();
    let usage = Usage {
        input: 10,
        output: 5,
        ..Usage::default()
    };
    terminal(&pool, &spec, usage).await;
    assert_eq!(
        engine
            .settle_legacy_wallet_terminal(&spec.id, &WORKER, usage, Outcome::Completed)
            .await,
        Err(Error::Invalid)
    );
    assert_eq!(engine.resolve(&spec.id).await.unwrap().unwrap().reserved, 5);

    let (spec, basis, proof) = prepared_legacy("legacy-budget", 20);
    engine
        .reserve_prepared_model_with_context(PERSONAL, &spec, &WORKER, None, None, basis, &proof)
        .await
        .unwrap();
    engine.start(&spec.id, &WORKER).await.unwrap();
    terminal(&pool, &spec, usage).await;
    engine
        .set_budget(
            MEMBER_SESSION,
            &Budget {
                scope: "self".into(),
                account_id: None,
                user_id: Some(2),
                key_id: None,
                period: "day".into(),
                anchor: 0,
                seconds: 0,
                limit: 12,
            },
        )
        .await
        .unwrap();
    assert_eq!(
        engine
            .settle_legacy_wallet_terminal(&spec.id, &WORKER, usage, Outcome::Completed)
            .await,
        Err(Error::BudgetExceeded)
    );
    assert_eq!(engine.resolve(&spec.id).await.unwrap().unwrap().reserved, 5);
    let supplementary: i64 = sqlx::query_scalar("SELECT count(*) FROM core_charging.usage_events WHERE request_id=$1 AND event_id='legacy-wallet-supplement:v1'").bind(&spec.id).fetch_one(&pool).await.unwrap();
    assert_eq!(supplementary, 0);
    // Fail after recording reserve to exercise rollback of budget/hold/receipt.
    engine
        .set_budget(
            MEMBER_SESSION,
            &Budget {
                scope: "self".into(),
                account_id: None,
                user_id: Some(2),
                key_id: None,
                period: "day".into(),
                anchor: 0,
                seconds: 0,
                limit: 100,
            },
        )
        .await
        .unwrap();
    recorder.mode.store(3, Ordering::SeqCst);
    assert!(
        engine
            .settle_legacy_wallet_terminal(&spec.id, &WORKER, usage, Outcome::Completed)
            .await
            .is_err()
    );
    assert_eq!(engine.resolve(&spec.id).await.unwrap().unwrap().reserved, 5);
}

#[sqlx::test(migrations = false)]
async fn legacy_wallet_action_cannot_borrow_from_scope_alone(pool: PgPool) {
    fixture(&pool).await;
    let wallet = WalletLedger::from_pool(pool.clone());
    wallet.open_wallet(102).await.unwrap();
    let mut tx = owner_seed(&pool).await;
    let request = WalletRequest {
        scope: "core-charging".into(),
        operation_key: "unbound".into(),
        actor_user_id: Some(2),
        reason: "Probe missing frozen terminal authority".into(),
        action: Action::LegacyWalletReserve {
            request_id: "missing".into(),
            account_id: 102,
            amount_units: Credits::try_from(5_i64).unwrap(),
        },
    };
    let sqlx::types::Json(result): sqlx::types::Json<WalletOutcome> =
        sqlx::query_scalar("SELECT core_billing.post_ledger($1)")
            .bind(sqlx::types::Json(request))
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    tx.commit().await.unwrap();
    assert!(matches!(result, WalletOutcome::Rejected { .. }));
    assert_eq!(wallet.balance(102).await.unwrap().debt_units, 0);
}

#[sqlx::test(migrations = false)]
async fn legacy_intent_uses_authorized_wallet_after_subscription_retirement(pool: PgPool) {
    let (engine, _) = fixture(&pool).await;
    subscription(&pool, 102, 120).await;
    owner_seed_sql(&pool, "UPDATE core_billing.account_policies SET preference='subscription_first' WHERE account_id=102").await.unwrap();
    let (spec, basis, proof) = prepared_legacy("legacy-subscription-first", 20);
    let charge = engine
        .reserve_prepared_model_with_context(PERSONAL, &spec, &WORKER, None, None, basis, &proof)
        .await
        .unwrap();
    assert_eq!(charge.source, Source::Wallet);
    assert_eq!(charge.reserved, 5);
    let (spec, basis, proof) = prepared_legacy("legacy-subscription-overflow", 20);
    let charge = engine
        .reserve_prepared_model_with_context(PERSONAL, &spec, &WORKER, None, None, basis, &proof)
        .await
        .unwrap();
    assert_eq!(charge.source, Source::Wallet);
    assert_eq!(charge.reserved, 5);
    owner_seed_sql(&pool, "UPDATE core_billing.account_policies SET preference='subscription_only' WHERE account_id=102").await.unwrap();
    let (spec, basis, proof) = prepared_legacy("legacy-subscription-only", 20);
    assert_eq!(
        engine
            .reserve_prepared_model_with_context(
                PERSONAL, &spec, &WORKER, None, None, basis, &proof
            )
            .await
            .unwrap_err(),
        Error::NoFunds
    );
}

#[sqlx::test(migrations = false)]
async fn legacy_terminal_reconcile_uses_original_authorization(pool: PgPool) {
    let (engine, _) = fixture(&pool).await;
    let (spec, basis, proof) = prepared_legacy("legacy-reconcile", 20);
    engine
        .reserve_prepared_model_with_context(PERSONAL, &spec, &WORKER, None, None, basis, &proof)
        .await
        .unwrap();
    engine.start(&spec.id, &WORKER).await.unwrap();
    let usage = Usage {
        input: 10,
        output: 5,
        ..Usage::default()
    };
    terminal(&pool, &spec, usage).await;
    engine.mark_unknown(&spec.id, &WORKER).await.unwrap();
    let original = engine.resolve(&spec.id).await.unwrap().unwrap();
    let settled = engine
        .reconcile(
            &spec.id,
            original.revision,
            usage,
            Outcome::Completed,
            "model-provider-terminal:v1",
        )
        .await
        .unwrap();
    assert_eq!(settled.settled, 15);
    assert_eq!(settled.payer_account_id, original.payer_account_id);
    assert_eq!(
        engine
            .reconcile(
                &spec.id,
                original.revision,
                usage,
                Outcome::Completed,
                "model-provider-terminal:v1"
            )
            .await
            .unwrap(),
        settled
    );
}

fn prepared_expression(id: &str) -> (Request, ReservationBasis, PreparedReservation) {
    prepared_expression_with_hold(id, None)
}

fn prepared_expression_with_hold(
    id: &str,
    statistical_hold: Option<i64>,
) -> (Request, ReservationBasis, PreparedReservation) {
    let (mut spec, basis, proof) = prepared_legacy(id, 125);
    let expression = r#"tier("standard",p*2+c*4)"#;
    spec.price.rounding = None;
    spec.price.input_per_million = 0;
    spec.price.cached_per_million = 0;
    spec.price.output_per_million = 0;
    spec.price.tiered = Some(
        serde_json::from_value(serde_json::json!({
            "tariff": {
                "revision": 1, "source_digest": contract::digest(expression.as_bytes()),
                "uses_cache_read": false, "uses_cache_write": false,
                "tiers": [{"up_to_input_tokens": null, "rates": {
                    "input": {"numerator": 2, "denominator": 1},
                    "output": {"numerator": 4, "denominator": 1},
                    "cache_read": {"numerator": 0, "denominator": 1},
                    "cache_write": {"numerator": 0, "denominator": 1}
                }}]
            },
            "input_semantics": "inclusive", "group_multiplier_ppm": 1000000,
            "speed_multiplier_ppm": 1000000, "credits_per_usd": 500000
        }))
        .unwrap(),
    );
    spec.reserve = spec.price.reservation_ceiling(basis).unwrap();
    let estimate = contract::LegacyTieredEstimate {
        source_expression: expression.into(),
        options: super::super::legacy_precharge::SourceOptions {
            preconsumed_tokens: 5000,
            count_token: true,
            get_media_token: true,
            get_media_token_not_stream: false,
        },
        prompt_tokens: if statistical_hold.is_some() { 0 } else { 5 },
        explicit_max_tokens: Some(20),
        group_ppm: 1_000_000,
        group_ratio_bits: 1.0_f64.to_bits(),
        source_free_model: false,
        trust: None,
        statistical_hold,
    };
    let estimated_hold = statistical_hold.unwrap_or(45);
    assert_eq!(estimate.hold(), Ok(estimated_hold));
    estimate.verify_price(&spec.price).unwrap();
    let proof = proof
        .with_legacy_precharge(LegacyPrechargeAuthorization::Cc52TieredWalletV1 {
            source_contract_sha256: "05".repeat(32),
            estimate_sha256: contract::typed_digest(&estimate).unwrap(),
            estimated_hold,
            operator_max_billable: 125,
            derive_native_reservation: false,
            estimate,
        })
        .unwrap();
    (spec, basis, proof)
}

#[sqlx::test(migrations = false)]
async fn legacy_expression_wallet_borrows_only_with_original_hash_and_terminal(pool: PgPool) {
    fixture(&pool).await;
    let wallet = WalletLedger::from_pool(pool.clone());
    wallet.open_wallet(102).await.unwrap();
    credit_wallet(&wallet, "expression-initial", 50).await;
    let engine = Charging::new(pool.clone(), Arc::new(TransactionalLedger));
    let (spec, basis, proof) = prepared_expression("legacy-expression-debt");
    let mut changed = spec.clone();
    changed.price.tiered.as_mut().unwrap().tariff.source_digest = "fe".repeat(32);
    assert_eq!(
        engine
            .reserve_prepared_model_with_context(
                PERSONAL, &changed, &WORKER, None, None, basis, &proof
            )
            .await
            .unwrap_err(),
        Error::Conflict
    );
    let charge = engine
        .reserve_prepared_model_with_context(PERSONAL, &spec, &WORKER, None, None, basis, &proof)
        .await
        .unwrap();
    assert_eq!(charge.reserved, 45);
    assert_eq!(spec.reserve, 140);
    engine.start(&spec.id, &WORKER).await.unwrap();
    let usage = Usage {
        input: 80,
        output: 20,
        ..Usage::default()
    };
    terminal(&pool, &spec, usage).await;
    let settled = engine
        .settle_legacy_wallet_terminal(&spec.id, &WORKER, usage, Outcome::Completed)
        .await
        .unwrap();
    assert_eq!(settled.settled, 120);
    let balance = wallet.balance(102).await.unwrap();
    assert_eq!((balance.spendable_units, balance.debt_units), (0, -70));
    assert_eq!(
        engine
            .settle_legacy_wallet_terminal(&spec.id, &WORKER, usage, Outcome::Completed)
            .await
            .unwrap(),
        settled
    );
    assert_eq!(wallet.balance(102).await.unwrap(), balance);
    engine
        .refund(
            &spec.id,
            "expression-refund",
            120,
            "synthetic expression refund",
        )
        .await
        .unwrap();
    let balance = wallet.balance(102).await.unwrap();
    assert_eq!((balance.spendable_units, balance.debt_units), (50, 0));
}

#[sqlx::test(migrations = false)]
async fn wallet_initial_hold_retries_after_recharge_without_creating_debt(pool: PgPool) {
    fixture(&pool).await;
    let wallet = WalletLedger::from_pool(pool.clone());
    wallet.open_wallet(102).await.unwrap();
    credit_wallet(&wallet, "reduced-initial", 50).await;
    let engine = Charging::new(pool.clone(), Arc::new(TransactionalLedger));
    engine.configure_wallet_initial_hold(1_250).unwrap();
    let spec = request("reduced-wallet-hold", 120);
    let charge = engine.reserve(PERSONAL, &spec, &WORKER).await.unwrap();
    assert_eq!(charge.reserved, 120);
    let balance = wallet.balance(102).await.unwrap();
    assert_eq!(
        (
            balance.spendable_units,
            balance.reserved_units,
            balance.debt_units
        ),
        (35, 15, 0)
    );

    // Recovery must work across a restart and a configuration change.
    let engine = Charging::new(pool.clone(), Arc::new(TransactionalLedger));
    engine.start(&spec.id, &WORKER).await.unwrap();
    let usage = Usage {
        input: 80,
        ..Usage::default()
    };
    engine
        .checkpoint(&spec.id, &WORKER, "provider-final", usage)
        .await
        .unwrap();
    assert_eq!(
        engine
            .settle(&spec.id, &WORKER, usage, Outcome::Completed)
            .await
            .unwrap_err(),
        Error::NoFunds
    );
    engine.mark_unknown(&spec.id, &WORKER).await.unwrap();
    let pending = engine.resolve(&spec.id).await.unwrap().unwrap();
    assert_eq!(
        (pending.state.as_str(), pending.reserved, pending.settled),
        ("reconcile", 120, 0)
    );
    assert_eq!(wallet.balance(102).await.unwrap(), balance);
    credit_wallet(&wallet, "reduced-recharge", 50).await;
    for _ in 0..2 {
        let settled = engine
            .reconcile(
                &spec.id,
                pending.revision,
                usage,
                Outcome::Completed,
                "synthetic-terminal",
            )
            .await
            .unwrap();
        assert_eq!(settled.settled, 80);
    }
    let balance = wallet.balance(102).await.unwrap();
    assert_eq!(
        (
            balance.spendable_units,
            balance.reserved_units,
            balance.debt_units
        ),
        (20, 0, 0)
    );
}

#[sqlx::test(migrations = false)]
async fn wallet_initial_hold_disables_legacy_overdraft_for_new_requests(pool: PgPool) {
    fixture(&pool).await;
    let wallet = WalletLedger::from_pool(pool.clone());
    wallet.open_wallet(102).await.unwrap();
    credit_wallet(&wallet, "reduced-legacy-initial", 8).await;
    let engine = Charging::new(pool.clone(), Arc::new(TransactionalLedger));
    engine.configure_wallet_initial_hold(1_250).unwrap();
    let (spec, basis, proof) = prepared_legacy("reduced-legacy-hold", 20);
    engine
        .reserve_prepared_model_with_context(PERSONAL, &spec, &WORKER, None, None, basis, &proof)
        .await
        .unwrap();
    engine.start(&spec.id, &WORKER).await.unwrap();
    let usage = Usage {
        input: 10,
        output: 5,
        ..Usage::default()
    };
    terminal(&pool, &spec, usage).await;
    let balance = wallet.balance(102).await.unwrap();
    assert_eq!(
        (
            balance.spendable_units,
            balance.reserved_units,
            balance.debt_units
        ),
        (7, 1, 0)
    );
    assert_eq!(
        engine
            .settle_legacy_wallet_terminal(&spec.id, &WORKER, usage, Outcome::Completed)
            .await
            .unwrap_err(),
        Error::NoFunds
    );
    assert_eq!(wallet.balance(102).await.unwrap(), balance);
    credit_wallet(&wallet, "reduced-legacy-recharge", 7).await;
    assert_eq!(
        engine
            .settle_legacy_wallet_terminal(&spec.id, &WORKER, usage, Outcome::Completed)
            .await
            .unwrap()
            .settled,
        15
    );
    let balance = wallet.balance(102).await.unwrap();
    assert_eq!(
        (
            balance.spendable_units,
            balance.reserved_units,
            balance.debt_units
        ),
        (0, 0, 0)
    );
}

#[sqlx::test(migrations = false)]
async fn statistical_precharge_retries_after_recharge_without_creating_debt(pool: PgPool) {
    fixture(&pool).await;
    let wallet = WalletLedger::from_pool(pool.clone());
    wallet.open_wallet(102).await.unwrap();
    credit_wallet(&wallet, "statistical-initial", 50).await;
    let engine = Charging::new(pool.clone(), Arc::new(TransactionalLedger));
    let (spec, basis, proof) = prepared_expression_with_hold("statistical-recharge", Some(20));
    let charge = engine
        .reserve_prepared_model_with_context(PERSONAL, &spec, &WORKER, None, None, basis, &proof)
        .await
        .unwrap();
    assert_eq!(charge.reserved, 20);
    engine.start(&spec.id, &WORKER).await.unwrap();
    let usage = Usage {
        input: 80,
        output: 20,
        ..Usage::default()
    };
    terminal(&pool, &spec, usage).await;
    assert_eq!(
        engine
            .settle_legacy_wallet_terminal(&spec.id, &WORKER, usage, Outcome::Completed)
            .await
            .unwrap_err(),
        Error::NoFunds
    );
    let charge = engine.resolve(&spec.id).await.unwrap().unwrap();
    assert_eq!((charge.reserved, charge.settled), (20, 0));
    let balance = wallet.balance(102).await.unwrap();
    assert_eq!((balance.spendable_units, balance.debt_units), (30, 0));
    credit_wallet(&wallet, "statistical-recharge", 75).await;
    let settled = engine
        .settle_legacy_wallet_terminal(&spec.id, &WORKER, usage, Outcome::Completed)
        .await
        .unwrap();
    assert_eq!(settled.settled, 120);
    let balance = wallet.balance(102).await.unwrap();
    assert_eq!((balance.spendable_units, balance.debt_units), (5, 0));
}

#[sqlx::test(migrations = false)]
async fn legacy_expression_terminal_budget_failure_is_atomic(pool: PgPool) {
    let (engine, _) = fixture(&pool).await;
    let (spec, basis, proof) = prepared_expression("legacy-expression-budget");
    engine
        .set_budget(
            MEMBER_SESSION,
            &Budget {
                scope: "self".into(),
                account_id: None,
                user_id: Some(2),
                key_id: None,
                period: "day".into(),
                anchor: 0,
                seconds: 0,
                limit: 80,
            },
        )
        .await
        .unwrap();
    engine
        .reserve_prepared_model_with_context(PERSONAL, &spec, &WORKER, None, None, basis, &proof)
        .await
        .unwrap();
    engine.start(&spec.id, &WORKER).await.unwrap();
    let usage = Usage {
        input: 80,
        output: 20,
        ..Usage::default()
    };
    terminal(&pool, &spec, usage).await;
    assert_eq!(
        engine
            .settle_legacy_wallet_terminal(&spec.id, &WORKER, usage, Outcome::Completed)
            .await
            .unwrap_err(),
        Error::BudgetExceeded
    );
    let retained = engine.resolve(&spec.id).await.unwrap().unwrap();
    assert_eq!(
        (retained.state.as_str(), retained.reserved),
        ("streaming", 45)
    );
    let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM core_charging.usage_events WHERE request_id=$1 AND event_id='legacy-wallet-supplement:v1'").bind(&spec.id).fetch_one(&pool).await.unwrap();
    assert_eq!(receipts, 0);
}

#[sqlx::test(migrations = false)]
async fn legacy_observation_recovery_requires_revision_route_and_full_audit(pool: PgPool) {
    fixture(&pool).await;
    let wallet = WalletLedger::from_pool(pool.clone());
    wallet.open_wallet(102).await.unwrap();
    credit_wallet(&wallet, "restricted-recovery", 8).await;
    let runtime = crate::test_runtime::RuntimeRole::create(&pool).await;
    runtime.optional("core_charging").await;
    runtime.optional("core_model").await;
    let denied = sqlx::query("SELECT provider_usage FROM core_model.output_checkpoints LIMIT 0")
        .execute(&runtime.pool)
        .await
        .unwrap_err();
    assert_eq!(
        denied.as_database_error().and_then(|e| e.code()).as_deref(),
        Some("42501")
    );
    let engine = Charging::new(runtime.pool.clone(), Arc::new(TransactionalLedger));
    let (spec, basis, proof) = prepared_legacy("legacy-observation-recovery", 20);
    engine
        .reserve_prepared_model_with_context(PERSONAL, &spec, &WORKER, None, None, basis, &proof)
        .await
        .unwrap();
    engine.start(&spec.id, &WORKER).await.unwrap();
    engine
        .record_route_dispatch(
            &spec.id,
            &WORKER,
            1,
            "legacy-route",
            "default",
            &"03".repeat(32),
        )
        .await
        .unwrap();
    engine.mark_unknown(&spec.id, &WORKER).await.unwrap();
    let frozen = engine.resolve(&spec.id).await.unwrap().unwrap();
    let usage = Usage {
        input: 10,
        output: 5,
        ..Usage::default()
    };
    assert_eq!(
        engine
            .reconcile_legacy_wallet_observation(
                &spec.id,
                frozen.revision,
                "legacy-route",
                usage,
                Outcome::Completed,
                "synthetic-full-audit"
            )
            .await
            .unwrap_err(),
        Error::Conflict
    );
    engine
        .record_provider_observation(
            &spec.id,
            &WORKER,
            "legacy-route",
            &serde_json::to_value(&crate::relay::Usage {
                input_tokens: Some(10),
                output_tokens: Some(5),
                ..Default::default()
            })
            .unwrap(),
            100,
            20,
        )
        .await
        .unwrap();
    assert_eq!(
        engine
            .reconcile_legacy_wallet_observation(
                &spec.id,
                frozen.revision,
                "foreign-route",
                usage,
                Outcome::Completed,
                "synthetic-full-audit"
            )
            .await
            .unwrap_err(),
        Error::Conflict
    );
    // Complete audit alone has no recovery authority without its committed terminal checkpoint.
    assert_eq!(
        engine
            .reconcile_legacy_wallet_observation(
                &spec.id,
                frozen.revision,
                "legacy-route",
                usage,
                Outcome::Completed,
                "synthetic-full-audit"
            )
            .await
            .unwrap_err(),
        Error::Conflict
    );
    owner_seed_query(&pool, sqlx::query(
        "INSERT INTO core_model.output_checkpoints(request_id,sequence,packet_sha256,packet_bytes,prepared_bytes,provider_usage,terminal_observed) VALUES ($1,1,$2,1,1,$3,true)"
    ).bind(&spec.id).bind(vec![1_u8;32]).bind(serde_json::to_value(&crate::relay::Usage { input_tokens: Some(10), output_tokens: Some(5), ..Default::default() }).unwrap())).await.unwrap();
    // Discovery-only rows have no holds, consumption, budget checks or ledger
    // entries. Their IDs fill the first page of the exact target's prefix range.
    let prefix = spec.id.strip_suffix('y').unwrap();
    owner_seed_query(&pool, sqlx::query(
        "WITH decoys AS ( \
           INSERT INTO core_charging.requests( \
             id,actor_user_id,key_id,owner_account_id,payer_account_id, \
             fingerprint,worker_digest,spec_digest,price,authorized_at,lease_until,hard_deadline,state,reserved) \
           SELECT $2 || 'x' || lpad(n::text,4,'0'), \
             r.actor_user_id,r.key_id,r.owner_account_id,r.payer_account_id, \
             r.fingerprint,r.worker_digest,r.spec_digest,r.price,r.authorized_at,r.lease_until,r.hard_deadline,'reconcile',0 \
           FROM core_charging.requests r CROSS JOIN generate_series(1,1000) n WHERE r.id=$1 \
           RETURNING id \
         ) INSERT INTO core_model.output_checkpoints( \
             request_id,sequence,packet_sha256,packet_bytes,prepared_bytes,provider_usage,terminal_observed) \
           SELECT id,1,decode(repeat('00',32),'hex'),0,0, \
             jsonb_build_object('input_tokens',0,'output_tokens',0),true FROM decoys"
    ).bind(&spec.id).bind(prefix)).await.unwrap();
    let (count, contains_target, last): (i64, bool, String) = sqlx::query_as(
        "SELECT count(*)::bigint,bool_or(request_id=$1),max(request_id) \
         FROM core_model.completed_streams_after(1000,$2)",
    )
    .bind(&spec.id)
    .bind(prefix)
    .fetch_one(&runtime.pool)
    .await
    .unwrap();
    assert_eq!((count, contains_target), (1000, false));
    let second_page_target: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM core_model.completed_streams_after(1000,$2) WHERE request_id=$1)"
    ).bind(&spec.id).bind(last).fetch_one(&runtime.pool).await.unwrap();
    assert!(second_page_target);
    // Isolate revision fencing after the required immutable evidence exists.
    assert_eq!(
        engine
            .reconcile_legacy_wallet_observation(
                &spec.id,
                frozen.revision - 1,
                "legacy-route",
                usage,
                Outcome::Completed,
                "synthetic-full-audit"
            )
            .await
            .unwrap_err(),
        Error::WrongState
    );
    engine
        .set_budget(
            MEMBER_SESSION,
            &Budget {
                scope: "self".into(),
                account_id: None,
                user_id: Some(2),
                key_id: None,
                period: "day".into(),
                anchor: 0,
                seconds: 0,
                limit: 10,
            },
        )
        .await
        .unwrap();
    assert_eq!(
        engine
            .reconcile_legacy_wallet_observation(
                &spec.id,
                frozen.revision,
                "legacy-route",
                usage,
                Outcome::Completed,
                "synthetic-full-audit"
            )
            .await
            .unwrap_err(),
        Error::BudgetExceeded
    );
    let terminal: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM core_charging.usage_events WHERE request_id=$1 AND event_id='model-provider-terminal:v1')").bind(&spec.id).fetch_one(&pool).await.unwrap();
    assert!(!terminal); // Reconstructed authority and funding roll back together.
    engine
        .set_budget(
            MEMBER_SESSION,
            &Budget {
                scope: "self".into(),
                account_id: None,
                user_id: Some(2),
                key_id: None,
                period: "day".into(),
                anchor: 0,
                seconds: 0,
                limit: 20,
            },
        )
        .await
        .unwrap();
    let settled = engine
        .reconcile_legacy_wallet_observation(
            &spec.id,
            frozen.revision,
            "legacy-route",
            usage,
            Outcome::Completed,
            "synthetic-full-audit",
        )
        .await
        .unwrap();
    assert_eq!(settled.settled, 15);
    assert_eq!(
        engine
            .reconcile_legacy_wallet_observation(
                &spec.id,
                frozen.revision,
                "legacy-route",
                usage,
                Outcome::Completed,
                "synthetic-full-audit"
            )
            .await
            .unwrap(),
        settled
    );
    let balance = wallet.balance(102).await.unwrap();
    assert_eq!((balance.spendable_units, balance.debt_units), (0, -7));
    drop(engine);
    runtime.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn legacy_expression_terminal_float_differs_from_native_exact(pool: PgPool) {
    fixture(&pool).await;
    let wallet = WalletLedger::from_pool(pool.clone());
    wallet.open_wallet(102).await.unwrap();
    credit_wallet(&wallet, "float-difference", 50).await;
    let engine = Charging::new(pool.clone(), Arc::new(TransactionalLedger));
    let (mut spec, basis, proof) = prepared_expression("legacy-float-terminal");
    let expression = r#"tier("standard",p*2+c*4+cr*2.3)"#;
    let mut frozen = serde_json::to_value(spec.price.tiered.as_ref().unwrap()).unwrap();
    frozen["tariff"]["source_digest"] = contract::digest(expression.as_bytes()).into();
    frozen["tariff"]["uses_cache_read"] = true.into();
    frozen["tariff"]["tiers"][0]["rates"]["cache_read"] =
        serde_json::json!({"numerator":23,"denominator":10});
    spec.price.tiered = Some(serde_json::from_value(frozen).unwrap());
    spec.reserve = spec.price.reservation_ceiling(basis).unwrap();
    let LegacyPrechargeAuthorization::Cc52TieredWalletV1 { mut estimate, .. } =
        proof.legacy_precharge().unwrap().clone()
    else {
        panic!("expression proof");
    };
    estimate.source_expression = expression.into();
    let proof = proof
        .with_legacy_precharge(LegacyPrechargeAuthorization::Cc52TieredWalletV1 {
            source_contract_sha256: "05".repeat(32),
            estimate_sha256: contract::typed_digest(&estimate).unwrap(),
            estimated_hold: estimate.hold().unwrap(),
            operator_max_billable: 125,
            derive_native_reservation: false,
            estimate,
        })
        .unwrap();
    assert_eq!(
        engine
            .reserve_prepared_model_with_context(
                PERSONAL, &spec, &WORKER, None, None, basis, &proof
            )
            .await
            .unwrap()
            .reserved,
        45
    );
    engine.start(&spec.id, &WORKER).await.unwrap();
    let usage = Usage {
        input: 50,
        cached: 50,
        ..Usage::default()
    };
    assert_eq!(spec.price.cost(usage), Ok(58));
    terminal(&pool, &spec, usage).await;
    assert_eq!(engine.terminal_amount(&spec.id, usage).await, Ok(57));
    let settled = engine
        .settle_legacy_wallet_terminal(&spec.id, &WORKER, usage, Outcome::Completed)
        .await
        .unwrap();
    assert_eq!(settled.settled, 57);
    assert_eq!(
        engine
            .settle_legacy_wallet_terminal(&spec.id, &WORKER, usage, Outcome::Completed)
            .await
            .unwrap(),
        settled
    );
    let balance = wallet.balance(102).await.unwrap();
    assert_eq!((balance.spendable_units, balance.debt_units), (0, -7));
    engine
        .refund(&spec.id, "float-refund", 57, "synthetic float refund")
        .await
        .unwrap();
    let balance = wallet.balance(102).await.unwrap();
    assert_eq!((balance.spendable_units, balance.debt_units), (50, 0));
}

fn prepared_derived_expression(
    id: &str,
    trust: Option<crate::billing::trust_pricing::FrozenTrustPrice>,
) -> (Request, ReservationBasis, PreparedReservation) {
    let (spec, basis, proof) = prepared_expression(id);
    let LegacyPrechargeAuthorization::Cc52TieredWalletV1 { mut estimate, .. } =
        proof.legacy_precharge().unwrap().clone()
    else {
        unreachable!()
    };
    estimate.trust = trust.clone();
    let mut frozen_price = spec.price.clone();
    frozen_price.user_trust = trust;
    let cap = frozen_price.reservation_ceiling(basis).unwrap();
    let proof = proof
        .with_legacy_precharge(LegacyPrechargeAuthorization::Cc52TieredWalletV1 {
            source_contract_sha256: "05".repeat(32),
            estimate_sha256: contract::typed_digest(&estimate).unwrap(),
            estimated_hold: estimate.hold().unwrap(),
            operator_max_billable: cap,
            derive_native_reservation: true,
            estimate,
        })
        .unwrap();
    (spec, basis, proof)
}

fn forged_derived_cap(proof: &PreparedReservation) -> PreparedReservation {
    let mut authorization = proof.legacy_precharge().unwrap().clone();
    let LegacyPrechargeAuthorization::Cc52TieredWalletV1 {
        operator_max_billable,
        ..
    } = &mut authorization
    else {
        unreachable!()
    };
    *operator_max_billable += 1;
    proof.clone().with_legacy_precharge(authorization).unwrap()
}

#[sqlx::test(migrations = false)]
async fn legacy_derived_cap_preserves_native_bound_with_estimated_wallet_hold(pool: PgPool) {
    fixture(&pool).await;
    let wallet = WalletLedger::from_pool(pool.clone());
    wallet.open_wallet(102).await.unwrap();
    credit_wallet(&wallet, "derived-native", 50).await;
    let engine = Charging::new(pool.clone(), Arc::new(TransactionalLedger));
    let (overhold_spec, overhold_basis, ordinary) = prepared_legacy("derived-overhold", 120);
    let LegacyPrechargeAuthorization::Cc52OrdinaryWalletV1 { mut estimate, .. } =
        ordinary.legacy_precharge().unwrap().clone()
    else {
        unreachable!()
    };
    estimate.options.preconsumed_tokens = 2000;
    let source_hold = super::super::legacy_precharge::ordinary_text(
        estimate.options,
        estimate.prompt_tokens,
        estimate.explicit_max_tokens,
        estimate.model_ratio_bits,
        estimate.group_ratio_bits,
        estimate.source_free_model,
    )
    .unwrap()
    .hold;
    let original_cap = overhold_spec
        .price
        .reservation_ceiling(overhold_basis)
        .unwrap();
    assert_eq!((i64::from(source_hold), original_cap), (2000, 120));
    assert!(matches!(
        ordinary.with_legacy_precharge(LegacyPrechargeAuthorization::Cc52OrdinaryWalletV1 {
            source_contract_sha256: "04".repeat(32),
            estimate_sha256: contract::typed_digest(&estimate).unwrap(),
            estimated_hold: i64::from(source_hold),
            operator_max_billable: original_cap,
            derive_native_reservation: true,
            estimate,
        }),
        Err(Error::Invalid)
    ));
    assert!(engine.resolve(&overhold_spec.id).await.unwrap().is_none());
    let commands: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM core_charging.ledger_commands WHERE request_id=$1",
    )
    .bind(&overhold_spec.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(commands, 0);
    assert_eq!(wallet.balance(102).await.unwrap().spendable_units, 50);
    let (spec, basis, proof) = prepared_derived_expression("derived-native", None);
    let native_cap = spec.price.reservation_ceiling(basis).unwrap();
    assert_eq!(proof.legacy_precharge().unwrap().max_billable(), native_cap);
    assert!(proof.legacy_precharge().unwrap().estimated_hold() < native_cap);
    assert_eq!(
        engine
            .reserve_prepared_model_with_context(
                PERSONAL,
                &spec,
                &WORKER,
                None,
                None,
                basis,
                &forged_derived_cap(&proof)
            )
            .await,
        Err(Error::Conflict)
    );
    assert!(engine.resolve(&spec.id).await.unwrap().is_none());
    assert_eq!(wallet.balance(102).await.unwrap().spendable_units, 50);
    let charge = engine
        .reserve_prepared_model_with_context(PERSONAL, &spec, &WORKER, None, None, basis, &proof)
        .await
        .unwrap();
    assert_eq!((charge.source, charge.reserved), (Source::Wallet, 45));
    let (_, frozen) = engine.reservation_contract(&spec.id).await.unwrap();
    let legacy = frozen.legacy_precharge().unwrap();
    assert!(legacy.derives_native_reservation());
    assert_eq!(legacy.max_billable(), native_cap);
    engine.start(&spec.id, &WORKER).await.unwrap();
    let usage = Usage {
        input: 80,
        output: 20,
        ..Usage::default()
    };
    terminal(&pool, &spec, usage).await;
    let settled = engine
        .settle_legacy_wallet_terminal(&spec.id, &WORKER, usage, Outcome::Completed)
        .await
        .unwrap();
    assert_eq!(settled.settled, 120);
    assert_eq!(
        engine
            .settle_legacy_wallet_terminal(&spec.id, &WORKER, usage, Outcome::Completed)
            .await
            .unwrap(),
        settled
    );
    assert_eq!(wallet.balance(102).await.unwrap().debt_units, -70);
    assert!(
        read_derived_attribution(&pool, &settled)
            .await
            .legacy_precharge()
            .unwrap()
            .derives_native_reservation()
    );
}

async fn read_derived_attribution(pool: &PgPool, charge: &Charge) -> contract::ReservationContract {
    let (proof,marker,fingerprint,spec): (serde_json::Value,serde_json::Value,Vec<u8>,Vec<u8>) = sqlx::query_as(
        "SELECT p.detail,a.detail,r.fingerprint,r.spec_digest FROM core_charging.requests r \
         JOIN core_charging.usage_events p ON p.request_id=r.id AND p.event_id='reservation-contract:v1' \
         JOIN core_charging.usage_events a ON a.request_id=r.id AND a.event_id='reservation-admission:v1' WHERE r.id=$1"
    ).bind(&charge.id).fetch_one(pool).await.unwrap();
    contract::read_attribution(
        Some(proof),
        Some(marker),
        &charge.price,
        &fingerprint,
        &spec,
    )
    .unwrap()
    .unwrap()
}

#[sqlx::test(migrations = false)]
async fn operator_writeoff_releases_unknown_wallet_holds_once(pool: PgPool) {
    fixture(&pool).await;
    let wallet = WalletLedger::from_pool(pool.clone());
    wallet.open_wallet(102).await.unwrap();
    credit_wallet(&wallet, "operator-writeoff", 1_000).await;
    let engine = Charging::new(pool.clone(), Arc::new(TransactionalLedger));
    let ids = ["cd".repeat(32), "ef".repeat(32)];
    for (id, (spec, basis, proof)) in ids
        .iter()
        .zip([prepared_expression(&ids[0]), prepared_legacy(&ids[1], 100)])
    {
        engine
            .reserve_prepared_model_with_context(
                PERSONAL, &spec, &WORKER, None, None, basis, &proof,
            )
            .await
            .unwrap();
        engine.start(id, &WORKER).await.unwrap();
        engine
            .record_route_dispatch(id, &WORKER, 1, "legacy-route", "default", &"03".repeat(32))
            .await
            .unwrap();
    }
    let raw = serde_json::to_value(crate::relay::Usage {
        input_tokens: Some(15),
        output_tokens: Some(3),
        ..Default::default()
    })
    .unwrap();
    engine
        .record_provider_observation(&ids[0], &WORKER, "legacy-route", &raw, 100, 20)
        .await
        .unwrap();
    engine.mark_unknown(&ids[0], &WORKER).await.unwrap();
    let input = |confirmation_digest| OperatorWriteoffRequest {
        request_ids: ids.to_vec(),
        reason: "Isolated owner waiver of unresolved supplier usage".into(),
        confirmation_digest,
    };

    let before = wallet.balance(102).await.unwrap();
    assert_eq!(before.reserved_units, 50);
    assert_eq!(
        engine.operator_writeoff(input(None)).await,
        Err(Error::WrongState)
    );
    engine.mark_unknown(&ids[1], &WORKER).await.unwrap();
    let preview = engine.operator_writeoff(input(None)).await.unwrap();
    assert_eq!(preview["mode"], "preview");
    assert_eq!(preview["release_credits"], 50);
    assert_eq!(preview["charge_credits"], 0);
    assert_eq!(wallet.balance(102).await.unwrap(), before);

    let digest = preview["confirmation_digest"].as_str().unwrap().to_owned();
    let mut changed = input(Some(digest.clone()));
    changed.reason = "A different authorization".into();
    assert_eq!(
        engine.operator_writeoff(changed).await,
        Err(Error::Conflict)
    );
    assert_eq!(wallet.balance(102).await.unwrap(), before);
    let applied = engine
        .operator_writeoff(input(Some(digest.clone())))
        .await
        .unwrap();
    assert_eq!(applied["mode"], "applied");
    let after = wallet.balance(102).await.unwrap();
    assert_eq!(after.reserved_units, 0);
    assert_eq!(after.spendable_units, before.spendable_units + 50);
    assert_eq!(
        engine.operator_writeoff(input(Some(digest))).await.unwrap(),
        applied
    );
    assert_eq!(wallet.balance(102).await.unwrap(), after);
    for id in &ids {
        let charge = engine.resolve(id).await.unwrap().unwrap();
        assert_eq!(charge.state, "settled");
        assert_eq!(
            (charge.settled, charge.refunded, charge.outcome.as_deref()),
            (0, 0, Some("failed"))
        );
    }
    let evidence: Value = sqlx::query_scalar(
        "SELECT detail->'raw_usage' FROM core_charging.usage_events \
         WHERE request_id=$1 AND event_id='provider-observation:terminal'",
    )
    .bind(&ids[0])
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(evidence, raw);
    let mut transaction = pool.begin().await.unwrap();
    assert_eq!(
        crate::usage::channel_projection::backfill_channel_usage(&mut transaction)
            .await
            .unwrap(),
        2
    );
    transaction.rollback().await.unwrap();
}

#[sqlx::test(migrations = false)]
async fn stale_wallet_waiver_obeys_deadline_and_is_idempotent(pool: PgPool) {
    fixture(&pool).await;
    let wallet = WalletLedger::from_pool(pool.clone());
    wallet.open_wallet(102).await.unwrap();
    credit_wallet(&wallet, "stale-wallet-waiver", 1000).await;
    let engine = Charging::new(pool.clone(), Arc::new(TransactionalLedger));
    let mut spec = request(&"ea".repeat(32), 120);
    spec.lease_seconds = 5;
    spec.maximum_seconds = 5;
    let charge = engine.reserve(PERSONAL, &spec, &WORKER).await.unwrap();
    engine.start(&spec.id, &WORKER).await.unwrap();
    engine.mark_unknown(&spec.id, &WORKER).await.unwrap();
    let pending = wallet.balance(102).await.unwrap();
    assert_eq!(pending.reserved_units, 120);
    assert_eq!(engine.waive_expired_wallet_holds(10).await.unwrap(), 0);
    assert_eq!(wallet.balance(102).await.unwrap(), pending);
    // Wait on the actual persisted deadline, not a fabricated database clock.
    sqlx::query("SELECT pg_sleep(greatest(0,($1::bigint-extract(epoch FROM clock_timestamp())+0.2))::double precision)")
        .bind(charge.hard_deadline).execute(&pool).await.unwrap();
    assert_eq!(engine.waive_expired_wallet_holds(10).await.unwrap(), 0);
    assert_eq!(
        engine
            .waive_expired_wallet_holds_with_grace(10, 0)
            .await
            .unwrap(),
        1
    );
    let settled = engine.resolve(&spec.id).await.unwrap().unwrap();
    assert_eq!(
        (
            settled.state.as_str(),
            settled.settled,
            settled.outcome.as_deref()
        ),
        ("settled", 0, Some("failed"))
    );
    let after = wallet.balance(102).await.unwrap();
    assert_eq!(
        (after.reserved_units, after.spendable_units),
        (0, pending.spendable_units + 120)
    );
    assert_eq!(
        engine
            .waive_expired_wallet_holds_with_grace(10, 0)
            .await
            .unwrap(),
        0
    );
    assert_eq!(wallet.balance(102).await.unwrap(), after);
}

#[sqlx::test(migrations = false)]
async fn dashboard_accepts_audited_writeoffs_and_rejects_a_mismatched_audit(pool: PgPool) {
    use axum::{
        body::{Body, to_bytes},
        http::{Request as HttpRequest, StatusCode, header},
    };
    use serde_json::json;
    use tower::ServiceExt;

    const WRITEOFF: &str = "operator-model-writeoff:v1";

    fixture(&pool).await;
    let admin = crate::identity::IdentityStore::from_pool(pool.clone())
        .bootstrap_user(8, 5)
        .await
        .unwrap();
    let wallet = WalletLedger::from_pool(pool.clone());
    wallet.open_wallet(102).await.unwrap();
    credit_wallet(&wallet, "writeoff-reader", 1_000).await;
    let engine = Charging::new(pool.clone(), Arc::new(TransactionalLedger));
    let (spec, basis, proof) = prepared_expression("normal-dashboard-receipt");
    engine
        .reserve_prepared_model_with_context(PERSONAL, &spec, &WORKER, None, None, basis, &proof)
        .await
        .unwrap();
    engine.start(&spec.id, &WORKER).await.unwrap();
    let usage = Usage {
        input: 4,
        output: 3,
        ..Default::default()
    };
    terminal(&pool, &spec, usage).await;
    let healthy = engine
        .settle_legacy_wallet_terminal(&spec.id, &WORKER, usage, Outcome::Completed)
        .await
        .unwrap();
    assert!(healthy.settled > 0);

    let router = crate::usage::router(crate::usage::UsageStore::new(pool.clone())).merge(
        crate::history_http::router(crate::history_read::HistoryStore::new(pool.clone())),
    );
    for (id, revision_offset, expected_status) in [
        ("cd", 0, StatusCode::OK),
        ("ef", 1, StatusCode::SERVICE_UNAVAILABLE),
    ] {
        let (spec, basis, proof) = prepared_expression(&id.repeat(32));
        engine
            .reserve_prepared_model_with_context(
                PERSONAL, &spec, &WORKER, None, None, basis, &proof,
            )
            .await
            .unwrap();
        engine.start(&spec.id, &WORKER).await.unwrap();
        engine
            .record_route_dispatch(
                &spec.id,
                &WORKER,
                1,
                "legacy-route",
                "default",
                &"03".repeat(32),
            )
            .await
            .unwrap();
        let raw = json!(crate::relay::Usage {
            input_tokens: Some(15),
            output_tokens: Some(3),
            ..Default::default()
        });
        engine
            .record_provider_observation(&spec.id, &WORKER, "legacy-route", &raw, 100, 20)
            .await
            .unwrap();
        engine.mark_unknown(&spec.id, &WORKER).await.unwrap();
        let pending = engine.resolve(&spec.id).await.unwrap().unwrap();

        // Seed a historical owner-posted receipt in this disposable database.
        let mut tx = owner_seed(&pool).await;
        let mut command: sqlx::types::Json<LedgerCommand> = sqlx::query_scalar(
            "SELECT command FROM core_charging.ledger_commands WHERE request_id=$1",
        )
        .bind(&spec.id)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        let key = serde_json::to_vec(&("core-charging-v1", &spec.id, "settle")).unwrap();
        command.0.operation_id = crate::hex_codec::encode(Sha256::digest(key));
        command.0.change = Change::Settle { amount: 0 };
        TransactionalLedger.apply(&mut tx, command.0).await.unwrap();
        sqlx::query(
            "UPDATE core_charging.requests SET state='settled',outcome='failed',revision=revision+1 WHERE id=$1",
        )
        .bind(&spec.id)
        .execute(&mut *tx)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO core_charging.usage_events(request_id,event_id,detail) VALUES ($1,$2,$3), ($1,'final',$4)",
        )
        .bind(&spec.id)
        .bind(WRITEOFF)
        .bind(json!({
            "kind": WRITEOFF,
            "operator": "test-owner",
            "reason": "Isolated historical usage receipt fixture",
            "confirmation_digest": "ab".repeat(32),
            "entry": {
                "request_id": spec.id,
                "model": pending.price.model,
                "group": pending.price.group,
                "payer_account_id": pending.payer_account_id,
                "revision": pending.revision + revision_offset,
                "release_credits": pending.reserved,
            },
        }))
        .bind(json!({
            "kind": "final",
            "usage": Usage::default(),
            "outcome": Outcome::Failed,
            "evidence": WRITEOFF,
            "counted_api_activity": false,
        }))
        .execute(&mut *tx)
        .await
        .unwrap();
        tx.commit().await.unwrap();

        for path in ["/api/data", "/api/data/flow"] {
            let response = router
                .clone()
                .oneshot(
                    HttpRequest::builder()
                        .uri(path)
                        .header(header::AUTHORIZATION, format!("Bearer {}", admin.secret))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            let status = response.status();
            let body = to_bytes(response.into_body(), 16_384).await.unwrap();
            let body: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(status, expected_status, "{path}: {body}");
            if status == StatusCode::OK {
                let rows = body["data"].as_array().unwrap();
                assert!(rows.iter().all(|row| row["model_name"] == "test-model"));
                for (field, expected) in [
                    ("count", 2),
                    ("token_used", usage.input + usage.output),
                    ("gross_settled_credits", healthy.settled),
                ] {
                    let total: i64 = rows.iter().map(|row| row[field].as_i64().unwrap()).sum();
                    assert_eq!(total, expected, "{path}: {field}");
                }
            }
        }
    }
}

#[sqlx::test(migrations = false)]
async fn operator_reconcile_caps_output_and_posts_once_on_real_wallet(pool: PgPool) {
    fixture(&pool).await;
    let wallet = WalletLedger::from_pool(pool.clone());
    wallet.open_wallet(102).await.unwrap();
    credit_wallet(&wallet, "operator-reconcile", 1_000).await;
    let engine = Charging::new(pool.clone(), Arc::new(TransactionalLedger));
    let id = "ab".repeat(32);
    let (mut spec, basis, proof) = prepared_legacy(&id, 1_000);
    let expression = r#"tier("standard", p*2+c*4+cc*2.5)"#;
    spec.price.rounding = None;
    spec.price.input_per_million = 0;
    spec.price.cached_per_million = 0;
    spec.price.output_per_million = 0;
    spec.price.tiered = Some(
        serde_json::from_value(serde_json::json!({
            "tariff": {
                "revision": 2,
                "source_digest": contract::digest(expression.as_bytes()),
                "uses_cache_read": false,
                "uses_cache_write": true,
                "tiers": [{"up_to_input_tokens": null, "rates": {
                    "input": {"numerator": 2, "denominator": 1},
                    "output": {"numerator": 4, "denominator": 1},
                    "cache_read": {"numerator": 0, "denominator": 1},
                    "cache_write": {"numerator": 5, "denominator": 2}
                }}]
            },
            "input_semantics": "inclusive",
            "group_multiplier_ppm": 1000000, "speed_multiplier_ppm": 1000000,
            "credits_per_usd": 500000
        }))
        .unwrap(),
    );
    spec.reserve = spec.price.reservation_ceiling(basis).unwrap();
    let estimate = contract::LegacyTieredEstimate {
        source_expression: expression.into(),
        options: super::super::legacy_precharge::SourceOptions {
            preconsumed_tokens: 5,
            count_token: true,
            get_media_token: true,
            get_media_token_not_stream: false,
        },
        prompt_tokens: 5,
        explicit_max_tokens: Some(20),
        group_ppm: 1_000_000,
        group_ratio_bits: 1.0_f64.to_bits(),
        source_free_model: false,
        trust: None,
        statistical_hold: None,
    };
    let proof = proof
        .with_legacy_precharge(LegacyPrechargeAuthorization::Cc52TieredWalletV1 {
            source_contract_sha256: "05".repeat(32),
            estimate_sha256: contract::typed_digest(&estimate).unwrap(),
            estimated_hold: estimate.hold().unwrap(),
            operator_max_billable: 1_000,
            derive_native_reservation: false,
            estimate,
        })
        .unwrap();
    let charge = engine
        .reserve_prepared_model_with_context(PERSONAL, &spec, &WORKER, None, None, basis, &proof)
        .await
        .unwrap();
    engine.start(&id, &WORKER).await.unwrap();
    engine
        .record_route_dispatch(&id, &WORKER, 1, "legacy-route", "default", &"03".repeat(32))
        .await
        .unwrap();
    let raw = serde_json::to_value(crate::relay::Usage {
        input_tokens: Some(100),
        output_tokens: Some(30),
        cached_input_tokens: Some(0),
        ..Default::default()
    })
    .unwrap();
    engine
        .record_provider_observation(&id, &WORKER, "legacy-route", &raw, 100, 20)
        .await
        .unwrap();
    engine.mark_unknown(&id, &WORKER).await.unwrap();
    let input = |confirmation_digest| OperatorReconcileRequest {
        request_ids: vec![id.clone()],
        route_id: "legacy-route".into(),
        reason: "Isolated verified upstream overrun".into(),
        confirmation_digest,
    };

    let before = wallet.balance(102).await.unwrap();
    let preview = engine.operator_reconcile(input(None)).await.unwrap();
    let amount = preview["settle_credits"].as_i64().unwrap();
    assert_eq!(amount, 140);
    assert_eq!(preview["supplement_credits"], amount - charge.reserved);
    assert_eq!(preview["entries"][0]["observed_output"], 30);
    assert_eq!(wallet.balance(102).await.unwrap(), before);
    assert_eq!(
        engine.resolve(&id).await.unwrap().unwrap().state,
        "reconcile"
    );
    assert_eq!(
        engine
            .operator_reconcile(input(Some("bad".into())))
            .await
            .unwrap_err(),
        Error::Conflict
    );
    assert_eq!(wallet.balance(102).await.unwrap(), before);
    let digest = preview["confirmation_digest"].as_str().unwrap().to_owned();
    let applied = engine
        .operator_reconcile(input(Some(digest.clone())))
        .await
        .unwrap();
    assert_eq!(applied["mode"], "applied");
    let resolved = engine.resolve(&id).await.unwrap().unwrap();
    assert_eq!((resolved.settled, resolved.usage.output), (140, 20));
    let after = wallet.balance(102).await.unwrap();
    assert_eq!(after.debt_units, 0);
    let replay = engine
        .operator_reconcile(input(Some(digest)))
        .await
        .unwrap();
    assert_eq!(replay, applied);
    assert_eq!(wallet.balance(102).await.unwrap(), after);
    let stored: serde_json::Value = sqlx::query_scalar(
        "SELECT detail->'raw_usage' FROM core_charging.usage_events WHERE request_id=$1 AND event_id='provider-observation:terminal'",
    ).bind(id).fetch_one(&pool).await.unwrap();
    assert_eq!(stored, raw);
}
