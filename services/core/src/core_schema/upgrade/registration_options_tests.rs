//! Exact Core90 predecessor, isolated owner migration and bounded runtime grants.
use super::super::payment_discounts::tests::engine_offline_boundary;
use super::*;
use crate::core_schema::{self, UpgradeDatabase, UpgradeRoles, upgrade_database};
use sqlx::{PgPool, postgres::PgPoolOptions};

#[sqlx::test(migrations = false)]
async fn registration_policy_upgrade_from_core90(pool: PgPool) {
    authorize_target().unwrap();
    let (database, oid, system, version): (String, i64, String, i32) = sqlx::query_as(
        "SELECT datname::text,oid::bigint,(SELECT system_identifier::text FROM pg_control_system()),
         current_setting('server_version_num')::integer FROM pg_database WHERE datname=current_database()",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let id = format!("{:016x}", rand::random::<u64>());
    let roles = UpgradeRoles {
        owner: format!("reg91_o_{id}"),
        installer: format!("reg91_i_{id}"),
        runtime: format!("reg91_r_{id}"),
        extensions: format!("reg91_e_{id}"),
    };
    let password = format!("synthetic-{id}");
    let installer = quote(&roles.installer);
    let owner = quote(&roles.owner);
    let runtime = quote(&roles.runtime);
    let extensions = quote(&roles.extensions);
    let quoted_database = quote(&database);
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "CREATE ROLE {owner} NOLOGIN;
         CREATE ROLE {installer} LOGIN NOINHERIT PASSWORD '{password}';
         CREATE ROLE {runtime} NOLOGIN;
         CREATE ROLE {extensions} NOLOGIN;
         GRANT {owner} TO {installer} WITH INHERIT FALSE, SET TRUE;
         ALTER DATABASE {quoted_database} OWNER TO {owner};
         REVOKE CONNECT,CREATE,TEMP ON DATABASE {quoted_database} FROM PUBLIC;
         GRANT CONNECT ON DATABASE {quoted_database} TO {installer};
         REVOKE EXECUTE ON FUNCTION pg_catalog.pg_control_system() FROM PUBLIC;
         GRANT EXECUTE ON FUNCTION pg_catalog.pg_control_system() TO {owner};"
    )))
    .execute(&pool)
    .await
    .unwrap();
    let installed = (*pool.connect_options())
        .clone()
        .username(&roles.installer)
        .password(&password);
    let owner_pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(installed.clone().options([("role", roles.owner.as_str())]))
        .await
        .unwrap();
    let mut tx = owner_pool.begin().await.unwrap();
    for (_, ddl) in &COMPONENTS[..ENGINE.predecessor_count] {
        sqlx::raw_sql(*ddl).execute(&mut *tx).await.unwrap();
    }
    for ddl in [
        core_schema::CONTRACT,
        core_schema::UPGRADE_METADATA,
        core_schema::ADDITIVE_UPGRADE_METADATA,
        core_schema::LEDGER_REVISION_METADATA,
        core_schema::CONSOLE_REVISION_METADATA,
        core_schema::OFFLINE_REVISION_METADATA,
    ] {
        sqlx::raw_sql(ddl).execute(&mut *tx).await.unwrap();
    }
    IdentityStore::record_schema_contract(&mut tx)
        .await
        .unwrap();
    crate::identity::grants::record_schema_contract(&mut tx)
        .await
        .unwrap();
    for (name, ddl) in &COMPONENTS[..ENGINE.predecessor_count] {
        sqlx::query("INSERT INTO core_meta.component_contract(name,fingerprint) VALUES($1,$2)")
            .bind(name)
            .bind(Sha256::digest(ddl.as_bytes()).to_vec())
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    let catalog = fingerprint(&definitions(&mut tx).await.unwrap());
    assert_eq!(hex(&catalog), ENGINE.predecessor_catalog);
    sqlx::query("INSERT INTO core_meta.runtime_contract(catalog_fingerprint) VALUES($1)")
        .bind(catalog)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "GRANT USAGE ON SCHEMA core_identity,core_console TO {runtime};
         GRANT SELECT ON core_console.options TO {runtime};
         GRANT EXECUTE ON FUNCTION core_console.lock_public_options() TO {runtime};
         INSERT INTO core_console.options(key,value,revision) VALUES('Notice','Keep this notice',7);"
    )))
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    owner_pool.close().await;
    pool.close().await;

    let request = UpgradeRequest {
        version: 1,
        procedure: PROCEDURE.into(),
        upgrade_id: format!("registration-91-{id}"),
        database: UpgradeDatabase {
            name: database.clone(),
            oid: oid.try_into().unwrap(),
            system_identifier: system,
            server_version_num: version.try_into().unwrap(),
        },
        roles,
        predecessor_manifest_sha256: ENGINE.predecessor_manifest.into(),
        predecessor_catalog_sha256: ENGINE.predecessor_catalog.into(),
        successor_manifest_sha256: ENGINE.target_manifest().unwrap(),
    };
    let mut url = reqwest::Url::parse(&std::env::var("DATABASE_URL").unwrap()).unwrap();
    url.set_path(&database);
    url.set_username(&request.roles.installer).unwrap();
    url.set_password(Some(&password)).unwrap();
    for expected in ["committed", "already_committed"] {
        engine_offline_boundary(&request).await;
        let report = upgrade_database(url.as_str(), request.clone())
            .await
            .unwrap();
        assert_eq!(report.status, expected);
        assert_eq!(report.components, 91);
    }
    let owner_pool = PgPoolOptions::new()
        .connect_with(installed.options([("role", request.roles.owner.as_str())]))
        .await
        .unwrap();
    let mut connection = owner_pool.acquire().await.unwrap();
    core_schema::check_component_set(&mut connection, &COMPONENTS[..91], false)
        .await
        .unwrap();
    assert_eq!(
        hex(&fingerprint(&definitions(&mut connection).await.unwrap())),
        serde_json::from_str::<serde_json::Value>(TARGET).unwrap()["catalog_sha256"]
            .as_str()
            .unwrap()
    );
    drop(connection);
    let notice: (String, i64) =
        sqlx::query_as("SELECT value,revision FROM core_console.options WHERE key='Notice'")
            .fetch_one(&owner_pool)
            .await
            .unwrap();
    assert_eq!(notice, ("Keep this notice".into(), 7));
    let bounded: bool = sqlx::query_scalar(
        "SELECT has_function_privilege($1,'core_identity.read_registration_policy()','EXECUTE')
                AND has_function_privilege($1,'core_console.write_registration_policy(jsonb)','EXECUTE')
                AND NOT has_table_privilege($1,'core_console.options','INSERT,UPDATE,DELETE')
                AND NOT has_function_privilege($2,'core_console.write_registration_policy(jsonb)','EXECUTE')
                AND NOT EXISTS(SELECT FROM pg_proc p
                  CROSS JOIN LATERAL aclexplode(coalesce(p.proacl,acldefault('f',p.proowner))) acl
                  WHERE p.oid IN ('core_identity.read_registration_policy()'::regprocedure,
                                  'core_console.write_registration_policy(jsonb)'::regprocedure)
                    AND acl.grantee=0 AND acl.privilege_type='EXECUTE')
                AND NOT has_table_privilege($1,'core_meta.registration_options_upgrades','SELECT')",
    )
    .bind(&request.roles.runtime)
    .bind(&request.roles.extensions)
    .fetch_one(&owner_pool)
    .await
    .unwrap();
    assert!(bounded);
}
