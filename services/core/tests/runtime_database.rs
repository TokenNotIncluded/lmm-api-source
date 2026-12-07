use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use lmm_core::{
    core_schema,
    identity::IdentityStore,
    legacy_auth::{self, LegacyAuthConfig},
    runtime_database::{self, RequiredCapabilities, RuntimeDatabaseError as Error},
};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

#[path = "common/runtime.rs"]
mod runtime;

#[sqlx::test(migrations = false)]
async fn legacy_discount_guard_preserves_optional_namespace_and_rejects_latent_writes(
    pool: PgPool,
) {
    core_schema::init(&pool).await.unwrap();
    let role = runtime::RuntimeRole::create(&pool).await;
    role.optional("core_events").await;
    let required = RequiredCapabilities {
        events: true,
        ..RequiredCapabilities::default()
    };
    let usage: bool = sqlx::query_scalar("SELECT has_schema_privilege('core_payments','USAGE')")
        .fetch_one(&role.pool)
        .await
        .unwrap();
    assert!(
        !usage,
        "the identity/events-only runtime must have no payments namespace access"
    );
    runtime_database::check(&role.pool, required).await.unwrap();
    for table in [
        "legacy_discount_bases",
        "legacy_discount_holds",
        "legacy_discount_owners",
        "legacy_discount_hold_state",
        "discount_code_usage",
    ] {
        for permission in ["UPDATE", "UPDATE(code_id)"] {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "GRANT {permission} ON core_payments.{table} TO {}",
                role.name
            )))
            .execute(&pool)
            .await
            .unwrap();
            // An absent schema grant must not hide an unsafe table/column grant.
            assert_eq!(
                runtime_database::check(&role.pool, required).await,
                Err(Error::UnsafePrivileges),
                "latent privilege accepted: {permission} ON {table}"
            );
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "REVOKE {permission} ON core_payments.{table} FROM {}",
                role.name
            )))
            .execute(&pool)
            .await
            .unwrap();
            runtime_database::check(&role.pool, required).await.unwrap();
        }
    }
    // Enabling payments requires real namespace and relation permissions; the
    // checker must report missing privileges without repairing any grants.
    assert_eq!(
        runtime_database::check(
            &role.pool,
            RequiredCapabilities {
                payments: true,
                events: true,
                ..RequiredCapabilities::default()
            }
        )
        .await,
        Err(Error::MissingPrivileges)
    );
    let usage: bool = sqlx::query_scalar("SELECT has_schema_privilege('core_payments','USAGE')")
        .fetch_one(&role.pool)
        .await
        .unwrap();
    assert!(!usage);
    role.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn payment_events_runtime_keeps_legacy_authority_read_only(pool: PgPool) {
    core_schema::init(&pool).await.unwrap();
    let role = runtime::RuntimeRole::create(&pool).await;
    role.optional("core_payments").await;
    role.optional("core_events").await;
    let required = RequiredCapabilities {
        payments: true,
        events: true,
        ..RequiredCapabilities::default()
    };
    // These are the unmodified production payment grants used by the separate
    // Core/Go live-process fixture. No grant is added to make startup succeed.
    let missing: Vec<String> = sqlx::query_scalar(
        "SELECT c.relname FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace
         WHERE n.nspname='core_payments' AND c.relkind IN ('r','p')
           AND c.relname<>'legacy_bases' AND NOT has_table_privilege(c.oid,'INSERT')
         ORDER BY c.relname",
    )
    .fetch_all(&role.pool)
    .await
    .unwrap();
    assert_eq!(missing, ["legacy_discount_bases", "legacy_discount_holds"]);
    runtime_database::check(&role.pool, required).await.unwrap();
    for (table, column) in [
        ("legacy_bases", "id"),
        ("legacy_discount_bases", "code_id"),
        ("legacy_discount_holds", "code_id"),
    ] {
        let privileges: (bool, bool, bool) = sqlx::query_as(
            "SELECT has_table_privilege('core_payments.'||$1,'SELECT'),
                has_table_privilege('core_payments.'||$1,'INSERT'),
                has_any_column_privilege('core_payments.'||$1,'INSERT')",
        )
        .bind(table)
        .fetch_one(&role.pool)
        .await
        .unwrap();
        assert_eq!(privileges, (true, false, false));
        for permission in ["INSERT".to_owned(), format!("INSERT({column})")] {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "GRANT {permission} ON core_payments.{table} TO {}",
                role.name
            )))
            .execute(&pool)
            .await
            .unwrap();
            assert_eq!(
                runtime_database::check(&role.pool, required).await,
                Err(Error::UnsafePrivileges),
                "owner-only legacy input gained {permission}: {table}"
            );
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "REVOKE {permission} ON core_payments.{table} FROM {}",
                role.name
            )))
            .execute(&pool)
            .await
            .unwrap();
            runtime_database::check(&role.pool, required).await.unwrap();
        }
        // Read access remains required even though INSERT is correctly absent.
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "REVOKE SELECT ON core_payments.{table} FROM {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(
            runtime_database::check(&role.pool, required).await,
            Err(Error::MissingPrivileges)
        );
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "GRANT SELECT ON core_payments.{table} TO {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
        runtime_database::check(&role.pool, required).await.unwrap();
    }
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "REVOKE INSERT ON core_payments.intents FROM {}",
        role.name
    )))
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(
        runtime_database::check(&role.pool, required).await,
        Err(Error::MissingPrivileges),
        "ordinary payment writes must remain required"
    );
    role.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn identity_usage_reads_require_complete_evidence_without_charging_writes(pool: PgPool) {
    core_schema::init(&pool).await.unwrap();
    let role = runtime::RuntimeRole::create(&pool).await;
    let required = RequiredCapabilities::default();
    runtime_database::check(&role.pool, required).await.unwrap();
    for table in ["requests", "usage_events", "ledger_commands", "refunds"] {
        let writable: bool = sqlx::query_scalar(
            "SELECT has_table_privilege('core_charging.' || $1, 'INSERT,UPDATE,DELETE') OR has_any_column_privilege('core_charging.' || $1, 'INSERT,UPDATE')",
        ).bind(table).fetch_one(&role.pool).await.unwrap();
        assert!(
            !writable,
            "usage reader gained charging write authority on {table}"
        );
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "REVOKE SELECT ON core_charging.{table} FROM {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(
            runtime_database::check(&role.pool, required).await,
            Err(Error::MissingPrivileges),
            "startup accepted missing usage evidence {table}"
        );
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "GRANT SELECT ON core_charging.{table} TO {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
        runtime_database::check(&role.pool, required).await.unwrap();
    }
    role.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn community_reads_require_charging_and_payment_evidence_grants(pool: PgPool) {
    core_schema::init(&pool).await.unwrap();
    let role = runtime::RuntimeRole::create(&pool).await;
    let required = RequiredCapabilities {
        community: true,
        ..RequiredCapabilities::default()
    };
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "GRANT USAGE ON SCHEMA core_charging,core_payments,core_migration TO {0}; GRANT SELECT ON core_charging.requests, core_payments.intents, core_payments.receipts, core_payments.accepted_proofs, core_payments.provider_events, core_payments.provider_refunds TO {0}; GRANT SELECT(source_archive_sha256,manifest) ON core_migration.import_runs TO {0}; GRANT USAGE ON SCHEMA core_oauth,core_market_oauth TO {0}; GRANT SELECT(user_id,created_at,issuance_kind) ON core_oauth.families TO {0}; GRANT SELECT(user_id,created_at) ON core_market_oauth.families TO {0}",
        role.name
    )))
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "GRANT SELECT(document,mapping,native_credential_floor,snapshot_observed_at,target_database,target_database_oid,target_nonce) ON core_history.connection_snapshot TO {}",
        role.name
    )))
    .execute(&pool)
    .await
    .unwrap();
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "GRANT USAGE ON SCHEMA core_console TO {0}; GRANT SELECT(key,value) ON core_console.options TO {0}",
        role.name
    )))
    .execute(&pool)
    .await
    .unwrap();
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "GRANT SELECT(document,mapping,snapshot_observed_at,target_database,target_database_oid,target_nonce) ON core_history.current_connection_snapshot TO {role}; GRANT SELECT(target_credential_id) ON core_history.current_connection_credential_map TO {role}",
        role=role.name
    ))).execute(&pool).await.unwrap();
    runtime_database::check(&role.pool, required).await.unwrap();
    for table in [
        "core_charging.requests",
        "core_payments.intents",
        "core_payments.receipts",
        "core_payments.accepted_proofs",
        "core_payments.provider_events",
        "core_payments.provider_refunds",
    ] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "REVOKE SELECT ON {table} FROM {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(
            runtime_database::check(&role.pool, required).await,
            Err(Error::MissingPrivileges)
        );
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "GRANT SELECT ON {table} TO {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
    }
    for column in ["source_archive_sha256", "manifest"] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "REVOKE SELECT({column}) ON core_migration.import_runs FROM {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(
            runtime_database::check(&role.pool, required).await,
            Err(Error::MissingPrivileges)
        );
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "GRANT SELECT({column}) ON core_migration.import_runs TO {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
    }
    let reader = lmm_core::community_read::CommunityRead::new(role.pool.clone())
        .await
        .unwrap();
    let facts = reader
        .connection_milestones(&lmm_core::community_read::UsersInfoRequest {
            user_ids: vec![404],
        })
        .await
        .unwrap();
    assert!(facts.users.is_empty());
    for (relation, column) in [
        ("core_oauth.families", "user_id"),
        ("core_oauth.families", "created_at"),
        ("core_oauth.families", "issuance_kind"),
        ("core_market_oauth.families", "user_id"),
        ("core_market_oauth.families", "created_at"),
    ] {
        assert!(
            !sqlx::query_scalar::<_, bool>(sqlx::AssertSqlSafe(format!(
                "SELECT has_table_privilege('{}','INSERT,UPDATE,DELETE')",
                relation
            )))
            .fetch_one(&role.pool)
            .await
            .unwrap()
        );
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "REVOKE SELECT({column}) ON {relation} FROM {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(
            runtime_database::check(&role.pool, required).await,
            Err(Error::MissingPrivileges)
        );
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "GRANT SELECT({column}) ON {relation} TO {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
    }

    // The current reader needs these exact columns; startup does not repair ACLs.
    for (relation, column) in [
        ("core_history.current_connection_snapshot", "document"),
        ("core_history.current_connection_snapshot", "mapping"),
        (
            "core_history.current_connection_snapshot",
            "snapshot_observed_at",
        ),
        (
            "core_history.current_connection_snapshot",
            "target_database",
        ),
        (
            "core_history.current_connection_snapshot",
            "target_database_oid",
        ),
        ("core_history.current_connection_snapshot", "target_nonce"),
        (
            "core_history.current_connection_credential_map",
            "target_credential_id",
        ),
    ] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "REVOKE SELECT({column}) ON {relation} FROM {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(
            runtime_database::check(&role.pool, required).await,
            Err(Error::MissingPrivileges)
        );
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "GRANT SELECT({column}) ON {relation} TO {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
        runtime_database::check(&role.pool, required).await.unwrap();
    }
    // Owner import material and immutable upgrade receipts never become runtime reads.
    for (relation, permission) in [
        (
            "core_history.current_connection_snapshot",
            "SELECT(metadata)",
        ),
        (
            "core_history.current_connection_snapshot",
            "SELECT(native_credential_floor)",
        ),
        (
            "core_history.current_connection_credential_map",
            "SELECT(source_key_id)",
        ),
        ("core_meta.assistant_agent_gift_upgrades", "SELECT"),
        ("core_meta.current_connection_history_upgrades", "SELECT"),
    ] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "GRANT {permission} ON {relation} TO {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(
            runtime_database::check(&role.pool, required).await,
            Err(Error::UnsafePrivileges)
        );
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "REVOKE {permission} ON {relation} FROM {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
        runtime_database::check(&role.pool, required).await.unwrap();
    }
    drop(reader);
    role.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn historical_reads_need_exact_readonly_runtime_authority(pool: PgPool) {
    core_schema::init(&pool).await.unwrap();
    let role = runtime::RuntimeRole::create(&pool).await;
    runtime_database::check(&role.pool, RequiredCapabilities::default())
        .await
        .unwrap();
    for table in [
        "sources",
        "log_records",
        "quota_aggregates",
        "legacy_passkey_handles",
    ] {
        let count: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT count(*) FROM core_history.{table}"
        )))
        .fetch_one(&role.pool)
        .await
        .unwrap();
        assert_eq!(count, 0);
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "REVOKE SELECT ON core_history.{table} FROM {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(
            runtime_database::check(&role.pool, RequiredCapabilities::default()).await,
            Err(Error::MissingPrivileges)
        );
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "GRANT SELECT ON core_history.{table} TO {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
    }
    for (grant, revoke) in [
        (
            "GRANT UPDATE(source_namespace) ON core_history.sources",
            "REVOKE UPDATE(source_namespace) ON core_history.sources",
        ),
        (
            "GRANT INSERT(request_id) ON core_history.log_records",
            "REVOKE INSERT(request_id) ON core_history.log_records",
        ),
        (
            "GRANT DELETE ON core_history.log_records",
            "REVOKE DELETE ON core_history.log_records",
        ),
        (
            "GRANT USAGE ON SEQUENCE core_history.sources_source_id_seq",
            "REVOKE USAGE ON SEQUENCE core_history.sources_source_id_seq",
        ),
    ] {
        sqlx::query(sqlx::AssertSqlSafe(format!("{grant} TO {}", role.name)))
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(
            runtime_database::check(&role.pool, RequiredCapabilities::default()).await,
            Err(Error::UnsafePrivileges),
            "{grant}"
        );
        sqlx::query(sqlx::AssertSqlSafe(format!("{revoke} FROM {}", role.name)))
            .execute(&pool)
            .await
            .unwrap();
        runtime_database::check(&role.pool, RequiredCapabilities::default())
            .await
            .unwrap();
    }
    for sql in [
        "INSERT INTO core_history.sources DEFAULT VALUES",
        "UPDATE core_history.log_records SET request_id='changed' WHERE FALSE",
        "DELETE FROM core_history.log_records WHERE FALSE",
        "SELECT nextval('core_history.sources_source_id_seq')",
    ] {
        let error = sqlx::query(sql).execute(&role.pool).await.unwrap_err();
        assert_eq!(
            error.as_database_error().and_then(|e| e.code()).as_deref(),
            Some("42501"),
            "{sql}"
        );
    }
    role.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn imported_admin_authority_reads_are_required_and_writes_are_forbidden(pool: PgPool) {
    core_schema::init(&pool).await.unwrap();
    let role = runtime::RuntimeRole::create(&pool).await;
    runtime_database::check(&role.pool, RequiredCapabilities::default())
        .await
        .unwrap();
    for table in [
        "privileged_import_facts",
        "permission_policies",
        "permission_policy_rows",
    ] {
        // Exercise actual SQL authority as well as the startup check. The role
        // needs these reads even when this fixture has no imported admins.
        let read = format!("SELECT count(*) FROM core_identity.{table}");
        let count: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe::<&str>(&read))
            .fetch_one(&role.pool)
            .await
            .unwrap();
        assert_eq!(count, 0);
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "REVOKE SELECT ON core_identity.{table} FROM {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(
            runtime_database::check(&role.pool, RequiredCapabilities::default()).await,
            Err(Error::MissingPrivileges),
            "missing imported-admin read accepted: {table}"
        );
        let denied = sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe::<&str>(&read))
            .fetch_one(&role.pool)
            .await
            .unwrap_err();
        assert_eq!(
            denied
                .as_database_error()
                .and_then(|error| error.code())
                .as_deref(),
            Some("42501")
        );
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "GRANT SELECT ON core_identity.{table} TO {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
        runtime_database::check(&role.pool, RequiredCapabilities::default())
            .await
            .unwrap();
    }
    let receipt_read = sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM core_identity.admin_activation_receipts",
    )
    .fetch_one(&role.pool)
    .await
    .unwrap_err();
    assert_eq!(
        receipt_read
            .as_database_error()
            .and_then(|error| error.code())
            .as_deref(),
        Some("42501"),
        "runtime must not read offline activation receipts"
    );
    for table in [
        "privileged_import_facts",
        "permission_policies",
        "permission_policy_rows",
        "admin_activation_receipts",
    ] {
        for statement in [
            format!("INSERT INTO core_identity.{table} DEFAULT VALUES"),
            format!("UPDATE core_identity.{table} SET user_id=DEFAULT WHERE FALSE"),
            format!("DELETE FROM core_identity.{table} WHERE FALSE"),
        ] {
            let denied = sqlx::query(sqlx::AssertSqlSafe::<&str>(&statement))
                .execute(&role.pool)
                .await
                .unwrap_err();
            assert_eq!(
                denied
                    .as_database_error()
                    .and_then(|error| error.code())
                    .as_deref(),
                Some("42501"),
                "offline authority write was not refused: {statement}"
            );
        }
        // A column grant can bypass a table-grant-only audit, so verify the
        // real checker rejects this extra authority even with empty tables.
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "GRANT UPDATE(user_id) ON core_identity.{table} TO {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(
            runtime_database::check(&role.pool, RequiredCapabilities::default()).await,
            Err(Error::UnsafePrivileges),
            "offline authority column write accepted: {table}"
        );
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "REVOKE UPDATE(user_id) ON core_identity.{table} FROM {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
        runtime_database::check(&role.pool, RequiredCapabilities::default())
            .await
            .unwrap();
    }
    role.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn restricted_role_checks_without_disabled_module_grants(pool: PgPool) {
    core_schema::init(&pool).await.unwrap();
    // Match the official isolated installer: identity-only runtime has no
    // public USAGE. ACL provisioning must not change deparsed catalog truth.
    sqlx::query("REVOKE USAGE ON SCHEMA public FROM PUBLIC")
        .execute(&pool)
        .await
        .unwrap();
    let role = runtime::RuntimeRole::create(&pool).await;
    let public_visible: bool = sqlx::query_scalar("SELECT has_schema_privilege('public','USAGE')")
        .fetch_one(&role.pool)
        .await
        .unwrap();
    assert!(!public_visible);
    assert_eq!(
        reqwest::Url::parse(&role.url).unwrap().username(),
        role.name
    );
    runtime_database::check(&role.pool, RequiredCapabilities::default())
        .await
        .unwrap();
    core_schema::check(&role.pool).await.unwrap();
    for requirements in [
        RequiredCapabilities {
            models: true,
            ..RequiredCapabilities::default()
        },
        RequiredCapabilities {
            events: true,
            ..RequiredCapabilities::default()
        },
        RequiredCapabilities {
            payments: true,
            ..RequiredCapabilities::default()
        },
        RequiredCapabilities {
            console: true,
            ..RequiredCapabilities::default()
        },
        RequiredCapabilities {
            commerce: true,
            ..RequiredCapabilities::default()
        },
        RequiredCapabilities {
            web_identity: true,
            ..RequiredCapabilities::default()
        },
    ] {
        assert!(
            runtime_database::check(&role.pool, requirements)
                .await
                .is_err()
        );
    }
    role.optional("web_identity").await;
    runtime_database::check(
        &role.pool,
        RequiredCapabilities {
            web_identity: true,
            ..RequiredCapabilities::default()
        },
    )
    .await
    .unwrap();
    let model_writes: bool =
        sqlx::query_scalar("SELECT has_table_privilege('core_charging.requests','INSERT,UPDATE')")
            .fetch_one(&role.pool)
            .await
            .unwrap();
    assert!(
        !model_writes,
        "Web key management must not require model request write authority"
    );
    for schema in [
        "core_charging",
        "core_events",
        "core_payments",
        "core_console",
        "core_model",
        "core_commerce",
    ] {
        role.optional(schema).await;
    }
    let trust_access: bool = sqlx::query_scalar(
        "SELECT has_schema_privilege('core_trust_pricing','USAGE') OR EXISTS(SELECT FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname='core_trust_pricing' AND c.relkind='r' AND (has_table_privilege(c.oid,'SELECT') OR has_any_column_privilege(c.oid,'SELECT')))",
    ).fetch_one(&role.pool).await.unwrap();
    assert!(
        !trust_access,
        "enabled model runtime must not need retired trust data"
    );
    runtime_database::check(
        &role.pool,
        RequiredCapabilities {
            models: true,
            images: false,
            events: true,
            payments: true,
            console: true,
            commerce: true,
            directory_ads: false,
            assistant: false,
            assistant_agent: false,
            assistant_tools: false,
            tool_market: false,
            web_identity: true,
            federated_auth: false,
            checkins: false,
            checkin_rewards: false,
            oauth2: false,
            managed_applications: false,
            market_oauth: false,
            wallet: false,
            bounties: false,
            community: false,
            ssmcp_relay: false,
        },
    )
    .await
    .unwrap();
    role.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn web_catalogue_fallback_requires_only_three_readonly_projections(pool: PgPool) {
    const ORIGIN: &str = "http://api.lmm.local";
    async fn request(
        app: &Router,
        method: &str,
        path: &str,
        secret: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {secret}"))
            .header("origin", ORIGIN);
        let body = match body {
            Some(body) => {
                request = request.header("content-type", "application/json");
                Body::from(body.to_string())
            }
            None => Body::empty(),
        };
        let response = app
            .clone()
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 65536).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap())
    }

    core_schema::init(&pool).await.unwrap();
    // SQLx owns this isolated database. Remove the default inherited permission
    // so the schema-USAGE negative case exercises actual effective authority.
    sqlx::query("REVOKE USAGE ON SCHEMA public FROM PUBLIC")
        .execute(&pool)
        .await
        .unwrap();
    let role = runtime::RuntimeRole::create(&pool).await;
    role.optional("web_identity").await;
    let requirements = RequiredCapabilities {
        web_identity: true,
        ..RequiredCapabilities::default()
    };
    let session = IdentityStore::from_pool(pool.clone())
        .bootstrap_user(1, 0)
        .await
        .unwrap();
    sqlx::raw_sql(r#"
        INSERT INTO routing_price_versions(version,document) VALUES(1,'{"version":1}');
        INSERT INTO routing_config_versions(version,price_version,document) VALUES(1,1,'{"version":1}');
        INSERT INTO routing_groups(version,name,enabled) VALUES(1,'default',TRUE),(1,'private',TRUE),(1,'disabled',FALSE);
        INSERT INTO routing_routes(version,id,group_name,model,enabled,speeds,max_attempts,retry_on,allow_replay_after_send)
          VALUES(1,1,'default','local-model',TRUE,ARRAY['standard'],1,'{}',FALSE),
                (1,2,'private','private-model',TRUE,ARRAY['standard'],1,'{}',FALSE),
                (1,3,'disabled','disabled-model',TRUE,ARRAY['standard'],1,'{}',FALSE);
        UPDATE routing_price_versions SET sealed=TRUE WHERE version=1;
        UPDATE routing_config_versions SET sealed=TRUE WHERE version=1;
        UPDATE routing_active_release SET config_version=1;
        INSERT INTO core_identity.user_routing_groups(user_id,group_name,source_reference)
          VALUES(1,'default','synthetic-operator'),(1,'disabled','synthetic-operator');
    "#).execute(&pool).await.unwrap();
    // No with_dashboard_routing: this is the real models-disabled SQL fallback,
    // and every HTTP request uses the restricted role rather than the owner.
    let app = legacy_auth::router(
        IdentityStore::from_pool(role.pool.clone()),
        LegacyAuthConfig::new(ORIGIN, &[71; 32])
            .unwrap()
            .with_insecure_local_http()
            .unwrap(),
    );
    let key_input = json!({"name":"Synthetic fallback key","remain_quota":100,"expired_time":-1,"unlimited_quota":false,"group":"default","one_time_reveal":true});
    let paths = [
        "/api/user/self/groups",
        "/api/token/auto-groups",
        "/api/user/models",
    ];
    runtime_database::check(&role.pool, requirements)
        .await
        .unwrap();
    for table in ["routing_active_release", "routing_groups", "routing_routes"] {
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "REVOKE SELECT ON public.{table} FROM {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
        // Identity-only startup does not require the optional Web catalogue.
        runtime_database::check(&role.pool, RequiredCapabilities::default())
            .await
            .unwrap();
        assert_eq!(
            runtime_database::check(&role.pool, requirements).await,
            Err(Error::MissingPrivileges),
            "missing projection accepted: {table}"
        );
        for path in paths {
            let expected = if table == "routing_routes" && path != "/api/user/models" {
                StatusCode::OK
            } else {
                StatusCode::SERVICE_UNAVAILABLE
            };
            assert_eq!(
                request(&app, "GET", path, &session.secret, None).await.0,
                expected
            );
        }
        if table != "routing_routes" {
            assert_eq!(
                request(
                    &app,
                    "POST",
                    "/api/token",
                    &session.secret,
                    Some(key_input.clone())
                )
                .await
                .0,
                StatusCode::SERVICE_UNAVAILABLE
            );
            let keys: i64 =
                sqlx::query_scalar("SELECT count(*) FROM core_identity.api_key_settings")
                    .fetch_one(&pool)
                    .await
                    .unwrap();
            assert_eq!(keys, 0, "failed validation must not create a key");
        }
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "GRANT SELECT ON public.{table} TO {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
        runtime_database::check(&role.pool, requirements)
            .await
            .unwrap();
    }
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "REVOKE USAGE ON SCHEMA public FROM {}",
        role.name
    )))
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(
        runtime_database::check(&role.pool, requirements).await,
        Err(Error::MissingPrivileges)
    );
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "GRANT USAGE ON SCHEMA public TO {}",
        role.name
    )))
    .execute(&pool)
    .await
    .unwrap();
    runtime_database::check(&role.pool, requirements)
        .await
        .unwrap();

    for command in [
        "INSERT INTO public.routing_active_release(singleton) VALUES(FALSE)",
        "UPDATE public.routing_groups SET enabled=enabled WHERE FALSE",
        "DELETE FROM public.routing_routes WHERE FALSE",
    ] {
        let error = sqlx::query(command).execute(&role.pool).await.unwrap_err();
        assert_eq!(
            error.as_database_error().and_then(|e| e.code()).as_deref(),
            Some("42501")
        );
    }
    for privilege in [
        "UPDATE ON public.routing_active_release",
        "UPDATE(config_version) ON public.routing_active_release",
        "UPDATE ON public.routing_groups",
        "UPDATE(enabled) ON public.routing_groups",
        "UPDATE ON public.routing_routes",
        "UPDATE(enabled) ON public.routing_routes",
    ] {
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "GRANT {privilege} TO {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(
            runtime_database::check(&role.pool, requirements).await,
            Err(Error::UnsafePrivileges)
        );
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "REVOKE {privilege} FROM {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
        runtime_database::check(&role.pool, requirements)
            .await
            .unwrap();
    }
    let other_reads: bool = sqlx::query_scalar(r#"
        SELECT EXISTS(SELECT FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace
          WHERE n.nspname='public' AND c.relname IN ('routing_credential_refs','routing_price_versions',
            'routing_config_versions','routing_price_rules','routing_upstreams','routing_targets','routing_aliases')
          AND (has_table_privilege(c.oid,'SELECT') OR has_any_column_privilege(c.oid,'SELECT')))
    "#).fetch_one(&role.pool).await.unwrap();
    assert!(
        !other_reads,
        "fallback does not require configuration documents or upstreams"
    );
    let groups = request(&app, "GET", paths[0], &session.secret, None).await;
    assert_eq!(groups.0, StatusCode::OK);
    assert_eq!(
        groups.1["data"],
        json!({
            "auto":{"desc":"auto","ratio":"model-specific"},
            "default":{"desc":"default","ratio":"model-specific"}
        })
    );
    let auto = request(&app, "GET", paths[1], &session.secret, None).await;
    assert_eq!(auto.0, StatusCode::OK);
    assert_eq!(auto.1["data"]["groups"], json!(["default"]));
    let models = request(&app, "GET", paths[2], &session.secret, None).await;
    assert_eq!(models.0, StatusCode::OK);
    assert_eq!(models.1["data"], json!(["local-model"]));
    let created = request(
        &app,
        "POST",
        "/api/token",
        &session.secret,
        Some(key_input.clone()),
    )
    .await;
    assert_eq!(created.0, StatusCode::OK);
    let mut updated = key_input;
    updated["id"] = created.1["data"]["id"].clone();
    updated.as_object_mut().unwrap().remove("one_time_reveal");
    assert_eq!(
        request(
            &app,
            "PUT",
            "/api/token",
            &session.secret,
            Some(updated.clone())
        )
        .await
        .0,
        StatusCode::OK
    );
    updated["group"] = json!("private");
    assert_eq!(
        request(&app, "PUT", "/api/token", &session.secret, Some(updated))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    core_schema::check(&role.pool).await.unwrap();
    sqlx::query("GRANT USAGE ON SCHEMA public TO PUBLIC")
        .execute(&pool)
        .await
        .unwrap();
    role.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn runtime_rejects_superuser_owner_and_direct_or_column_ledger_writes(pool: PgPool) {
    core_schema::init(&pool).await.unwrap();
    assert_eq!(
        runtime_database::check(&pool, RequiredCapabilities::default()).await,
        Err(Error::UnsafePrivileges)
    );
    let role = runtime::RuntimeRole::create(&pool).await;
    for (grant, revoke) in [
        (
            "GRANT UPDATE ON core_billing.balance_state TO",
            "REVOKE UPDATE ON core_billing.balance_state FROM",
        ),
        (
            "GRANT UPDATE(balance_units) ON core_billing.balance_state TO",
            "REVOKE UPDATE(balance_units) ON core_billing.balance_state FROM",
        ),
        (
            "GRANT INSERT ON core_meta.component_contract TO",
            "REVOKE INSERT ON core_meta.component_contract FROM",
        ),
        (
            "GRANT UPDATE ON core_migration.import_runs TO",
            "REVOKE UPDATE ON core_migration.import_runs FROM",
        ),
        (
            "GRANT CREATE ON SCHEMA public TO",
            "REVOKE CREATE ON SCHEMA public FROM",
        ),
    ] {
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!("{grant} {}", role.name)))
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(
            runtime_database::check(&role.pool, RequiredCapabilities::default()).await,
            Err(Error::UnsafePrivileges)
        );
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!("{revoke} {}", role.name)))
            .execute(&pool)
            .await
            .unwrap();
        runtime_database::check(&role.pool, RequiredCapabilities::default())
            .await
            .unwrap();
    }
    role.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn runtime_rejects_set_role_inherited_owner_and_admin_paths(pool: PgPool) {
    core_schema::init(&pool).await.unwrap();
    let role = runtime::RuntimeRole::create(&pool).await;
    let owner = format!("lmm_test_owner_{:016x}", rand::random::<u64>());
    let schema = format!("lmm_test_owned_{:016x}", rand::random::<u64>());
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "CREATE ROLE {owner} NOLOGIN; CREATE SCHEMA {schema} AUTHORIZATION {owner}"
    )))
    .execute(&pool)
    .await
    .unwrap();
    runtime_database::check(&role.pool, RequiredCapabilities::default())
        .await
        .unwrap();
    for options in [
        "WITH INHERIT FALSE, SET TRUE",
        "WITH INHERIT TRUE, SET FALSE",
        "WITH INHERIT FALSE, SET FALSE, ADMIN TRUE",
    ] {
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "GRANT {owner} TO {} {options}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(
            runtime_database::check(&role.pool, RequiredCapabilities::default()).await,
            Err(Error::UnsafePrivileges)
        );
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "REVOKE {owner} FROM {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "DROP SCHEMA {schema}; DROP ROLE {owner}"
    )))
    .execute(&pool)
    .await
    .unwrap();
    role.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn partial_refund_runtime_requires_receipts_counters_and_closed_money_port(pool: PgPool) {
    core_schema::init(&pool).await.unwrap();
    let role = runtime::RuntimeRole::create(&pool).await;
    role.optional("core_charging").await;
    role.optional("core_events").await;
    role.optional("core_commerce").await;
    let required = RequiredCapabilities {
        commerce: true,
        ..RequiredCapabilities::default()
    };
    runtime_database::check(&role.pool, required).await.unwrap();
    for permission in [
        "SELECT ON core_commerce.refund_operations",
        "INSERT(order_id) ON core_commerce.refund_totals",
        "UPDATE(revision) ON core_commerce.refund_totals",
        "EXECUTE ON FUNCTION core_commerce.post_refund_delta(bigint,text,jsonb,bigint,bigint,boolean)",
    ] {
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "REVOKE {permission} FROM {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(
            runtime_database::check(&role.pool, required).await,
            Err(Error::MissingPrivileges),
            "missing partial refund permission: {permission}"
        );
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "GRANT {permission} TO {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
    }
    runtime_database::check(&role.pool, required).await.unwrap();
    role.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn missing_ledger_execute_is_rejected_and_check_never_changes_grants(pool: PgPool) {
    core_schema::init(&pool).await.unwrap();
    let role = runtime::RuntimeRole::create(&pool).await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "REVOKE EXECUTE ON FUNCTION core_billing.post_ledger(jsonb) FROM {}",
        role.name
    )))
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(
        runtime_database::check(&role.pool, RequiredCapabilities::default()).await,
        Err(Error::MissingPrivileges)
    );
    let allowed: bool = sqlx::query_scalar(
        "SELECT has_function_privilege('core_billing.post_ledger(jsonb)','EXECUTE')",
    )
    .fetch_one(&role.pool)
    .await
    .unwrap();
    assert!(!allowed, "verification must not repair or grant authority");
    role.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn model_continuation_requires_each_execute_grant(pool: PgPool) {
    core_schema::init(&pool).await.unwrap();
    let role = runtime::RuntimeRole::create(&pool).await;
    role.optional("core_charging").await;
    role.optional("core_model").await;
    let required = RequiredCapabilities {
        models: true,
        ..RequiredCapabilities::default()
    };
    runtime_database::check(&role.pool, required).await.unwrap();
    for function in [
        "resolve_continuation(text,text)",
        "record_continuation(text,bytea,text,text,text,bytea,bigint)",
        "activate_continuation(text)",
        "activate_continuations_after(integer,text)",
    ] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "REVOKE EXECUTE ON FUNCTION core_model.{function} FROM {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(
            runtime_database::check(&role.pool, required).await,
            Err(Error::MissingPrivileges),
            "missing continuation EXECUTE accepted: {function}"
        );
        let executable: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT has_function_privilege('core_model.{function}','EXECUTE')"
        )))
        .fetch_one(&role.pool)
        .await
        .unwrap();
        assert!(!executable, "checker must not restore EXECUTE: {function}");
        runtime_database::check(&role.pool, RequiredCapabilities::default())
            .await
            .unwrap();
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "GRANT EXECUTE ON FUNCTION core_model.{function} TO {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
        runtime_database::check(&role.pool, required).await.unwrap();
    }
    role.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn payment_discount_management_rejects_table_and_column_update_grants(pool: PgPool) {
    core_schema::init(&pool).await.unwrap();
    let role = runtime::RuntimeRole::create(&pool).await;
    role.optional("core_payments").await;
    let requirements = [
        RequiredCapabilities::default(),
        RequiredCapabilities {
            payments: true,
            ..RequiredCapabilities::default()
        },
    ];
    for required in requirements {
        runtime_database::check(&role.pool, required).await.unwrap();
    }
    for (table, column) in [
        ("discount_code_tombstones", "deleted_by"),
        ("discount_management_batches", "result"),
    ] {
        // No rows or immutable triggers are needed to test effective UPDATE
        // authority. PostgreSQL checks permissions even when no row matches.
        let update = format!("UPDATE core_payments.{table} SET {column}={column} WHERE false");
        let denied = sqlx::query(sqlx::AssertSqlSafe::<&str>(&update))
            .execute(&role.pool)
            .await
            .unwrap_err();
        assert_eq!(
            denied.as_database_error().unwrap().code().as_deref(),
            Some("42501")
        );
        for privilege in ["UPDATE".to_owned(), format!("UPDATE({column})")] {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "GRANT {privilege} ON core_payments.{table} TO {}",
                role.name
            )))
            .execute(&pool)
            .await
            .unwrap();
            sqlx::query(sqlx::AssertSqlSafe::<&str>(&update))
                .execute(&role.pool)
                .await
                .unwrap();
            for required in requirements {
                assert_eq!(
                    runtime_database::check(&role.pool, required).await,
                    Err(Error::UnsafePrivileges),
                    "unexpected update accepted: {privilege} ON {table}"
                );
            }
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "REVOKE {privilege} ON core_payments.{table} FROM {}",
                role.name
            )))
            .execute(&pool)
            .await
            .unwrap();
            for required in requirements {
                runtime_database::check(&role.pool, required).await.unwrap();
            }
        }
    }
    role.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn noinherit_set_role_cannot_hide_a_nonowner_groups_ledger_authority(pool: PgPool) {
    core_schema::init(&pool).await.unwrap();
    let role = runtime::RuntimeRole::create(&pool).await;
    let group = format!("lmm_test_writer_{:016x}", rand::random::<u64>());
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!("CREATE ROLE {group} NOLOGIN; GRANT UPDATE ON core_billing.balance_state TO {group}; GRANT {group} TO {} WITH INHERIT FALSE, SET TRUE",role.name)))
        .execute(&pool).await.unwrap();
    let directly_allowed: bool =
        sqlx::query_scalar("SELECT has_table_privilege('core_billing.balance_state','UPDATE')")
            .fetch_one(&role.pool)
            .await
            .unwrap();
    assert!(
        !directly_allowed,
        "the test must exercise hidden SET ROLE authority"
    );
    assert_eq!(
        runtime_database::check(&role.pool, RequiredCapabilities::default()).await,
        Err(Error::UnsafePrivileges)
    );
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "REVOKE {group} FROM {}; DROP OWNED BY {group}; DROP ROLE {group}",
        role.name
    )))
    .execute(&pool)
    .await
    .unwrap();
    role.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn new_evidence_and_import_tables_reject_table_and_column_write_grants(pool: PgPool) {
    core_schema::init(&pool).await.unwrap();
    let role = runtime::RuntimeRole::create(&pool).await;
    for (grant, revoke) in [
        (
            "UPDATE ON core_console.initialization",
            "UPDATE ON core_console.initialization",
        ),
        (
            "UPDATE(revision) ON core_console.announcement_reads",
            "UPDATE(revision) ON core_console.announcement_reads",
        ),
        (
            "INSERT ON core_model.output_checkpoints",
            "INSERT ON core_model.output_checkpoints",
        ),
        (
            "UPDATE ON core_payments.accepted_proofs",
            "UPDATE ON core_payments.accepted_proofs",
        ),
        (
            "INSERT ON core_payments.legacy_bases",
            "INSERT ON core_payments.legacy_bases",
        ),
        (
            "UPDATE(signed_payload) ON core_payments.legacy_proofs",
            "UPDATE(signed_payload) ON core_payments.legacy_proofs",
        ),
        (
            "UPDATE ON core_payments.provider_identifiers",
            "UPDATE ON core_payments.provider_identifiers",
        ),
        (
            "DELETE ON core_payments.legacy_applications",
            "DELETE ON core_payments.legacy_applications",
        ),
        (
            "DELETE ON core_payments.refund_holds",
            "DELETE ON core_payments.refund_holds",
        ),
        (
            "TRUNCATE ON core_payments.intents",
            "TRUNCATE ON core_payments.intents",
        ),
        (
            "INSERT ON core_billing.opening_imports",
            "INSERT ON core_billing.opening_imports",
        ),
        (
            "UPDATE ON core_billing.account_opening_counters",
            "UPDATE ON core_billing.account_opening_counters",
        ),
        (
            "INSERT ON core_charging.budget_opening_consumption",
            "INSERT ON core_charging.budget_opening_consumption",
        ),
        (
            "UPDATE ON core_commerce.orders",
            "UPDATE ON core_commerce.orders",
        ),
        (
            "UPDATE(receipt) ON core_commerce.refund_operations",
            "UPDATE(receipt) ON core_commerce.refund_operations",
        ),
        (
            "UPDATE(order_id) ON core_commerce.refund_totals",
            "UPDATE(order_id) ON core_commerce.refund_totals",
        ),
        (
            "INSERT(refunded_units) ON core_commerce.refund_totals",
            "INSERT(refunded_units) ON core_commerce.refund_totals",
        ),
        (
            "UPDATE ON core_charging.external_consumption",
            "UPDATE ON core_charging.external_consumption",
        ),
        (
            "INSERT ON core_identity.developer_access",
            "INSERT ON core_identity.developer_access",
        ),
        (
            "INSERT ON core_commerce.legacy_refund_grants",
            "INSERT ON core_commerce.legacy_refund_grants",
        ),
        (
            "INSERT ON core_commerce.legacy_refund_operations",
            "INSERT ON core_commerce.legacy_refund_operations",
        ),
        (
            "UPDATE ON core_commerce.legacy_refund_grants",
            "UPDATE ON core_commerce.legacy_refund_grants",
        ),
        (
            "EXECUTE ON FUNCTION core_commerce.import_legacy_refund_grant(jsonb)",
            "EXECUTE ON FUNCTION core_commerce.import_legacy_refund_grant(jsonb)",
        ),
        (
            "EXECUTE ON FUNCTION core_billing.import_opening_balance(jsonb)",
            "EXECUTE ON FUNCTION core_billing.import_opening_balance(jsonb)",
        ),
        (
            "EXECUTE ON FUNCTION core_billing.import_account_opening_counters(jsonb)",
            "EXECUTE ON FUNCTION core_billing.import_account_opening_counters(jsonb)",
        ),
    ] {
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "GRANT {grant} TO {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(
            runtime_database::check(&role.pool, RequiredCapabilities::default()).await,
            Err(Error::UnsafePrivileges),
            "unexpected grant accepted: {grant}"
        );
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "REVOKE {revoke} FROM {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
        runtime_database::check(&role.pool, RequiredCapabilities::default())
            .await
            .unwrap();
    }
    role.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn security_definer_public_execute_and_search_path_are_rejected(pool: PgPool) {
    core_schema::init(&pool).await.unwrap();
    let role = runtime::RuntimeRole::create(&pool).await;
    sqlx::query("GRANT EXECUTE ON FUNCTION core_billing.post_ledger(jsonb) TO PUBLIC")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        runtime_database::check(&role.pool, RequiredCapabilities::default()).await,
        Err(Error::UnsafePrivileges)
    );
    sqlx::query("REVOKE EXECUTE ON FUNCTION core_billing.post_ledger(jsonb) FROM PUBLIC")
        .execute(&pool)
        .await
        .unwrap();
    runtime_database::check(&role.pool, RequiredCapabilities::default())
        .await
        .unwrap();
    sqlx::query("ALTER FUNCTION core_billing.post_ledger(jsonb) SET search_path=public,pg_catalog")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        runtime_database::check(&role.pool, RequiredCapabilities::default()).await,
        Err(Error::UnsafePrivileges)
    );
    role.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn image_authority_requires_explicit_grants_and_preserves_immutable_facts(pool: PgPool) {
    core_schema::init(&pool).await.unwrap();
    // An admitted raw provider response may grow when JSONB prints separators.
    // This exact raw envelope remains persistable without enlarging HTTP caps.
    let (raw_bytes, normalized_bytes, valid): (i32, i32, bool) = sqlx::query_as(
        "WITH envelope AS (SELECT format('{\"data\":[{\"b64_json\":\"%s\",\"revised_prompt\":\"%s\"}]}',repeat('A',33554432),repeat('p',65490)) AS raw) SELECT octet_length(raw),octet_length((raw::jsonb)::text),core_image.valid_output(raw::jsonb) FROM envelope",
    ).fetch_one(&pool).await.unwrap();
    assert_eq!(raw_bytes, 33619968);
    assert!(normalized_bytes > raw_bytes);
    assert!(normalized_bytes <= raw_bytes + 4096);
    assert!(
        valid,
        "normalizing an admitted envelope must not lose its receipt"
    );
    let role = runtime::RuntimeRole::create(&pool).await;
    role.optional("core_charging").await;
    role.optional("core_model").await;
    let models = RequiredCapabilities {
        models: true,
        ..RequiredCapabilities::default()
    };
    runtime_database::check(&role.pool, models).await.unwrap();
    let image_writes:bool=sqlx::query_scalar("SELECT has_column_privilege('core_charging.requests','image_operation_id','INSERT') OR has_column_privilege('core_charging.requests','image_usage','UPDATE') OR has_table_privilege((SELECT c.oid FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname='core_image' AND c.relname='operations'),'INSERT')")
        .fetch_one(&role.pool).await.unwrap();
    assert!(
        !image_writes,
        "ordinary model authority must not gain image spending writes"
    );
    let images = RequiredCapabilities {
        images: true,
        ..models
    };
    assert_eq!(
        runtime_database::check(&role.pool, images).await,
        Err(Error::MissingPrivileges)
    );
    role.optional("core_image").await;
    runtime_database::check(&role.pool, images).await.unwrap();
    let market_mutation:bool=sqlx::query_scalar("SELECT has_table_privilege('core_tool_market.credit_calls','INSERT,UPDATE,DELETE') OR has_any_column_privilege('core_tool_market.credit_calls','INSERT,UPDATE')")
        .fetch_one(&role.pool).await.unwrap();
    assert!(
        !market_mutation,
        "drawing admission may inspect, never fabricate, its Core market call"
    );
    for (grant, revoke) in [
        (
            "GRANT UPDATE(fingerprint) ON core_image.operations",
            "REVOKE UPDATE(fingerprint) ON core_image.operations",
        ),
        (
            "GRANT UPDATE ON core_image.operations",
            "REVOKE UPDATE ON core_image.operations",
        ),
        (
            "GRANT DELETE ON core_image.operations",
            "REVOKE DELETE ON core_image.operations",
        ),
    ] {
        sqlx::query(sqlx::AssertSqlSafe(format!("{grant} TO {}", role.name)))
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(
            runtime_database::check(&role.pool, images).await,
            Err(Error::UnsafePrivileges),
            "{grant}"
        );
        sqlx::query(sqlx::AssertSqlSafe(format!("{revoke} FROM {}", role.name)))
            .execute(&pool)
            .await
            .unwrap();
        // PostgreSQL's table-wide REVOKE also removes column UPDATE grants.
        // Restore only the exact image capability before checking readiness.
        role.optional("core_image").await;
        runtime_database::check(&role.pool, images).await.unwrap();
    }
    for function in [
        "valid_output(jsonb)",
        "native_counter(jsonb,numeric)",
        "native_reservation(jsonb,jsonb)",
        "valid_native_tokens(jsonb)",
        "valid_native_usage(jsonb)",
        "valid_image_usage(jsonb)",
    ] {
        // The suffix's pure validators inherit PUBLIC EXECUTE. Remove that
        // fallback only in this disposable database to test the direct grant.
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "REVOKE EXECUTE ON FUNCTION core_image.{function} FROM PUBLIC"
        )))
        .execute(&pool)
        .await
        .unwrap();
        runtime_database::check(&role.pool, images).await.unwrap();
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "REVOKE EXECUTE ON FUNCTION core_image.{function} FROM {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(
            runtime_database::check(&role.pool, images).await,
            Err(Error::MissingPrivileges),
            "{function}"
        );
        role.optional("core_image").await;
        runtime_database::check(&role.pool, images).await.unwrap();
    }
    role.cleanup().await;
}

