//! Real Commerce partial-refund/capture-remainder acceptance for Core94.
//! Orders and refund authority go through CommerceStore; restricted income is
//! created through GitStore's frozen quote/authorize/complete path.
use super::*;
use lmm_core::commerce::{
    git_store::{FrozenOrder, GitStore, Policy, Price as GitPrice},
    partial_refunds::RefundMode,
};
use std::collections::BTreeMap;
#[path = "../common/runtime.rs"]
mod runtime;

// Ordinary wallet, sales credit, ordinary reserve, sales reserve, debt.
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

fn journal(reference: &str) -> i64 {
    reference
        .strip_prefix("commerce:journal:")
        .unwrap()
        .parse()
        .unwrap()
}

async fn delta(pool: &PgPool, id: i64, account: i64, bucket: &str) -> i64 {
    sqlx::query_scalar(
        "SELECT COALESCE(sum(e.delta_units),0)::bigint FROM core_billing.ledger_entries e \
         JOIN core_billing.ledger_accounts a ON a.id=e.ledger_account_id \
         WHERE e.journal_id=$1 AND a.owner_account_id=$2 AND a.bucket=$3",
    )
    .bind(id)
    .bind(account)
    .bind(bucket)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn totals(pool: &PgPool) -> (i64, i64, i64) {
    sqlx::query_as(
        "SELECT refunded_units,refunded_native,retired_quantity FROM core_commerce.refund_totals",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn earn_sales(pool: &PgPool, f: &Fixture, recipient: i64, amount: i64, donor: i64) {
    let buyer = f.identity.bootstrap_user(donor, 1).await.unwrap();
    let account = f
        .identity
        .authorize(&buyer.secret)
        .await
        .unwrap()
        .owner_account_id;
    f.ledger.open_wallet(account).await.unwrap();
    let platform = f
        .identity
        .authorize(&f.outsider)
        .await
        .unwrap()
        .owner_account_id;
    f.ledger.open_wallet(platform).await.unwrap();
    fund(&f.ledger, account, amount, &format!("source-donor-{donor}")).await;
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
                id: 11,
            },
            fee_basis_points: 0,
            epay_notify_url:
                "https://partial-refund.example.test/api/git-store/payment/epay/notify".into(),
            epay_return_url: "https://partial-refund.example.test/store".into(),
        },
        vec![77; 32],
    )
    .unwrap();
    store.check_runtime().await.unwrap();
    let mut sale = FrozenOrder {
        id: String::new(),
        product_id: "ab".repeat(32),
        product_title: format!("Synthetic source income {donor}"),
        seller_id: recipient,
        buyer_id: donor,
        quantity: 1,
        total: GitPrice {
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
        .quote(&buyer.secret, &serde_json::to_vec(&sale).unwrap())
        .await
        .unwrap();
    sale.id = format!("{donor:064x}");
    sale.fee_amount = quote.fee_amount;
    sale.seller_amount = quote.seller_amount;
    sale.quote_reference = quote.reference;
    sale.created_at = 1;
    let wire = serde_json::to_vec(&sale).unwrap();
    let payment = store.authorize(&buyer.secret, &wire).await.unwrap();
    assert_eq!(payment.outcome, "succeeded");
    let settled = store
        .complete(
            &wire,
            &payment.reference,
            &payment.command_hash,
            &"ef".repeat(32),
        )
        .await
        .unwrap();
    assert_eq!(settled.outcome, "succeeded");
    let capture: i64 = settled
        .reference
        .strip_prefix("gitstore:journal:")
        .unwrap()
        .parse()
        .unwrap();
    let recipient_account: i64 =
        sqlx::query_scalar("SELECT personal_account_id FROM core_identity.users WHERE id=$1")
            .bind(recipient)
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(
        delta(pool, capture, recipient_account, "sales_credit").await,
        amount
    );
    drop(store);
    runtime.cleanup().await;
}

async fn mixed(pool: &PgPool) -> Fixture {
    let f = fixture(pool, 60).await;
    earn_sales(pool, &f, 7, 100, 13).await;
    assert_eq!(position(pool, f.buyer_id).await, [60, 100, 0, 0, 0]);
    f
}

#[sqlx::test(migrations = false)]
async fn paid_refund_and_remaining_capture_preserve_each_source_across_settled_refunds(
    pool: PgPool,
) {
    let f = mixed(&pool).await;
    let cmd = command(9401, credit_price(160));
    let pay = f.store.execute(&f.buyer, &bytes(&cmd)).await.unwrap();
    assert_eq!(pay.outcome, "succeeded");
    assert_eq!(position(&pool, f.buyer_id).await, [0, 0, 60, 100, 0]);
    let first = partial_refund(
        &cmd,
        "paid-sales-slice",
        RefundMode::Amount,
        0,
        0,
        40,
        RefundJournalKeys {
            payment: &pay.reference,
            settlement: "",
        },
    );
    let wire = bytes(&first);
    assert_eq!(
        f.store.execute(&f.buyer, &wire).await,
        Err(Error::Forbidden)
    );
    let (left, right) = tokio::join!(
        f.store.execute(&f.seller, &wire),
        f.store.execute(&f.seller, &wire),
    );
    let first_receipt = left.unwrap();
    assert_eq!(right.unwrap(), first_receipt);
    assert_eq!(first_receipt.outcome, "succeeded");
    assert_eq!(position(&pool, f.buyer_id).await, [0, 40, 60, 60, 0]);
    assert_eq!(
        delta(
            &pool,
            journal(&first_receipt.reference),
            f.buyer_id,
            "sales_credit"
        )
        .await,
        40
    );
    assert_eq!(
        delta(
            &pool,
            journal(&first_receipt.reference),
            f.buyer_id,
            "wallet"
        )
        .await,
        0
    );
    assert_eq!(totals(&pool).await, (40, 40, 0));
    let settle = action(&cmd, "settle", &pay.reference, "");
    let capture = f
        .store
        .complete_delivery(
            &bytes(&settle),
            &pay.command_hash,
            "sales-partial-original-grant",
        )
        .await
        .unwrap();
    assert_eq!(capture.outcome, "succeeded");
    assert_eq!(position(&pool, f.buyer_id).await, [0, 40, 0, 0, 0]);
    assert_eq!(position(&pool, f.seller_id).await, [60, 60, 0, 0, 0]);
    assert_eq!(
        delta(
            &pool,
            journal(&capture.reference),
            f.buyer_id,
            "sales_reserved"
        )
        .await,
        -60
    );
    assert_eq!(
        delta(&pool, journal(&capture.reference), f.buyer_id, "reserved").await,
        -60
    );
    assert_eq!(
        delta(
            &pool,
            journal(&capture.reference),
            f.seller_id,
            "sales_credit"
        )
        .await,
        60
    );
    assert_eq!(
        delta(&pool, journal(&capture.reference), f.seller_id, "wallet").await,
        60
    );

    // The actual capture contains only 60 sales units, although the original
    // reserve held 100. The next 70 refund is therefore 60 sales + 10 ordinary.
    let second = partial_refund(
        &cmd,
        "settled-cross-source",
        RefundMode::Amount,
        0,
        0,
        70,
        RefundJournalKeys {
            payment: &pay.reference,
            settlement: &capture.reference,
        },
    );
    let second_receipt = f.store.execute(&f.seller, &bytes(&second)).await.unwrap();
    assert_eq!(second_receipt.outcome, "succeeded");
    assert_eq!(position(&pool, f.buyer_id).await, [10, 100, 0, 0, 0]);
    assert_eq!(position(&pool, f.seller_id).await, [50, 0, 0, 0, 0]);
    let last = partial_refund(
        &cmd,
        "settled-final-ordinary",
        RefundMode::Amount,
        0,
        1,
        50,
        RefundJournalKeys {
            payment: &pay.reference,
            settlement: &capture.reference,
        },
    );
    let last_receipt = f.store.execute(&f.seller, &bytes(&last)).await.unwrap();
    assert_eq!(last_receipt.outcome, "succeeded");
    assert_eq!(position(&pool, f.buyer_id).await, [60, 100, 0, 0, 0]);
    assert_eq!(position(&pool, f.seller_id).await, [0, 0, 0, 0, 0]);
    assert_eq!(totals(&pool).await, (160, 160, 1));
    let journals = count(&pool, "core_billing.ledger_journals").await;
    assert_eq!(
        f.store.execute(&f.seller, &wire).await.unwrap(),
        first_receipt
    );
    assert_eq!(
        f.store.execute(&f.seller, &bytes(&second)).await.unwrap(),
        second_receipt
    );
    assert_eq!(
        f.store.execute(&f.seller, &bytes(&last)).await.unwrap(),
        last_receipt
    );
    assert_eq!(count(&pool, "core_billing.ledger_journals").await, journals);
    assert_eq!(count(&pool, "core_commerce.refund_operations").await, 3);
    balanced(&pool).await;
}

#[sqlx::test(migrations = false)]
async fn refunding_all_sales_before_capture_leaves_only_ordinary_settled_refunds(pool: PgPool) {
    let f = mixed(&pool).await;
    let cmd = command(9402, credit_price(160));
    let pay = f.store.execute(&f.buyer, &bytes(&cmd)).await.unwrap();
    let first = partial_refund(
        &cmd,
        "return-all-sales",
        RefundMode::Amount,
        0,
        0,
        100,
        RefundJournalKeys {
            payment: &pay.reference,
            settlement: "",
        },
    );
    assert_eq!(
        f.store
            .execute(&f.seller, &bytes(&first))
            .await
            .unwrap()
            .outcome,
        "succeeded"
    );
    assert_eq!(position(&pool, f.buyer_id).await, [0, 100, 60, 0, 0]);
    let settle = action(&cmd, "settle", &pay.reference, "");
    let capture = f
        .store
        .complete_delivery(
            &bytes(&settle),
            &pay.command_hash,
            "ordinary-remainder-original-grant",
        )
        .await
        .unwrap();
    assert_eq!(position(&pool, f.buyer_id).await, [0, 100, 0, 0, 0]);
    assert_eq!(position(&pool, f.seller_id).await, [60, 0, 0, 0, 0]);
    assert_eq!(
        delta(
            &pool,
            journal(&capture.reference),
            f.seller_id,
            "sales_credit"
        )
        .await,
        0
    );
    for (key, retired, ordinary) in [("ordinary-half", 0, 30), ("ordinary-rest", 1, 60)] {
        let refund = partial_refund(
            &cmd,
            key,
            RefundMode::Amount,
            0,
            retired,
            30,
            RefundJournalKeys {
                payment: &pay.reference,
                settlement: &capture.reference,
            },
        );
        let receipt = f.store.execute(&f.seller, &bytes(&refund)).await.unwrap();
        assert_eq!(receipt.outcome, "succeeded");
        assert_eq!(
            delta(&pool, journal(&receipt.reference), f.buyer_id, "wallet").await,
            30
        );
        assert_eq!(
            delta(
                &pool,
                journal(&receipt.reference),
                f.buyer_id,
                "sales_credit"
            )
            .await,
            0
        );
        assert_eq!(position(&pool, f.buyer_id).await, [ordinary, 100, 0, 0, 0]);
    }
    assert_eq!(position(&pool, f.seller_id).await, [0, 0, 0, 0, 0]);
    assert_eq!(totals(&pool).await, (160, 160, 1));
    balanced(&pool).await;
}

#[sqlx::test(migrations = false)]
async fn settled_partial_refund_cannot_replace_missing_ordinary_with_later_sales_income(
    pool: PgPool,
) {
    let f = mixed(&pool).await;
    let cmd = command(9403, credit_price(160));
    let pay = f.store.execute(&f.buyer, &bytes(&cmd)).await.unwrap();
    let capture = f
        .store
        .complete_delivery(
            &bytes(&action(&cmd, "settle", &pay.reference, "")),
            &pay.command_hash,
            "settled-mixed-original-grant",
        )
        .await
        .unwrap();
    assert_eq!(position(&pool, f.seller_id).await, [60, 100, 0, 0, 0]);
    let first = partial_refund(
        &cmd,
        "first-eighty-sales",
        RefundMode::Amount,
        0,
        0,
        80,
        RefundJournalKeys {
            payment: &pay.reference,
            settlement: &capture.reference,
        },
    );
    let first_receipt = f.store.execute(&f.seller, &bytes(&first)).await.unwrap();
    assert_eq!(position(&pool, f.buyer_id).await, [0, 80, 0, 0, 0]);
    assert_eq!(position(&pool, f.seller_id).await, [60, 20, 0, 0, 0]);
    let transfer = f
        .ledger
        .execute(&Request {
            scope: "core-wallet-transfer".into(),
            operation_key: "spend-original-ordinary".into(),
            actor_user_id: Some(9),
            reason: "Synthetic normal proceeds already transferred".into(),
            action: Action::Transfer {
                from_account_id: f.seller_id,
                to_account_id: f.buyer_id,
                amount_units: Credits::try_from(60).unwrap(),
            },
        })
        .await
        .unwrap();
    assert!(matches!(transfer, Outcome::Posted { .. }));
    earn_sales(&pool, &f, 9, 80, 15).await;
    assert_eq!(position(&pool, f.seller_id).await, [0, 100, 0, 0, 0]);
    let refund = partial_refund(
        &cmd,
        "needs-thirty-ordinary",
        RefundMode::Amount,
        0,
        0,
        50,
        RefundJournalKeys {
            payment: &pay.reference,
            settlement: &capture.reference,
        },
    );
    let wire = bytes(&refund);
    let before = count(&pool, "core_billing.ledger_journals").await;
    assert_eq!(f.store.execute(&f.seller, &wire).await, Err(Error::Pending));
    assert_eq!(f.store.reconcile(&wire).await.unwrap(), None);
    assert_eq!(count(&pool, "core_billing.ledger_journals").await, before);
    assert_eq!(count(&pool, "core_commerce.refund_operations").await, 1);
    assert_eq!(totals(&pool).await, (80, 80, 0));
    assert_eq!(position(&pool, f.seller_id).await, [0, 100, 0, 0, 0]);

    // The same uncertain request can recover once its ordinary component is
    // available. It returns the original remaining 20 sales + 30 ordinary.
    fund(&f.ledger, f.seller_id, 30, "restore-first-ordinary-slice").await;
    let receipt = f.store.execute(&f.seller, &wire).await.unwrap();
    assert_eq!(receipt.outcome, "succeeded");
    assert_eq!(
        delta(
            &pool,
            journal(&receipt.reference),
            f.buyer_id,
            "sales_credit"
        )
        .await,
        20
    );
    assert_eq!(
        delta(&pool, journal(&receipt.reference), f.buyer_id, "wallet").await,
        30
    );
    assert_eq!(position(&pool, f.seller_id).await, [0, 80, 0, 0, 0]);
    let final_refund = partial_refund(
        &cmd,
        "remaining-ordinary-only",
        RefundMode::Amount,
        0,
        1,
        30,
        RefundJournalKeys {
            payment: &pay.reference,
            settlement: &capture.reference,
        },
    );
    let final_wire = bytes(&final_refund);
    assert_eq!(
        f.store.execute(&f.seller, &final_wire).await,
        Err(Error::Pending)
    );
    assert_eq!(f.store.reconcile(&final_wire).await.unwrap(), None);
    assert_eq!(totals(&pool).await, (130, 130, 0));
    fund(&f.ledger, f.seller_id, 30, "restore-final-ordinary-slice").await;
    let last_receipt = f.store.execute(&f.seller, &final_wire).await.unwrap();
    assert_eq!(last_receipt.outcome, "succeeded");
    assert_eq!(position(&pool, f.seller_id).await, [0, 80, 0, 0, 0]);
    // Buyer also received the unrelated 60 ordinary transfer above.
    assert_eq!(position(&pool, f.buyer_id).await, [120, 100, 0, 0, 0]);
    assert_eq!(totals(&pool).await, (160, 160, 1));
    let after = count(&pool, "core_billing.ledger_journals").await;
    assert_eq!(
        f.store.execute(&f.seller, &bytes(&first)).await.unwrap(),
        first_receipt
    );
    assert_eq!(f.store.execute(&f.seller, &wire).await.unwrap(), receipt);
    assert_eq!(
        f.store.execute(&f.seller, &final_wire).await.unwrap(),
        last_receipt
    );
    assert_eq!(count(&pool, "core_billing.ledger_journals").await, after);
    assert_eq!(count(&pool, "core_commerce.refund_operations").await, 3);
    balanced(&pool).await;
}
