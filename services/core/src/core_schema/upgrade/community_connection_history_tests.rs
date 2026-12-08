//! Synthetic retained history is imported at its reviewed Core77 boundary,
//! then preserved through every real owner suffix to the current runtime schema.
//! This module is compiled only by provider_clients cfg(test); no production
//! historical installer or import authority is exposed.
use super::{ENGINE, PROCEDURE, prefix77};
use crate::core_schema::upgrade::payment_discounts::tests::engine_offline_boundary;
use crate::core_schema::upgrade::quote;
use crate::{
    community_read::{CommunityRead, UsersInfoRequest},
    core_schema::{self, UpgradeDatabase, UpgradeRequest, UpgradeRoles, upgrade_database},
    hex_codec,
    identity::IdentityStore,
    runtime_database::{self, RequiredCapabilities},
};
use serde_json::json;
use sqlx::{Connection, PgConnection, PgPool, Row, postgres::PgPoolOptions};
use std::{
    path::PathBuf,
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

fn evidence() -> PathBuf {
    let path = PathBuf::from(
        std::env::var("CONNECTION55_EVIDENCE").expect("private evidence directory required"),
    );
    assert!(
        path.starts_with(
            PathBuf::from(std::env::var("HOME").unwrap())
                .join(".local/state/lmm-api/connection-filter")
        )
    );
    path
}

#[sqlx::test(migrations = false)]
#[ignore = "explicit private new-PG catalog capture only"]
async fn capture_connection55(pool: PgPool) {
    use sha2::{Digest, Sha256};
    use std::io::Write;
    core_schema::init(&pool).await.unwrap();
    let catalog: String = sqlx::query_scalar(
        "SELECT encode(catalog_fingerprint,'hex') FROM core_meta.runtime_contract WHERE singleton",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let mut raw = serde_json::to_vec(&core_schema::schema_manifest()).unwrap();
    raw.push(b'\n');
    let record =
        json!({"manifest_sha256":hex_codec::encode(Sha256::digest(raw)),"catalog_sha256":catalog});
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(evidence().join("fresh-target-capture.json"))
        .unwrap();
    writeln!(file, "{}", serde_json::to_string_pretty(&record).unwrap()).unwrap();
    file.sync_all().unwrap();
}

async fn protected_state(pool: &PgPool) -> Vec<(String, String)> {
    let tables:Vec<(String,String)>=sqlx::query_as("SELECT n.nspname,c.relname FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace WHERE c.relkind='r' AND n.nspname LIKE 'core_%' AND NOT(n.nspname='core_history' AND c.relname='connection_snapshot') ORDER BY 1,2").fetch_all(pool).await.unwrap();
    let mut state = vec![];
    for (schema, table) in tables {
        let digest:String=sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT md5(coalesce(string_agg(row_to_json(t)::text,E'\\n' ORDER BY row_to_json(t)::text),'')) FROM {schema}.{table} t"))).fetch_one(pool).await.unwrap();
        state.push((format!("{schema}.{table}"), digest));
    }
    state
}

#[sqlx::test(migrations = false)]
async fn retained_snapshot_import_and_runtime_funnel(pool: PgPool) {
    let out = evidence();
    let db = pool.connect_options().get_database().unwrap().to_owned();
    assert!(db.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'));
    ENGINE.authorize_target().unwrap();
    let facts = sqlx::query("SELECT d.oid::bigint AS oid,current_setting('server_version_num')::bigint AS version,(SELECT system_identifier::text FROM pg_control_system()) AS system,session_user::text AS original FROM pg_database d WHERE datname=current_database()")
        .fetch_one(&pool).await.unwrap();
    let suffix = format!("{:016x}", rand::random::<u64>());
    let request = UpgradeRequest {
        version: 1,
        procedure: PROCEDURE.into(),
        upgrade_id: format!("connection-history-provider78-{suffix}"),
        database: UpgradeDatabase {
            name: db.clone(),
            oid: u32::try_from(facts.get::<i64, _>("oid")).unwrap(),
            system_identifier: facts.get("system"),
            server_version_num: u32::try_from(facts.get::<i64, _>("version")).unwrap(),
        },
        roles: UpgradeRoles {
            installer: format!("history78_i_{suffix}"),
            owner: format!("history78_o_{suffix}"),
            runtime: "connection_history_runtime".into(),
            extensions: format!("history78_e_{suffix}"),
        },
        predecessor_manifest_sha256: ENGINE.predecessor_manifest.into(),
        predecessor_catalog_sha256: ENGINE.predecessor_catalog.into(),
        successor_manifest_sha256: ENGINE.target_manifest().unwrap(),
    };
    let original: String = facts.get("original");
    let options = (*pool.connect_options()).clone();
    let password = format!("synthetic-{:032x}", rand::random::<u128>());
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "CREATE ROLE {owner} NOLOGIN; CREATE ROLE {installer} LOGIN NOINHERIT PASSWORD '{password}'; CREATE ROLE {runtime} NOLOGIN; CREATE ROLE {extensions} NOLOGIN; GRANT {owner} TO {installer} WITH INHERIT FALSE, SET TRUE; ALTER DATABASE {database} OWNER TO {owner}; ALTER SCHEMA public OWNER TO {owner}; REVOKE CONNECT,CREATE,TEMP ON DATABASE {database} FROM PUBLIC; GRANT CONNECT ON DATABASE {database} TO {installer}; REVOKE EXECUTE ON FUNCTION pg_catalog.pg_control_system() FROM PUBLIC; GRANT EXECUTE ON FUNCTION pg_catalog.pg_control_system() TO {owner}; ALTER DATABASE {database} SET lmm.migration_instance_nonce='{nonce}';",
        owner=quote(&request.roles.owner), installer=quote(&request.roles.installer),
        runtime=quote(&request.roles.runtime), extensions=quote(&request.roles.extensions),
        database=quote(&db), nonce="d".repeat(64))))
        .execute(&pool).await.unwrap();
    let owner_options = options
        .clone()
        .username(&request.roles.installer)
        .password(&password)
        .options([("role", request.roles.owner.as_str())]);
    let owner = PgPoolOptions::new()
        .max_connections(3)
        .connect_with(owner_options.clone())
        .await
        .unwrap();
    // Install the actual pinned predecessor. Changing a fresh78 receipt/count
    // would hide precisely the historical import contract this test exercises.
    prefix77(&owner).await;
    let identity = IdentityStore::from_pool(owner.clone());
    let registered = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
        - 2 * 86400;
    let mut times = serde_json::Map::new();
    for uid in 11..=16 {
        let session = identity.bootstrap_user(uid, 0).await.unwrap();
        let account = identity
            .authorize(&session.secret)
            .await
            .unwrap()
            .owner_account_id;
        times.insert(account.to_string(), json!(registered));
        sqlx::query("UPDATE core_identity.accounts SET created_at=to_timestamp($1) WHERE id=$2")
            .bind(registered)
            .bind(account)
            .execute(&owner)
            .await
            .unwrap();
        let request = json!({"migration_id":"synthetic-connection-opening","source_entity_key":format!("legacy.users/{}",uid+90),
    "source_archive_sha256":"a".repeat(64),"mapping_sha256":"b".repeat(64),"source_row_sha256":"c".repeat(64),
    "observed_at":registered+3600,"account_id":account,"available_units":0,"reserved_units":0,"affiliate_units":0});
        let mut tx = owner.begin().await.unwrap();
        sqlx::query("SET TRANSACTION ISOLATION LEVEL SERIALIZABLE")
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query("SET LOCAL synchronous_commit=on")
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query("SELECT core_billing.import_opening_balance($1)")
            .bind(request)
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    }
    sqlx::query("INSERT INTO core_migration.import_runs(migration_id,source_archive_sha256,mapping_sha256,manifest) VALUES('synthetic-connection-identity',repeat('a',64),repeat('b',64),$1)").bind(json!({"scope":"legacy-cutover-identity.v1","source_archive_sha256":"a".repeat(64),"registration_times":times})).execute(&owner).await.unwrap();
    for (id, uid, offset) in [
        (1001_i64, 11_i64, 100_i64),
        (1002, 12, 200),
        (1003, 14, 100),
        (1004, 14, 50),
        (1005, 15, 0),
        (1006, 15, 300),
    ] {
        let created = if id == 1005 { 0 } else { registered + offset };
        sqlx::query("INSERT INTO core_identity.credentials(id,digest,kind,user_id,user_version,owner_account_id,expires_at,revoked_at,created_at,session_started_at) OVERRIDING SYSTEM VALUE SELECT $1,decode(lpad(to_hex($1::bigint),64,'0'),'hex'),'api_key',id,auth_version,personal_account_id,now()-interval '1 day',now()-interval '1 day',to_timestamp($2),to_timestamp($2) FROM core_identity.users WHERE id=$3").bind(id).bind(created).bind(uid).execute(&owner).await.unwrap();
    }
    sqlx::query("SELECT setval(pg_get_serial_sequence('core_identity.credentials','id'),1006)")
        .execute(&owner)
        .await
        .unwrap();
    let before = protected_state(&owner).await;
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let script = source.join("services/core/tests/community_connection_history_fixture.py");
    let child_db = db.clone();
    let child_out = out.clone();
    let child_owner = request.roles.owner.clone();
    let output = tokio::task::spawn_blocking(move || {
        Command::new("python3")
            .arg(script)
            .arg(child_db)
            .arg(registered.to_string())
            .arg(child_owner)
            .env("CONNECTION55_EVIDENCE", child_out)
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    std::fs::write(out.join("import-fixture.stdout.log"), &output.stdout).unwrap();
    std::fs::write(out.join("import-fixture.stderr.log"), &output.stderr).unwrap();
    assert!(
        output.status.success(),
        "synthetic importer: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        before,
        protected_state(&owner).await,
        "historical import mutated another Core table"
    );
    let sealed_snapshot: serde_json::Value =
        sqlx::query_scalar("SELECT to_jsonb(s) FROM core_history.connection_snapshot s")
            .fetch_one(&owner)
            .await
            .unwrap();
    let predecessor_components: i64 =
        sqlx::query_scalar("SELECT count(*) FROM core_meta.component_contract")
            .fetch_one(&owner)
            .await
            .unwrap();
    assert_eq!(predecessor_components, 77);
    let mut upgrade_url = reqwest::Url::parse(&std::env::var("DATABASE_URL").unwrap()).unwrap();
    upgrade_url.set_path(&format!("/{db}"));
    upgrade_url.set_username(&request.roles.installer).unwrap();
    upgrade_url.set_password(Some(&password)).unwrap();
    owner.close().await;
    pool.close().await;
    // Observe the target from the separate control database, then call the
    // shipped upgrade API with the installer/owner/runtime/extensions boundary.
    engine_offline_boundary(&request).await;
    let upgraded = upgrade_database(upgrade_url.as_str(), request.clone())
        .await
        .unwrap();
    assert_eq!(upgraded.status, "committed");
    assert_eq!(upgraded.components, 78);
    // The historical importer stays pinned to 77. A current runtime cannot
    // validate a 78 database, so exercise each shipped exact successor in order.
    // This deliberately fails if a later component is added without its real
    // public upgrade here; it never relabels a partial schema as current.
    let stages = [
        (
            crate::core_schema::upgrade::subscription_reset::PROCEDURE,
            include_str!("subscription_reset_target.json"),
        ),
        (
            crate::core_schema::upgrade::legacy_gift::PROCEDURE,
            include_str!("legacy_gift_target.json"),
        ),
        (
            crate::core_schema::upgrade::legacy_discount_packet::PROCEDURE,
            include_str!("legacy_discount_packet_target.json"),
        ),
        (
            crate::core_schema::upgrade::assistant_service_funding::PROCEDURE,
            include_str!("assistant_service_funding_target.json"),
        ),
        (
            crate::core_schema::upgrade::assistant_agent_gift::PROCEDURE,
            include_str!("assistant_agent_gift_target.json"),
        ),
        (
            crate::core_schema::upgrade::current_connection_history::PROCEDURE,
            include_str!("current_connection_history_target.json"),
        ),
        (
            crate::core_schema::upgrade::assistant_confirmed_actions::PROCEDURE,
            include_str!("assistant_confirmed_actions_target.json"),
        ),
        (
            crate::core_schema::upgrade::legacy_affiliate_aliases::PROCEDURE,
            include_str!("legacy_affiliate_aliases_target.json"),
        ),
        (
            crate::core_schema::upgrade::assistant_invitation_confirmation::PROCEDURE,
            include_str!("assistant_invitation_confirmation_target.json"),
        ),
        (
            crate::core_schema::upgrade::assistant_weekly_discounts::PROCEDURE,
            include_str!("assistant_weekly_discounts_target.json"),
        ),
        (
            crate::core_schema::upgrade::route_runtime::PROCEDURE,
            include_str!("route_runtime_target.json"),
        ),
        (
            crate::core_schema::upgrade::oauth_client_registry::PROCEDURE,
            include_str!("oauth_client_registry_target.json"),
        ),
        (
            crate::core_schema::upgrade::registration_options::PROCEDURE,
            include_str!("registration_options_target.json"),
        ),
        (
            crate::core_schema::upgrade::route_affinity_capacity::PROCEDURE,
            include_str!("route_affinity_capacity_target.json"),
        ),
        (
            crate::core_schema::upgrade::git_store::PROCEDURE,
            include_str!("git_store_target.json"),
        ),
        (
            crate::core_schema::upgrade::git_store_sales_credit::PROCEDURE,
            include_str!("git_store_sales_credit_target.json"),
        ),
    ];
    assert_eq!(core_schema::component_count(), 78 + stages.len());
    let replay = upgrade_database(upgrade_url.as_str(), request.clone())
        .await
        .unwrap();
    assert_eq!(replay.status, "already_committed");
    assert_eq!(
        replay.successor_catalog_sha256,
        upgraded.successor_catalog_sha256
    );
    let mut predecessor_manifest = request.successor_manifest_sha256.clone();
    let mut predecessor_catalog = upgraded.successor_catalog_sha256;
    let mut reports = vec![];
    for (index, (procedure, target_json)) in stages.into_iter().enumerate() {
        let target: serde_json::Value = serde_json::from_str(target_json).unwrap();
        let successor = 79 + index;
        let stage = UpgradeRequest {
            procedure: procedure.into(),
            upgrade_id: format!("connection-history-forward-{successor}-{suffix}"),
            predecessor_manifest_sha256: predecessor_manifest,
            predecessor_catalog_sha256: predecessor_catalog,
            successor_manifest_sha256: target["manifest_sha256"].as_str().unwrap().to_owned(),
            ..request.clone()
        };
        engine_offline_boundary(&stage).await;
        let report = upgrade_database(upgrade_url.as_str(), stage.clone())
            .await
            .unwrap();
        assert_eq!(report.status, "committed");
        assert_eq!(report.components, successor);
        assert_eq!(
            report.successor_catalog_sha256,
            target["catalog_sha256"].as_str().unwrap()
        );
        let replay = upgrade_database(upgrade_url.as_str(), stage.clone())
            .await
            .unwrap();
        assert_eq!(replay.status, "already_committed");
        assert_eq!(replay.request_sha256, report.request_sha256);
        assert_eq!(
            replay.successor_catalog_sha256,
            report.successor_catalog_sha256
        );
        predecessor_manifest = stage.successor_manifest_sha256;
        predecessor_catalog = report.successor_catalog_sha256.clone();
        reports.push(report);
    }
    std::fs::write(
        out.join("forward-upgrades.json"),
        serde_json::to_vec_pretty(&reports).unwrap(),
    )
    .unwrap();
    let owner = PgPoolOptions::new()
        .max_connections(3)
        .connect_with(owner_options)
        .await
        .unwrap();
    core_schema::check(&owner).await.unwrap();
    let retained_snapshot: serde_json::Value =
        sqlx::query_scalar("SELECT to_jsonb(s) FROM core_history.connection_snapshot s")
            .fetch_one(&owner)
            .await
            .unwrap();
    assert_eq!(
        sealed_snapshot, retained_snapshot,
        "owner77->current must retain the exact historical snapshot and its predecessor binding"
    );
    // Upgrade metadata/OAuth contracts legitimately advance. Runtime purity is
    // measured against the actual successor, keeping every original read test.
    let before = protected_state(&owner).await;
    let mut admin = PgConnection::connect_with(&options).await.unwrap();
    sqlx::query(
        "ALTER ROLE connection_history_runtime LOGIN PASSWORD 'synthetic-history-runtime-only'",
    )
    .execute(&mut admin)
    .await
    .unwrap();
    admin.close().await.unwrap();
    let grant = Command::new("psql")
        .arg("-v")
        .arg(format!("owner_role={}", request.roles.owner))
        .args([
            "-X",
            "-q",
            "-v",
            "ON_ERROR_STOP=1",
            "-v",
            "runtime_role=connection_history_runtime",
            "-v",
            "enable_community=true",
            "-f",
        ])
        .arg(source.join("deployment/postgres/grant-core-runtime.sql"))
        .env("PGDATABASE", &db)
        .output()
        .unwrap();
    std::fs::write(out.join("runtime-grant.stderr.log"), &grant.stderr).unwrap();
    assert!(
        grant.status.success(),
        "runtime grant: {}",
        String::from_utf8_lossy(&grant.stderr)
    );
    let opts = options
        .clone()
        .username("connection_history_runtime")
        .password("synthetic-history-runtime-only");
    let runtime = PgPoolOptions::new()
        .max_connections(3)
        .connect_with(opts)
        .await
        .unwrap();
    let role: String = sqlx::query_scalar("SELECT current_user")
        .fetch_one(&runtime)
        .await
        .unwrap();
    assert_eq!(role, "connection_history_runtime");
    core_schema::check(&runtime).await.unwrap();
    runtime_database::check(
        &runtime,
        RequiredCapabilities {
            community: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert!(
        sqlx::query("DELETE FROM core_history.connection_snapshot")
            .execute(&runtime)
            .await
            .is_err()
    );
    for operation in [
        "INSERT INTO core_history.connection_snapshot DEFAULT VALUES",
        "UPDATE core_history.connection_snapshot SET target_nonce=repeat('e',64)",
        "DELETE FROM core_history.connection_snapshot",
        "TRUNCATE core_history.connection_snapshot",
        "SELECT document_utf8 FROM core_history.connection_snapshot",
    ] {
        let error = sqlx::query(operation).execute(&runtime).await.unwrap_err();
        assert_eq!(
            error.as_database_error().and_then(|e| e.code()).as_deref(),
            Some("42501")
        );
    }
    // Community-only provisioning must satisfy the display-rate startup probe
    // without granting console writes or private option revision reads.
    CommunityRead::new(runtime.clone()).await.unwrap();
    for operation in [
        "SELECT revision FROM core_console.options",
        "UPDATE core_console.options SET value=value WHERE FALSE",
    ] {
        let error = sqlx::query(operation).execute(&runtime).await.unwrap_err();
        assert_eq!(
            error.as_database_error().and_then(|e| e.code()).as_deref(),
            Some("42501")
        );
    }
    for (scope, revoke, grant) in [
        (
            "schema",
            "REVOKE USAGE ON SCHEMA core_console FROM connection_history_runtime",
            "GRANT USAGE ON SCHEMA core_console TO connection_history_runtime",
        ),
        (
            "key",
            "REVOKE SELECT(key) ON core_console.options FROM connection_history_runtime",
            "GRANT SELECT(key) ON core_console.options TO connection_history_runtime",
        ),
        (
            "value",
            "REVOKE SELECT(value) ON core_console.options FROM connection_history_runtime",
            "GRANT SELECT(value) ON core_console.options TO connection_history_runtime",
        ),
    ] {
        sqlx::query(revoke).execute(&owner).await.unwrap();
        assert_eq!(
            runtime_database::check(
                &runtime,
                RequiredCapabilities {
                    community: true,
                    ..Default::default()
                }
            )
            .await,
            Err(runtime_database::RuntimeDatabaseError::MissingPrivileges),
            "missing display-rate {scope} privilege must block community startup"
        );
        assert!(matches!(
            CommunityRead::new(runtime.clone()).await,
            Err(crate::community_read::Error::Unavailable)
        ));
        sqlx::query(grant).execute(&owner).await.unwrap();
    }
    for column in [
        "document",
        "mapping",
        "native_credential_floor",
        "snapshot_observed_at",
        "target_database",
        "target_database_oid",
        "target_nonce",
    ] {
        sqlx::query(sqlx::AssertSqlSafe(format!("REVOKE SELECT({column}) ON core_history.connection_snapshot FROM connection_history_runtime"))).execute(&owner).await.unwrap();
        assert_eq!(
            runtime_database::check(
                &runtime,
                RequiredCapabilities {
                    community: true,
                    ..Default::default()
                }
            )
            .await,
            Err(runtime_database::RuntimeDatabaseError::MissingPrivileges),
            "missing SELECT({column}) must block community startup"
        );
        let missing = CommunityRead::new(runtime.clone()).await.unwrap();
        assert!(
            missing
                .connection_milestones(&UsersInfoRequest { user_ids: vec![11] })
                .await
                .is_err()
        );
        sqlx::query(sqlx::AssertSqlSafe(format!("GRANT SELECT({column}) ON core_history.connection_snapshot TO connection_history_runtime"))).execute(&owner).await.unwrap();
    }
    // Reset optional grants with the shipped script, preserving baseline history.
    let revoke = Command::new("psql")
        .arg("-v")
        .arg(format!("owner_role={}", request.roles.owner))
        .args([
            "-X",
            "-q",
            "-v",
            "ON_ERROR_STOP=1",
            "-v",
            "runtime_role=connection_history_runtime",
            "-v",
            "confirm_revoke=true",
            "-f",
        ])
        .arg(source.join("deployment/postgres/revoke-core-runtime.sql"))
        .env("PGDATABASE", &db)
        .output()
        .unwrap();
    std::fs::write(out.join("runtime-revoke.stderr.log"), &revoke.stderr).unwrap();
    assert!(
        revoke.status.success(),
        "runtime revoke: {}",
        String::from_utf8_lossy(&revoke.stderr)
    );
    let snapshot_readable: bool = sqlx::query_scalar(
        "SELECT has_any_column_privilege('core_history.connection_snapshot','SELECT')",
    )
    .fetch_one(&runtime)
    .await
    .unwrap();
    assert!(
        !snapshot_readable,
        "optional reset left snapshot column grants"
    );
    for table in [
        "current_connection_snapshot",
        "current_connection_credential_map",
    ] {
        let readable: bool =
            sqlx::query_scalar("SELECT has_any_column_privilege($1,'core_history.'||$2,'SELECT')")
                .bind(&request.roles.runtime)
                .bind(table)
                .fetch_one(&owner)
                .await
                .unwrap();
        assert!(
            !readable,
            "optional reset left current-history reads: {table}"
        );
    }
    let display_options_readable: bool =
        sqlx::query_scalar("SELECT has_any_column_privilege('connection_history_runtime','core_console.options','SELECT')")
            .fetch_one(&owner)
            .await
            .unwrap();
    assert!(
        !display_options_readable,
        "optional reset left display-rate option column grants"
    );
    let baseline_readable: bool = sqlx::query_scalar(
        "SELECT has_schema_privilege('core_history','USAGE') AND has_table_privilege('core_history.sources','SELECT')",
    ).fetch_one(&runtime).await.unwrap();
    assert!(
        baseline_readable,
        "optional reset removed baseline history reads"
    );
    assert_eq!(
        runtime_database::check(
            &runtime,
            RequiredCapabilities {
                community: true,
                ..Default::default()
            }
        )
        .await,
        Err(runtime_database::RuntimeDatabaseError::MissingPrivileges)
    );
    let regrant = Command::new("psql")
        .arg("-v")
        .arg(format!("owner_role={}", request.roles.owner))
        .args([
            "-X",
            "-q",
            "-v",
            "ON_ERROR_STOP=1",
            "-v",
            "runtime_role=connection_history_runtime",
            "-v",
            "enable_community=true",
            "-f",
        ])
        .arg(source.join("deployment/postgres/grant-core-runtime.sql"))
        .env("PGDATABASE", &db)
        .output()
        .unwrap();
    std::fs::write(out.join("runtime-regrant.stderr.log"), &regrant.stderr).unwrap();
    assert!(
        regrant.status.success(),
        "runtime regrant: {}",
        String::from_utf8_lossy(&regrant.stderr)
    );
    runtime_database::check(
        &runtime,
        RequiredCapabilities {
            community: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let read = CommunityRead::new(runtime.clone()).await.unwrap();
    let facts = read
        .connection_milestones(&UsersInfoRequest {
            user_ids: (11..=16).collect(),
        })
        .await
        .unwrap();
    std::fs::write(
        out.join("runtime-facts.json"),
        serde_json::to_vec_pretty(&facts).unwrap(),
    )
    .unwrap();
    assert_eq!(facts.users.len(), 6);
    assert_eq!(facts.users[0].api_key_created_at, Some(registered + 100));
    assert_eq!(facts.users[1].oauth_authorized_at, Some(registered + 150));
    assert_eq!(
        facts.users[1].api_key_created_at, None,
        "managed imported token classified as ordinary API key"
    );
    assert_eq!(facts.users[3].oauth_authorized_at, Some(registered + 50));
    assert!(
        facts.users[..4]
            .iter()
            .all(|f| f.history_complete && f.history_source == "retained_snapshot_and_native")
    );
    assert!(!facts.users[4].history_complete && !facts.users[5].history_complete);
    assert_eq!(
        facts.users[4].history_source,
        "retained_snapshot_and_native"
    );
    assert_eq!(facts.users[5].history_source, "incomplete_legacy");
    assert_eq!(
        facts.users[0].application_submitted_at,
        Some(registered + 10)
    );
    assert_eq!(facts.users[0].access_approved_at, Some(registered + 20));
    assert!(
        facts.users[1].approval_history_complete && facts.users[1].access_approved_at.is_none()
    );
    assert!(
        !facts.users[4].application_history_complete && !facts.users[4].approval_history_complete
    );
    assert!(
        read.connection_milestones(&UsersInfoRequest {
            user_ids: vec![11; 101]
        })
        .await
        .is_err()
    );
    let isolated = read
        .connection_milestones(&UsersInfoRequest {
            user_ids: vec![12, 999],
        })
        .await
        .unwrap();
    assert_eq!(isolated.users.len(), 1);
    assert_eq!(isolated.users[0].user_id, 12);
    let socket = out.join("core.sock");
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    let router = crate::community_read::http::router(
        read.clone(),
        b"synthetic-community-purpose-token-20261104",
    )
    .unwrap();
    let server = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    let child_source = source.clone();
    let output = tokio::task::spawn_blocking(move || {
        Command::new("go")
            .args([
                "test",
                "./internal/modules/acquisition",
                "-run",
                "^TestConnectionHistoryFunnelLive$",
                "-v",
                "-count=1",
            ])
            .current_dir(child_source.join("services/extensions"))
            .env("LMM_TEST_CONNECTION_HISTORY_SOCKET", socket)
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    server.abort();
    let _ = server.await;
    std::fs::write(out.join("go-history.stdout.log"), &output.stdout).unwrap();
    std::fs::write(out.join("go-history.stderr.log"), &output.stderr).unwrap();
    assert!(
        output.status.success(),
        "Go historical funnel: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .contains("--- PASS: TestConnectionHistoryFunnelLive")
    );
    assert_eq!(
        before,
        protected_state(&owner).await,
        "historical read mutated another Core table"
    );
    // A genuine later native key is retained in addition to the sealed source.
    sqlx::query("INSERT INTO core_identity.credentials(digest,kind,user_id,user_version,owner_account_id,expires_at) SELECT decode(repeat('ef',32),'hex'),'api_key',id,auth_version,personal_account_id,now()+interval '1 day' FROM core_identity.users WHERE id=13").execute(&owner).await.unwrap();
    let later = read
        .connection_milestones(&UsersInfoRequest { user_ids: vec![13] })
        .await
        .unwrap();
    assert!(
        later.users[0]
            .api_key_created_at
            .is_some_and(|at| at > registered + 3600)
    );
    assert!(later.users[0].history_complete);
    let immutable = sqlx::query(
        "UPDATE core_history.connection_snapshot SET source_archive_sha256=repeat('f',64)",
    )
    .execute(&owner)
    .await;
    assert!(immutable.is_err());

    runtime.close().await;
    owner.close().await;
    let mut admin = PgConnection::connect_with(&options).await.unwrap();
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "REASSIGN OWNED BY {owner} TO {original}; DROP OWNED BY {installer},{owner},{runtime},{extensions} CASCADE; ALTER DATABASE {database} OWNER TO {original}; DROP ROLE {installer},{owner},{runtime},{extensions};",
        owner=quote(&request.roles.owner), original=quote(&original),
        installer=quote(&request.roles.installer), runtime=quote(&request.roles.runtime),
        extensions=quote(&request.roles.extensions), database=quote(&db))))
        .execute(&mut admin).await.unwrap();
    admin.close().await.unwrap();
}
