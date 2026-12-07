//! Author regressions: SQLx-owned PostgreSQL and newly registered synthetic users.
//! No production account, preconfigured credential, network provider, or skipped case.
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use lmm_core::{
    core_schema,
    identity::{
        BrowserAuth, BrowserBundle, BrowserLoginOutcome, BrowserRegistration,
        BrowserSessionMetadata, IdentityError, IdentityStore,
        grants::{
            AuthorizationRequest, ConsentPage, LmmIssuer, LmmProfile, ReadError, RevokeForm,
            TokenForm, TokenWire,
        },
    },
    runtime_database::{self, RequiredCapabilities},
};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use std::time::Duration;
use totp_rs::{Algorithm, Builder, Secret};

#[path = "common/runtime.rs"]
mod runtime;

const ISSUER: &str = "https://issuer.example.test";
const RESOURCE: &str = "https://issuer.example.test/api/oauth2";
const REDIRECT: &str = "http://127.0.0.1:38423/oauth/lmm/callback";
const PASSWORD: &str = "test passphrase";
const VERIFIER: &str = "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ-._~";

struct Fixture {
    store: IdentityStore,
    browser: BrowserAuth,
    session: BrowserBundle,
    issuer: LmmIssuer,
    user: i64,
}

fn profile() -> LmmProfile {
    LmmProfile::new(ISSUER, vec!["default".into(), "private".into()]).unwrap()
}

async fn fixture(pool: &PgPool) -> Fixture {
    core_schema::init(pool).await.unwrap();
    let store = IdentityStore::from_pool(pool.clone())
        .with_registration_enabled(true)
        .with_mfa_keys("test".into(), vec![("test".into(), vec![47; 32])])
        .unwrap();
    let browser = BrowserAuth::new(store.clone(), &[43; 32]).unwrap();
    browser
        .register(&BrowserRegistration {
            username: "alice",
            password: PASSWORD,
            email: "",
        })
        .await
        .unwrap();
    let user: i64 = sqlx::query_scalar(
        "SELECT user_id FROM core_identity.user_profiles WHERE username='alice'",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    // Installation-owner fixture operations precede browser authentication.
    sqlx::query("INSERT INTO core_identity.developer_access(user_id,granted,source_reference) VALUES ($1,TRUE,'synthetic-oauth-test')")
        .bind(user).execute(pool).await.unwrap();
    sqlx::raw_sql(r#"
        INSERT INTO routing_price_versions(version,document) VALUES(1,'{"version":1}');
        INSERT INTO routing_config_versions(version,price_version,document) VALUES(1,1,'{"version":1}');
        INSERT INTO routing_groups(version,name,enabled) VALUES
            (1,'default',TRUE),(1,'private',TRUE),(1,'disabled',FALSE);
        UPDATE routing_price_versions SET sealed=TRUE WHERE version=1;
        UPDATE routing_config_versions SET sealed=TRUE WHERE version=1;
        UPDATE routing_active_release SET config_version=1;
    "#).execute(pool).await.unwrap();
    for group in ["default", "private", "disabled"] {
        sqlx::query("INSERT INTO core_identity.user_routing_groups(user_id,group_name,source_reference) VALUES ($1,$2,'synthetic-oauth-test')")
            .bind(user).bind(group).execute(pool).await.unwrap();
    }
    let session = browser
        .login("alice", PASSWORD, &BrowserSessionMetadata::default())
        .await
        .unwrap();
    let issuer = LmmIssuer::open(store.clone(), profile(), 900, 86400)
        .await
        .unwrap();
    Fixture {
        store,
        browser,
        session,
        issuer,
        user,
    }
}

fn request() -> AuthorizationRequest {
    AuthorizationRequest {
        response_type: "code".into(),
        client_id: "lmm".into(),
        redirect_uri: REDIRECT.into(),
        scope: "catalog:read balance:read".into(),
        resource: RESOURCE.into(),
        code_challenge: URL_SAFE_NO_PAD.encode(Sha256::digest(VERIFIER.as_bytes())),
        code_challenge_method: "S256".into(),
        state: "synthetic-state".into(),
    }
}

fn group_scope(group: &str) -> String {
    format!("group:{}", URL_SAFE_NO_PAD.encode(group.as_bytes()))
}

async fn consent_page(issuer: &LmmIssuer, cookie: &str) -> ConsentPage {
    let first = issuer.begin(request()).await.unwrap();
    assert!(first.account.is_none());
    let page = issuer
        .continue_authorization(&first.binding, &first.csrf, Some(cookie))
        .await
        .unwrap();
    assert_eq!(page.account.as_deref(), Some("alice"));
    assert_eq!(page.groups, ["default", "private"]);
    page
}

async fn authorization_code(issuer: &LmmIssuer, cookie: &str) -> String {
    let page = consent_page(issuer, cookie).await;
    let result = issuer
        .consent(&page.binding, &page.csrf, Some(cookie), true)
        .await
        .unwrap();
    let url = reqwest::Url::parse(&result.uri).unwrap();
    assert_eq!(url.origin().ascii_serialization(), "http://127.0.0.1:38423");
    assert_eq!(url.path(), "/oauth/lmm/callback");
    let pairs: Vec<_> = url.query_pairs().collect();
    assert_eq!(pairs.iter().filter(|(k, _)| k == "code").count(), 1);
    assert_eq!(
        pairs.iter().find(|(k, _)| k == "state").unwrap().1,
        "synthetic-state"
    );
    assert_eq!(pairs.iter().find(|(k, _)| k == "iss").unwrap().1, ISSUER);
    pairs
        .iter()
        .find(|(k, _)| k == "code")
        .unwrap()
        .1
        .to_string()
}

fn code_form(code: &str) -> TokenForm {
    TokenForm {
        grant_type: "authorization_code".into(),
        client_id: "lmm".into(),
        resource: RESOURCE.into(),
        code: Some(code.into()),
        redirect_uri: Some(REDIRECT.into()),
        code_verifier: Some(VERIFIER.into()),
        refresh_token: None,
        scope: None,
    }
}

fn refresh_form(refresh: &str, scope: Option<String>) -> TokenForm {
    TokenForm {
        grant_type: "refresh_token".into(),
        client_id: "lmm".into(),
        resource: RESOURCE.into(),
        code: None,
        redirect_uri: None,
        code_verifier: None,
        refresh_token: Some(refresh.into()),
        scope,
    }
}

async fn exchange(issuer: &LmmIssuer, form: TokenForm) -> Result<TokenWire, IdentityError> {
    let input = form.validate(issuer.profile())?;
    issuer.token(input).await
}

async fn token(issuer: &LmmIssuer, cookie: &str) -> TokenWire {
    exchange(issuer, code_form(&authorization_code(issuer, cookie).await))
        .await
        .unwrap()
}

fn assert_canonical(value: &str, prefix: &str) {
    let raw = value
        .strip_prefix(prefix)
        .expect("wrong credential purpose prefix");
    assert_eq!(raw.len(), 43);
    let bytes = URL_SAFE_NO_PAD
        .decode(raw)
        .expect("noncanonical base64url credential");
    assert_eq!(bytes.len(), 32);
    // A boolean assertion avoids printing credentials if this fails.
    assert!(URL_SAFE_NO_PAD.encode(bytes) == raw);
}

async fn assert_consumed(pool: &PgPool, page: &ConsentPage) {
    let consumed: bool = sqlx::query_scalar(
        "SELECT consumed_at IS NOT NULL FROM core_oauth.authorization_requests WHERE binding_digest=$1",
    ).bind(Sha256::digest(page.binding.as_bytes()).to_vec()).fetch_one(pool).await.unwrap();
    assert!(consumed);
}

async fn assert_denied(issuer: &LmmIssuer, token: &TokenWire) {
    assert!(matches!(
        issuer.balance(&token.access_token).await,
        Err(ReadError::Identity(
            IdentityError::Unauthorized | IdentityError::Forbidden
        ))
    ));
    assert!(matches!(
        exchange(issuer, refresh_form(&token.refresh_token, None)).await,
        Err(IdentityError::Unauthorized | IdentityError::Forbidden)
    ));
}

async fn runtime_issuer(pool: &PgPool) -> (runtime::RuntimeRole, LmmIssuer) {
    let role = std::sync::Arc::new(runtime::RuntimeRole::create(pool).await);
    let setup_role = role.clone();
    let owner = pool.clone();
    let setup = tokio::spawn(async move {
        let role = setup_role;
        let (session_user, current_user): (String, String) =
            sqlx::query_as("SELECT session_user::text,current_user::text")
                .fetch_one(&role.pool)
                .await
                .expect("runtime identity query failed");
        assert!(
            session_user == role.name && current_user == role.name,
            "runtime session does not use the isolated role"
        );
        assert!(
            reqwest::Url::parse(&role.url)
                .map(|url| url.username() == role.name)
                .unwrap_or(false),
            "runtime URL does not select the isolated role"
        );
        role.optional("web_identity").await;
        // These are issuer-state privileges; policy tables remain SELECT-only.
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            r#"
        GRANT USAGE ON SCHEMA core_oauth,core_oauth_registry TO {0};
        GRANT SELECT ON core_oauth_registry.clients TO {0};
        GRANT SELECT ON core_oauth.contract TO {0};
        GRANT SELECT,INSERT ON core_oauth.authorization_requests,core_oauth.authorization_codes,
            core_oauth.families,core_oauth.access_tokens,core_oauth.refresh_tokens TO {0};
        GRANT UPDATE(consumed_at) ON core_oauth.authorization_requests,
            core_oauth.authorization_codes,core_oauth.refresh_tokens TO {0};
        GRANT UPDATE(scopes,revoked_at) ON core_oauth.families TO {0};
        GRANT EXECUTE ON FUNCTION core_oauth.readonly_scope_set(text[]) TO {0};
        GRANT EXECUTE ON FUNCTION core_oauth.client_scope_set(text,text[],boolean) TO {0};
    "#,
            role.name
        )))
        .execute(&owner)
        .await
        .unwrap();
        runtime_database::check(
            &role.pool,
            RequiredCapabilities {
                web_identity: true,
                oauth2: true,
                ..RequiredCapabilities::default()
            },
        )
        .await
        .unwrap();
        LmmIssuer::open(
            IdentityStore::from_pool(role.pool.clone()),
            profile(),
            900,
            86400,
        )
        .await
        .unwrap()
    })
    .await;
    let role = match std::sync::Arc::try_unwrap(role) {
        Ok(role) => role,
        Err(_) => panic!("runtime setup retained an unexpected role reference"),
    };
    match setup {
        Ok(issuer) => (role, issuer),
        Err(error) => {
            role.cleanup().await;
            std::panic::resume_unwind(error.into_panic());
        }
    }
}

