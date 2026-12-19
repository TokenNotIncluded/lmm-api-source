//! Real PostgreSQL wallet/EPay acceptance. All credentials and balances here
//! belong to SQLx-owned disposable databases; no real provider is contacted.
use lmm_core::{
    accounts::{Account, AccountKind},
    billing::{
        Credits,
        ledger::{Action, Ledger, Outcome, Request},
    },
    commerce::{
        Error,
        git_store::{FrozenOrder, GitStore, PaymentReceipt, Policy, Price},
    },
    core_schema,
    funding::FundingPolicy,
    identity::IdentityStore,
};
use md5::{Digest, Md5};
use serde_json::{Value, json};
use sqlx::{PgPool, Row};
use std::collections::BTreeMap;
#[path = "common/runtime.rs"]
mod runtime;

#[path = "git_store/sales_credit.rs"]
mod sales_credit;

const KEY: &str = "synthetic-epay-key-only-in-disposable-tests";
struct Fixture {
    owner: PgPool,
    runtime: runtime::RuntimeRole,
    identity: IdentityStore,
    store: GitStore,
    ledger: Ledger,
    buyer: String,
    seller: String,
    outsider: String,
    buyer_account: i64,
    seller_account: i64,
    platform_account: i64,
}
fn personal(id: i64) -> Account {
    Account {
        kind: AccountKind::Personal,
        id,
    }
}
fn policy(bps: i64) -> Policy {
    Policy {
        platform_account: personal(11),
        fee_basis_points: bps,
        epay_notify_url: "https://shop.example.test/api/git-store/payment/epay/notify".into(),
        epay_return_url: "https://shop.example.test/store".into(),
    }
}
fn wire(order: &FrozenOrder) -> Vec<u8> {
    serde_json::to_vec(order).unwrap()
}
async fn fund(ledger: &Ledger, account: i64, amount: i64, key: &str) {
    if amount == 0 {
        return;
    }
    let result = ledger
        .execute(&Request {
            scope: "gitstore-fixture".into(),
            operation_key: key.into(),
            actor_user_id: None,
            reason: "Synthetic disposable PostgreSQL test credits".into(),
            action: Action::Credit {
                account_id: account,
                amount_units: Credits::try_from(amount).unwrap(),
                payment_reference: format!("synthetic-gitstore:{key}"),
            },
        })
        .await
        .unwrap();
    assert!(matches!(result, Outcome::Posted { .. }));
}
async fn fixture(pool: PgPool, buyer_funds: i64, seller_funds: i64, bps: i64) -> Fixture {
    core_schema::init(&pool).await.unwrap();
    let identity = IdentityStore::from_pool(pool.clone());
    let buyer = identity.bootstrap_user(7, 1).await.unwrap().secret;
    let seller = identity.bootstrap_user(9, 1).await.unwrap().secret;
    identity.bootstrap_user(11, 1).await.unwrap();
    let outsider = identity.bootstrap_user(13, 1).await.unwrap().secret;
    let buyer_account = identity.authorize(&buyer).await.unwrap().owner_account_id;
    let seller_account = identity.authorize(&seller).await.unwrap().owner_account_id;
    let platform_account: i64 =
        sqlx::query_scalar("SELECT personal_account_id FROM core_identity.users WHERE id=11")
            .fetch_one(&pool)
            .await
            .unwrap();
    let ledger = Ledger::from_pool(pool.clone());
    for id in [buyer_account, seller_account, platform_account] {
        ledger.open_wallet(id).await.unwrap();
    }
    fund(&ledger, buyer_account, buyer_funds, "buyer").await;
    fund(&ledger, seller_account, seller_funds, "seller").await;
    let runtime = runtime::RuntimeRole::create(&pool).await;
    runtime.optional("core_commerce").await;
    runtime.optional("core_charging").await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(
        include_str!("../schema/git_store_grants.sql").replace(":\"runtime_role\"", &runtime.name),
    ))
    .execute(&pool)
    .await
    .unwrap();
    let store = GitStore::new(runtime.pool.clone(), policy(bps), vec![77; 32]).unwrap();
    store.check_runtime().await.unwrap();
    Fixture {
        owner: pool,
        runtime,
        identity,
        store,
        ledger,
        buyer,
        seller,
        outsider,
        buyer_account,
        seller_account,
        platform_account,
    }
}
fn draft(method: &str, amount: i64) -> FrozenOrder {
    FrozenOrder {
        id: String::new(),
        product_id: "ab".repeat(32),
        product_title: "Synthetic serial".into(),
        seller_id: 9,
        buyer_id: 7,
        quantity: 1,
        total: Price {
            amount,
            unit: "credits".into(),
        },
        payment_method: method.into(),
        fee_amount: 0,
        seller_amount: 0,
        quote_reference: String::new(),
        created_at: 0,
    }
}
async fn quoted(f: &Fixture, id: u64, method: &str, amount: i64) -> FrozenOrder {
    let mut order = draft(method, amount);
    let quote = f.store.quote(&f.buyer, &wire(&order)).await.unwrap();
    order.id = format!("{id:064x}");
    order.fee_amount = quote.fee_amount;
    order.seller_amount = quote.seller_amount;
    order.quote_reference = quote.reference;
    order.created_at = 1;
    order
}
fn merchant(revision: i64) -> Value {
    json!({"expected_revision":revision,"enabled":true,"merchant_id":"fixture-merchant",
        "endpoint":"https://epay.example.test","payment_type":"alipay","currency":"CNY",
        "credits_per_minor":10,"max_order_credits":1000000,"secret_key":KEY,
        "authorize_fee":true,"accepted_fee_basis_points":500})
}
fn signed(order: &str, transaction: &str, minor: i64, key: &str) -> (Vec<u8>, Vec<u8>) {
    let mut values = BTreeMap::from([
        ("pid".to_owned(), "fixture-merchant".to_owned()),
        ("type".to_owned(), "alipay".to_owned()),
        ("out_trade_no".to_owned(), format!("gitstore_{order}")),
        ("trade_no".to_owned(), transaction.to_owned()),
        ("trade_status".to_owned(), "TRADE_SUCCESS".to_owned()),
        (
            "money".to_owned(),
            format!("{}.{:02}", minor / 100, minor % 100),
        ),
    ]);
    let input = values
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&")
        + key;
    let signature = Md5::digest(input.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    values.insert("sign".into(), signature.clone());
    values.insert("sign_type".into(), "MD5".into());
    (
        form_urlencoded::Serializer::new(String::new())
            .extend_pairs(values)
            .finish()
            .into_bytes(),
        signature.into_bytes(),
    )
}
async fn complete(f: &Fixture, order: &FrozenOrder, payment: &PaymentReceipt) -> PaymentReceipt {
    f.store
        .complete(
            &wire(order),
            &payment.reference,
            &payment.command_hash,
            &"ef".repeat(32),
        )
        .await
        .unwrap()
}
async fn balance(f: &Fixture, account: i64) -> (i64, i64) {
    let balance = f.ledger.balance(account).await.unwrap();
    (balance.available_units, balance.reserved_units)
}
async fn posts(f: &Fixture) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM core_billing.ledger_journals WHERE scope='core-gitstore'",
    )
    .fetch_one(&f.owner)
    .await
    .unwrap()
}
async fn balanced(f: &Fixture) {
    let bad: i64 = sqlx::query_scalar("SELECT count(*) FROM (SELECT journal_id FROM core_billing.ledger_entries GROUP BY journal_id HAVING sum(delta_units)<>0) s")
        .fetch_one(&f.owner).await.unwrap();
    assert_eq!(bad, 0);
}

