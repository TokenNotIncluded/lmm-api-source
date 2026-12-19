//! The actual PaymentsStore hold/verified-refund paths, with synthetic signed
//! Stripe evidence and Core94 SQL. No provider network or production data.
use super::*;
use lmm_core::{
    accounts::{Account, AccountKind},
    commerce::git_store::{FrozenOrder, GitStore, Policy, Price},
};
#[path = "../common/runtime.rs"]
mod runtime;

async fn position(pool: &PgPool, account: i64) -> [i64; 5] {
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT a.bucket,b.balance_units FROM core_billing.ledger_accounts a \
         JOIN core_billing.balance_state b ON b.ledger_account_id=a.id \
         WHERE a.owner_account_id=$1",
    )
    .bind(account)
    .fetch_all(pool)
    .await
    .unwrap();
    let values: BTreeMap<_, _> = rows.into_iter().collect();
    [
        "wallet",
        "sales_credit",
        "reserved",
        "sales_reserved",
        "debt",
    ]
    .map(|bucket| {
        *values
            .get(bucket)
            .unwrap_or_else(|| panic!("missing {bucket}"))
    })
}

async fn post(f: &Fixture, scope: &str, key: &str, action: Action) -> i64 {
    match f
        .ledger
        .execute(&ledger::Request {
            scope: scope.into(),
            operation_key: key.into(),
            actor_user_id: None,
            reason: "Synthetic Core94 payment refund acceptance".into(),
            action,
        })
        .await
        .unwrap()
    {
        Outcome::Posted {
            journal_id,
            entries,
        } => {
            assert_eq!(
                entries
                    .iter()
                    .map(|e| i128::from(e.delta_units))
                    .sum::<i128>(),
                0
            );
            journal_id
        }
        other => panic!("expected posting, got {other:?}"),
    }
}

async fn sales(pool: &PgPool, f: &Fixture, amount: i64, key: &str, buyer_id: i64) {
    // Each sale has a real buyer session and a frozen Core GitStore order.
    // Core93 already rejects bare GitStore split captures; do not bypass that
    // authority check by inventing orders or changing the split scope.
    let buyer = f.identity.bootstrap_user(buyer_id, 1).await.unwrap();
    let account = f
        .identity
        .authorize(&buyer.secret)
        .await
        .unwrap()
        .owner_account_id;
    let seller_id = f.identity.authorize(&f.secret).await.unwrap().user_id;
    f.ledger.open_wallet(account).await.unwrap();
    f.ledger.open_wallet(f.account).await.unwrap();
    post(
        f,
        "sales-refund-fixture",
        &format!("credit-{key}"),
        Action::Credit {
            account_id: account,
            amount_units: Credits::try_from(amount).unwrap(),
            payment_reference: format!("synthetic-sales-refund:{key}"),
        },
    )
    .await;
    let runtime = runtime::RuntimeRole::create(pool).await;
    runtime.optional("core_commerce").await;
    runtime.optional("core_charging").await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(
        include_str!("../../schema/git_store_grants.sql")
            .replace(":\"runtime_role\"", &runtime.name),
    ))
    .execute(pool)
    .await
    .unwrap();
    let store = GitStore::new(
        runtime.pool.clone(),
        Policy {
            platform_account: Account {
                kind: AccountKind::Personal,
                id: 104,
            },
            fee_basis_points: 0,
            epay_notify_url: "https://sales-refund.example.test/api/git-store/payment/epay/notify"
                .into(),
            epay_return_url: "https://sales-refund.example.test/store".into(),
        },
        vec![77; 32],
    )
    .unwrap();
    store.check_runtime().await.unwrap();
    let mut order = FrozenOrder {
        id: String::new(),
        product_id: "ab".repeat(32),
        product_title: format!("Synthetic restricted sale {key}"),
        seller_id,
        buyer_id,
        quantity: 1,
        total: Price {
            amount,
            unit: "credits".into(),
        },
        payment_method: "balance".into(),
        fee_amount: 0,
        seller_amount: 0,
        quote_reference: String::new(),
        created_at: 0,
    };
    let quote = store
        .quote(&buyer.secret, &serde_json::to_vec(&order).unwrap())
        .await
        .unwrap();
    order.id = format!("{buyer_id:064x}");
    order.fee_amount = quote.fee_amount;
    order.seller_amount = quote.seller_amount;
    order.quote_reference = quote.reference;
    order.created_at = 1;
    let bytes = serde_json::to_vec(&order).unwrap();
    let payment = store.authorize(&buyer.secret, &bytes).await.unwrap();
    assert_eq!(payment.outcome, "succeeded");

    // Roll the exact same provider into recovery-only mode while retaining its
    // schema, ledger permissions, credentials, and already accepted receipt.
    let store = store.retire_new_orders();
    assert!(matches!(
        store.quote(&buyer.secret, &bytes).await,
        Err(lmm_core::commerce::Error::Forbidden)
    ));
    assert_eq!(
        store.authorize(&buyer.secret, &bytes).await.unwrap(),
        payment
    );
    let mut unaccepted = order.clone();
    unaccepted.id = format!("{buyer_id:063x}f");
    let unaccepted_bytes = serde_json::to_vec(&unaccepted).unwrap();
    let rejection = store
        .authorize(&buyer.secret, &unaccepted_bytes)
        .await
        .unwrap();
    assert_eq!(rejection.outcome, "rejected");
    assert_eq!(store.query(&unaccepted_bytes).await.unwrap(), rejection);
    let admitted: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM core_gitstore.orders WHERE id=$1)")
            .bind(&unaccepted.id)
            .fetch_one(pool)
            .await
            .unwrap();
    assert!(!admitted);

    let settlement = store
        .complete(
            &bytes,
            &payment.reference,
            &payment.command_hash,
            &"ef".repeat(32),
        )
        .await
        .unwrap();
    assert_eq!(settlement.outcome, "succeeded");
    let capture: i64 = settlement
        .reference
        .strip_prefix("gitstore:journal:")
        .unwrap()
        .parse()
        .unwrap();
    let frozen: (String, i64, i64) = sqlx::query_as(
        "SELECT state,seller_account_id,gross_credits FROM core_gitstore.orders WHERE id=$1",
    )
    .bind(&order.id)
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(frozen, ("settled".into(), f.account, amount));
    let source: i64 = sqlx::query_scalar(
        "SELECT COALESCE(sum(e.delta_units),0)::bigint \
         FROM core_billing.ledger_entries e JOIN core_billing.ledger_accounts a \
         ON a.id=e.ledger_account_id JOIN core_billing.ledger_journals j ON j.id=e.journal_id \
         WHERE j.scope='core-gitstore' AND j.id=$1 \
         AND a.owner_account_id=$2 AND a.bucket='sales_credit'",
    )
    .bind(capture)
    .bind(f.account)
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(source, amount);
    drop(store);
    runtime.cleanup().await;
}