#[sqlx::test(migrations = false)]
async fn code_exchange_enforces_canonical_pkce_and_exact_client_resource_redirect(pool: PgPool) {
    let f = fixture(&pool).await;
    for wrong in ["scope", "pkce", "redirect"] {
        let mut input = request();
        match wrong {
            "scope" => input.scope = "catalog:read balance:read models:invoke".into(),
            "pkce" => input.code_challenge_method = "plain".into(),
            _ => input.redirect_uri = "http://localhost:38423/oauth/lmm/callback".into(),
        }
        let expected = if wrong == "scope" {
            IdentityError::Forbidden
        } else {
            IdentityError::Invalid
        };
        assert!(
            matches!(f.issuer.begin(input).await, Err(error) if error == expected),
            "wrong refusal for authorization {wrong}"
        );
    }
    let code = authorization_code(&f.issuer, &f.session.refresh_token).await;
    assert_canonical(&code, "lmm_oc_");
    for wrong in ["client", "resource", "redirect", "verifier", "noncanonical"] {
        let mut form = code_form(&code);
        match wrong {
            "client" => form.client_id = "lmm-pi".into(),
            "resource" => form.resource = "https://other.example.test/api/oauth2".into(),
            "redirect" => {
                form.redirect_uri = Some("http://127.0.0.1:38424/oauth/lmm/callback".into())
            }
            "verifier" => form.code_verifier = Some("x".repeat(64)),
            _ => form.code = Some(format!("lmm_oc_{}B", "A".repeat(42))),
        }
        assert!(
            matches!(
                exchange(&f.issuer, form).await,
                Err(IdentityError::Unauthorized)
            ),
            "accepted mismatched {wrong}"
        );
        let consumed: bool = sqlx::query_scalar(
            "SELECT consumed_at IS NOT NULL FROM core_oauth.authorization_codes WHERE digest=$1",
        )
        .bind(Sha256::digest(code.as_bytes()).to_vec())
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(!consumed, "rejected input consumed the valid code");
    }
    let issued = exchange(&f.issuer, code_form(&code)).await.unwrap();
    assert_canonical(&issued.access_token, "lmm_at_");
    assert_canonical(&issued.refresh_token, "lmm_rt_");
    assert_eq!(issued.token_type, "Bearer");
    assert!((1..=900).contains(&issued.expires_in));
    assert!(issued.scope.split(' ').any(|s| s == group_scope("default")));
    assert!(issued.scope.split(' ').any(|s| s == group_scope("private")));
    assert!(!issued.scope.contains("models:invoke"));
    assert!(matches!(
        f.store.authorize(&issued.access_token).await,
        Err(IdentityError::Unauthorized)
    ));
    assert!(matches!(
        exchange(&f.issuer, code_form(&code)).await,
        Err(IdentityError::Unauthorized)
    ));
    let balance =
        serde_json::to_value(f.issuer.balance(&issued.access_token).await.unwrap()).unwrap();
    assert_eq!(balance["schema_version"], 2);
    assert_eq!(balance["currency"], "USD");
    assert_eq!(balance["quota"], 0);
    assert_eq!(balance["public_credit_balance"], "0");
}

