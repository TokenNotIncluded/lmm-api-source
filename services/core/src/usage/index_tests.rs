//! Exact compiled projection SQL against private, freshly installed PostgreSQL.
use super::*;
use crate::{
    accounts::{Account, AccountKind},
    billing::charging::{Change, LedgerCommand, Price, Source},
    funding::FundingPolicy,
    identity::IdentityStore,
};
use axum::{
    body::{Body, to_bytes},
    http::Request as HttpRequest,
};
use tower::ServiceExt;

struct Fixture {
    pool: PgPool,
    owner: i64,
    key: i64,
    secret: String,
    now: i64,
}
async fn fixture(pool: &PgPool) -> Fixture {
    crate::core_schema::init(pool).await.unwrap();
    let identity = IdentityStore::from_pool(pool.clone());
    let session = identity.bootstrap_user(7, 0).await.unwrap();
    let owner = identity
        .authorize(&session.secret)
        .await
        .unwrap()
        .owner_account_id;
    let key = identity
        .issue_key(
            &session.secret,
            Account {
                kind: AccountKind::Personal,
                id: 7,
            },
            FundingPolicy::new_personal_key(),
            3600,
        )
        .await
        .unwrap()
        .id;
    let now = sqlx::query_scalar("SELECT floor(extract(epoch FROM now()))::bigint")
        .fetch_one(pool)
        .await
        .unwrap();
    Fixture {
        pool: pool.clone(),
        owner,
        key,
        secret: session.secret,
        now,
    }
}
async fn requests(f: &Fixture, prefix: &str, count: i64, at: i64) {
    let mut tx = f.pool.begin().await.unwrap();
    sqlx::query("SET TRANSACTION ISOLATION LEVEL SERIALIZABLE")
        .execute(&mut *tx)
        .await
        .unwrap();
    let price = serde_json::to_value(Price {
        rounding: None,
        tool: None,
        text_request: None,
        audio: None,
        grounding: None,

        user_trust: None,
        image: None,
        version: "index-fixture".into(),
        model: "test-model".into(),
        group: "default".into(),
        input_per_million: 0,
        cached_per_million: 0,
        output_per_million: 0,
        upstream_cost_group_ppm: None,
        tiered: None,
    })
    .unwrap();
    sqlx::query(r#"INSERT INTO core_charging.requests(id,actor_user_id,key_id,owner_account_id,payer_account_id,fingerprint,worker_digest,spec_digest,price,authorized_at,lease_until,hard_deadline,state,reserved)
      SELECT $1||lpad(g::text,6,'0'),7,$2,$3,$3,decode(repeat('03',32),'hex'),decode(repeat('03',32),'hex'),decode(repeat('03',32),'hex'),$4,$5,$5+300,$5+600,'reserved',1 FROM generate_series(1,$6::bigint) g"#)
        .bind(prefix).bind(f.key).bind(f.owner).bind(price).bind(at).bind(count).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
}
async fn commands(f: &Fixture, prefix: &str, count: i64, one_request: bool) {
    let mut tx = f.pool.begin().await.unwrap();
    sqlx::query("SET TRANSACTION ISOLATION LEVEL SERIALIZABLE")
        .execute(&mut *tx)
        .await
        .unwrap();
    let template = serde_json::to_value(LedgerCommand {
        operation_id: "0".repeat(64),
        request_id: "template".into(),
        actor_user_id: 7,
        key_id: Some(f.key),
        oauth_source: None,
        owner_account_id: f.owner,
        payer_account_id: f.owner,
        price_version: "index-fixture".into(),
        source: Source::Wallet,
        change: Change::Reserve { total: 1 },
    })
    .unwrap();
    sqlx::query(r#"INSERT INTO core_charging.ledger_commands(operation_id,request_id,command)
      SELECT op,id,$4::jsonb || jsonb_build_object('operation_id',op,'request_id',id)
      FROM (SELECT md5($1||g::text)||md5('command:'||$1||g::text) AS op,
        $1||lpad((CASE WHEN $3 THEN 1 ELSE g END)::text,6,'0') AS id FROM generate_series(1,$2::bigint) g) s"#)
        .bind(prefix).bind(count).bind(one_request).bind(template).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
}
async fn endpoint(f: &Fixture, path: &str, suffix: &str) -> (StatusCode, Value) {
    let response = router(UsageStore::new(f.pool.clone()))
        .oneshot(
            HttpRequest::builder()
                .uri(format!(
                    "{path}?start_timestamp={}&end_timestamp={}&{suffix}",
                    f.now - 60,
                    f.now
                ))
                .header("authorization", format!("Bearer {}", f.secret))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let body =
        serde_json::from_slice(&to_bytes(response.into_body(), 1 << 20).await.unwrap()).unwrap();
    (status, body)
}
fn command_nodes<'a>(plan: &'a Value, output: &mut Vec<&'a Value>) {
    if plan["Relation Name"] == "ledger_commands"
        || plan["Index Name"] == "ledger_commands_request_operation"
    {
        output.push(plan);
    }
    if let Some(children) = plan["Plans"].as_array() {
        for child in children {
            command_nodes(child, output);
        }
    }
}

#[sqlx::test(migrations = false)]
async fn exact_projection_uses_request_index_at_20k_and_40k_unrelated_history(pool: PgPool) {
    let f = fixture(&pool).await;
    requests(&f, "selected-", 1000, f.now).await;
    commands(&f, "selected-", 1000, false).await;
    for total in [20_000, 40_000] {
        let prefix = format!("history-{total}-");
        requests(&f, &prefix, 1, 1).await;
        commands(&f, &prefix, 20_000, true).await;
        sqlx::raw_sql("ANALYZE core_charging.requests; ANALYZE core_charging.ledger_commands")
            .execute(&pool)
            .await
            .unwrap();
        let sql = format!("EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON) {SELECT_REQUESTS}");
        let plan: Value = sqlx::query_scalar(sqlx::AssertSqlSafe::<&str>(&sql))
            .bind(7i64)
            .bind(f.owner)
            .bind(f.now - 60)
            .bind(f.now)
            .bind(0i16)
            .bind("")
            .bind("")
            .bind("")
            .bind("")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(plan[0]["Plan"]["Actual Rows"].as_f64(), Some(1000.0));
        let ids: Vec<String> = (1..=64).map(|n| format!("selected-{n:06}")).collect();
        let plan: Value = sqlx::query_scalar("EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON) SELECT request_id,operation_id,command FROM core_charging.ledger_commands WHERE request_id=ANY($1) ORDER BY request_id COLLATE \"C\",operation_id COLLATE \"C\"")
            .bind(&ids).fetch_one(&pool).await.unwrap();
        assert_eq!(plan[0]["Plan"]["Actual Rows"].as_f64(), Some(64.0));
        let mut nodes = Vec::new();
        command_nodes(&plan[0]["Plan"], &mut nodes);
        assert!(!nodes.is_empty());
        assert!(nodes.iter().all(|n| n["Node Type"] != "Seq Scan"), "{plan}");
        assert!(
            nodes
                .iter()
                .any(|n| n["Index Name"] == "ledger_commands_request_operation"
                    && n["Actual Loops"].as_f64() == Some(1.0)
                    && n["Index Cond"]
                        .as_str()
                        .is_some_and(|s| s.contains("request_id = ANY"))),
            "{plan}"
        );
        println!(
            "history={total}, selected=1000, execution_ms={}, command_nodes={:?}",
            plan[0]["Execution Time"], nodes
        );
        if let Ok(directory) = std::env::var("LMM_USAGE_PLAN_DIR") {
            std::fs::write(
                std::path::Path::new(&directory).join(format!("index2-plan-{total}.json")),
                serde_json::to_vec_pretty(&plan).unwrap(),
            )
            .unwrap();
        }
        // Use the actual production five-second connection timeout, not a mock.
        let bounded = crate::config::database_pool(&test_url(&pool))
            .await
            .unwrap();
        let timeout: String = sqlx::query_scalar("SHOW statement_timeout")
            .fetch_one(&bounded)
            .await
            .unwrap();
        assert_eq!(timeout, "5s");
        let runtime = Fixture {
            pool: bounded.clone(),
            owner: f.owner,
            key: f.key,
            secret: f.secret.clone(),
            now: f.now,
        };
        let started = std::time::Instant::now();
        let (status, body) = endpoint(&runtime, "/api/log/self", "page_size=1").await;
        let elapsed = started.elapsed();
        assert!(elapsed < std::time::Duration::from_secs(5));
        println!(
            "history={total}, page_size=1, timeout={timeout}, endpoint_elapsed_ms={}",
            elapsed.as_millis()
        );
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["data"]["total"], 1000);
        assert_eq!(body["data"]["items"].as_array().unwrap().len(), 1);
        bounded.close().await;
    }
}
fn test_url(pool: &PgPool) -> String {
    let mut url = reqwest::Url::parse(&std::env::var("DATABASE_URL").unwrap()).unwrap();
    assert_eq!(url.host_str(), Some("127.0.0.1"));
    url.set_path(pool.connect_options().get_database().unwrap());
    url.to_string()
}

#[sqlx::test(migrations = false)]
async fn unmatched_command_outside_page_one_still_fails_all_projections(pool: PgPool) {
    let f = fixture(&pool).await;
    requests(&f, "selected-", 2, f.now).await;
    commands(&f, "selected-", 2, false).await;
    let (status, body) = endpoint(&f, "/api/log/self", "page_size=1").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["data"]["items"][0]["request_id"], "selected-000002");
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SET TRANSACTION ISOLATION LEVEL SERIALIZABLE")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("UPDATE core_charging.ledger_commands SET command=jsonb_set(command,'{change}','{\"operation\":\"settle\",\"amount\":1}') WHERE request_id='selected-000001'").execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    for path in ["/api/log/self", "/api/log/self/stat", "/api/data/self"] {
        let (status, body) = endpoint(&f, path, "page_size=1").await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
        assert_eq!(body["success"], false);
        assert!(body.get("data").is_none());
    }
}