async fn fresh94(pool: &PgPool) -> Fixture {
    // Install the real full schema, rather than the deliberately historical
    // standalone ledger::SCHEMA fixture used by unrelated legacy tests.
    lmm_core::core_schema::init(pool).await.unwrap();
    let f = fixture_with_initialized_schema(pool, 1).await;
    let platform = f.identity.bootstrap_user(104, 1).await.unwrap();
    let account = f
        .identity
        .authorize(&platform.secret)
        .await
        .unwrap()
        .owner_account_id;
    f.ledger.open_wallet(account).await.unwrap();
    f
}

async fn spent_original_with_sales(pool: &PgPool) -> (Fixture, pb::PaymentIntent) {
    let f = fresh94(pool).await;
    let original = prepare(&f, "sales_original_topup", 100).await;
    credit(&f, &original, "sales_original_credit").await;
    assert_eq!(position(pool, f.account).await, [500_000, 0, 0, 0, 0]);
    post(
        &f,
        "core-charging",
        "spend_original_topup",
        Action::Charge {
            account_id: f.account,
            amount_units: Credits::try_from(500_000).unwrap(),
        },
    )
    .await;
    sales(pool, &f, 500_000, "first-sale", 102).await;
    assert_eq!(position(pool, f.account).await, [0, 500_000, 0, 0, 0]);
    (f, original)
}

