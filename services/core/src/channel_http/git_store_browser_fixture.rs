//! Synthetic keys/accounts for the existing real HTTP + Core RPC browser gate.
//! This is a test-only module. Runtime funding still uses the production RPC,
//! identity checks, restricted SQL role and ledger implementation.
use lmm_core::{
    accounts::{Account, AccountKind},
    billing::ledger::Ledger,
    commerce::git_store::{GitStore, Policy, rpc::GitStoreRpc},
    identity::IdentityStore,
};
use serde_json::{Value, json};
use sqlx::PgPool;
#[path = "../../tests/common/runtime.rs"]
mod runtime;

pub(super) struct Fixture {
    runtime: runtime::RuntimeRole,
    rpc: GitStoreRpc,
    buyer: i64,
    seller: i64,
    platform: i64,
}
impl Fixture {
    pub(super) async fn start(pool: &PgPool, identity: &IdentityStore) -> Self {
        identity.bootstrap_user(9, 1).await.unwrap();
        let mut accounts = Vec::new();
        for user in [7_i64, 8, 9] {
            accounts.push(
                sqlx::query_scalar::<_, i64>(
                    "SELECT personal_account_id FROM core_identity.users WHERE id=$1",
                )
                .bind(user)
                .fetch_one(pool)
                .await
                .unwrap(),
            );
        }
        let ledger = Ledger::from_pool(pool.clone());
        for account in &accounts {
            ledger.open_wallet(*account).await.unwrap();
        }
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
                    id: 9,
                },
                fee_basis_points: 500,
                epay_notify_url: "https://browser.example.test/api/git-store/payment/epay/notify"
                    .into(),
                epay_return_url: "https://browser.example.test/store".into(),
            },
            vec![79; 32],
        )
        .unwrap();
        store.check_runtime().await.unwrap();
        let token_path = std::path::PathBuf::from(
            std::env::var_os("BROWSER_GIT_STORE_TOKEN_FILE")
                .expect("dedicated GitStore service credential file"),
        );
        let token = lmm_core::internal_rpc::read_service_token(&token_path).unwrap();
        let rpc = GitStoreRpc::new(store, &token).unwrap();
        Self {
            runtime,
            rpc,
            buyer: accounts[0],
            seller: accounts[1],
            platform: accounts[2],
        }
    }
    pub(super) fn rpc(&self) -> GitStoreRpc {
        self.rpc.clone()
    }
    pub(super) fn scenario(&self, nonce: &str) -> Value {
        json!({"seller":{"username":"browseradmin","user_id":8},
            "buyer":{"username":"browserpayer","user_id":7},"platform_user_id":9,
            "price_credits":200,"fee_basis_points":500,"nonce":nonce,
            "epay":{"merchant_id":"browser-fixture","endpoint":"https://epay.example.test",
                "payment_type":"alipay","currency":"CNY","credits_per_minor":10,
                "max_order_credits":1000000,
                "secret_key":"synthetic-browser-epay-key-only-in-disposable-test"}})
    }
    pub(super) async fn verify(&self, pool: &PgPool, proof: &Value) -> Value {
        assert_eq!(proof["buyer_id"], 7);
        assert_eq!(proof["seller_id"], 8);
        assert_eq!(proof["platform_user_id"], 9);
        assert_eq!(proof["total"], 200);
        assert_eq!(proof["fee_amount"], 10);
        assert_eq!(proof["seller_amount"], 190);
        assert_eq!(proof["redeem_repeat_status"], 409);
        assert_eq!(proof["delivery_repeat_equal"], true);
        assert_eq!(proof["financial_post_count"], 2);
        assert_eq!(proof["external_provider_minor"], 20);
        assert_eq!(proof["external_callback_repeat_success"], true);
        assert_eq!(proof["merchant_configuration_put_count"], 1);
        let balance_order = proof["balance_order_id"].as_str().unwrap();
        let voucher_order = proof["voucher_order_id"].as_str().unwrap();
        let external_order = proof["external_order_id"].as_str().unwrap();
        assert_ne!(balance_order, voucher_order);
        assert_ne!(balance_order, external_order);
        assert_ne!(voucher_order, external_order);
        let (count,voucher_posts):(i64,i64)=sqlx::query_as(
            "SELECT (SELECT count(*) FROM core_gitstore.orders),(SELECT count(*) FROM core_gitstore.orders WHERE id=$1)")
            .bind(voucher_order).fetch_one(pool).await.unwrap();
        assert_eq!((count, voucher_posts), (2, 0));
        let mut receipts = Vec::new();
        for (id, method) in [(balance_order, "balance"), (external_order, "seller_epay")] {
            let order:(String,i64,i64,i64,i64,i64,i64,String,i64,Value,Value)=sqlx::query_as(
                "SELECT state,buyer_account_id,seller_account_id,platform_account_id,gross_credits,fee_credits,seller_credits,payment_method,reserve_journal_id,payment_receipt,settlement_receipt FROM core_gitstore.orders WHERE id=$1")
                .bind(id).fetch_one(pool).await.unwrap();
            assert_eq!(
                (
                    order.0.as_str(),
                    order.1,
                    order.2,
                    order.3,
                    order.4,
                    order.5,
                    order.6,
                    order.7.as_str()
                ),
                (
                    "settled",
                    self.buyer,
                    self.seller,
                    self.platform,
                    200,
                    10,
                    190,
                    method
                )
            );
            assert_eq!(order.9["outcome"], "succeeded");
            assert_eq!(order.10["outcome"], "succeeded");
            assert_eq!(order.9["command_hash"], order.10["command_hash"]);
            let capture: i64 = order.10["reference"]
                .as_str()
                .unwrap()
                .strip_prefix("gitstore:journal:")
                .unwrap()
                .parse()
                .unwrap();
            let journals:Vec<(i64,String)>=sqlx::query_as("SELECT id,kind FROM core_billing.ledger_journals WHERE scope='core-gitstore' AND id IN($1,$2) ORDER BY id")
                .bind(order.8).bind(capture).fetch_all(pool).await.unwrap();
            assert_eq!(
                journals,
                vec![
                    (order.8, "reserve".into()),
                    (capture, "split_commerce_capture".into())
                ]
            );
            let entries:Vec<(i64,String,Option<i64>,i64)>=sqlx::query_as(
                "SELECT e.journal_id,a.bucket,a.owner_account_id,e.delta_units FROM core_billing.ledger_entries e JOIN core_billing.ledger_accounts a ON a.id=e.ledger_account_id WHERE e.journal_id IN($1,$2) ORDER BY e.journal_id,a.id")
                .bind(order.8).bind(capture).fetch_all(pool).await.unwrap();
            for (journal, _) in &journals {
                assert_eq!(
                    entries
                        .iter()
                        .filter(|row| row.0 == *journal)
                        .map(|row| row.3)
                        .sum::<i64>(),
                    0
                );
            }
            let wallet_delta = |account| {
                entries
                    .iter()
                    .filter(|row| row.1 == "wallet" && row.2 == Some(account))
                    .map(|row| row.3)
                    .sum::<i64>()
            };
            let sales_credit_delta = |account| {
                entries
                    .iter()
                    .filter(|row| row.1 == "sales_credit" && row.2 == Some(account))
                    .map(|row| row.3)
                    .sum::<i64>()
            };
            let (expected, expected_sales) = if method == "balance" {
                ((-200, 0, 10), (0, 190, 0))
            } else {
                ((0, 0, 0), (0, -10, 10))
            };
            assert_eq!(
                (
                    wallet_delta(self.buyer),
                    wallet_delta(self.seller),
                    wallet_delta(self.platform)
                ),
                expected
            );
            assert_eq!(
                (
                    sales_credit_delta(self.buyer),
                    sales_credit_delta(self.seller),
                    sales_credit_delta(self.platform)
                ),
                expected_sales
            );
            receipts.push(json!({"order_id":id,"payment_method":method,"reserve_journal":order.8,
                "capture_journal":capture,"wallet_delta":{"buyer":expected.0,"seller":expected.1,"platform":expected.2},
                "sales_credit_delta":{"buyer":expected_sales.0,"seller":expected_sales.1,"platform":expected_sales.2},
                "entries":entries.into_iter().map(|(journal,bucket,owner,delta)|
                    json!({"journal_id":journal,"bucket":bucket,"account_id":owner,"delta":delta})).collect::<Vec<_>>()}));
        }
        let ledger = Ledger::from_pool(pool.clone());
        let buyer = ledger.balance(self.buyer).await.unwrap();
        let seller = ledger.balance(self.seller).await.unwrap();
        let platform = ledger.balance(self.platform).await.unwrap();
        assert_eq!((buyer.available_units, buyer.reserved_units), (800, 0));
        assert_eq!(
            (
                seller.available_units,
                seller.spendable_units,
                seller.reserved_units
            ),
            (180, 180, 0)
        );
        assert_eq!((platform.available_units, platform.reserved_units), (20, 0));
        let balances: Vec<(i64, String, i64)> = sqlx::query_as(
            "SELECT a.owner_account_id,a.bucket,b.balance_units FROM core_billing.ledger_accounts a JOIN core_billing.balance_state b ON b.ledger_account_id=a.id WHERE a.owner_account_id IN($1,$2,$3) AND a.bucket IN('wallet','sales_credit','reserved','sales_reserved') ORDER BY a.owner_account_id,a.bucket",
        )
        .bind(self.buyer)
        .bind(self.seller)
        .bind(self.platform)
        .fetch_all(pool)
        .await
        .unwrap();
        assert_eq!(balances.len(), 12);
        let bucket_balance = |account, bucket: &str| {
            balances
                .iter()
                .find(|row| row.0 == account && row.1 == bucket)
                .expect("wallet and sales buckets must exist")
                .2
        };
        let wallet_after = (
            bucket_balance(self.buyer, "wallet"),
            bucket_balance(self.seller, "wallet"),
            bucket_balance(self.platform, "wallet"),
        );
        let sales_credit_after = (
            bucket_balance(self.buyer, "sales_credit"),
            bucket_balance(self.seller, "sales_credit"),
            bucket_balance(self.platform, "sales_credit"),
        );
        assert_eq!(wallet_after, (800, 0, 10));
        assert_eq!(sales_credit_after, (0, 180, 10));
        for account in [self.buyer, self.seller, self.platform] {
            assert_eq!(bucket_balance(account, "reserved"), 0);
            assert_eq!(bucket_balance(account, "sales_reserved"), 0);
        }
        let reserved_after: i64 = balances
            .iter()
            .filter(|row| row.1 == "reserved" || row.1 == "sales_reserved")
            .map(|row| row.2)
            .sum();
        assert_eq!(reserved_after, 0);
        let posts: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM core_billing.ledger_journals WHERE scope='core-gitstore'",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        assert_eq!(posts, 4);
        let bases: Vec<(String, i64, String)> = sqlx::query_as(
            "SELECT order_id,charged_minor,currency FROM core_gitstore.payment_bases",
        )
        .fetch_all(pool)
        .await
        .unwrap();
        assert_eq!(bases, vec![(external_order.to_owned(), 20, "CNY".into())]);
        let topups: i64 = sqlx::query_scalar("SELECT count(*) FROM core_payments.intents")
            .fetch_one(pool)
            .await
            .unwrap();
        assert_eq!(topups, 0);
        json!({"balance_gross_credits":200,"balance_seller_credits":190,"fee_credits_per_order":10,
            "external_principal_minted":0,"external_fee_only":true,
            "buyer_remaining":800,"seller_spendable":180,"platform_balance":20,
            "wallet_after":{"buyer":wallet_after.0,"seller":wallet_after.1,"platform":wallet_after.2},
            "sales_credit_after":{"buyer":sales_credit_after.0,"seller":sales_credit_after.1,"platform":sales_credit_after.2},
            "reserved_after":reserved_after,"funded_orders":count,"voucher_funds_posts":voucher_posts,
            "provider_payment_bases":bases.len(),"ledger_journals":posts,"orders":receipts,
            "provider_evidence":"synthetic EPay signature in disposable browser fixture; no real provider payment"})
    }
    pub(super) async fn cleanup(self) {
        self.runtime.cleanup().await;
    }
}