#[sqlx::test(migrations = false)]
async fn balance_capture_consumes_only_original_gross_and_credits_exact_net_fee_once(pool: PgPool) {
    let f = fixture(pool, 1000, 0, 500).await;
    let order = quoted(&f, 1, "balance", 201).await;
    let bytes = wire(&order);
    let (left, right) = tokio::join!(
        f.store.authorize(&f.buyer, &bytes),
        f.store.authorize(&f.buyer, &bytes)
    );
    let payment = left.unwrap();
    assert_eq!(payment, right.unwrap());
    assert_eq!(
        (
            payment.outcome.as_str(),
            payment.fee_amount,
            payment.seller_amount
        ),
        ("succeeded", 10, 191)
    );
    assert_eq!(balance(&f, f.buyer_account).await, (799, 201));
    assert_eq!(balance(&f, f.seller_account).await, (0, 0));
    let first = complete(&f, &order, &payment).await;
    assert_eq!(first, complete(&f, &order, &payment).await);
    assert_eq!(f.store.query(&bytes).await.unwrap(), payment);
    assert_eq!(balance(&f, f.buyer_account).await, (799, 0));
    assert_eq!(balance(&f, f.seller_account).await, (191, 0));
    assert_eq!(
        f.ledger
            .balance(f.seller_account)
            .await
            .unwrap()
            .spendable_units,
        191
    );
    assert_eq!(balance(&f, f.platform_account).await, (10, 0));
    assert_eq!(posts(&f).await, 2);
    assert_eq!(
        f.store
            .complete(
                &bytes,
                &payment.reference,
                &payment.command_hash,
                &"12".repeat(32)
            )
            .await,
        Err(Error::Conflict)
    );
    let mut changed = order.clone();
    changed.seller_id = 13;
    assert_eq!(
        f.store.authorize(&f.buyer, &wire(&changed)).await,
        Err(Error::Conflict)
    );
    assert_eq!(posts(&f).await, 2);
    balanced(&f).await;
    f.runtime.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn insufficient_balance_is_durable_rejection_and_a_new_quote_can_succeed(pool: PgPool) {
    let f = fixture(pool, 100, 0, 500).await;
    let order = quoted(&f, 2, "balance", 200).await;
    let rejected = f.store.authorize(&f.buyer, &wire(&order)).await.unwrap();
    assert_eq!(rejected.outcome, "rejected");
    assert_eq!(f.store.query(&wire(&order)).await.unwrap(), rejected);
    assert_eq!(posts(&f).await, 0);
    assert_eq!(balance(&f, f.buyer_account).await, (100, 0));
    fund(&f.ledger, f.buyer_account, 200, "later-topup").await;
    assert_eq!(
        f.store.authorize(&f.buyer, &wire(&order)).await.unwrap(),
        rejected
    );
    let next = quoted(&f, 3, "balance", 200).await;
    assert_eq!(
        f.store
            .authorize(&f.buyer, &wire(&next))
            .await
            .unwrap()
            .outcome,
        "succeeded"
    );
    assert_eq!(balance(&f, f.buyer_account).await, (100, 200));
    assert_eq!(posts(&f).await, 1);
    balanced(&f).await;
    f.runtime.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn wrong_actor_cannot_poison_an_order_and_expired_quote_rejection_is_queryable(pool: PgPool) {
    let f = fixture(pool, 1000, 0, 500).await;
    let mut order = quoted(&f, 4, "balance", 200).await;
    assert_eq!(
        f.store.authorize(&f.outsider, &wire(&order)).await,
        Err(Error::Forbidden)
    );
    assert_eq!(f.store.query(&wire(&order)).await, Err(Error::Missing));
    let api = f
        .identity
        .issue_key(
            &f.buyer,
            personal(7),
            FundingPolicy::new_personal_key(),
            3600,
        )
        .await
        .unwrap();
    assert_eq!(
        f.store.authorize(&api.secret, &wire(&order)).await,
        Err(Error::Forbidden)
    );
    assert_eq!(f.store.query(&wire(&order)).await, Err(Error::Missing));
    // Immutable owner-created expired quote; no clock sleeps or production mutation.
    let expired = "cc".repeat(32);
    sqlx::query("INSERT INTO core_gitstore.quotes SELECT $1,basis,buyer_account_id,seller_account_id,platform_account_id,fee_basis_points,fee_credits,seller_credits,merchant_revision,quoted_minor,1 FROM core_gitstore.quotes WHERE id=$2")
        .bind(&expired).bind(&order.quote_reference).execute(&f.owner).await.unwrap();
    order.quote_reference = expired;
    let rejected = f.store.authorize(&f.buyer, &wire(&order)).await.unwrap();
    assert_eq!(rejected.outcome, "rejected");
    assert_eq!(f.store.query(&wire(&order)).await.unwrap(), rejected);
    assert_eq!(posts(&f).await, 0);
    f.runtime.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn merchant_consent_is_current_seller_only_and_credentials_never_enter_public_dto(
    pool: PgPool,
) {
    let f = fixture(pool, 1000, 100, 500).await;
    let mut input = merchant(0);
    input["authorize_fee"] = json!(false);
    assert!(matches!(
        f.store
            .configure_merchant(&f.seller, &serde_json::to_vec(&input).unwrap())
            .await,
        Err(Error::Invalid)
    ));
    input = merchant(0);
    input["accepted_fee_basis_points"] = json!(499);
    assert!(matches!(
        f.store
            .configure_merchant(&f.seller, &serde_json::to_vec(&input).unwrap())
            .await,
        Err(Error::Invalid)
    ));
    input = merchant(0);
    input["seller_id"] = json!(9);
    assert!(matches!(
        f.store
            .configure_merchant(&f.buyer, &serde_json::to_vec(&input).unwrap())
            .await,
        Err(Error::Invalid)
    ));
    let configured = f
        .store
        .configure_merchant(&f.seller, &serde_json::to_vec(&merchant(0)).unwrap())
        .await
        .unwrap();
    assert!(configured.enabled && configured.fee_authorized && configured.key_configured);
    let public = serde_json::to_value(configured).unwrap();
    assert!(public.get("secret_key").is_none());
    assert!(!public.to_string().contains(KEY));
    let row =
        sqlx::query("SELECT public_config,encrypted_secret FROM core_gitstore.merchant_versions")
            .fetch_one(&f.owner)
            .await
            .unwrap();
    let stored: Value = row.try_get("public_config").unwrap();
    let encrypted: Vec<u8> = row.try_get("encrypted_secret").unwrap();
    assert!(!stored.to_string().contains(KEY));
    assert!(
        !encrypted
            .windows(KEY.len())
            .any(|part| part == KEY.as_bytes())
    );
    let methods = f.store.payment_methods(&f.buyer, 9).await.unwrap();
    assert_eq!(methods["payment_methods"].as_array().unwrap().len(), 2);
    assert_eq!(f.store.merchant(&f.buyer).await.unwrap().revision, 0);
    let mut keep = merchant(1);
    keep.as_object_mut().unwrap().remove("secret_key");
    assert_eq!(
        f.store
            .configure_merchant(&f.seller, &serde_json::to_vec(&keep).unwrap())
            .await
            .unwrap()
            .revision,
        2
    );
    let wrong = GitStore::new(f.runtime.pool.clone(), policy(500), vec![78; 32]).unwrap();
    assert!(matches!(
        wrong.payment_methods(&f.buyer, 9).await,
        Err(Error::Storage)
    ));
    assert!(matches!(
        f.store
            .configure_merchant(&f.seller, &serde_json::to_vec(&merchant(1)).unwrap())
            .await,
        Err(Error::Conflict)
    ));
    sqlx::query("UPDATE core_identity.users SET auth_version=auth_version+1 WHERE id=9")
        .execute(&f.owner)
        .await
        .unwrap();
    assert_eq!(
        f.store.payment_methods(&f.buyer, 9).await.unwrap()["payment_methods"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    f.runtime.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn external_success_uses_verified_frozen_merchant_and_captures_only_seller_fee(pool: PgPool) {
    let mut f = fixture(pool, 0, 100, 500).await;
    f.store
        .configure_merchant(&f.seller, &serde_json::to_vec(&merchant(0)).unwrap())
        .await
        .unwrap();
    let quote = f
        .store
        .quote(&f.buyer, &wire(&draft("seller_epay", 201)))
        .await
        .unwrap();
    assert_eq!(quote.provider_amount_minor, Some(21));
    assert_eq!(quote.provider_currency.as_deref(), Some("CNY"));
    let order = quoted(&f, 5, "seller_epay", 201).await;
    let pending = f.store.authorize(&f.buyer, &wire(&order)).await.unwrap();
    assert_eq!(pending.outcome, "pending");
    f.store = f.store.clone().retire_new_orders();
    assert_eq!(
        f.store.authorize(&f.buyer, &wire(&order)).await.unwrap(),
        pending
    );
    assert!(
        pending
            .checkout_url
            .starts_with("https://epay.example.test/submit.php?")
    );
    assert_eq!(balance(&f, f.buyer_account).await, (0, 0));
    assert_eq!(balance(&f, f.seller_account).await, (90, 10));
    assert_eq!(
        f.store
            .complete(
                &wire(&order),
                &pending.reference,
                &pending.command_hash,
                &"ef".repeat(32)
            )
            .await,
        Err(Error::Conflict)
    );
    for (amount, key) in [(20, KEY), (21, "wrong-key-000000000000000000000000")] {
        let (body, signature) = signed(&order.id, "provider-native-1", amount, key);
        assert!(matches!(
            f.store.admit_epay(&order.id, &body, &signature).await,
            Err(Error::Forbidden)
        ));
    }
    assert_eq!(f.store.query(&wire(&order)).await.unwrap(), pending);
    f.store
        .configure_merchant(
            &f.seller,
            &serde_json::to_vec(&json!({"expected_revision":1,"enabled":false})).unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        f.store.payment_methods(&f.buyer, 9).await.unwrap()["payment_methods"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let (body, signature) = signed(&order.id, "provider-native-1", 21, KEY);
    let (one, two) = tokio::join!(
        f.store.admit_epay(&order.id, &body, &signature),
        f.store.admit_epay(&order.id, &body, &signature)
    );
    let paid = one.unwrap();
    assert_eq!(paid, two.unwrap());
    assert_eq!(paid.outcome, "succeeded");
    assert!(paid.checkout_url.is_empty());
    let settled = complete(&f, &order, &paid).await;
    assert_eq!(settled, complete(&f, &order, &paid).await);
    assert_eq!(
        f.store
            .admit_epay(&order.id, &body, &signature)
            .await
            .unwrap(),
        paid
    );
    assert_eq!(balance(&f, f.buyer_account).await, (0, 0));
    assert_eq!(balance(&f, f.seller_account).await, (90, 0));
    assert_eq!(balance(&f, f.platform_account).await, (10, 0));
    assert_eq!(posts(&f).await, 2);
    let counts:(i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM core_gitstore.payment_bases),(SELECT count(*) FROM core_payments.intents),(SELECT count(*) FROM core_payments.receipts)")
        .fetch_one(&f.owner).await.unwrap();
    assert_eq!(counts, (1, 0, 0));
    balanced(&f).await;
    f.runtime.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn seller_fee_shortage_is_rejected_before_checkout_and_wrong_provider_payment_is_never_reused(
    pool: PgPool,
) {
    let f = fixture(pool, 1000, 9, 500).await;
    f.store
        .configure_merchant(&f.seller, &serde_json::to_vec(&merchant(0)).unwrap())
        .await
        .unwrap();
    let poor = quoted(&f, 6, "seller_epay", 200).await;
    let rejected = f.store.authorize(&f.buyer, &wire(&poor)).await.unwrap();
    assert_eq!(rejected.outcome, "rejected");
    assert!(rejected.checkout_url.is_empty());
    assert_eq!(balance(&f, f.buyer_account).await, (1000, 0));
    assert_eq!(balance(&f, f.seller_account).await, (9, 0));
    fund(&f.ledger, f.seller_account, 100, "seller-later").await;
    assert_eq!(
        f.store.authorize(&f.buyer, &wire(&poor)).await.unwrap(),
        rejected
    );
    let first = quoted(&f, 7, "seller_epay", 200).await;
    let second = quoted(&f, 8, "seller_epay", 200).await;
    f.store.authorize(&f.buyer, &wire(&first)).await.unwrap();
    f.store.authorize(&f.buyer, &wire(&second)).await.unwrap();
    let (body, sig) = signed(&first.id, "same-native-transaction", 20, KEY);
    f.store.admit_epay(&first.id, &body, &sig).await.unwrap();
    let (body, sig) = signed(&second.id, "same-native-transaction", 20, KEY);
    assert_eq!(
        f.store.admit_epay(&second.id, &body, &sig).await,
        Err(Error::Conflict)
    );
    assert_eq!(
        f.store.query(&wire(&second)).await.unwrap().outcome,
        "pending"
    );
    assert_eq!(balance(&f, f.buyer_account).await, (1000, 0));
    balanced(&f).await;
    f.runtime.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn immutable_facts_and_frozen_capture_are_enforced_in_the_database(pool: PgPool) {
    let f = fixture(pool, 1000, 0, 500).await;
    let order = quoted(&f, 9, "balance", 200).await;
    let paid = f.store.authorize(&f.buyer, &wire(&order)).await.unwrap();
    assert!(
        sqlx::query("UPDATE core_gitstore.orders SET command='{}' WHERE id=$1")
            .bind(&order.id)
            .execute(&f.runtime.pool)
            .await
            .is_err()
    );
    assert!(
        sqlx::query("DELETE FROM core_gitstore.orders WHERE id=$1")
            .bind(&order.id)
            .execute(&f.runtime.pool)
            .await
            .is_err()
    );
    assert!(
        sqlx::query("UPDATE core_gitstore.orders SET state='rejected' WHERE id=$1")
            .bind(&order.id)
            .execute(&f.runtime.pool)
            .await
            .is_err()
    );
    let reserve: i64 =
        sqlx::query_scalar("SELECT reserve_journal_id FROM core_gitstore.orders WHERE id=$1")
            .bind(&order.id)
            .fetch_one(&f.owner)
            .await
            .unwrap();
    let bad = f
        .ledger
        .execute(&Request {
            scope: "core-gitstore".into(),
            operation_key: format!("settle:{}", order.id),
            actor_user_id: Some(7),
            reason: "wrong frozen seller test".into(),
            action: Action::SplitCommerceCapture {
                reservation_journal_id: reserve,
                seller_account_id: f.buyer_account,
                platform_account_id: f.platform_account,
                amount_units: Credits::try_from(200).unwrap(),
                fee_basis_points: 500,
            },
        })
        .await;
    assert!(matches!(
        bad,
        Err(lmm_core::billing::ledger::Error::InvalidRequest)
    ));
    // The failed SQL guard rolls back the canonical settlement key as well as
    // all ledger changes, so the original authorized capture remains usable.
    let operations: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM core_billing.ledger_operations WHERE scope='core-gitstore'",
    )
    .fetch_one(&f.owner)
    .await
    .unwrap();
    assert_eq!(operations, 1);
    assert_eq!(posts(&f).await, 1);
    assert_eq!(balance(&f, f.seller_account).await, (0, 0));
    assert_eq!(balance(&f, f.platform_account).await, (0, 0));
    assert_eq!(balance(&f, f.buyer_account).await, (800, 200));
    complete(&f, &order, &paid).await;
    assert_eq!(posts(&f).await, 2);
    assert_eq!(balance(&f, f.buyer_account).await, (800, 0));
    assert_eq!(balance(&f, f.seller_account).await, (190, 0));
    assert_eq!(balance(&f, f.platform_account).await, (10, 0));
    assert_eq!(f.store.query(&wire(&order)).await.unwrap(), paid);
    balanced(&f).await;
    f.runtime.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn shared_wallet_parties_are_merged_without_duplicate_net_or_fee(pool: PgPool) {
    let f = fixture(pool, 1000, 0, 500).await;
    let mut self_order = draft("balance", 200);
    self_order.seller_id = 7;
    let quote = f.store.quote(&f.buyer, &wire(&self_order)).await.unwrap();
    self_order.id = format!("{:064x}", 20);
    self_order.created_at = 1;
    self_order.quote_reference = quote.reference;
    self_order.fee_amount = quote.fee_amount;
    self_order.seller_amount = quote.seller_amount;
    let paid = f
        .store
        .authorize(&f.buyer, &wire(&self_order))
        .await
        .unwrap();
    complete(&f, &self_order, &paid).await;
    assert_eq!(balance(&f, f.buyer_account).await, (990, 0));
    assert_eq!(balance(&f, f.platform_account).await, (10, 0));
    let mut platform_sale = draft("balance", 200);
    platform_sale.seller_id = 11;
    let quote = f
        .store
        .quote(&f.buyer, &wire(&platform_sale))
        .await
        .unwrap();
    platform_sale.id = format!("{:064x}", 21);
    platform_sale.created_at = 1;
    platform_sale.quote_reference = quote.reference;
    platform_sale.fee_amount = quote.fee_amount;
    platform_sale.seller_amount = quote.seller_amount;
    let paid = f
        .store
        .authorize(&f.buyer, &wire(&platform_sale))
        .await
        .unwrap();
    complete(&f, &platform_sale, &paid).await;
    assert_eq!(balance(&f, f.buyer_account).await, (790, 0));
    assert_eq!(balance(&f, f.platform_account).await, (210, 0));
    assert_eq!(balance(&f, f.seller_account).await, (0, 0));
    balanced(&f).await;
    f.runtime.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn zero_fee_external_order_requires_provider_proof_and_mints_no_wallet_principal(
    pool: PgPool,
) {
    let f = fixture(pool, 0, 0, 0).await;
    let mut input = merchant(0);
    input["accepted_fee_basis_points"] = json!(0);
    f.store
        .configure_merchant(&f.seller, &serde_json::to_vec(&input).unwrap())
        .await
        .unwrap();
    let order = quoted(&f, 22, "seller_epay", 1).await;
    let pending = f.store.authorize(&f.buyer, &wire(&order)).await.unwrap();
    assert_eq!(pending.outcome, "pending");
    assert_eq!(posts(&f).await, 0);
    let (body, signature) = signed(&order.id, "zero-fee-provider-payment", 1, KEY);
    let paid = f
        .store
        .admit_epay(&order.id, &body, &signature)
        .await
        .unwrap();
    let receipt = complete(&f, &order, &paid).await;
    assert!(receipt.reference.starts_with("gitstore:zero-fee:"));
    assert_eq!(receipt, complete(&f, &order, &paid).await);
    for account in [f.buyer_account, f.seller_account, f.platform_account] {
        assert_eq!(balance(&f, account).await, (0, 0));
    }
    assert_eq!(posts(&f).await, 0);
    f.runtime.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn startup_rejects_missing_shared_charging_or_ledger_authority(pool: PgPool) {
    let f = fixture(pool, 1000, 0, 500).await;
    // These are existing deployment prerequisites, not additional authority
    // over immutable Git store quotes or frozen order economics.
    for privilege in [
        "SELECT ON core_charging.budgets",
        "SELECT ON core_charging.requests",
        "SELECT ON core_charging.external_consumption",
        "SELECT ON core_charging.budget_opening_consumption",
        "INSERT ON core_charging.external_consumption",
        "UPDATE(refunded) ON core_charging.external_consumption",
        "EXECUTE ON FUNCTION core_charging.period_window(text,bigint,bigint,bigint)",
        "EXECUTE ON FUNCTION core_charging.committed_credits(text,bigint,bigint,bigint)",
        "EXECUTE ON FUNCTION core_billing.open_ledger_wallet(bigint)",
        "EXECUTE ON FUNCTION core_billing.post_ledger(jsonb)",
    ] {
        // Remove every effective grant in this disposable database, including
        // default PUBLIC execution rights of pure budget helper functions.
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "REVOKE {privilege} FROM PUBLIC, {}",
            f.runtime.name
        )))
        .execute(&f.owner)
        .await
        .unwrap();
        assert_eq!(
            f.store.check_runtime().await,
            Err(Error::Forbidden),
            "startup accepted missing {privilege}"
        );
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "GRANT {privilege} TO {}",
            f.runtime.name
        )))
        .execute(&f.owner)
        .await
        .unwrap();
        f.store.check_runtime().await.unwrap();
    }
    let immutable: bool = sqlx::query_scalar(
        "SELECT NOT has_any_column_privilege('core_gitstore.quotes','UPDATE')
         AND NOT has_column_privilege('core_gitstore.orders','command','UPDATE')",
    )
    .fetch_one(&f.runtime.pool)
    .await
    .unwrap();
    assert!(immutable);
    let order = quoted(&f, 23, "balance", 200).await;
    let paid = f.store.authorize(&f.buyer, &wire(&order)).await.unwrap();
    assert_eq!(paid.outcome, "succeeded");
    complete(&f, &order, &paid).await;
    assert_eq!(balance(&f, f.buyer_account).await, (800, 0));
    assert_eq!(balance(&f, f.seller_account).await, (190, 0));
    assert_eq!(balance(&f, f.platform_account).await, (10, 0));
    balanced(&f).await;
    f.runtime.cleanup().await;
}