#[sqlx::test(migrations = false)]
async fn refresh_shrinks_authority_and_lineage_replay_revokes_the_family(pool: PgPool) {
    let f = fixture(&pool).await;
    let first = token(&f.issuer, &f.session.refresh_token).await;
    let narrowed = format!("balance:read {}", group_scope("default"));
    let next = exchange(
        &f.issuer,
        refresh_form(&first.refresh_token, Some(narrowed.clone())),
    )
    .await
    .unwrap();
    assert!(next.scope == narrowed);
    assert!(f.issuer.balance(&first.access_token).await.is_ok());
    assert!(matches!(
        f.issuer.catalog(&first.access_token).await,
        Err(ReadError::Identity(IdentityError::Forbidden))
    ));
    let expanded = format!(
        "catalog:read balance:read {} {}",
        group_scope("default"),
        group_scope("private")
    );
    assert!(matches!(
        exchange(&f.issuer, refresh_form(&next.refresh_token, Some(expanded))).await,
        Err(IdentityError::Forbidden)
    ));
    assert!(f.issuer.balance(&next.access_token).await.is_ok());
    assert!(matches!(
        exchange(&f.issuer, refresh_form(&first.refresh_token, None)).await,
        Err(IdentityError::Unauthorized)
    ));
    assert_denied(&f.issuer, &next).await;
    assert_denied(&f.issuer, &first).await;
}

#[sqlx::test(migrations = false)]
async fn revocation_is_idempotent_bound_to_issuer_and_accepts_access_or_refresh(pool: PgPool) {
    let f = fixture(&pool).await;
    let first = token(&f.issuer, &f.session.refresh_token).await;
    let second = token(&f.issuer, &f.session.refresh_token).await;
    let other = LmmIssuer::open(
        f.store.clone(),
        LmmProfile::new("https://other.example.test", vec!["default".into()]).unwrap(),
        900,
        86400,
    )
    .await
    .unwrap();
    assert!(matches!(
        other.revoke(&first.access_token).await,
        Err(IdentityError::Unauthorized)
    ));
    assert!(f.issuer.balance(&first.access_token).await.is_ok());
    assert!(matches!(
        RevokeForm {
            client_id: "other".into(),
            token: first.access_token.clone(),
            token_type_hint: Some("access_token".into())
        }
        .validate(),
        Err(IdentityError::Invalid)
    ));
    f.issuer.revoke(&first.access_token).await.unwrap();
    f.issuer.revoke(&first.access_token).await.unwrap();
    assert_denied(&f.issuer, &first).await;
    assert!(f.issuer.balance(&second.access_token).await.is_ok());
    f.issuer.revoke(&second.refresh_token).await.unwrap();
    assert_denied(&f.issuer, &second).await;
    f.issuer
        .revoke(&format!("lmm_rt_{}", URL_SAFE_NO_PAD.encode([0u8; 32])))
        .await
        .unwrap();
}

#[sqlx::test(migrations = false)]
async fn consent_consumes_csrf_and_refuses_missing_cookie_or_incomplete_mfa(pool: PgPool) {
    let f = fixture(&pool).await;
    let before_enable = consent_page(&f.issuer, &f.session.refresh_token).await;
    let setup = f
        .browser
        .mfa_setup(f.session.data["access_token"].as_str().unwrap())
        .await
        .unwrap();
    let epoch: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&pool)
            .await
            .unwrap();
    let secret = Secret::try_from_base32(&setup.secret).unwrap();
    let code = Builder::new()
        .with_algorithm(Algorithm::SHA1)
        .with_digits(6)
        .with_step_duration(30)
        .with_skew(1)
        .with_secret(secret.as_bytes())
        .build()
        .unwrap()
        .generate(u64::try_from(epoch).unwrap())
        .to_string();
    let enabled = f
        .browser
        .mfa_enable(f.session.data["access_token"].as_str().unwrap(), &code)
        .await
        .unwrap();
    assert!(matches!(
        f.issuer
            .consent(
                &before_enable.binding,
                &before_enable.csrf,
                Some(&f.session.refresh_token),
                true
            )
            .await,
        Err(IdentityError::Unauthorized)
    ));
    assert_consumed(&pool, &before_enable).await;
    let page = consent_page(&f.issuer, &enabled.refresh_token).await;
    assert!(matches!(
        f.issuer
            .consent(&page.binding, &page.csrf, None, true)
            .await,
        Err(IdentityError::Unauthorized)
    ));
    assert_consumed(&pool, &page).await;
    assert!(matches!(
        f.issuer
            .consent(
                &page.binding,
                &page.csrf,
                Some(&enabled.refresh_token),
                true
            )
            .await,
        Err(IdentityError::Unauthorized)
    ));
    let challenge = match f
        .browser
        .login_with_mfa(
            "alice",
            PASSWORD,
            &BrowserSessionMetadata::default(),
            &"a".repeat(64),
        )
        .await
        .unwrap()
    {
        BrowserLoginOutcome::Challenge(challenge) => challenge,
        BrowserLoginOutcome::Disabled(_) => panic!("unexpected disabled account"),
        BrowserLoginOutcome::Session(_) => panic!("required factor was bypassed"),
    };
    let first = f.issuer.begin(request()).await.unwrap();
    let anonymous = f
        .issuer
        .continue_authorization(&first.binding, &first.csrf, Some(&challenge.flow_token))
        .await
        .unwrap();
    assert!(anonymous.account.is_none());
    assert!(matches!(
        f.issuer
            .consent(
                &anonymous.binding,
                &anonymous.csrf,
                Some(&challenge.flow_token),
                true
            )
            .await,
        Err(IdentityError::Unauthorized)
    ));
    assert_consumed(&pool, &anonymous).await;
    let families: i64 = sqlx::query_scalar("SELECT count(*) FROM core_oauth.families")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(families, 0);
    // Only the completed browser authentication can issue the final grant.
    assert_canonical(
        &authorization_code(&f.issuer, &enabled.refresh_token).await,
        "lmm_oc_",
    );
}

#[sqlx::test(migrations = false)]
async fn committed_group_revocation_denies_pending_code_and_existing_tokens(pool: PgPool) {
    let f = fixture(&pool).await;
    let issued = token(&f.issuer, &f.session.refresh_token).await;
    let code = authorization_code(&f.issuer, &f.session.refresh_token).await;
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("UPDATE core_identity.user_routing_groups SET enabled=FALSE WHERE user_id=$1 AND group_name='private'")
        .bind(f.user).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    assert!(matches!(
        exchange(&f.issuer, code_form(&code)).await,
        Err(IdentityError::Unauthorized)
    ));
    assert_denied(&f.issuer, &issued).await;
}

#[sqlx::test(migrations = false)]
async fn committed_developer_revocation_denies_pending_code_and_existing_tokens(pool: PgPool) {
    let f = fixture(&pool).await;
    let issued = token(&f.issuer, &f.session.refresh_token).await;
    let code = authorization_code(&f.issuer, &f.session.refresh_token).await;
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("UPDATE core_identity.developer_access SET granted=FALSE WHERE user_id=$1")
        .bind(f.user)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert!(matches!(
        exchange(&f.issuer, code_form(&code)).await,
        Err(IdentityError::Unauthorized)
    ));
    assert_denied(&f.issuer, &issued).await;
}

