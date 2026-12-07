use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Request, StatusCode},
};
use lmm_core::{
    accounts::{Account, AccountKind},
    funding::FundingPolicy,
    identity::{AgePublicKeyError, IdentityStore},
    legacy_auth::{self, LegacyAuthConfig},
};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const ORIGIN: &str = "http://api.lmm.local";

async fn fresh(pool: PgPool) -> IdentityStore {
    let store = IdentityStore::from_pool(pool.clone()).with_registration_enabled(true);
    store.init_database().await.unwrap();
    sqlx::raw_sql(sqlx::AssertSqlSafe(lmm_core::abuse::SCHEMA))
        .execute(&pool)
        .await
        .unwrap();
    store.check_schema().await.unwrap();
    store
}

fn app(store: IdentityStore) -> Router {
    let config = LegacyAuthConfig::new(ORIGIN, &[43; 32])
        .unwrap()
        .with_insecure_local_http()
        .unwrap();
    legacy_auth::router(store, config)
}

async fn call(
    app: &Router,
    method: &str,
    path: &str,
    body: Option<Value>,
    bearer: Option<&str>,
) -> (StatusCode, HeaderMap, Value) {
    let mut request = Request::builder().method(method).uri(path);
    if method == "POST" {
        request = request.header("origin", ORIGIN);
    }
    if let Some(bearer) = bearer {
        request = request.header("authorization", format!("Bearer {bearer}"));
    }
    let body = if let Some(body) = body {
        request = request.header("content-type", "application/json");
        Body::from(body.to_string())
    } else {
        Body::empty()
    };
    let response = app
        .clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, headers, value)
}

#[sqlx::test(migrations = false)]
async fn existing_and_new_users_have_stable_keys_without_identity_writes(pool: PgPool) {
    let unconfigured = fresh(pool.clone()).await;
    unconfigured.bootstrap_user(101, 0).await.unwrap();
    assert_eq!(
        unconfigured.age_public_key(101).await,
        Err(AgePublicKeyError::Unavailable)
    );
    let store = unconfigured.with_age_master_key(vec![7; 32]).unwrap();
    store.bootstrap_user(202, 0).await.unwrap();
    let counts_sql = "SELECT (SELECT count(*) FROM core_identity.users), (SELECT count(*) FROM core_identity.accounts), (SELECT count(*) FROM core_identity.credentials), (SELECT count(*) FROM core_identity.audit)";
    let before: (i64, i64, i64, i64) = sqlx::query_as(counts_sql).fetch_one(&pool).await.unwrap();
    let existing = store.age_public_key(101).await.unwrap();
    let new = store.age_public_key(202).await.unwrap();
    assert_ne!(existing.age_public_key, new.age_public_key);
    let reopened = IdentityStore::from_pool(pool.clone())
        .with_age_master_key(vec![7; 32])
        .unwrap();
    assert_eq!(existing, reopened.age_public_key(101).await.unwrap());
    let wrong_root = IdentityStore::from_pool(pool.clone())
        .with_age_master_key(vec![8; 32])
        .unwrap();
    assert_ne!(
        existing.age_public_key,
        wrong_root.age_public_key(101).await.unwrap().age_public_key
    );
    for missing in [i64::MIN, -1, 0, 999] {
        assert_eq!(
            store.age_public_key(missing).await,
            Err(AgePublicKeyError::NotFound)
        );
    }
    let after: (i64, i64, i64, i64) = sqlx::query_as(counts_sql).fetch_one(&pool).await.unwrap();
    assert_eq!(before, after);
    sqlx::query("UPDATE core_identity.user_profiles SET display_name='Renamed' WHERE user_id=101")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(existing, store.age_public_key(101).await.unwrap());
}

#[sqlx::test(migrations = false)]
async fn public_directory_is_minimal_and_self_keeps_browser_authority(pool: PgPool) {
    let store = fresh(pool.clone())
        .await
        .with_age_master_key(vec![7; 32])
        .unwrap();
    let router = app(store.clone());
    let (status, _, _) = call(
        &router,
        "POST",
        "/api/user/register",
        Some(json!({"username":"age-user","password":"abc12345","accepted_legal":true})),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, login) = call(
        &router,
        "POST",
        "/api/user/login",
        Some(json!({"username":"age-user","password":"abc12345"})),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let user_id = login["data"]["user"]["id"].as_i64().unwrap();
    let access = login["data"]["access_token"].as_str().unwrap();
    let path = format!("/api/user/age-public-key/{user_id}");
    let (status, headers, public) = call(&router, "GET", &path, None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["cache-control"], "no-store");
    assert!(headers.get("set-cookie").is_none());
    let expected = store.age_public_key(user_id).await.unwrap();
    assert_eq!(public["data"], serde_json::to_value(&expected).unwrap());
    assert_eq!(public["data"].as_object().unwrap().len(), 2);
    assert!(!public.to_string().contains("AGE-SECRET-KEY-"));
    let (status, _, profile) = call(&router, "GET", "/api/user/self", None, Some(access)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(profile["data"]["age_public_key"], expected.age_public_key);
    assert!(!profile.to_string().contains("AGE-SECRET-KEY-"));
    assert_eq!(
        call(&router, "GET", "/api/user/self", None, None).await.0,
        StatusCode::UNAUTHORIZED
    );
    let api_key = store
        .issue_key(
            access,
            Account {
                kind: AccountKind::Personal,
                id: user_id,
            },
            FundingPolicy::new_personal_key(),
            3600,
        )
        .await
        .unwrap();
    assert_eq!(
        call(
            &router,
            "GET",
            "/api/user/self",
            None,
            Some(&api_key.secret)
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    for path in [
        "/api/user/age-public-key/0",
        "/api/user/age-public-key/-1",
        "/api/user/age-public-key/not-a-user",
        "/api/user/age-public-key/9223372036854775808",
        "/api/user/age-public-key/999999",
    ] {
        let (status, _, body) = call(&router, "GET", path, None, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["code"], "AGE_PUBLIC_KEY_NOT_FOUND");
        assert!(body.get("data").is_none());
    }
    let unconfigured = app(IdentityStore::from_pool(pool.clone()));
    let (status, _, missing) = call(&unconfigured, "GET", &path, None, None).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(missing["code"], "AGE_PUBLIC_KEY_UNAVAILABLE");
    let (status, _, profile) =
        call(&unconfigured, "GET", "/api/user/self", None, Some(access)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(profile["data"].get("age_public_key").is_none());
    sqlx::query("UPDATE core_identity.users SET active=FALSE WHERE id=$1")
        .bind(user_id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        call(&router, "GET", &path, None, None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(&router, "GET", "/api/user/self", None, Some(access))
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    sqlx::query("UPDATE core_identity.users SET active=TRUE WHERE id=$1")
        .bind(user_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE core_identity.accounts SET active=FALSE WHERE id=(SELECT personal_account_id FROM core_identity.users WHERE id=$1)")
        .bind(user_id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        call(&router, "GET", &path, None, None).await.0,
        StatusCode::NOT_FOUND
    );
}