#[sqlx::test(migrations = false)]
async fn receipt_stream_validates_past_2048_without_silent_truncation(pool: PgPool) {
    let f = fixture(&pool).await;
    requests(&f, "selected-", 1, f.now).await;
    commands(&f, "selected-", 2048, true).await;
    let (status, body) = endpoint(&f, "/api/log/self", "page_size=1").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SET TRANSACTION ISOLATION LEVEL SERIALIZABLE")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("INSERT INTO core_charging.ledger_commands(operation_id,request_id,command) SELECT repeat('f',64),request_id,jsonb_set(command,'{operation_id}',to_jsonb(repeat('f',64))) FROM core_charging.ledger_commands LIMIT 1").execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    for path in ["/api/log/self", "/api/log/self/stat", "/api/data/self"] {
        let (status, body) = endpoint(&f, path, "page_size=1").await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SET TRANSACTION ISOLATION LEVEL SERIALIZABLE")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("UPDATE core_charging.ledger_commands SET command=jsonb_set(command,'{change}','{\"operation\":\"settle\",\"amount\":1}') WHERE operation_id=repeat('f',64)").execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    for path in ["/api/log/self", "/api/log/self/stat", "/api/data/self"] {
        let (status, body) = endpoint(&f, path, "page_size=1").await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
        assert!(body.get("data").is_none());
    }
}

