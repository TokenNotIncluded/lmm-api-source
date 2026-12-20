use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Request, StatusCode},
};
use lmm_core::{
    accounts::{Account, AccountKind},
    funding::FundingPolicy,
    identity::{IdentityError, IdentityStore, LoginRequest},
    legacy_auth::{self, LegacyAuthConfig},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tower::ServiceExt;

#[sqlx::test(migrations = false)]
async fn unsupported_registration_email_is_rejected_before_identity_writes(pool: PgPool) {
    use lmm_core::identity::{BrowserAuth, BrowserAuthError, BrowserRegistration};
    let (store, app) = setup(pool.clone()).await;
    let counts_sql = "SELECT (SELECT count(*) FROM core_identity.users), (SELECT count(*) FROM core_identity.accounts), (SELECT count(*) FROM core_identity.password_logins), (SELECT count(*) FROM core_identity.user_profiles), (SELECT count(*) FROM core_identity.credentials), (SELECT count(*) FROM core_identity.audit)";
    let before: (i64, i64, i64, i64, i64, i64) =
        sqlx::query_as(counts_sql).fetch_one(&pool).await.unwrap();
    for email in ["person@example.invalid", " person@example.invalid "] {
        let (status, headers, body) = call(
            &app,
            "POST",
            "/api/user/register",
            Some(json!({
                "username":"email-request", "password":"abc12345",
                "accepted_legal":true, "email":email
            })),
            &[],
        )
        .await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body["code"], "AUTH_REGISTRATION_FEATURE_UNAVAILABLE");
        assert_eq!(body["success"], false);
        assert!(body.get("data").is_none());
        assert!(headers.get("set-cookie").is_none());
        assert_eq!(headers["cache-control"], "no-store");
    }
    let browser = BrowserAuth::new(store, &[43; 32]).unwrap();
    assert!(matches!(
        browser
            .register(&BrowserRegistration {
                username: "direct-email",
                password: "abc12345",
                email: "person@example.invalid",
            })
            .await,
        Err(BrowserAuthError::Identity(IdentityError::Forbidden))
    ));
    // HTTP rate-limit observations may change. Identity data must not.
    let after: (i64, i64, i64, i64, i64, i64) =
        sqlx::query_as(counts_sql).fetch_one(&pool).await.unwrap();
    assert_eq!(before, after);
    register(&app, "no-email").await;
    let (_, bundle) = login(&app, "no-email").await;
    assert_eq!(bundle["user"]["email"], "");
}