#[sqlx::test(migrations = false)]
async fn normal_runtime_role_keeps_policy_identity_immutable_for_full_grant_lifecycle(
    pool: PgPool,
) {
    let f = fixture(&pool).await;
    let (role, issuer) = runtime_issuer(&pool).await;
    // Clean the role even when the assertions in this author test panic.
    let runtime_pool = role.pool.clone();
    let checks = tokio::spawn(async move {
        for (table, column, membership_update) in [
            ("core_identity.developer_access", "granted", false),
            ("core_identity.user_routing_groups", "user_id", true),
            ("public.routing_active_release", "config_version", false),
            ("public.routing_groups", "enabled", false),
            ("public.routing_routes", "enabled", false),
        ] {
            let acl: (bool, bool, Vec<String>) = sqlx::query_as(
                "SELECT has_table_privilege($1,'SELECT'),has_table_privilege($1,'INSERT,UPDATE,DELETE'),ARRAY(SELECT attname::text FROM pg_attribute WHERE attrelid=$1::regclass AND attnum>0 AND NOT attisdropped AND has_column_privilege($1,attname,'UPDATE') ORDER BY attname)",
            ).bind(table).fetch_one(&runtime_pool).await.unwrap();
            let writable_columns = if membership_update { vec!["enabled".to_owned()] } else { vec![] };
            assert_eq!(acl, (true, false, writable_columns), "policy ACL expanded for {table}");
            let result = sqlx::query(sqlx::AssertSqlSafe(format!("UPDATE {table} SET {column}={column} WHERE FALSE")))
                .execute(&runtime_pool).await;
            assert!(matches!(result, Err(sqlx::Error::Database(ref error))
                if error.code().as_deref() == Some("42501")), "policy UPDATE unexpectedly allowed");
        }
        let issued = token(&issuer, &f.session.refresh_token).await;
        let balance = serde_json::to_value(issuer.balance(&issued.access_token).await.unwrap()).unwrap();
        assert_eq!(balance["quota"], 0);
        let next = exchange(&issuer, refresh_form(&issued.refresh_token, None)).await.unwrap();
        issuer.revoke(&next.access_token).await.unwrap();
        assert_denied(&issuer, &next).await;
    }).await;
    role.cleanup().await;
    checks.unwrap();
}