#[sqlx::test(migrations = false)]
async fn old_topup_refund_hold_cannot_use_sales_but_ordinary_funds_still_refund(pool: PgPool) {
    let (f, original) = spent_original_with_sales(&pool).await;
    let request = pb::HoldRefundRequest {
        mutation: mutation("reject_sales_cashout"),
        intent_id: original.intent_id,
        refund_amount_minor: 20,
    };
    let before = journals(&pool).await;
    let denied = f.store.hold(&f.secret, request.clone()).await.unwrap();
    assert_eq!((denied.state, denied.journal_id), (6, 0));
    assert_eq!(denied.rejection_code, "InsufficientFunds");
    assert_eq!(position(&pool, f.account).await, [0, 500_000, 0, 0, 0]);
    assert_eq!(journals(&pool).await, before);
    let holds: i64 = sqlx::query_scalar("SELECT count(*) FROM core_payments.refund_holds")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(holds, 0);

    // A later legitimate cash top-up remains ordinary. It must not make an old
    // rejected idempotency key silently spend money; a new request can succeed.
    let ordinary = prepare(&f, "new_ordinary_topup", 20).await;
    credit(&f, &ordinary, "new_ordinary_credit").await;
    assert_eq!(
        position(&pool, f.account).await,
        [100_000, 500_000, 0, 0, 0]
    );
    assert_eq!(f.store.hold(&f.secret, request).await.unwrap(), denied);
    let allowed = pb::HoldRefundRequest {
        mutation: mutation("ordinary_refund_hold"),
        intent_id: original.intent_id,
        refund_amount_minor: 20,
    };
    let held = f.store.hold(&f.secret, allowed.clone()).await.unwrap();
    assert_eq!(held.state, 2);
    assert!(held.journal_id > 0);
    assert_eq!(f.store.hold(&f.secret, allowed).await.unwrap(), held);
    assert_eq!(
        position(&pool, f.account).await,
        [0, 500_000, 100_000, 0, 0]
    );
    let complete = pb::ResolveRefundRequest {
        mutation: mutation("ordinary_refund_complete"),
        intent_id: original.intent_id,
        hold_receipt_id: held.receipt_id.clone(),
        evidence: Some(proof(event(
            &original,
            "evt_ordinary_sales_refund",
            Some((
                "re_ordinary_sales_refund",
                20,
                "succeeded",
                Some(&held.receipt_id),
            )),
        ))),
    };
    let receipt = f.store.resolve(complete.clone(), true).await.unwrap();
    assert_eq!(receipt.state, 3);
    let posted = journals(&pool).await;
    assert_eq!(f.store.resolve(complete, true).await.unwrap(), receipt);
    assert_eq!(journals(&pool).await, posted);
    assert_eq!(position(&pool, f.account).await, [0, 500_000, 0, 0, 0]);
    let bad: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM (SELECT journal_id FROM core_billing.ledger_entries \
         GROUP BY journal_id HAVING sum(delta_units)<>0) q",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(bad, 0);
}

#[sqlx::test(migrations = false)]
async fn verified_external_refund_restores_cash_debt_without_spending_sales_credit(pool: PgPool) {
    let (f, original) = spent_original_with_sales(&pool).await;
    let request = pb::ExternalRefundRequest {
        mutation: mutation("actual_external_refund"),
        intent_id: original.intent_id,
        evidence: Some(proof(event(
            &original,
            "evt_external_sales_refund",
            Some(("re_external_sales_refund", 100, "succeeded", None)),
        ))),
    };
    let before = journals(&pool).await;
    let receipt = f.store.external_refund(request.clone()).await.unwrap();
    assert_eq!(receipt.state, 5);
    assert!(receipt.journal_id > 0);
    assert_eq!(f.store.external_refund(request).await.unwrap(), receipt);
    assert_eq!(journals(&pool).await, before + 1);
    assert_eq!(
        position(&pool, f.account).await,
        [0, 500_000, 0, 0, -500_000]
    );
    // Later sales remain restricted instead of paying refundable cash debt.
    sales(&pool, &f, 200_000, "later-sale", 103).await;
    assert_eq!(
        position(&pool, f.account).await,
        [0, 700_000, 0, 0, -500_000]
    );
    // Ordinary top-ups still repay the original cash debt normally.
    let ordinary = prepare(&f, "repay_cash_debt_topup", 20).await;
    credit(&f, &ordinary, "repay_cash_debt_credit").await;
    assert_eq!(
        position(&pool, f.account).await,
        [0, 700_000, 0, 0, -400_000]
    );
    let blocked: i64 = sqlx::query_scalar("SELECT count(*) FROM core_payments.blocked_refunds")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(blocked, 0);
    let bad: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM (SELECT journal_id FROM core_billing.ledger_entries \
         GROUP BY journal_id HAVING sum(delta_units)<>0) q",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(bad, 0);
}