#[sqlx::test(migrations = false)]
async fn observed_upstream_errors_remain_visible_while_money_is_unsettled(pool: PgPool) {
    let f = fixture(&pool).await;
    requests(&f, "provider-", 7, f.now).await;
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SET TRANSACTION ISOLATION LEVEL SERIALIZABLE")
        .execute(&mut *tx)
        .await
        .unwrap();
    for state in ["streaming", "reconcile"] {
        sqlx::query("UPDATE core_charging.requests SET state=$1,revision=revision+1")
            .bind(state)
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    for (id, status) in [
        ("provider-000001", 404),
        ("provider-000002", 503),
        ("provider-000003", 200),
    ] {
        let sample = json!({
            "schema": "core.performance.v1",
            "finished_at": f.now,
            "elapsed_us": 1000,
            "first_output_us": null,
            "output_tokens": null,
            "success": false,
            "status_code": status,
        });
        sqlx::query("INSERT INTO core_charging.usage_events (request_id,event_id,detail) VALUES ($1,'performance-v1',$2)")
            .bind(id).bind(sample).execute(&mut *tx).await.unwrap();
    }
    for (id, code) in [
        ("provider-000004", "request_cancelled"),
        ("provider-000003", "relay_timeout"),
        ("provider-000005", "settlement_pending"),
        ("provider-000006", "unrecognized_code"),
    ] {
        let observation = json!({
            "inbound_protocol": "chat",
            "error_code": code,
            "error_stage": null,
            "sse_frame": null,
        });
        sqlx::query("INSERT INTO core_charging.usage_events (request_id,event_id,detail) VALUES ($1,'relay-protocol:v1',$2)")
            .bind(id).bind(observation).execute(&mut *tx).await.unwrap();
    }
    tx.commit().await.unwrap();

    let (status, body) = endpoint(&f, "/api/log/self/stat", "").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["data"]["total_count"], 7);
    assert_eq!(body["data"]["pending_count"], 7);
    assert_eq!(body["data"]["error_count"], 4);
    assert_eq!(body["data"]["reserved_credits"], 7);

    let (status, body) = endpoint(&f, "/api/log/self", "status=error").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let items = body["data"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 4);
    assert_eq!(items[0]["request_result"], "disconnected");
    assert_eq!(items[1]["request_result"], "error");
    assert_eq!(items[1]["status_code"], 200);
    assert_eq!(items[2]["status_code"], 503);
    assert_eq!(items[3]["status_code"], 404);
    assert!(
        items
            .iter()
            .all(|item| item["billing_basis"] == "incomplete"
                && item["settlement_status"] == "pending"
                && item["quota"].is_null()
                && item.get("relay_diagnostics").is_none())
    );
    let (status, body) = endpoint(&f, "/api/log/self", "status=pending").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["data"]["total"], 7);
}