async fn blocked_issuer(
    pool: &PgPool,
    role: &str,
    barrier: i32,
    deadline: tokio::time::Instant,
) -> Option<i32> {
    tokio::time::timeout_at(deadline, async {
        loop {
            let pid: Option<i32> = sqlx::query_scalar(
                "SELECT a.pid FROM pg_stat_activity a JOIN pg_locks l ON l.pid=a.pid
                 WHERE a.datname=current_database() AND a.usename=$1
                   AND l.locktype='relation' AND l.relation='core_oauth.access_tokens'::regclass
                   AND l.mode='RowExclusiveLock' AND NOT l.granted
                   AND $2=ANY(pg_blocking_pids(a.pid)) LIMIT 1",
            )
            .bind(role)
            .bind(barrier)
            .fetch_optional(pool)
            .await
            .unwrap();
            if let Some(pid) = pid {
                break pid;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .ok()
}

async fn revoker_waits_for_user_authority(
    pool: &PgPool,
    revoker: i32,
    issuer: i32,
    deadline: tokio::time::Instant,
) -> bool {
    tokio::time::timeout_at(deadline, async {
        loop {
            let waits: bool = sqlx::query_scalar(
                "SELECT $2=ANY(pg_blocking_pids($1)) AND EXISTS (
                    SELECT 1 FROM pg_locks w JOIN pg_locks h ON
                        h.locktype='transactionid' AND h.transactionid=w.transactionid
                    WHERE w.pid=$1 AND w.locktype='transactionid' AND w.mode='ShareLock'
                        AND NOT w.granted AND h.pid=$2 AND h.mode='ExclusiveLock' AND h.granted)",
            )
            .bind(revoker)
            .bind(issuer)
            .fetch_one(pool)
            .await
            .unwrap();
            if waits {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .is_ok()
}

async fn issue_then_revoke(pool: &PgPool, f: Fixture, issuer: LmmIssuer, role: &str, group: bool) {
    let code = authorization_code(&issuer, &f.session.refresh_token).await;
    let version: i64 =
        sqlx::query_scalar("SELECT auth_version FROM core_identity.users WHERE id=$1")
            .bind(f.user)
            .fetch_one(pool)
            .await
            .unwrap();
    let mut barrier = pool.begin().await.unwrap();
    let barrier_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *barrier)
        .await
        .unwrap();
    sqlx::query("LOCK TABLE core_oauth.access_tokens IN SHARE MODE")
        .execute(&mut *barrier)
        .await
        .unwrap();
    let token_issuer = issuer.clone();
    // Both observations share one budget below the issuer's 1s lock timeout.
    let deadline = tokio::time::Instant::now() + Duration::from_millis(600);
    let issuing = tokio::spawn(async move { exchange(&token_issuer, code_form(&code)).await });
    let issuer_pid = blocked_issuer(pool, role, barrier_pid, deadline).await;
    if issuer_pid.is_none() {
        barrier.rollback().await.unwrap();
        let _ = issuing.await;
        panic!("issuer did not reach the actual access-token insert barrier");
    }
    let mut revocation = pool.begin().await.unwrap();
    let revoker_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *revocation)
        .await
        .unwrap();
    let revoke_user = f.user;
    let revoking = tokio::spawn(async move {
        let sql = if group {
            "UPDATE core_identity.user_routing_groups SET enabled=FALSE WHERE user_id=$1 AND group_name='private'"
        } else {
            "UPDATE core_identity.developer_access SET granted=FALSE WHERE user_id=$1"
        };
        let rows = sqlx::query(sql)
            .bind(revoke_user)
            .execute(&mut *revocation)
            .await
            .unwrap()
            .rows_affected();
        revocation.commit().await.unwrap();
        rows
    });
    let waits =
        revoker_waits_for_user_authority(pool, revoker_pid, issuer_pid.unwrap(), deadline).await;
    barrier.commit().await.unwrap();
    let issued = issuing.await.unwrap();
    let revoked = revoking.await.unwrap();
    assert!(
        waits,
        "revocation did not wait on the issuer's user authority transaction"
    );
    let issued = issued.expect("issuance holding authority should commit before revocation");
    assert_eq!(revoked, 1);
    let next_version: i64 =
        sqlx::query_scalar("SELECT auth_version FROM core_identity.users WHERE id=$1")
            .bind(f.user)
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(next_version, version + 1);
    assert_denied(&issuer, &issued).await;
}

#[sqlx::test(migrations = false)]
async fn developer_revocation_waits_for_runtime_issuance_then_denies_the_new_family(pool: PgPool) {
    let f = fixture(&pool).await;
    let (role, issuer) = runtime_issuer(&pool).await;
    let role_name = role.name.clone();
    let owner = pool.clone();
    let checks =
        tokio::spawn(async move { issue_then_revoke(&owner, f, issuer, &role_name, false).await })
            .await;
    role.cleanup().await;
    checks.unwrap();
}

#[sqlx::test(migrations = false)]
async fn group_revocation_waits_for_runtime_issuance_then_denies_the_new_family(pool: PgPool) {
    let f = fixture(&pool).await;
    let (role, issuer) = runtime_issuer(&pool).await;
    let role_name = role.name.clone();
    let owner = pool.clone();
    let checks =
        tokio::spawn(async move { issue_then_revoke(&owner, f, issuer, &role_name, true).await })
            .await;
    role.cleanup().await;
    checks.unwrap();
}

#[sqlx::test(migrations = false)]
async fn continue_cannot_renew_a_request_that_expires_while_browser_family_is_locked(pool: PgPool) {
    let f = fixture(&pool).await;
    let count_before: i64 =
        sqlx::query_scalar("SELECT count(*) FROM core_oauth.authorization_requests")
            .fetch_one(&pool)
            .await
            .unwrap();
    let mut barrier = pool.begin().await.unwrap();
    let barrier_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *barrier)
        .await
        .unwrap();
    sqlx::query("SELECT sid FROM core_identity.web_sessions WHERE sid=$1 FOR UPDATE")
        .bind(f.session.data["session"]["sid"].as_str().unwrap())
        .fetch_one(&mut *barrier)
        .await
        .unwrap();
    let mut observer = pool.acquire().await.unwrap();
    // Warm the continuation's connection before creating its 400ms lifetime.
    let ready_connection = pool.acquire().await.unwrap();
    drop(ready_connection);
    let binding = URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>());
    let csrf = URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>());
    let binding_digest = Sha256::digest(binding.as_bytes()).to_vec();
    let input = request();
    // The expiry is part of the original INSERT. Immutable rows are never
    // edited to simulate expiry, and server time decides both boundaries.
    let deadline = tokio::time::Instant::now() + Duration::from_millis(800);
    sqlx::query(
        "WITH born AS (SELECT statement_timestamp()-interval '299.6 seconds' AS at)
         INSERT INTO core_oauth.authorization_requests
           (binding_digest,csrf_digest,client_id,issuer,resource,redirect_uri,state,
            pkce_challenge,requested_scopes,granted_scopes,created_at,expires_at)
         SELECT $1,$2,$3,$4,$5,$6,$7,$8,
           ARRAY['catalog:read','balance:read']::text[],ARRAY[]::text[],at,at+interval '300 seconds'
         FROM born",
    )
    .bind(&binding_digest)
    .bind(Sha256::digest(csrf.as_bytes()).to_vec())
    .bind(input.client_id)
    .bind(ISSUER)
    .bind(input.resource)
    .bind(input.redirect_uri)
    .bind(input.state)
    .bind(input.code_challenge)
    .execute(&mut *observer)
    .await
    .unwrap();
    let continuing = tokio::spawn(async move {
        f.issuer
            .continue_authorization(&binding, &csrf, Some(&f.session.refresh_token))
            .await
    });
    let blocked_while_live = tokio::time::timeout_at(deadline, async {
        loop {
            let live: Option<bool> = sqlx::query_scalar(
                "SELECT r.expires_at>clock_timestamp()
                 FROM core_oauth.authorization_requests r
                 WHERE r.binding_digest=$1 AND EXISTS (
                   SELECT 1 FROM pg_stat_activity a
                   JOIN pg_locks w ON w.pid=a.pid
                   JOIN pg_locks h ON h.locktype='transactionid' AND h.transactionid=w.transactionid
                   WHERE a.datname=current_database()
                     AND a.query LIKE 'SELECT sid FROM core_identity.web_sessions%'
                     AND $2=ANY(pg_blocking_pids(a.pid))
                     AND w.locktype='transactionid' AND w.mode='ShareLock' AND NOT w.granted
                     AND h.pid=$2 AND h.mode='ExclusiveLock' AND h.granted)",
            )
            .bind(&binding_digest)
            .bind(barrier_pid)
            .fetch_optional(&mut *observer)
            .await
            .unwrap();
            if let Some(live) = live {
                break live;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .ok();
    let crossed_expiry = if blocked_while_live == Some(true) {
        tokio::time::timeout_at(deadline, async {
            loop {
                let expired: bool = sqlx::query_scalar(
                    "SELECT expires_at<=clock_timestamp() FROM core_oauth.authorization_requests WHERE binding_digest=$1",
                ).bind(&binding_digest).fetch_one(&mut *observer).await.unwrap();
                if expired { break; }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }).await.is_ok()
    } else {
        false
    };
    // Always release the owner barrier before evaluating the timing evidence.
    barrier.commit().await.unwrap();
    let result = continuing.await.unwrap();
    assert_eq!(
        blocked_while_live,
        Some(true),
        "continuation did not block before expiry"
    );
    assert!(
        crossed_expiry,
        "server clock did not cross expiry within the lock budget"
    );
    assert!(matches!(result, Err(IdentityError::Unauthorized)));
    let consumed: bool = sqlx::query_scalar(
        "SELECT consumed_at IS NOT NULL FROM core_oauth.authorization_requests WHERE binding_digest=$1",
    ).bind(binding_digest).fetch_one(&mut *observer).await.unwrap();
    let count_after: i64 =
        sqlx::query_scalar("SELECT count(*) FROM core_oauth.authorization_requests")
            .fetch_one(&mut *observer)
            .await
            .unwrap();
    assert!(
        consumed,
        "expired continuation rolled back its consumed CSRF"
    );
    assert_eq!(
        count_after,
        count_before + 1,
        "expired continuation created a replacement request"
    );
}

#[sqlx::test(migrations = false)]
async fn sql_scope_format_accepts_unicode_and_rejects_controls_and_noncanonical_groups(
    pool: PgPool,
) {
    core_schema::init(&pool).await.unwrap();
    let scoped = |group: String| vec!["catalog:read".to_owned(), group];
    let mut cases: Vec<(String, Vec<String>, bool)> = Vec::new();
    for (name, group) in [
        ("normal", "default".to_owned()),
        ("chinese", "中文模型".to_owned()),
        ("emoji", "模型🚀🧪".to_owned()),
        ("maximum_utf8_bytes", "🚀".repeat(16)),
    ] {
        cases.push((name.into(), scoped(group_scope(&group)), true));
    }
    // Encode the actual Unicode scalar values, not textual backslash escapes.
    // This exhausts Rust's C0/DEL/C1 control range, including LF and U+0085.
    // U+0000 reaches PostgreSQL as canonical ASCII base64url; UTF8 conversion
    // must reject the decoded NUL instead of relying on a text parameter error.
    for point in (0..=0x1f).chain(0x7f..=0x9f) {
        let group = char::from_u32(point).unwrap().to_string();
        cases.push((
            format!("control U+{point:04X}"),
            scoped(group_scope(&group)),
            false,
        ));
    }
    for (name, scopes) in [
        ("embedded_C1", scoped(group_scope("before\u{0085}after"))),
        (
            "invalid_utf8",
            scoped(format!("group:{}", URL_SAFE_NO_PAD.encode([0xffu8]))),
        ),
        ("too_many_utf8_bytes", scoped(group_scope(&"🚀".repeat(17)))),
        (
            "padded_base64",
            scoped(format!("{}=", group_scope("default"))),
        ),
        ("noncanonical_tail_bits", scoped("group:ZGVmYXVsdB".into())),
        (
            "duplicate_group",
            vec![
                "catalog:read".into(),
                group_scope("default"),
                group_scope("default"),
            ],
        ),
        (
            "duplicate_read",
            vec![
                "catalog:read".into(),
                "catalog:read".into(),
                group_scope("default"),
            ],
        ),
        (
            "missing_group",
            vec!["catalog:read".into(), "balance:read".into()],
        ),
        (
            "missing_read",
            vec![group_scope("default"), group_scope("private")],
        ),
        (
            "unsupported_read",
            vec!["models:invoke".into(), group_scope("default")],
        ),
    ] {
        cases.push((name.into(), scopes, false));
    }
    for (name, scopes, expected) in cases {
        let actual: bool = sqlx::query_scalar("SELECT core_oauth.readonly_scope_set($1)")
            .bind(scopes)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(actual, expected, "scope format case {name}");
    }
}

// OIDC follows the same real browser/session/PKCE fixture as native OAuth.
fn oidc_keys(id: &str) -> lmm_core::identity::grants::OidcSigningKeys {
    use rsa::pkcs8::EncodePrivateKey;
    let key = rsa::PrivateKey::new(&mut rand::rng(), 2048).unwrap();
    let pem = key.to_pkcs8_pem(Default::default()).unwrap();
    lmm_core::identity::grants::OidcSigningKeys::from_pem(id, pem.as_bytes(), vec![]).unwrap()
}
fn oidc_request(nonce: Option<&str>) -> lmm_core::identity::grants::OidcAuthorizationRequest {
    let native = request();
    lmm_core::identity::grants::OidcAuthorizationRequest {
        response_type: native.response_type,
        client_id: native.client_id,
        redirect_uri: native.redirect_uri,
        scope: format!("openid {}", native.scope),
        resource: native.resource,
        code_challenge: native.code_challenge,
        code_challenge_method: native.code_challenge_method,
        state: native.state,
        nonce: nonce.map(str::to_owned),
    }
}
fn verify_id_token(
    issuer: &LmmIssuer,
    token: &TokenWire,
    nonce: Option<&str>,
    user: i64,
) -> serde_json::Value {
    use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
    let jwks: jsonwebtoken::jwk::JwkSet =
        serde_json::from_value(issuer.oidc_jwks().unwrap()).unwrap();
    let jwt = token
        .id_token
        .as_ref()
        .expect("openid code exchange must issue an ID token");
    let header = decode_header(jwt).unwrap();
    let jwk = jwks.find(header.kid.as_ref().unwrap()).unwrap();
    let mut validation = Validation::new(Algorithm::RS256);
    validation.set_issuer(&[ISSUER]);
    validation.set_audience(&["lmm"]);
    let claims =
        decode::<serde_json::Value>(jwt, &DecodingKey::from_jwk(jwk).unwrap(), &validation)
            .unwrap()
            .claims;
    assert_eq!(claims["sub"], user.to_string());
    assert_eq!(claims.get("nonce").and_then(|n| n.as_str()), nonce);
    assert!(claims["exp"].as_i64().unwrap() > claims["iat"].as_i64().unwrap());
    assert!(claims["auth_time"].as_i64().unwrap() <= claims["iat"].as_i64().unwrap());
    claims
}
#[sqlx::test(migrations = false)]
async fn oidc_code_nonce_userinfo_rotation_and_scope_revocation(pool: PgPool) {
    let f = fixture(&pool).await;
    let issuer = f
        .issuer
        .with_oidc_signing_keys(oidc_keys("first"))
        .await
        .unwrap();
    assert_eq!(issuer.oidc_metadata().unwrap()["issuer"], ISSUER);
    assert_eq!(
        issuer.oidc_metadata().unwrap()["id_token_signing_alg_values_supported"],
        serde_json::json!(["RS256"])
    );
    for nonce in [Some("exact-client-nonce"), None] {
        let first = issuer.begin_oidc(oidc_request(nonce)).await.unwrap();
        assert!(first.openid);
        // Multiple unauthenticated continues preserve the immutable nonce.
        let next = issuer
            .continue_authorization(&first.binding, &first.csrf, None)
            .await
            .unwrap();
        assert!(next.openid);
        let page = issuer
            .continue_authorization(&next.binding, &next.csrf, Some(&f.session.refresh_token))
            .await
            .unwrap();
        assert!(page.openid);
        let redirect = issuer
            .consent(
                &page.binding,
                &page.csrf,
                Some(&f.session.refresh_token),
                true,
            )
            .await
            .unwrap();
        let url = reqwest::Url::parse(&redirect.uri).unwrap();
        let code = url
            .query_pairs()
            .find(|(k, _)| k == "code")
            .unwrap()
            .1
            .to_string();
        let issued = exchange(&issuer, code_form(&code)).await.unwrap();
        assert!(issued.scope.split(' ').any(|s| s == "openid"));
        let claims = verify_id_token(&issuer, &issued, nonce, f.user);
        assert_eq!(
            issuer.userinfo(&issued.access_token).await.unwrap()["sub"],
            claims["sub"]
        );
        assert!(exchange(&issuer, code_form(&code)).await.is_err());
        let rotated = exchange(&issuer, refresh_form(&issued.refresh_token, None))
            .await
            .unwrap();
        let refreshed = verify_id_token(&issuer, &rotated, nonce, f.user);
        assert_eq!(refreshed["auth_time"], claims["auth_time"]);
        let scope = format!("balance:read {}", group_scope("default"));
        let narrowed = exchange(&issuer, refresh_form(&rotated.refresh_token, Some(scope)))
            .await
            .unwrap();
        assert!(narrowed.id_token.is_none());
        assert!(matches!(
            issuer.userinfo(&narrowed.access_token).await,
            Err(ReadError::Identity(IdentityError::Forbidden))
        ));
        let escalation = format!("{} openid", narrowed.scope);
        assert!(
            exchange(
                &issuer,
                refresh_form(&narrowed.refresh_token, Some(escalation))
            )
            .await
            .is_err()
        );
        issuer.revoke(&issued.access_token).await.unwrap();
        assert!(issuer.userinfo(&issued.access_token).await.is_err());
    }
    let native = token(&issuer, &f.session.refresh_token).await;
    assert!(native.id_token.is_none());
    assert!(issuer.userinfo(&native.access_token).await.is_err());
}
#[sqlx::test(migrations = false)]
async fn oidc_http_discovery_jwks_bearer_and_disabled_mode(pool: PgPool) {
    use axum::{
        body::{Body, to_bytes},
        http::{Request, StatusCode},
    };
    use tower::ServiceExt;
    let f = fixture(&pool).await;
    let disabled = lmm_core::oauth2_http::router(f.issuer.clone());
    for path in [
        "/.well-known/openid-configuration",
        "/api/oauth2/jwks",
        "/api/oauth2/userinfo",
    ] {
        assert_eq!(
            disabled
                .clone()
                .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );
    }
    let issuer = f
        .issuer
        .with_oidc_signing_keys(oidc_keys("active"))
        .await
        .unwrap();
    for bad in ["", "a\nb", &"n".repeat(257)] {
        assert!(issuer.begin_oidc(oidc_request(Some(bad))).await.is_err());
    }
    let app = lmm_core::oauth2_http::router(issuer.clone());
    let discovery = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/.well-known/openid-configuration")
                .header("host", "attacker.invalid")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(discovery.status(), StatusCode::OK);
    let document: serde_json::Value =
        serde_json::from_slice(&to_bytes(discovery.into_body(), 16384).await.unwrap()).unwrap();
    assert_eq!(document["issuer"], ISSUER);
    let jwks = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/oauth2/jwks")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let keys: serde_json::Value =
        serde_json::from_slice(&to_bytes(jwks.into_body(), 16384).await.unwrap()).unwrap();
    assert_eq!(keys["keys"][0]["kid"], "active");
    assert!(keys["keys"][0].get("d").is_none());
    let first = issuer
        .begin_oidc(oidc_request(Some("http-nonce")))
        .await
        .unwrap();
    let page = issuer
        .continue_authorization(&first.binding, &first.csrf, Some(&f.session.refresh_token))
        .await
        .unwrap();
    let redirect = issuer
        .consent(
            &page.binding,
            &page.csrf,
            Some(&f.session.refresh_token),
            true,
        )
        .await
        .unwrap();
    let code = reqwest::Url::parse(&redirect.uri)
        .unwrap()
        .query_pairs()
        .find(|(k, _)| k == "code")
        .unwrap()
        .1
        .to_string();
    let body = form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("grant_type", "authorization_code"),
            ("client_id", "lmm"),
            ("resource", RESOURCE),
            ("code", code.as_str()),
            ("redirect_uri", REDIRECT),
            ("code_verifier", VERIFIER),
        ])
        .finish();
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/oauth2/token")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let wire: serde_json::Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 16384).await.unwrap()).unwrap();
    assert!(wire["id_token"].is_string());
    for method in ["GET", "POST"] {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri("/api/oauth2/userinfo")
                    .header(
                        "authorization",
                        format!("Bearer {}", wire["access_token"].as_str().unwrap()),
                    )
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["cache-control"], "no-store");
        let claims: serde_json::Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 4096).await.unwrap()).unwrap();
        assert_eq!(claims, serde_json::json!({"sub":f.user.to_string()}));
    }
    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/oauth2/userinfo")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert!(response.headers().contains_key("www-authenticate"));
}

#[test]
fn oidc_signing_key_rotation_accepts_retired_public_keys_and_rejects_duplicate_ids() {
    use lmm_core::identity::grants::OidcSigningKeys;
    use rsa::pkcs8::{EncodePrivateKey, EncodePublicKey};
    let old = rsa::PrivateKey::new(&mut rand::rng(), 2048).unwrap();
    let new = rsa::PrivateKey::new(&mut rand::rng(), 2048).unwrap();
    let pem = new.to_pkcs8_pem(Default::default()).unwrap();
    let old_public = old
        .to_public_key()
        .to_public_key_pem(Default::default())
        .unwrap();
    assert!(
        OidcSigningKeys::from_pem(
            "new",
            pem.as_bytes(),
            vec![("old".into(), old_public.as_bytes().to_vec())]
        )
        .is_ok()
    );
    assert!(
        OidcSigningKeys::from_pem(
            "new",
            pem.as_bytes(),
            vec![("new".into(), old_public.as_bytes().to_vec())]
        )
        .is_err()
    );
    assert!(OidcSigningKeys::from_pem("new", b"not a private key", vec![]).is_err());
}

#[sqlx::test(migrations = false)]
async fn oidc_runtime_role_can_issue_and_revocation_denies_userinfo(pool: PgPool) {
    let f = fixture(&pool).await;
    let (role, issuer) = runtime_issuer(&pool).await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(
        include_str!("../schema/oauth2_oidc_grants.sql")
            .replace(":\"runtime_role\"", &format!("\"{}\"", role.name)),
    ))
    .execute(&pool)
    .await
    .unwrap();
    let checks = tokio::spawn(async move {
        let issuer = issuer
            .with_oidc_signing_keys(oidc_keys("runtime"))
            .await
            .unwrap();
        let first = issuer
            .begin_oidc(oidc_request(Some("runtime-nonce")))
            .await
            .unwrap();
        let page = issuer
            .continue_authorization(&first.binding, &first.csrf, Some(&f.session.refresh_token))
            .await
            .unwrap();
        let redirect = issuer
            .consent(
                &page.binding,
                &page.csrf,
                Some(&f.session.refresh_token),
                true,
            )
            .await
            .unwrap();
        let code = reqwest::Url::parse(&redirect.uri)
            .unwrap()
            .query_pairs()
            .find(|(k, _)| k == "code")
            .unwrap()
            .1
            .to_string();
        let issued = exchange(&issuer, code_form(&code)).await.unwrap();
        verify_id_token(&issuer, &issued, Some("runtime-nonce"), f.user);
        assert_eq!(
            issuer.userinfo(&issued.access_token).await.unwrap()["sub"],
            f.user.to_string()
        );
        issuer.revoke(&issued.access_token).await.unwrap();
        assert!(issuer.userinfo(&issued.access_token).await.is_err());
    })
    .await;
    role.cleanup().await;
    checks.unwrap();
}

#[sqlx::test(migrations = false)]
async fn registered_client_login_refresh_and_disable(pool: PgPool) {
    registered_client_login(pool, false).await;
}

#[sqlx::test(migrations = false)]
async fn registered_client_profile_scope_shares_the_lmm_handle(pool: PgPool) {
    registered_client_login(pool, true).await;
}

async fn registered_client_login(pool: PgPool, share_profile: bool) {
    use axum::{
        body::{Body, to_bytes},
        http::{Request, StatusCode},
    };
    use serde_json::{Value, json};
    use tower::ServiceExt;

    let f = fixture(&pool).await;
    let router = lmm_core::identity_http::router(f.store.clone());
    let bearer = format!(
        "Bearer {}",
        f.session.data["access_token"].as_str().unwrap()
    );
    let redirect = "https://app.example.test/sign-in/lmm";
    let input = json!({"name":"Example Login","kind":"web","redirect_uris":[redirect]});
    let response = router
        .clone()
        .oneshot(
            Request::post("/core/v1/oauth-clients")
                .header("authorization", &bearer)
                .header("content-type", "application/json")
                .body(Body::from(input.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let registration: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 16384).await.unwrap()).unwrap();
    let client = registration["client_id"].as_str().unwrap();
    assert_eq!(registration["owner_user_id"], f.user);
    let forbidden = router
        .clone()
        .oneshot(
            Request::post("/core/v1/admin/oauth-clients")
                .header("authorization", &bearer)
                .header("content-type", "application/json")
                .body(Body::from(input.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);

    let issuer = if share_profile {
        sqlx::raw_sql(include_str!("../schema/ssmcp_relay_billing.sql"))
            .execute(&pool)
            .await
            .unwrap();
        sqlx::raw_sql(include_str!("../schema/ssmcp_relay_oidc_profile.sql"))
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "UPDATE core_oauth.contract SET catalog_fingerprint=decode($1,'hex') WHERE singleton",
        )
        .bind("bc379a5766012ecd303b832a73035f65db0638da9275edd76ebeb0d06ec5c49c")
        .execute(&pool)
        .await
        .unwrap();
        if let Err(error) = core_schema::managed_applications_ready(&pool).await {
            // Measure this exact isolated fixture with the production catalog
            // algorithm. A failed contract remains a failure; never rewrite it.
            let manifest = core_schema::schema_manifest();
            let mut manifest_bytes = serde_json::to_vec(&manifest).unwrap();
            manifest_bytes.push(b'\n');
            let mut tx = pool.begin().await.unwrap();
            sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
                .execute(&mut *tx)
                .await
                .unwrap();
            let definitions: Vec<String> =
                sqlx::query_scalar(sqlx::AssertSqlSafe(manifest.catalog.query_utf8))
                    .fetch_all(&mut *tx)
                    .await
                    .unwrap();
            let mut catalog = Sha256::new();
            for definition in &definitions {
                catalog.update((definition.len() as u64).to_be_bytes());
                catalog.update(definition.as_bytes());
            }
            let (server_version_num, base_catalog, oauth_catalog): (i32, String, String) =
                sqlx::query_as(
                    "SELECT current_setting('server_version_num')::integer,
                        (SELECT encode(catalog_fingerprint,'hex') FROM core_meta.runtime_contract WHERE singleton),
                        (SELECT encode(catalog_fingerprint,'hex') FROM core_oauth.contract WHERE singleton)",
                )
                .fetch_one(&mut *tx)
                .await
                .unwrap();
            let installed: std::collections::BTreeMap<String, String> = sqlx::query_as(
                "SELECT name,encode(fingerprint,'hex') FROM core_meta.component_contract",
            )
            .fetch_all(&mut *tx)
            .await
            .unwrap()
            .into_iter()
            .collect();
            tx.commit().await.unwrap();
            let expected: std::collections::BTreeMap<String, String> = manifest
                .components
                .iter()
                .map(|component| {
                    (
                        component.name.to_owned(),
                        component.raw_schema_sha256.clone(),
                    )
                })
                .collect();
            let hex = |bytes: &[u8]| {
                let mut encoded = [0_u8; 64];
                zhex::encode_lower(bytes, &mut encoded).unwrap();
                std::str::from_utf8(&encoded).unwrap().to_owned()
            };
            let evidence = json!({
                "fixture": "core92-registered-client-profile",
                "server_version_num": server_version_num,
                "component_count": manifest.components.len(),
                "component_receipts_match_manifest": installed == expected,
                "manifest_sha256": hex(Sha256::digest(manifest_bytes).as_ref()),
                "catalog_query_sha256": manifest.catalog.query_sha256,
                "base_catalog_sha256": base_catalog,
                "catalog_sha256": hex(catalog.finalize().as_ref()),
                "oauth_catalog_sha256": oauth_catalog,
                "optional_sql_sha256": {
                    "ssmcp_relay_billing.sql": hex(Sha256::digest(
                        include_bytes!("../schema/ssmcp_relay_billing.sql")
                    ).as_ref()),
                    "ssmcp_relay_oidc_profile.sql": hex(Sha256::digest(
                        include_bytes!("../schema/ssmcp_relay_oidc_profile.sql")
                    ).as_ref()),
                },
            });
            panic!("managed application catalog rejected: {error:?}; fixture evidence: {evidence}");
        }
        LmmIssuer::open(f.store.clone(), profile(), 900, 86400)
            .await
            .unwrap()
    } else {
        f.issuer
    };
    let issuer = issuer
        .with_oidc_signing_keys(oidc_keys("registered"))
        .await
        .unwrap();
    let request = |redirect_uri: &str| {
        let mut input = oidc_request(Some("registered-nonce"));
        input.client_id = client.into();
        input.redirect_uri = redirect_uri.into();
        input.scope = if share_profile {
            "openid profile"
        } else {
            "openid"
        }
        .into();
        input
    };
    assert!(
        issuer
            .begin_oidc(request("https://app.example.test/other"))
            .await
            .is_err()
    );
    let first = issuer.begin_oidc(request(redirect)).await.unwrap();
    assert_eq!(first.display_label.as_deref(), Some("Example Login"));
    assert_eq!(first.share_handle, share_profile);
    let page = issuer
        .continue_authorization(&first.binding, &first.csrf, Some(&f.session.refresh_token))
        .await
        .unwrap();
    assert_eq!(page.share_handle, share_profile);
    let callback = issuer
        .consent(
            &page.binding,
            &page.csrf,
            Some(&f.session.refresh_token),
            true,
        )
        .await
        .unwrap();
    let url = reqwest::Url::parse(&callback.uri).unwrap();
    let code = url
        .query_pairs()
        .find(|(key, _)| key == "code")
        .unwrap()
        .1
        .into_owned();
    let mut form = code_form(&code);
    form.client_id = client.into();
    form.redirect_uri = Some(redirect.into());
    let issued = exchange(&issuer, form).await.unwrap();
    assert_eq!(
        issued.scope,
        if share_profile {
            "openid profile"
        } else {
            "openid"
        }
    );
    let userinfo = issuer.userinfo(&issued.access_token).await.unwrap();
    assert_eq!(
        userinfo["preferred_username"].as_str(),
        share_profile.then_some("alice")
    );
    assert!(issued.id_token.is_some());
    assert_eq!(
        issuer.userinfo(&issued.access_token).await.unwrap()["sub"],
        f.user.to_string()
    );
    assert!(issuer.balance(&issued.access_token).await.is_err());

    let mut refresh = refresh_form(&issued.refresh_token, Some("openid".into()));
    refresh.client_id = client.into();
    let rotated = exchange(&issuer, refresh).await.unwrap();
    assert_eq!(rotated.scope, "openid");
    assert_eq!(
        issuer.userinfo(&rotated.access_token).await.unwrap()["preferred_username"],
        Value::Null
    );
    let disabled = router
        .oneshot(
            Request::delete(format!("/core/v1/oauth-clients/{client}"))
                .header("authorization", bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(disabled.status(), StatusCode::NO_CONTENT);
    assert!(issuer.begin_oidc(request(redirect)).await.is_err());
    assert!(issuer.userinfo(&rotated.access_token).await.is_err());
    let mut refresh = refresh_form(&rotated.refresh_token, None);
    refresh.client_id = client.into();
    assert!(exchange(&issuer, refresh).await.is_err());
    issuer
        .revoke_for_client(client, &rotated.access_token)
        .await
        .unwrap();
}