#[sqlx::test(migrations = false)]
async fn ledger_revision_metadata_is_readonly_runtime_evidence(pool: PgPool) {
    core_schema::init(&pool).await.unwrap();
    let role = runtime::RuntimeRole::create(&pool).await;
    for (table, column) in [
        ("ledger_revisions", "procedure"),
        ("core59_to62_upgrades", "request"),
    ] {
        runtime_database::check(&role.pool, RequiredCapabilities::default())
            .await
            .unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(format!(
                "SELECT count(*) FROM core_meta.{table}"
            )))
            .fetch_one(&role.pool)
            .await
            .unwrap(),
            0
        );
        let denied = sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE core_meta.{table} SET {column}={column} WHERE false"
        )))
        .execute(&role.pool)
        .await
        .unwrap_err();
        assert_eq!(
            denied.as_database_error().unwrap().code().as_deref(),
            Some("42501")
        );
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "REVOKE SELECT ON core_meta.{table} FROM {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(
            runtime_database::check(&role.pool, RequiredCapabilities::default()).await,
            Err(Error::MissingPrivileges)
        );
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "GRANT SELECT,UPDATE({column}) ON core_meta.{table} TO {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(
            runtime_database::check(&role.pool, RequiredCapabilities::default()).await,
            Err(Error::UnsafePrivileges)
        );
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "REVOKE UPDATE({column}) ON core_meta.{table} FROM {}",
            role.name
        )))
        .execute(&pool)
        .await
        .unwrap();
    }
    role.cleanup().await;
}
