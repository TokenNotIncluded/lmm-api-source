//! Public offline Core92 -> Core93 with a real funded legacy Commerce order.
use lmm_core::{
    accounts::{Account, AccountKind},
    billing::{
        Credits,
        ledger::{Action, Ledger, Outcome, Request},
    },
    commerce::{CommerceStore, CreditPrice, MoneyCommand, OrderSnapshot, Price},
    core_schema::{
        self, UpgradeDatabase, UpgradeError, UpgradeRequest, UpgradeRoles, upgrade_database,
    },
    identity::IdentityStore,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, postgres::PgPoolOptions};
#[allow(dead_code)]
#[path = "common/affinity_capacity_fixture.rs"]
mod fence;
#[path = "common/git_store_predecessor.rs"]
mod predecessor;
use predecessor::{catalog, hex};
const TARGET: &str = include_str!("../src/core_schema/upgrade/git_store_target.json");
const STORE_PREDECESSOR: &str = "b3cb9b57f2adb549db8bb3fe1eb16284630cd7d231379ad256f275edafa4709b";
fn personal(id: i64) -> Account {
    Account {
        kind: AccountKind::Personal,
        id,
    }
}
fn operation_key(command: &MoneyCommand) -> String {
    hex(Sha256::digest(
        serde_json::to_vec(&json!([
            "store-money-v1",
            command.shop_id,
            command.order_id,
            command.kind
        ]))
        .unwrap(),
    ))
}
fn command() -> MoneyCommand {
    let price = Price::Credits(CreditPrice {
        amount_credits: 80,
        unit: "credits".into(),
    });
    let mut command = MoneyCommand {
        key: String::new(),
        kind: "pay".into(),
        shop_id: "b2".repeat(32),
        order_id: "c3".repeat(32),
        buyer: personal(7),
        seller: personal(8),
        total: price.clone(),
        payment_ref: String::new(),
        settlement_ref: String::new(),
        refund: None,
        order_snapshot: OrderSnapshot {
            variant_id: "d4".repeat(32),
            quantity: 1,
            unit_price: price,
            created_by: 7,
        },
    };
    command.key = operation_key(&command);
    command
}
fn wire(command: &MoneyCommand) -> Vec<u8> {
    serde_json::to_vec(&[command]).unwrap()
}
async fn facts(pool: &PgPool) -> Value {
    sqlx::query_scalar("SELECT jsonb_build_object(
        'users',(SELECT jsonb_agg(to_jsonb(t) ORDER BY id) FROM core_identity.users t),
        'orders',(SELECT jsonb_agg(to_jsonb(t) ORDER BY id) FROM core_commerce.orders t),
        'journals',(SELECT jsonb_agg(to_jsonb(t) ORDER BY id) FROM core_billing.ledger_journals t),
        'entries',(SELECT jsonb_agg(to_jsonb(t) ORDER BY journal_id,ledger_account_id) FROM core_billing.ledger_entries t),
        'balances',(SELECT jsonb_agg(to_jsonb(t) ORDER BY ledger_account_id) FROM core_billing.balance_state t),
        'notice',(SELECT value FROM core_console.options WHERE key='Notice'))")
        .fetch_one(pool).await.unwrap()
}
#[sqlx::test(migrations = false)]
async fn offline_upgrade_preserves_funded_orders_and_replays_once(pool: PgPool) {
    upgrade(pool, false).await;
}
#[sqlx::test(migrations = false)]
async fn optional_store_upgrade_retains_old_store_trigger_and_history(pool: PgPool) {
    upgrade(pool, true).await;
}
async fn upgrade(pool: PgPool, with_store: bool) {
    let target: Value = serde_json::from_str(TARGET).unwrap();
    let (database,oid,system,version):(String,i64,String,i32)=sqlx::query_as(
        "SELECT datname::text,oid::bigint,(SELECT system_identifier::text FROM pg_control_system()),
         current_setting('server_version_num')::integer FROM pg_database WHERE datname=current_database()")
        .fetch_one(&pool).await.unwrap();
    let id = format!("{:016x}", rand::random::<u64>());
    let roles = UpgradeRoles {
        owner: format!("gs93_o_{id}"),
        installer: format!("gs93_i_{id}"),
        runtime: format!("gs93_r_{id}"),
        extensions: format!("gs93_e_{id}"),
    };
    let password = format!("synthetic-gitstore-{id}");
    let owner = fence::quote(&roles.owner);
    let installer = fence::quote(&roles.installer);
    let runtime = fence::quote(&roles.runtime);
    let extensions = fence::quote(&roles.extensions);
    let quoted_database = fence::quote(&database);
    sqlx::raw_sql(sqlx::AssertSqlSafe(
        format!(
        "CREATE ROLE {owner} NOLOGIN; CREATE ROLE {installer} LOGIN NOINHERIT PASSWORD '{password}';
         CREATE ROLE {runtime} NOLOGIN; CREATE ROLE {extensions} NOLOGIN;
         GRANT {owner} TO {installer} WITH INHERIT FALSE, SET TRUE;
         ALTER DATABASE {quoted_database} OWNER TO {owner};
         REVOKE CONNECT,CREATE,TEMP ON DATABASE {quoted_database} FROM PUBLIC;
         GRANT CONNECT ON DATABASE {quoted_database} TO {installer};
         REVOKE EXECUTE ON FUNCTION pg_catalog.pg_control_system() FROM PUBLIC;
         GRANT EXECUTE ON FUNCTION pg_catalog.pg_control_system() TO {owner};"),
    ))
    .execute(&pool)
    .await
    .unwrap();
    let options = (*pool.connect_options())
        .clone()
        .username(&roles.installer)
        .password(&password);
    let owner_options = options.clone().options([("role", roles.owner.as_str())]);
    let owned = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(owner_options.clone())
        .await
        .unwrap();
    core_schema::init(&owned).await.unwrap();
    let mut tx = owned.begin().await.unwrap();
    predecessor::restore_core92(&mut tx).await;
    if with_store {
        for ddl in [
            lmm_core::ssmcp_relay::SCHEMA,
            include_str!("../schema/ssmcp_relay_oidc_profile.sql"),
            include_str!("../schema/ssmcp_relay_store.sql"),
        ] {
            sqlx::raw_sql(ddl).execute(&mut *tx).await.unwrap();
        }
        sqlx::query("UPDATE core_oauth.contract SET catalog_fingerprint=decode('bc379a5766012ecd303b832a73035f65db0638da9275edd76ebeb0d06ec5c49c','hex') WHERE singleton")
            .execute(&mut *tx).await.unwrap();
    }
    let observed = hex(catalog(&mut tx).await);
    let previous = if with_store {
        STORE_PREDECESSOR
    } else {
        predecessor::PRE_CATALOG
    };
    assert_eq!(observed, previous);
    // Test both ordinary base receipts and a previously committed optional-store
    // receipt: each must resolve only to its measured Core93 successor.
    if with_store {
        sqlx::query("UPDATE core_meta.runtime_contract SET catalog_fingerprint=decode($1,'hex') WHERE singleton")
            .bind(previous).execute(&mut *tx).await.unwrap();
    }
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "GRANT USAGE ON SCHEMA core_identity,core_commerce,core_billing TO {runtime};
         GRANT SELECT ON core_identity.users,core_commerce.orders TO {runtime};
         GRANT UPDATE(revoked_at) ON core_identity.credentials TO {runtime};
         GRANT USAGE ON SEQUENCE core_identity.credentials_id_seq TO {runtime};
         GRANT EXECUTE ON FUNCTION core_billing.post_ledger(jsonb) TO {runtime};
         ALTER DEFAULT PRIVILEGES IN SCHEMA core_meta GRANT SELECT ON TABLES TO {extensions};
         INSERT INTO core_console.options(key,value,revision) VALUES('Notice','Keep the old store history',7);")))
        .execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    let identity = IdentityStore::from_pool(owned.clone());
    let buyer = identity.bootstrap_user(7, 1).await.unwrap().secret;
    let seller = identity.bootstrap_user(8, 1).await.unwrap().secret;
    let buyer_account = identity.authorize(&buyer).await.unwrap().owner_account_id;
    let seller_account = identity.authorize(&seller).await.unwrap().owner_account_id;
    let ledger = Ledger::from_pool(owned.clone());
    ledger.open_wallet(buyer_account).await.unwrap();
    ledger.open_wallet(seller_account).await.unwrap();
    assert!(matches!(
        ledger
            .execute(&Request {
                scope: "gitstore-upgrade-fixture".into(),
                operation_key: "funded-before-upgrade".into(),
                actor_user_id: Some(7),
                reason: "Synthetic old store balance in disposable PG".into(),
                action: Action::Credit {
                    account_id: buyer_account,
                    amount_units: Credits::try_from(500).unwrap(),
                    payment_reference: "synthetic:upgrade".into()
                }
            })
            .await
            .unwrap(),
        Outcome::Posted { .. }
    ));
    let old = command();
    if with_store {
        sqlx::query("INSERT INTO core_ssmcp_relay.store_skus(shop_id,variant_id,seller_account_id) VALUES($1,$2,$3)")
            .bind(&old.shop_id).bind(&old.order_snapshot.variant_id).bind(seller_account).execute(&owned).await.unwrap();
    }
    let payment = CommerceStore::from_pool(owned.clone())
        .execute(&buyer, &wire(&old))
        .await
        .unwrap();
    assert_eq!(payment.outcome, "succeeded");
    let baseline = facts(&owned).await;
    let old_function:(i64,Option<String>)=sqlx::query_as("SELECT proowner::bigint,proacl::text FROM pg_proc WHERE oid='core_billing.post_ledger(jsonb)'::regprocedure")
        .fetch_one(&owned).await.unwrap();
    owned.close().await;
    pool.close().await;
    let request = UpgradeRequest {
        version: 1,
        procedure: "core-git-store-v1".into(),
        upgrade_id: format!("git-store-93-{id}"),
        database: UpgradeDatabase {
            name: database.clone(),
            oid: oid.try_into().unwrap(),
            system_identifier: system,
            server_version_num: version.try_into().unwrap(),
        },
        roles,
        predecessor_manifest_sha256: predecessor::PRE_MANIFEST.into(),
        predecessor_catalog_sha256: previous.into(),
        successor_manifest_sha256: target["manifest_sha256"].as_str().unwrap().into(),
    };
    let mut url = reqwest::Url::parse(&std::env::var("DATABASE_URL").unwrap()).unwrap();
    url.set_path(&database);
    url.set_username(&request.roles.installer).unwrap();
    url.set_password(Some(&password)).unwrap();
    fence::engine_offline_boundary(&request).await;
    let failed = upgrade_database(url.as_str(), request.clone()).await;
    assert!(
        matches!(
            failed,
            Err(UpgradeError::Rejected(
                "GIT_STORE_RECEIPT_PRIVILEGES_INVALID"
            ))
        ),
        "unexpected rollback result"
    );
    let inspect = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(owner_options.clone())
        .await
        .unwrap();
    let mut c = inspect.acquire().await.unwrap();
    assert_eq!(hex(catalog(&mut c).await), previous);
    drop(c);
    assert_eq!(facts(&inspect).await, baseline);
    let absent:bool=sqlx::query_scalar("SELECT to_regnamespace('core_gitstore') IS NULL AND to_regclass('core_meta.git_store_upgrades') IS NULL")
        .fetch_one(&inspect).await.unwrap();
    assert!(absent);
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "ALTER DEFAULT PRIVILEGES IN SCHEMA core_meta REVOKE SELECT ON TABLES FROM {extensions}"
    )))
    .execute(&inspect)
    .await
    .unwrap();
    inspect.close().await;
    let mut first_receipt = None;
    for expected in ["committed", "already_committed"] {
        fence::engine_offline_boundary(&request).await;
        let report = upgrade_database(url.as_str(), request.clone())
            .await
            .unwrap();
        assert_eq!(report.status, expected);
        assert_eq!(report.components, 93);
        assert_eq!(report.predecessor_catalog_sha256, previous);
        let inspect = PgPoolOptions::new()
            .max_connections(1)
            .connect_with(owner_options.clone())
            .await
            .unwrap();
        assert_eq!(facts(&inspect).await, baseline);
        core_schema::managed_applications_ready(&inspect)
            .await
            .unwrap();
        let receipt: Value =
            sqlx::query_scalar("SELECT to_jsonb(t) FROM core_meta.git_store_upgrades t")
                .fetch_one(&inspect)
                .await
                .unwrap();
        if let Some(first) = &first_receipt {
            assert_eq!(&receipt, first);
        } else {
            first_receipt = Some(receipt);
        }
        let bounded:bool=sqlx::query_scalar(
            "SELECT has_schema_privilege($1,'core_gitstore','USAGE')
             AND has_table_privilege($1,'core_gitstore.orders','SELECT,INSERT')
             AND has_column_privilege($1,'core_gitstore.orders','state','UPDATE')
             AND NOT has_table_privilege($1,'core_gitstore.orders','DELETE,TRUNCATE,TRIGGER')
             AND NOT has_column_privilege($1,'core_gitstore.orders','command','UPDATE')
             AND NOT has_table_privilege($1,'core_meta.git_store_upgrades','SELECT,INSERT,UPDATE,DELETE')
             AND NOT has_schema_privilege($2,'core_gitstore','USAGE')")
            .bind(&request.roles.runtime).bind(&request.roles.extensions).fetch_one(&inspect).await.unwrap();
        assert!(bounded);
        let unchanged:(i64,Option<String>)=sqlx::query_as("SELECT proowner::bigint,proacl::text FROM pg_proc WHERE oid='core_billing.post_ledger(jsonb)'::regprocedure")
            .fetch_one(&inspect).await.unwrap();
        assert_eq!(unchanged, old_function);
        inspect.close().await;
    }
    let reopened = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(owner_options)
        .await
        .unwrap();
    let mut settle = old.clone();
    settle.kind = "settle".into();
    settle.key = operation_key(&settle);
    settle.payment_ref = payment.reference;
    assert_eq!(
        CommerceStore::from_pool(reopened.clone())
            .execute(&seller, &wire(&settle))
            .await
            .unwrap()
            .outcome,
        "succeeded"
    );
    let ledger = Ledger::from_pool(reopened.clone());
    assert_eq!(
        ledger.balance(buyer_account).await.unwrap().available_units,
        420
    );
    assert_eq!(
        ledger.balance(buyer_account).await.unwrap().reserved_units,
        0
    );
    assert_eq!(
        ledger
            .balance(seller_account)
            .await
            .unwrap()
            .available_units,
        80
    );
    if with_store {
        let bytes: i64 =
            sqlx::query_scalar("SELECT remaining_bytes FROM core_ssmcp_relay.paid WHERE payer=$1")
                .bind(buyer_account)
                .fetch_one(&reopened)
                .await
                .unwrap();
        assert_eq!(bytes, 1_073_741_824);
    }
    let new_orders: i64 = sqlx::query_scalar("SELECT count(*) FROM core_gitstore.orders")
        .fetch_one(&reopened)
        .await
        .unwrap();
    assert_eq!(new_orders, 0);
    assert_eq!(
        facts(&reopened).await["notice"],
        json!("Keep the old store history")
    );
    reopened.close().await;
}
