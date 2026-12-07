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
            "price_credits":200,"fee_basis_points":500,"nonce":nonce})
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
        let balance_order = proof["balance_order_id"].as_str().unwrap();
        let voucher_order = proof["voucher_order_id"].as_str().unwrap();
        assert_ne!(balance_order, voucher_order);
        let (count, voucher_posts): (i64,i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM core_gitstore.orders),(SELECT count(*) FROM core_gitstore.orders WHERE id=$1)")
            .bind(voucher_order).fetch_one(pool).await.unwrap();
        assert_eq!((count, voucher_posts), (1, 0));
        let order: (String,i64,i64,i64,i64,i64,i64,String,i64,Value,Value) = sqlx::query_as(
            "SELECT state,buyer_account_id,seller_account_id,platform_account_id,gross_credits,fee_credits,seller_credits,payment_method,reserve_journal_id,payment_receipt,settlement_receipt FROM core_gitstore.orders WHERE id=$1")
            .bind(balance_order).fetch_one(pool).await.unwrap();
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
                "balance"
            )
        );
        assert_eq!(order.9["outcome"], "succeeded");
        assert_eq!(order.10["outcome"], "succeeded");
        assert_eq!(order.9["command_hash"], order.10["command_hash"]);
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
            (190, 190, 0)
        );
        assert_eq!((platform.available_units, platform.reserved_units), (10, 0));
        let journals: Vec<(i64,String)> = sqlx::query_as("SELECT id,kind FROM core_billing.ledger_journals WHERE scope='core-gitstore' ORDER BY id")
            .fetch_all(pool).await.unwrap();
        assert_eq!(journals.len(), 2);
        assert_eq!(journals[0], (order.8, "reserve".into()));
        assert_eq!(journals[1].1, "split_commerce_capture");
        let entries: Vec<(i64,String,Option<i64>,i64)> = sqlx::query_as(
            "SELECT e.journal_id,a.bucket,a.owner_account_id,e.delta_units FROM core_billing.ledger_entries e JOIN core_billing.ledger_accounts a ON a.id=e.ledger_account_id WHERE e.journal_id IN($1,$2) ORDER BY e.journal_id,a.id")
            .bind(journals[0].0).bind(journals[1].0).fetch_all(pool).await.unwrap();
        for (id, _) in &journals {
            assert_eq!(
                entries
                    .iter()
                    .filter(|row| row.0 == *id)
                    .map(|row| row.3)
                    .sum::<i64>(),
                0
            );
        }
        let provider_facts: i64 =
            sqlx::query_scalar("SELECT count(*) FROM core_gitstore.payment_bases")
                .fetch_one(pool)
                .await
                .unwrap();
        assert_eq!(provider_facts, 0);
        json!({"gross_credits":200,"seller_credits":190,"fee_credits":10,
            "buyer_remaining":800,"seller_spendable":190,"reserved_after":0,
            "funded_orders":count,"voucher_funds_posts":voucher_posts,
            "reserve_journal":journals[0].0,"capture_journal":journals[1].0,
            "entries":entries.into_iter().map(|(journal,bucket,owner,delta)|
                json!({"journal_id":journal,"bucket":bucket,"account_id":owner,"delta":delta})).collect::<Vec<_>>()})
    }
    pub(super) async fn cleanup(self) {
        self.runtime.cleanup().await;
    }
}