const ORIGIN: &str = "http://api.lmm.local";
fn config() -> LegacyAuthConfig {
    LegacyAuthConfig::new(ORIGIN, &[43; 32])
        .unwrap()
        .with_insecure_local_http()
        .unwrap()
}
async fn setup(pool: PgPool) -> (IdentityStore, Router) {
    let store = IdentityStore::from_pool(pool.clone()).with_registration_enabled(true);
    store.init_database().await.unwrap();
    // Explicit installer-owned fixture: management/user projection reads abuse.
    sqlx::raw_sql(sqlx::AssertSqlSafe(lmm_core::abuse::SCHEMA))
        .execute(&pool)
        .await
        .unwrap();
    store.check_schema().await.unwrap();
    let app = legacy_auth::router(store.clone(), config());
    (store, app)
}
async fn call(
    app: &Router,
    method: &str,
    path: &str,
    body: Option<Value>,
    headers: &[(&str, &str)],
) -> (StatusCode, HeaderMap, Value) {
    let mut builder = Request::builder().method(method).uri(path);
    if method == "POST" {
        builder = builder.header("origin", ORIGIN)
    }
    for (name, value) in headers {
        builder = builder.header(*name, *value)
    }
    let body = if let Some(body) = body {
        builder = builder.header("content-type", "application/json");
        Body::from(body.to_string())
    } else {
        Body::empty()
    };
    let response = app
        .clone()
        .oneshot(builder.body(body).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), 65536).await.unwrap();
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, headers, value)
}
fn cookie(headers: &HeaderMap) -> String {
    headers["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned()
}
async fn register(app: &Router, name: &str) -> Value {
    let response = call(
        app,
        "POST",
        "/api/user/register",
        Some(json!({"username":name,"password":"abc12345","accepted_legal":true})),
        &[],
    )
    .await;
    assert_eq!(response.0, StatusCode::OK, "{:?}", response.2);
    assert!(response.1.get("set-cookie").is_none());
    assert!(response.2.get("data").is_none());
    response.2
}
async fn login(app: &Router, name: &str) -> (HeaderMap, Value) {
    let (status, headers, body) = call(
        app,
        "POST",
        "/api/user/login",
        Some(json!({"username":name,"password":"abc12345"})),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    (headers, body["data"].clone())
}

#[sqlx::test(migrations = false)]
async fn web_session_defaults_share_one_clock_and_enforce_thirty_day_limit(pool: PgPool) {
    let (store, _) = setup(pool.clone()).await;
    let credential = store.bootstrap_user(1, 0).await.unwrap();
    sqlx::query("UPDATE core_identity.credentials SET expires_at=statement_timestamp()+interval '15 minutes' WHERE id=$1")
        .bind(credential.id)
        .execute(&pool)
        .await
        .unwrap();
    let sid = "e".repeat(64);
    // Delay row creation inside this statement: a wall-clock default cannot
    // accidentally pass the equality check just because evaluation was fast.
    let (created_at_statement_start, same_activity_clock, exact_lifetime): (bool, bool, bool) =
        sqlx::query_as(
            "WITH delay AS MATERIALIZED (SELECT pg_sleep(0.01))
             INSERT INTO core_identity.web_sessions
                 (sid,user_id,user_version,current_credential_id,refresh_digest,ip,user_agent)
             SELECT $1,c.user_id,c.user_version,c.id,$2,'',''
             FROM core_identity.credentials c CROSS JOIN delay WHERE c.id=$3
             RETURNING created_at=statement_timestamp(),last_active_at=created_at,
                       expires_at=created_at+interval '30 days'",
        )
        .bind(&sid)
        .bind(vec![7_u8; 32])
        .bind(credential.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(created_at_statement_start);
    assert!(same_activity_clock);
    assert!(exact_lifetime);

    let error = sqlx::query(
        "UPDATE core_identity.web_sessions
         SET expires_at=created_at+interval '30 days 1 microsecond' WHERE sid=$1",
    )
    .bind(&sid)
    .execute(&pool)
    .await
    .unwrap_err();
    assert_eq!(
        error.as_database_error().unwrap().code().as_deref(),
        Some("23514")
    );
    let still_exact: bool = sqlx::query_scalar(
        "SELECT expires_at=created_at+interval '30 days'
         FROM core_identity.web_sessions WHERE sid=$1",
    )
    .bind(&sid)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(still_exact);
}

#[sqlx::test(migrations = false)]
async fn browser_password_cookie_refresh_and_logout_flow(pool: PgPool) {
    let (store, app) = setup(pool.clone()).await;
    register(&app, "小明").await;
    let wrong = call(
        &app,
        "POST",
        "/api/user/login",
        Some(json!({"username":"小明","password":"wrong"})),
        &[],
    )
    .await;
    assert_eq!(wrong.0, StatusCode::UNAUTHORIZED);
    let (headers, bundle) = login(&app, "小明").await;
    assert_eq!(headers["cache-control"], "no-store");
    let raw = headers["set-cookie"].to_str().unwrap();
    assert!(raw.contains("Path=/api/user/auth"));
    assert!(raw.contains("HttpOnly"));
    assert!(raw.contains("SameSite=Strict"));
    assert!(!raw.contains("Secure"));
    let original_cookie = cookie(&headers);
    let sid = bundle["session"]["sid"].as_str().unwrap();
    let access = bundle["access_token"].as_str().unwrap();
    assert_eq!(sid.len(), 64);
    assert_ne!(access, original_cookie.split_once('=').unwrap().1);
    assert_eq!(bundle["token_type"], "Bearer");
    assert_eq!(bundle["user"]["username"], "小明");
    assert_eq!(bundle["user"]["role"], 1);
    assert!(bundle["user"].get("quota").is_none());
    for field in [
        "current",
        "login_method",
        "ip",
        "user_agent",
        "created_at",
        "last_active_at",
        "expires_at",
    ] {
        assert!(bundle["session"].get(field).is_some(), "{field}")
    }
    let ttl = bundle["access_expires_at"].as_i64().unwrap()
        - bundle["session"]["created_at"].as_i64().unwrap();
    assert!((898..=901).contains(&ttl));
    let bearer = format!("Bearer {access}");
    let current = call(
        &app,
        "GET",
        "/api/user/self",
        None,
        &[("authorization", &bearer)],
    )
    .await;
    assert_eq!(current.0, StatusCode::OK);
    assert_eq!(current.2["data"]["id"], bundle["user"]["id"]);
    let refresh_headers = [
        ("cookie", original_cookie.as_str()),
        ("x-auth-session", sid),
    ];
    let (a, b) = tokio::join!(
        call(
            &app,
            "POST",
            "/api/user/auth/refresh",
            None,
            &refresh_headers
        ),
        call(
            &app,
            "POST",
            "/api/user/auth/refresh",
            None,
            &refresh_headers
        )
    );
    assert_eq!(a.0, StatusCode::OK, "{:?}", a.2);
    assert_eq!(b.0, StatusCode::OK, "{:?}", b.2);
    assert_eq!(cookie(&a.1), cookie(&b.1));
    assert_eq!(a.2["data"]["access_token"], b.2["data"]["access_token"]);
    assert_eq!(a.2["data"]["session"]["sid"], sid);
    assert!(store.authorize(access).await.is_err());
    let updated_cookie = cookie(&a.1);
    let next_access = a.2["data"]["access_token"].as_str().unwrap();
    assert!(store.authorize(next_access).await.is_ok());
    let logout = call(
        &app,
        "POST",
        "/api/user/auth/logout",
        None,
        &[("cookie", &updated_cookie), ("x-auth-session", sid)],
    )
    .await;
    assert_eq!(logout.0, StatusCode::OK);
    assert!(
        logout.1["set-cookie"]
            .to_str()
            .unwrap()
            .contains("Max-Age=0")
    );
    assert!(store.authorize(next_access).await.is_err());
    let expired = call(
        &app,
        "POST",
        "/api/user/auth/refresh",
        None,
        &[("cookie", &updated_cookie)],
    )
    .await;
    assert_eq!(expired.0, StatusCode::UNAUTHORIZED);
    assert_eq!(expired.2["code"], "AUTH_SESSION_REVOKED");
    assert_eq!(
        call(
            &app,
            "POST",
            "/api/user/auth/logout",
            None,
            &[("cookie", &updated_cookie)]
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        call(&app, "POST", "/api/user/auth/logout", None, &[])
            .await
            .0,
        StatusCode::OK
    );
}
#[sqlx::test(migrations = false)]
async fn refresh_mismatch_unknown_and_old_replay_have_separate_effects(pool: PgPool) {
    let (store, app) = setup(pool.clone()).await;
    register(&app, "alice").await;
    let (headers, bundle) = login(&app, "alice").await;
    let original = cookie(&headers);
    let sid = bundle["session"]["sid"].as_str().unwrap();
    let access = bundle["access_token"].as_str().unwrap();
    let mismatch = call(
        &app,
        "POST",
        "/api/user/auth/refresh",
        None,
        &[("cookie", &original), ("x-auth-session", "another-login")],
    )
    .await;
    assert_eq!(mismatch.0, StatusCode::CONFLICT);
    assert_eq!(mismatch.2["code"], "AUTH_SESSION_MISMATCH");
    assert!(mismatch.1.get("set-cookie").is_none());
    assert!(store.authorize(access).await.is_ok());
    let forged = format!("new_api_refresh={sid}.lmmr_{}", "f".repeat(64));
    let invalid = call(
        &app,
        "POST",
        "/api/user/auth/refresh",
        None,
        &[("cookie", &forged)],
    )
    .await;
    assert_eq!(invalid.0, StatusCode::UNAUTHORIZED);
    assert!(store.authorize(access).await.is_ok());
    let renewed = call(
        &app,
        "POST",
        "/api/user/auth/refresh",
        None,
        &[("cookie", &original)],
    )
    .await;
    assert_eq!(renewed.0, StatusCode::OK);
    let current = renewed.2["data"]["access_token"].as_str().unwrap();
    sqlx::query("UPDATE core_identity.web_sessions SET previous_valid_until=clock_timestamp()-interval '1 second' WHERE sid=$1").bind(sid).execute(&pool).await.unwrap();
    let reuse = call(
        &app,
        "POST",
        "/api/user/auth/refresh",
        None,
        &[("cookie", &original)],
    )
    .await;
    assert_eq!(reuse.0, StatusCode::UNAUTHORIZED);
    assert_eq!(reuse.2["code"], "AUTH_SESSION_REVOKED");
    assert!(store.authorize(current).await.is_err());
}
#[sqlx::test(migrations = false)]
async fn browser_credentials_cannot_escalate_via_native_refresh_or_api_keys(pool: PgPool) {
    let (store, app) = setup(pool.clone()).await;
    register(&app, "bob").await;
    let (headers, bundle) = login(&app, "bob").await;
    let access = bundle["access_token"].as_str().unwrap();
    let principal = store.authorize(access).await.unwrap();
    sqlx::query("INSERT INTO core_identity.developer_access(user_id,granted,source_reference) VALUES ($1,TRUE,'synthetic-test-grant')")
        .bind(principal.user_id).execute(&pool).await.unwrap();
    assert!(matches!(
        store.refresh_session(access).await,
        Err(IdentityError::Forbidden)
    ));
    let key = store
        .issue_key(
            access,
            Account {
                kind: AccountKind::Personal,
                id: principal.user_id,
            },
            FundingPolicy::new_personal_key(),
            3600,
        )
        .await
        .unwrap();
    let bearer = format!("Bearer {}", key.secret);
    let self_response = call(
        &app,
        "GET",
        "/api/user/self",
        None,
        &[("authorization", &bearer)],
    )
    .await;
    assert_eq!(self_response.0, StatusCode::FORBIDDEN);
    assert_eq!(
        call(
            &app,
            "GET",
            "/api/user/self",
            None,
            &[("cookie", &cookie(&headers))]
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    store.logout(access).await.unwrap();
    assert!(store.authorize(access).await.is_err());
    assert_eq!(
        call(
            &app,
            "POST",
            "/api/user/auth/refresh",
            None,
            &[("cookie", &cookie(&headers))]
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    assert!(store.authorize(&key.secret).await.is_ok());
}
#[sqlx::test(migrations = false)]
async fn imported_bcrypt_username_email_and_policy_are_preserved(pool: PgPool) {
    let (store, app) = setup(pool.clone()).await;
    let bootstrap = store.bootstrap_user(773, 5).await.unwrap();
    store.logout(&bootstrap.secret).await.unwrap();
    let hash = bcrypt::hash("abc12345", 4).unwrap();
    sqlx::query("INSERT INTO core_identity.password_logins(login_name,user_id,password_hash) VALUES ('legacy-773',773,$1)").bind(&hash).execute(&pool).await.unwrap();
    sqlx::query("UPDATE core_identity.user_profiles SET username='旧用户',display_name='真实名字',email='old@example.test',email_login_allowed=TRUE,legacy_bcrypt_allowed=TRUE,password_login_allowed=TRUE WHERE user_id=773").execute(&pool).await.unwrap();
    let (_, bundle) = login(&app, "old@example.test").await;
    assert_eq!(bundle["user"]["id"], 773);
    assert_eq!(bundle["user"]["username"], "旧用户");
    assert_eq!(bundle["user"]["display_name"], "真实名字");
    assert_eq!(bundle["user"]["role"], 10);
    let upgraded: String = sqlx::query_scalar(
        "SELECT password_hash FROM core_identity.password_logins WHERE user_id=773",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(upgraded.starts_with("$argon2id$"));
    assert_ne!(hash, upgraded);
    let allowed: bool = sqlx::query_scalar(
        "SELECT legacy_bcrypt_allowed FROM core_identity.user_profiles WHERE user_id=773",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(!allowed);
    sqlx::query(
        "UPDATE core_identity.user_profiles SET second_factor_required=TRUE WHERE user_id=773",
    )
    .execute(&pool)
    .await
    .unwrap();
    let denied = call(
        &app,
        "POST",
        "/api/user/login",
        Some(json!({"username":"旧用户","password":"abc12345"})),
        &[],
    )
    .await;
    // An imported enforced policy with no usable native factor remains
    // unavailable; a valid password must neither bypass it nor mint a flow.
    assert_eq!(denied.0, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(denied.2["code"], "MFA_UNAVAILABLE");
    assert!(denied.2.get("data").is_none());
    assert!(denied.1.get("set-cookie").is_none());
    assert!(
        store
            .login(&LoginRequest {
                login_name: "legacy-773".into(),
                password: "abc12345".into()
            })
            .await
            .is_err()
    );
    sqlx::query("UPDATE core_identity.user_profiles SET second_factor_required=FALSE,password_login_allowed=FALSE WHERE user_id=773").execute(&pool).await.unwrap();
    assert!(
        store
            .login(&LoginRequest {
                login_name: "legacy-773".into(),
                password: "abc12345".into()
            })
            .await
            .is_err()
    );
}
#[sqlx::test(migrations = false)]
async fn origin_ambiguity_and_registration_are_fail_closed(pool: PgPool) {
    let (_, app) = setup(pool.clone()).await;
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/user/register")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"username":"a","password":"abc12345","accepted_legal":true}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let duplicate_origin = call(
        &app,
        "POST",
        "/api/user/register",
        Some(json!({"username":"a","password":"abc12345","accepted_legal":true})),
        &[("origin", "http://evil.test")],
    )
    .await;
    assert_eq!(duplicate_origin.0, StatusCode::FORBIDDEN);
    register(&app, "a").await;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM core_identity.accounts")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
    let duplicate = call(
        &app,
        "POST",
        "/api/user/register",
        Some(json!({"username":"a","password":"abc12345","accepted_legal":true})),
        &[],
    )
    .await;
    assert_eq!(duplicate.0, StatusCode::CONFLICT);
    let after: i64 = sqlx::query_scalar("SELECT count(*) FROM core_identity.accounts")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(after, 1);
    let (headers, bundle) = login(&app, "a").await;
    let cookie = cookie(&headers);
    let duplicate_cookie = format!("{cookie}; {cookie}");
    assert_eq!(
        call(
            &app,
            "POST",
            "/api/user/auth/refresh",
            None,
            &[("cookie", &duplicate_cookie)]
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    let access = bundle["access_token"].as_str().unwrap();
    let duplicate_bearer = format!("Bearer {access}");
    assert_eq!(
        call(
            &app,
            "GET",
            "/api/user/self",
            None,
            &[
                ("authorization", &duplicate_bearer),
                ("authorization", &duplicate_bearer)
            ]
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert!(
        LegacyAuthConfig::new("http://evil.test", &[1; 32])
            .unwrap()
            .with_insecure_local_http()
            .is_err()
    );
    assert!(LegacyAuthConfig::new(ORIGIN, &[1; 8]).is_err());
}
#[sqlx::test(migrations = false)]
async fn family_expiry_and_disable_apply_to_native_authority_too(pool: PgPool) {
    let (store, app) = setup(pool.clone()).await;
    register(&app, "carol").await;
    let (headers, bundle) = login(&app, "carol").await;
    let access = bundle["access_token"].as_str().unwrap();
    let user = bundle["user"]["id"].as_i64().unwrap();
    sqlx::query("UPDATE core_identity.users SET active=FALSE WHERE id=$1")
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    assert!(store.authorize(access).await.is_err());
    assert_eq!(
        call(
            &app,
            "POST",
            "/api/user/auth/refresh",
            None,
            &[("cookie", &cookie(&headers))]
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    sqlx::query("UPDATE core_identity.users SET active=TRUE WHERE id=$1")
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    let (headers, bundle) = login(&app, "carol").await;
    let access = bundle["access_token"].as_str().unwrap();
    let sid = bundle["session"]["sid"].as_str().unwrap();
    sqlx::query("UPDATE core_identity.web_sessions SET created_at=clock_timestamp()-interval '8 days',expires_at=clock_timestamp()+interval '10 days' WHERE sid=$1").bind(sid).execute(&pool).await.unwrap();
    assert!(store.authorize(access).await.is_err());
    assert_eq!(
        call(
            &app,
            "POST",
            "/api/user/auth/refresh",
            None,
            &[("cookie", &cookie(&headers))]
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    let digests: Vec<Vec<u8>> =
        sqlx::query_scalar("SELECT refresh_digest FROM core_identity.web_sessions")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert!(digests.iter().all(|hash| hash.len() == 32));
    assert!(
        !digests
            .iter()
            .any(|hash| hash == &Sha256::digest(access.as_bytes()).to_vec())
    );
}

#[sqlx::test(migrations = false)]
async fn consent_email_alias_and_policy_changes_are_enforced(pool: PgPool) {
    let (store, app) = setup(pool.clone()).await;
    for consent in [None, Some(false)] {
        let mut body = json!({"username":"consent","password":"abc12345"});
        if let Some(consent) = consent {
            body["accepted_legal"] = json!(consent);
        }
        let denied = call(&app, "POST", "/api/user/register", Some(body), &[]).await;
        assert_eq!(denied.0, StatusCode::BAD_REQUEST);
        assert_eq!(denied.2["code"], "AUTH_LEGAL_ACCEPTANCE_REQUIRED");
    }
    let registered=call(&app,"POST","/api/user/register",Some(json!({"username":"owner","password":"abc12345","accepted_legal":true,"email":"unverified@test.tld"})),&[]).await;
    assert_eq!(registered.0, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        registered.2["code"],
        "AUTH_REGISTRATION_FEATURE_UNAVAILABLE"
    );
    assert!(registered.1.get("set-cookie").is_none());
    register(&app, "owner").await;
    let (_, bundle) = login(&app, "owner").await;
    assert_eq!(bundle["user"]["email"], "");
    assert_eq!(
        call(
            &app,
            "POST",
            "/api/user/login",
            Some(json!({"username":"unverified@test.tld","password":"abc12345"})),
            &[]
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    let id = bundle["user"]["id"].as_i64().unwrap();
    sqlx::query("UPDATE core_identity.user_profiles SET email='a@b.test',email_login_allowed=TRUE WHERE user_id=$1").bind(id).execute(&pool).await.unwrap();
    let collision = call(
        &app,
        "POST",
        "/api/user/register",
        Some(json!({"username":"a@b.test","password":"abc12345","accepted_legal":true})),
        &[],
    )
    .await;
    assert_eq!(collision.0, StatusCode::CONFLICT);
    let (_, alias) = login(&app, "a@b.test").await;
    assert_eq!(alias["user"]["id"], id);
    let access = alias["access_token"].as_str().unwrap();
    assert!(store.authorize(access).await.is_ok());
    sqlx::query(
        "UPDATE core_identity.user_profiles SET second_factor_required=TRUE WHERE user_id=$1",
    )
    .bind(id)
    .execute(&pool)
    .await
    .unwrap();
    assert!(store.authorize(access).await.is_err());
}

#[sqlx::test(migrations = false)]
async fn verified_email_login_accepts_original_case_without_guessing_an_owner(pool: PgPool) {
    let (_, app) = setup(pool.clone()).await;
    let input = "A.B+Tag@Example.TEST";
    let email = "a.b+tag@example.test";
    register(&app, "case-owner").await;
    let (_, bundle) = login(&app, "case-owner").await;
    let owner = bundle["user"]["id"].as_i64().unwrap();
    sqlx::query(
        "UPDATE core_identity.user_profiles SET email=$2,email_login_allowed=TRUE,email_version=1
         WHERE user_id=$1",
    )
    .bind(owner)
    .bind(email)
    .execute(&pool)
    .await
    .unwrap();

    let attempt = |name: &str, password: &str| {
        call(
            &app,
            "POST",
            "/api/user/login",
            Some(json!({"username":name,"password":password})),
            &[],
        )
    };
    let assert_denied = |(status, headers, body): (StatusCode, HeaderMap, Value)| {
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["code"], "AUTH_UNAUTHORIZED");
        assert!(headers.get("set-cookie").is_none());
    };
    // Legacy permission alone keeps the original exact alias.
    assert_eq!(login(&app, email).await.1["user"]["id"], owner);
    assert_denied(attempt(input, "abc12345").await);
    sqlx::query(
        "INSERT INTO core_identity.email_addresses(email_key,user_id,state,email_version,verified_at)
         VALUES ($1,$2,'verified',1,clock_timestamp())",
    )
    .bind(email)
    .bind(owner)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(login(&app, input).await.1["user"]["id"], owner);
    assert_denied(attempt(input, "incorrect password").await);
    assert_denied(attempt(&format!("\t{input}"), "abc12345").await);

    sqlx::query(
        "UPDATE core_identity.user_profiles SET email_login_allowed=FALSE WHERE user_id=$1",
    )
    .bind(owner)
    .execute(&pool)
    .await
    .unwrap();
    assert_denied(attempt(input, "abc12345").await);
    sqlx::query("UPDATE core_identity.user_profiles SET email_login_allowed=TRUE WHERE user_id=$1")
        .bind(owner)
        .execute(&pool)
        .await
        .unwrap();

    // A distinct exact username and the verified mailbox now name two owners.
    register(&app, input).await;
    assert_denied(attempt(input, "abc12345").await);
    // An exact username remains another owner's identifier even if that account
    // signs in only through an external identity and has no local verifier.
    sqlx::query("DELETE FROM core_identity.password_logins WHERE user_id=(SELECT user_id FROM core_identity.user_profiles WHERE username=$1)")
        .bind(input).execute(&pool).await.unwrap();
    assert_denied(attempt(input, "abc12345").await);
    assert_eq!(login(&app, "case-owner").await.1["user"]["id"], owner);
}

#[sqlx::test(migrations = false)]
async fn email_login_resolves_imported_aliases_and_current_verified_owners(pool: PgPool) {
    let (_, app) = setup(pool.clone()).await;
    register(&app, "mail-owner").await;
    let owner = login(&app, "mail-owner").await.1["user"]["id"]
        .as_i64()
        .unwrap();
    let original = "Old+Alias@Example.TEST";
    let key = "old+alias@example.test";
    let denied = |name: &str| {
        call(
            &app,
            "POST",
            "/api/user/login",
            Some(json!({"username":name, "password":"abc12345"})),
            &[],
        )
    };
    let check_denied = |(status, headers, body): (StatusCode, HeaderMap, Value)| {
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["code"], "AUTH_UNAUTHORIZED");
        assert!(headers.get("set-cookie").is_none());
    };

    // legacy_cutover_import preserves the profile bytes and records the trimmed,
    // lowercase mailbox for an unambiguous legacy owner, without verifying mail.
    sqlx::query(
        "UPDATE core_identity.user_profiles SET email=$2,email_login_allowed=TRUE WHERE user_id=$1",
    )
    .bind(owner)
    .bind(format!(" {original} "))
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO core_identity.email_addresses(email_key,user_id,state,email_version)
        VALUES ($1,$2,'legacy_unverified',0)",
    )
    .bind(key)
    .bind(owner)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(login(&app, original).await.1["user"]["id"], owner);
    check_denied(denied(key).await);

    // An authority row must still match the opted-in profile and its generation.
    sqlx::query("UPDATE core_identity.email_addresses SET state='verified',email_version=1,verified_at=clock_timestamp() WHERE email_key=$1")
        .bind(key).execute(&pool).await.unwrap();
    check_denied(denied(original).await);
    sqlx::query("UPDATE core_identity.user_profiles SET email_version=1 WHERE user_id=$1")
        .bind(owner)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(login(&app, key).await.1["user"]["id"], owner);
    assert_eq!(login(&app, original).await.1["user"]["id"], owner);
    sqlx::query(
        "UPDATE core_identity.user_profiles SET email='other@example.test' WHERE user_id=$1",
    )
    .bind(owner)
    .execute(&pool)
    .await
    .unwrap();
    check_denied(denied(key).await);
    check_denied(denied("other@example.test").await);
    sqlx::query("UPDATE core_identity.user_profiles SET email=$2,email_login_allowed=FALSE WHERE user_id=$1")
        .bind(owner).bind(key).execute(&pool).await.unwrap();
    check_denied(denied(key).await);

    // Exact text cannot override a stale generation, a conflict or another owner.
    sqlx::query("UPDATE core_identity.user_profiles SET email_login_allowed=TRUE,email_version=2 WHERE user_id=$1")
        .bind(owner).execute(&pool).await.unwrap();
    check_denied(denied(key).await);
    sqlx::query("UPDATE core_identity.email_addresses SET user_id=NULL,state='conflict',verified_at=NULL WHERE email_key=$1")
        .bind(key).execute(&pool).await.unwrap();
    check_denied(denied(key).await);
    register(&app, "another-owner").await;
    let other = login(&app, "another-owner").await.1["user"]["id"]
        .as_i64()
        .unwrap();
    sqlx::query("UPDATE core_identity.email_addresses SET user_id=$2,state='verified',verified_at=clock_timestamp() WHERE email_key=$1")
        .bind(key).bind(other).execute(&pool).await.unwrap();
    check_denied(denied(key).await);
    assert_eq!(login(&app, "mail-owner").await.1["user"]["id"], owner);
}

#[sqlx::test(migrations = false)]
async fn invalid_cookie_recovers_valid_bearer_logout_and_mutation_races_do_not_deadlock(
    pool: PgPool,
) {
    let (store, app) = setup(pool.clone()).await;
    register(&app, "racer").await;
    let (_, bundle) = login(&app, "racer").await;
    let access = bundle["access_token"].as_str().unwrap();
    let bearer = format!("Bearer {access}");
    let sid = bundle["session"]["sid"].as_str().unwrap();
    let result = call(
        &app,
        "POST",
        "/api/user/auth/logout",
        None,
        &[
            ("cookie", "new_api_refresh=invalid"),
            ("authorization", &bearer),
            ("x-auth-session", sid),
        ],
    )
    .await;
    assert_eq!(result.0, StatusCode::OK);
    assert!(
        result.1["set-cookie"]
            .to_str()
            .unwrap()
            .contains("Max-Age=0")
    );
    assert!(store.authorize(access).await.is_err());
    for _ in 0..3 {
        let (headers, bundle) = login(&app, "racer").await;
        let cookie = cookie(&headers);
        let access = bundle["access_token"].as_str().unwrap().to_owned();
        let bearer = format!("Bearer {access}");
        let sid = bundle["session"]["sid"].as_str().unwrap();
        let logout_headers = [("authorization", bearer.as_str()), ("x-auth-session", sid)];
        let refresh_headers = [("cookie", cookie.as_str()), ("x-auth-session", sid)];
        let (logout, refresh) = tokio::join!(
            call(&app, "POST", "/api/user/auth/logout", None, &logout_headers),
            call(
                &app,
                "POST",
                "/api/user/auth/refresh",
                None,
                &refresh_headers
            )
        );
        assert_eq!(logout.0, StatusCode::OK, "{:?}", logout.2);
        assert!(
            matches!(refresh.0, StatusCode::OK | StatusCode::UNAUTHORIZED),
            "{:?}",
            refresh.2
        );
        let final_cookie = if refresh.0 == StatusCode::OK {
            cookie_from(&refresh.1)
        } else {
            cookie.clone()
        };
        assert_eq!(
            call(
                &app,
                "POST",
                "/api/user/auth/refresh",
                None,
                &[("cookie", &final_cookie)]
            )
            .await
            .0,
            StatusCode::UNAUTHORIZED,
            "Logout must revoke the family regardless of the refresh winner"
        );
    }
}
fn cookie_from(headers: &HeaderMap) -> String {
    cookie(headers)
}

#[sqlx::test(migrations = false)]
async fn historical_bearer_logout_revokes_stable_family_after_refresh(pool: PgPool) {
    let (store, app) = setup(pool.clone()).await;
    register(&app, "history").await;
    let (original_headers, original_bundle) = login(&app, "history").await;
    let original_cookie = cookie(&original_headers);
    let old_access = original_bundle["access_token"].as_str().unwrap();
    let sid = original_bundle["session"]["sid"].as_str().unwrap();
    let old_digest = Sha256::digest(old_access.as_bytes());
    let old_id: i64 =
        sqlx::query_scalar("SELECT id FROM core_identity.credentials WHERE digest=$1")
            .bind(old_digest.to_vec())
            .fetch_one(&pool)
            .await
            .unwrap();
    let renewed = call(
        &app,
        "POST",
        "/api/user/auth/refresh",
        None,
        &[("cookie", &original_cookie)],
    )
    .await;
    assert_eq!(renewed.0, StatusCode::OK);
    let renewed_cookie = cookie(&renewed.1);
    let new_access = renewed.2["data"]["access_token"].as_str().unwrap();
    assert!(store.authorize(old_access).await.is_err());
    assert!(store.refresh_session(old_access).await.is_err());
    assert!(store.authorize(new_access).await.is_ok());
    let old_bearer = format!("Bearer {old_access}");
    let binding: (String, i64, bool, bool, i64, i64, Vec<u8>) = sqlx::query_as("SELECT m.sid,s.current_credential_id,c.revoked_at IS NOT NULL,c.expires_at>clock_timestamp(),floor(extract(epoch FROM c.expires_at))::bigint,floor(extract(epoch FROM clock_timestamp()))::bigint,nc.digest FROM core_identity.credentials c JOIN core_identity.web_session_credentials m ON m.credential_id=c.id JOIN core_identity.web_sessions s ON s.sid=m.sid JOIN core_identity.credentials nc ON nc.id=s.current_credential_id WHERE c.id=$1 AND c.digest=$2")
        .bind(old_id).bind(old_digest.to_vec()).fetch_one(&pool).await.unwrap();
    assert_eq!(binding.0, sid);
    assert_ne!(old_id, binding.1);
    assert!(binding.2 && binding.3);
    let current_digest = Sha256::digest(new_access.as_bytes());
    assert_eq!(binding.6, current_digest.to_vec());
    let old_digest_hex = format!("{:x}", axum::body::Bytes::copy_from_slice(&old_digest));
    let current_digest_hex = format!("{:x}", axum::body::Bytes::copy_from_slice(&current_digest));
    eprintln!(
        "historical logout binding: old_id={old_id} old_sha256={old_digest_hex} old_expires_at={} observed_at={} current_id={} current_sha256={current_digest_hex} sid={sid}",
        binding.4, binding.5, binding.1
    );
    let old_self = call(
        &app,
        "GET",
        "/api/user/self",
        None,
        &[("authorization", &old_bearer)],
    )
    .await;
    assert_eq!(old_self.0, StatusCode::UNAUTHORIZED);
    let deletion = call(
        &app,
        "DELETE",
        &format!("/api/user/sessions/{sid}"),
        None,
        &[
            ("origin", ORIGIN),
            ("authorization", &old_bearer),
            ("x-auth-session", sid),
        ],
    )
    .await;
    assert_eq!(deletion.0, StatusCode::UNAUTHORIZED);
    assert!(deletion.1.get("set-cookie").is_none());
    let live: bool = sqlx::query_scalar(
        "SELECT revoked_at IS NULL FROM core_identity.web_sessions WHERE sid=$1",
    )
    .bind(sid)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(live);
    assert!(store.authorize(new_access).await.is_ok());
    register(&app, "history-other").await;
    let (other_headers, other_bundle) = login(&app, "history-other").await;
    let other_sid = other_bundle["session"]["sid"].as_str().unwrap();
    let other_access = other_bundle["access_token"].as_str().unwrap();
    let wrong = call(
        &app,
        "POST",
        "/api/user/auth/logout",
        None,
        &[
            ("authorization", &old_bearer),
            ("x-auth-session", other_sid),
        ],
    )
    .await;
    assert_eq!(wrong.0, StatusCode::CONFLICT);
    assert_eq!(wrong.2["code"], "AUTH_SESSION_MISMATCH");
    assert!(wrong.1.get("set-cookie").is_none());
    assert!(store.authorize(new_access).await.is_ok());
    assert!(store.authorize(other_access).await.is_ok());
    let logout = call(
        &app,
        "POST",
        "/api/user/auth/logout",
        None,
        &[("authorization", &old_bearer), ("x-auth-session", sid)],
    )
    .await;
    assert_eq!(logout.0, StatusCode::OK);
    assert_eq!(logout.2["data"]["revoked_sid"], sid);
    assert!(store.authorize(other_access).await.is_ok());
    let other_refresh = call(
        &app,
        "POST",
        "/api/user/auth/refresh",
        None,
        &[("cookie", &cookie(&other_headers))],
    )
    .await;
    assert_eq!(other_refresh.0, StatusCode::OK);
    assert!(store.authorize(new_access).await.is_err());
    assert!(store.authorize(old_access).await.is_err());
    let revoked = call(
        &app,
        "POST",
        "/api/user/auth/refresh",
        None,
        &[("cookie", &renewed_cookie)],
    )
    .await;
    assert_eq!(revoked.0, StatusCode::UNAUTHORIZED);
    assert_eq!(revoked.2["code"], "AUTH_SESSION_REVOKED");
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM core_identity.web_session_credentials WHERE sid=$1",
    )
    .bind(sid)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(count, 2);
}

#[sqlx::test(migrations = false)]
async fn logout_history_never_accepts_unknown_expired_key_or_other_sid(pool: PgPool) {
    let (store, app) = setup(pool.clone()).await;
    register(&app, "limits").await;
    let (headers, bundle) = login(&app, "limits").await;
    let original_cookie = cookie(&headers);
    let original_access = bundle["access_token"].as_str().unwrap();
    let sid = bundle["session"]["sid"].as_str().unwrap();
    let user = bundle["user"]["id"].as_i64().unwrap();
    let renewed = call(
        &app,
        "POST",
        "/api/user/auth/refresh",
        None,
        &[("cookie", &original_cookie)],
    )
    .await;
    assert_eq!(renewed.0, StatusCode::OK);
    let mut current_cookie = cookie(&renewed.1);
    let current_access = renewed.2["data"]["access_token"].as_str().unwrap();
    let wrong_sid = call(
        &app,
        "POST",
        "/api/user/auth/logout",
        None,
        &[
            ("authorization", &format!("Bearer {original_access}")),
            ("x-auth-session", "caller-selected-family"),
        ],
    )
    .await;
    assert_eq!(wrong_sid.0, StatusCode::CONFLICT);
    assert_eq!(wrong_sid.2["code"], "AUTH_SESSION_MISMATCH");
    assert!(wrong_sid.1.get("set-cookie").is_none());
    assert!(store.authorize(current_access).await.is_ok());
    sqlx::query("INSERT INTO core_identity.developer_access(user_id,granted,source_reference) VALUES ($1,TRUE,'synthetic-test-grant')")
        .bind(user).execute(&pool).await.unwrap();
    let key = store
        .issue_key(
            current_access,
            Account {
                kind: AccountKind::Personal,
                id: user,
            },
            FundingPolicy::new_personal_key(),
            3600,
        )
        .await
        .unwrap();
    assert!(
        sqlx::query(
            "INSERT INTO core_identity.web_session_credentials(credential_id,sid) VALUES ($1,$2)"
        )
        .bind(key.id)
        .bind(sid)
        .execute(&pool)
        .await
        .is_err()
    );
    assert!(
        sqlx::query("DELETE FROM core_identity.web_session_credentials WHERE sid=$1")
            .bind(sid)
            .execute(&pool)
            .await
            .is_err()
    );
    assert!(
        sqlx::query("TRUNCATE core_identity.web_session_credentials")
            .execute(&pool)
            .await
            .is_err()
    );
    let (other_headers, other_bundle) = login(&app, "limits").await;
    let other_sid = other_bundle["session"]["sid"].as_str().unwrap();
    let other_access = other_bundle["access_token"].as_str().unwrap();
    assert!(sqlx::query("UPDATE core_identity.web_session_credentials SET sid=$2 WHERE credential_id=(SELECT id FROM core_identity.credentials WHERE digest=$1)").bind(Sha256::digest(original_access.as_bytes()).to_vec()).bind(other_sid).execute(&pool).await.is_err());
    for token in [format!("lmms_{}", "d".repeat(64)), key.secret.clone()] {
        let response = call(
            &app,
            "POST",
            "/api/user/auth/logout",
            None,
            &[
                ("authorization", &format!("Bearer {token}")),
                ("x-auth-session", sid),
            ],
        )
        .await;
        assert_eq!(response.0, StatusCode::OK);
        assert!(response.2["data"]["revoked_sid"].is_null());
        let probe = call(
            &app,
            "POST",
            "/api/user/auth/refresh",
            None,
            &[("cookie", &current_cookie)],
        )
        .await;
        assert_eq!(probe.0, StatusCode::OK);
        current_cookie = cookie(&probe.1);
        assert!(store.authorize(other_access).await.is_ok());
    }
    sqlx::query("UPDATE core_identity.credentials SET expires_at=clock_timestamp()-interval '1 second' WHERE digest=$1").bind(Sha256::digest(original_access.as_bytes()).to_vec()).execute(&pool).await.unwrap();
    let expired = call(
        &app,
        "POST",
        "/api/user/auth/logout",
        None,
        &[
            ("authorization", &format!("Bearer {original_access}")),
            ("x-auth-session", sid),
        ],
    )
    .await;
    assert_eq!(expired.0, StatusCode::OK);
    assert!(expired.2["data"]["revoked_sid"].is_null());
    assert_eq!(
        call(
            &app,
            "POST",
            "/api/user/auth/refresh",
            None,
            &[("cookie", &current_cookie)]
        )
        .await
        .0,
        StatusCode::OK
    );
    assert!(store.authorize(other_access).await.is_ok());
    assert_eq!(
        call(
            &app,
            "POST",
            "/api/user/auth/logout",
            None,
            &[("cookie", &cookie(&other_headers))]
        )
        .await
        .0,
        StatusCode::OK
    );
}

#[sqlx::test(migrations = false)]
async fn logout_receipt_is_absent_without_actual_family_proof(pool: PgPool) {
    let (store, app) = setup(pool).await;
    register(&app, "receipt-proof").await;
    let (headers, bundle) = login(&app, "receipt-proof").await;
    let access = bundle["access_token"].as_str().unwrap();
    let sid = bundle["session"]["sid"].as_str().unwrap();
    let unknown = format!("new_api_refresh={}.lmmr_{}", "0".repeat(64), "d".repeat(64));
    let invalid = format!("new_api_refresh={sid}.lmmr_{}", "e".repeat(64));
    for candidate in [None, Some(unknown.as_str()), Some(invalid.as_str())] {
        let request_headers: Vec<(&str, &str)> = candidate
            .into_iter()
            .map(|value| ("cookie", value))
            .collect();
        let response = call(
            &app,
            "POST",
            "/api/user/auth/logout",
            None,
            &request_headers,
        )
        .await;
        assert_eq!(response.0, StatusCode::OK);
        assert_eq!(response.2["success"], true);
        assert!(response.2["data"]["revoked_sid"].is_null());
        assert!(store.authorize(access).await.is_ok());
    }
    let response = call(
        &app,
        "POST",
        "/api/user/auth/logout",
        None,
        &[("cookie", &cookie(&headers)), ("x-auth-session", sid)],
    )
    .await;
    assert_eq!(response.0, StatusCode::OK);
    assert_eq!(response.2["data"]["revoked_sid"], sid);
    assert!(store.authorize(access).await.is_err());
}

#[sqlx::test(migrations = false)]
async fn recovery_email_status_is_self_only_and_requires_current_verified_authority(pool: PgPool) {
    let (_, app) = setup(pool.clone()).await;
    register(&app, "recovery-first").await;
    register(&app, "recovery-second").await;
    let (_, first) = login(&app, "recovery-first").await;
    let (_, second) = login(&app, "recovery-second").await;
    let first_id = first["user"]["id"].as_i64().unwrap();
    let first_bearer = format!("Bearer {}", first["access_token"].as_str().unwrap());
    let second_bearer = format!("Bearer {}", second["access_token"].as_str().unwrap());
    let self_path = "/api/user/self";
    let anon = call(&app, "GET", self_path, None, &[]).await;
    assert_eq!(anon.0, StatusCode::UNAUTHORIZED);
    assert!(anon.2.get("data").is_none());
    sqlx::raw_sql(
        "ALTER TABLE core_identity.user_profiles ADD COLUMN IF NOT EXISTS email_version BIGINT NOT NULL DEFAULT 0;
         CREATE TABLE IF NOT EXISTS core_identity.email_addresses (
            email_key TEXT PRIMARY KEY, user_id BIGINT UNIQUE REFERENCES core_identity.users(id),
            state TEXT NOT NULL, email_version BIGINT NOT NULL, verified_at TIMESTAMPTZ
         );",
    )
    .execute(&pool)
    .await
    .unwrap();
    let status = async |bearer: &str| {
        let (code, headers, body) =
            call(&app, "GET", self_path, None, &[("authorization", bearer)]).await;
        assert_eq!(code, StatusCode::OK);
        assert_eq!(headers["cache-control"], "no-store");
        body["data"]["recovery_email_verified"].as_bool().unwrap()
    };
    sqlx::query("UPDATE core_identity.user_profiles SET email='fixture@example.test',email_login_allowed=TRUE WHERE user_id=$1")
        .bind(first_id).execute(&pool).await.unwrap();
    assert!(!status(&first_bearer).await);
    assert!(!status(&second_bearer).await);
    sqlx::query("INSERT INTO core_identity.email_addresses(email_key,user_id,state,email_version) VALUES ('fixture@example.test',$1,'legacy_unverified',0)")
        .bind(first_id).execute(&pool).await.unwrap();
    assert!(!status(&first_bearer).await);
    sqlx::query("UPDATE core_identity.email_addresses SET state='verified',email_version=1,verified_at=now() WHERE user_id=$1")
        .bind(first_id).execute(&pool).await.unwrap();
    assert!(!status(&first_bearer).await);
    sqlx::query("UPDATE core_identity.user_profiles SET email_version=1 WHERE user_id=$1")
        .bind(first_id)
        .execute(&pool)
        .await
        .unwrap();
    assert!(status(&first_bearer).await);
    assert!(!status(&second_bearer).await);
    sqlx::query(
        "UPDATE core_identity.user_profiles SET email='fixture@example.test' WHERE user_id=$1",
    )
    .bind(second["user"]["id"].as_i64().unwrap())
    .execute(&pool)
    .await
    .unwrap();
    assert!(!status(&first_bearer).await);
    assert!(!status(&second_bearer).await);
}