#[sqlx::test(migrations = false)]
async fn shared_usage_streams_past_100000_without_silent_truncation(pool: PgPool) {
    let f = fixture(&pool).await;
    requests(&f, "selected-", 100000, f.now).await;
    let (status, body) = endpoint(&f, "/api/log/self", "page_size=1").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["data"]["total"], 100000);
    requests(&f, "extra-", 1, f.now).await;
    let (status, body) = endpoint(&f, "/api/log/self", "page_size=1").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["data"]["total"], 100001);
    let (status, body) = endpoint(&f, "/api/log/self/stat", "page_size=1").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["data"]["incomplete_count"], 100001);
    assert_eq!(body["data"]["reserved_credits"], 100001);
    let (status, body) = endpoint(&f, "/api/data/self", "page_size=1").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["data"], json!([]));

    let self_secret = f.secret.clone();
    let admin = IdentityStore::from_pool(pool.clone())
        .bootstrap_user(900, 5)
        .await
        .unwrap();
    let admin_fixture = Fixture {
        secret: admin.secret,
        ..f
    };
    let (status, body) = endpoint(&admin_fixture, "/core/v1/usage/admin/logs", "page_size=1").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["data"]["total"], 100001);
    let response = router(UsageStore::new(pool.clone()))
        .oneshot(
            HttpRequest::builder()
                .uri(format!(
                    "/core/v1/usage/admin/export.csv?start_timestamp={}&end_timestamp={}",
                    admin_fixture.now - 60,
                    admin_fixture.now
                ))
                .header("authorization", format!("Bearer {}", admin_fixture.secret))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let csv = to_bytes(response.into_body(), 32 * 1024 * 1024)
        .await
        .unwrap();
    assert_eq!(csv.iter().filter(|&&byte| byte == b'\n').count(), 100002);

    let mut tx = pool.begin().await.unwrap();
    let self_context = crate::assistant_tools_core::context::from_session(&mut tx, &self_secret)
        .await
        .unwrap();
    let self_summary = assistant_summary_in_transaction(
        &mut tx,
        &self_context,
        &crate::assistant_tools_core::account::UsageSummaryArgs::default(),
    )
    .await
    .unwrap();
    assert_eq!(self_summary["scope"], "self");
    assert_eq!(
        self_summary["coverage"]["native_requests_validated"],
        100001
    );
    assert_eq!(self_summary["incomplete_native_requests"], 100001);
    let admin_context =
        crate::assistant_tools_core::context::from_session(&mut tx, &admin_fixture.secret)
            .await
            .unwrap();
    let admin_summary = assistant_summary_in_transaction(
        &mut tx,
        &admin_context,
        &crate::assistant_tools_core::account::UsageSummaryArgs {
            user_id: Some(7),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(admin_summary["scope"], "administrator_target");
    assert_eq!(
        admin_summary["coverage"]["native_requests_validated"],
        100001
    );
    assert_eq!(admin_summary["incomplete_native_requests"], 100001);
    tx.commit().await.unwrap();

    // Corruption in the 100001st, non-page request must still fail closed.
    commands(&admin_fixture, "extra-", 1, true).await;
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SET TRANSACTION ISOLATION LEVEL SERIALIZABLE")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("UPDATE core_charging.ledger_commands SET command=jsonb_set(command,'{actor_user_id}','8') WHERE request_id='extra-000001'").execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    let (status, body) = endpoint(&admin_fixture, "/core/v1/usage/admin/logs", "page_size=1").await;
    assert_ne!(status, StatusCode::OK, "{body}");
    assert!(body.get("data").is_none());
    let mut tx = pool.begin().await.unwrap();
    let context = crate::assistant_tools_core::context::from_session(&mut tx, &self_secret)
        .await
        .unwrap();
    assert!(
        assistant_summary_in_transaction(
            &mut tx,
            &context,
            &crate::assistant_tools_core::account::UsageSummaryArgs::default()
        )
        .await
        .is_err()
    );
    tx.rollback().await.unwrap();
}

#[sqlx::test(migrations = false)]
async fn native_admin_and_self_exports_share_filters_and_authorization(pool: PgPool) {
    let f = fixture(&pool).await;
    requests(&f, "mine-", 1, f.now).await;
    let identity = IdentityStore::from_pool(pool.clone());
    let admin = identity.bootstrap_user(900, 5).await.unwrap();
    let other = identity.bootstrap_user(8, 0).await.unwrap();
    let other_owner = identity
        .authorize(&other.secret)
        .await
        .unwrap()
        .owner_account_id;
    let other_key = identity
        .issue_key(
            &other.secret,
            Account {
                kind: AccountKind::Personal,
                id: 8,
            },
            FundingPolicy::new_personal_key(),
            3600,
        )
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SET TRANSACTION ISOLATION LEVEL SERIALIZABLE")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(r#"INSERT INTO core_charging.requests(id,actor_user_id,key_id,owner_account_id,payer_account_id,fingerprint,worker_digest,spec_digest,price,authorized_at,lease_until,hard_deadline,state,reserved)
      SELECT 'other-request',8,$1,$2,$2,fingerprint,worker_digest,spec_digest,price,authorized_at,lease_until,hard_deadline,state,reserved
      FROM core_charging.requests WHERE id='mine-000001'"#)
        .bind(other_key.id).bind(other_owner).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    let app = router(UsageStore::new(pool.clone()));
    async fn read(app: Router, secret: &str, path: &str) -> (StatusCode, String) {
        let response = app
            .oneshot(
                HttpRequest::builder()
                    .uri(path)
                    .header("authorization", format!("Bearer {secret}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
        (status, String::from_utf8(bytes.to_vec()).unwrap())
    }
    let query = format!(
        "start_timestamp={}&end_timestamp={}&model_name=test-model&group=default",
        f.now - 60,
        f.now
    );
    let (status, body) = read(
        app.clone(),
        &admin.secret,
        &format!("/core/v1/usage/admin/logs?{query}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let body: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(body["data"]["total"], 2);
    for (secret, endpoint, expected) in [
        (&f.secret, "/core/v1/usage/self/export.csv", "mine-000001"),
        (
            &other.secret,
            "/core/v1/usage/self/export.csv",
            "other-request",
        ),
    ] {
        let (status, csv) = read(app.clone(), secret, &format!("{endpoint}?{query}")).await;
        assert_eq!(status, StatusCode::OK, "{csv}");
        assert_eq!(csv.split("\r\n").filter(|line| !line.is_empty()).count(), 2);
        assert!(csv.contains(expected));
    }
    for path in ["logs", "stats", "export.csv"] {
        for secret in [&f.secret, &other_key.secret] {
            let (status, _) = read(
                app.clone(),
                secret,
                &format!("/core/v1/usage/admin/{path}?{query}"),
            )
            .await;
            assert_eq!(status, StatusCode::FORBIDDEN);
        }
    }
    let filtered = format!("{query}&request_id=mine-000001");
    let (_, body) = read(
        app.clone(),
        &admin.secret,
        &format!("/core/v1/usage/admin/logs?{filtered}"),
    )
    .await;
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["data"]["total"],
        1
    );
    let (_, body) = read(
        app.clone(),
        &admin.secret,
        &format!("/core/v1/usage/admin/stats?{filtered}"),
    )
    .await;
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["data"]["incomplete_count"],
        1
    );
    let (_, csv) = read(
        app.clone(),
        &admin.secret,
        &format!("/core/v1/usage/admin/export.csv?{filtered}"),
    )
    .await;
    assert!(csv.contains("mine-000001"));
    assert!(!csv.contains("other-request"));
    let (status, _) = read(
        app.clone(),
        &f.secret,
        &format!("/core/v1/usage/self/export.csv?{query}&page_size=20"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, body) = read(
        app,
        &admin.secret,
        &format!("/core/v1/usage/admin/logs?{query}&username=missing-user"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["data"]["total"],
        0
    );
}

#[sqlx::test(migrations = false)]
async fn personal_archive_hint_preserves_native_logs_and_strict_history(pool: PgPool) {
    let f = fixture(&pool).await;
    let path = "/api/log/self";
    let (_, native) = endpoint(&f, path, "page_size=1").await;
    assert!(native["data"].get("history_unmapped").is_none());
    sqlx::query(
        "INSERT INTO core_history.sources(contract_version,source_archive_sha256,mapping_sha256,
         source_namespace,observed_at,complete)
         VALUES('core.history-source.v1',repeat('a',64),repeat('b',64),'prior',1700000000,true)",
    )
    .execute(&pool)
    .await
    .unwrap();
    let (status, native) = endpoint(&f, path, "page_size=1").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(native["data"]["history_unmapped"], true);
    assert_eq!(native["data"]["total"], 0);
    let store = crate::history_read::HistoryStore::new(pool.clone());
    let query = crate::history_read::HistoryQuery::default();
    let read = || {
        store.read(
            &f.secret,
            crate::history_read::ReadRoute::SelfSession,
            &query,
        )
    };
    assert_eq!(
        read().await.unwrap_err(),
        crate::history_read::HistoryError::Unavailable
    );
    sqlx::query(
        "INSERT INTO core_history.scope_receipts
         SELECT source_id,7,$1,NULL,source_archive_sha256,mapping_sha256,repeat('c',64),false
         FROM core_history.sources",
    )
    .bind(f.owner)
    .execute(&pool)
    .await
    .unwrap();
    let (_, partial) = endpoint(&f, path, "page_size=1").await;
    assert!(partial["data"].get("history_unmapped").is_none());
    assert_eq!(
        read().await.unwrap_err(),
        crate::history_read::HistoryError::Unavailable
    );
    sqlx::query("UPDATE core_history.scope_receipts SET complete=true")
        .execute(&pool)
        .await
        .unwrap();
    let (_, covered) = endpoint(&f, path, "page_size=1").await;
    assert!(covered["data"].get("history_unmapped").is_none());
    assert_eq!(read().await.unwrap().total, 0);
    sqlx::query("ALTER TABLE core_history.scope_receipts RENAME TO archived_receipts")
        .execute(&pool)
        .await
        .unwrap();
    let (status, native) = endpoint(&f, path, "page_size=1").await;
    assert_eq!(status, StatusCode::OK);
    assert!(native["data"].get("history_unmapped").is_none());
}
