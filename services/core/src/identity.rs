//! Core-owned users, accounts and authority. The store never calls Go.
//! Identity checks are not reservations: billing must recheck authority in its
//! own transaction before taking funds. Model routes remain unavailable.
pub mod admin_approval;
pub mod admin_users;
pub(crate) mod permissions;
pub mod personal_token;
pub(crate) use permissions::authorize_admin_read_snapshot;
pub use permissions::{
    Action, CONTRACT_VERSION as PERMISSIONS_CONTRACT, CatalogDecision, Effect, PermissionReadStore,
    PlatformRole, PolicyLoadError, PolicySnapshot, PolicySnapshotError, canonical_policy_payload,
    complete_policy_snapshot, has_privileged_import_facts, load_complete_policy,
    permission_read_router, policy_sha256,
};
pub(crate) mod assistant_workspace_rate;
mod auth;
mod browser;
pub(crate) mod network_policy;
pub use network_policy::scope_request_ip;
pub(crate) mod registration_policy;
pub(crate) use browser::FederatedCallbackInput;
pub use browser::{
    ACCOUNT_APPEALS_SCHEMA, ACCOUNT_LIFECYCLE_SCHEMA, AccountAppealContext, AccountAppealGrant,
    AccountAppealReceipt, AccountClosureOutcome, AccountClosurePreview, AccountClosureReceipt,
    AccountClosureRequest, BrowserAuth, BrowserAuthError, BrowserBundle, BrowserRegistration,
    BrowserSessionMetadata, PASSKEY_SCHEMA, PasskeyChallenge, PasskeyConfig,
};
pub(crate) use browser::{FederatedBindOutcome, FederatedLoginOutcome};
mod company;
pub use browser::{
    ACCOUNT_LINKS_SCHEMA, AccountBindFinish, AccountBindStart, AccountLinkProvider,
    AccountUnlinkRequest,
};
mod compat;
pub(crate) use compat::AUTOMATIC_ROUTING_SELECTION;
pub(crate) use compat::assistant as assistant_actions;
pub(crate) use compat::quota as assistant_key_quota;
mod credentials;
pub mod email;
pub use company::CompanyBillingProfileInput;
pub use compat::authorize_model_request_in_transaction;
pub use compat::{DashboardKeyInput, DashboardKeyQuery, ProfileUpdate};
pub mod grants;
mod lifecycle;
mod mfa;
pub use mfa::{
    BrowserLoginOutcome, LoginOutcome, MfaChallenge, MfaCompletion, MfaError, MfaResult, MfaSetup,
    MfaStatus,
};
mod external_login;
pub(crate) mod federated;
mod telegram;
pub(crate) use telegram::SCHEMA as TELEGRAM_AUTH_SCHEMA;
pub use telegram::{TelegramAuthorization, TelegramFlow, TelegramLogin};
mod oauth;
pub use external_login::{ExternalOAuth, ExternalProvider};
mod resource;
pub use auth::{CredentialSummary, LoginRequest};
pub use lifecycle::{InviteSummary, MemberSummary, MemberUpdate};
pub use oauth::GoogleOAuth;
pub(crate) use oauth::VerifiedGoogleIdentity;
pub(crate) use resource::{NewResourceAction, reject_marked_new_action};
mod schema;
mod teams;
pub use teams::{InviteRequest, TeamSummary};

use crate::{
    accounts::{Account, AccountKind, TeamRole},
    funding::{BillingPreference, FundingPolicy},
};
use rand::TryRng as _;
use rand::rngs::SysRng;
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{
    PgConnection, PgPool, Row,
    postgres::{PgPoolOptions, PgRow},
};
use std::{fmt, time::Duration};

const MAX_TTL: i64 = 31_536_000;
const SESSION_TTL: i64 = 604_800;
const AUTH: &str = "SELECT c.id,c.kind,c.user_id,c.user_version,u.auth_version AS current_user_version,c.owner_account_id,c.personal_billing_preference,u.personal_account_id,t.id AS team_id,CASE u.platform_role WHEN 'superadmin' THEN 6::smallint WHEN 'admin' THEN 5::smallint ELSE 0::smallint END AS platform_level FROM core_identity.credentials c JOIN core_identity.users u ON u.id=c.user_id JOIN core_identity.accounts pa ON pa.id=u.personal_account_id JOIN core_identity.accounts own ON own.id=c.owner_account_id LEFT JOIN core_identity.teams t ON t.account_id=c.owner_account_id WHERE c.revoked_at IS NULL AND c.expires_at>clock_timestamp() AND u.active AND pa.active AND own.active AND NOT EXISTS (SELECT 1 FROM core_identity.api_key_settings ks WHERE ks.credential_id=c.id AND NOT ks.enabled) AND NOT EXISTS (SELECT 1 FROM core_identity.web_sessions ws WHERE ws.current_credential_id=c.id AND (ws.revoked_at IS NOT NULL OR ws.expires_at<=clock_timestamp() OR ws.user_version<>u.auth_version OR (ws.weekly_logout AND ws.created_at<=clock_timestamp()-interval '7 days')))";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IdentityError {
    Unauthorized,
    Forbidden,
    Invalid,
    Conflict,
    Storage,
}
impl fmt::Display for IdentityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for IdentityError {}
impl From<sqlx::Error> for IdentityError {
    #[track_caller]
    fn from(error: sqlx::Error) -> Self {
        #[cfg(test)]
        {
            let location = std::panic::Location::caller();
            match &error {
                sqlx::Error::Database(db) => eprintln!(
                    "identity PG at {location}: {code:?} {message}; constraint={constraint:?}",
                    code = db.code(),
                    message = db.message(),
                    constraint = db.constraint()
                ),
                sqlx::Error::ColumnDecode { index, source } => {
                    eprintln!("identity PG decode at {location}: field={index}, {source}");
                }
                _ => eprintln!(
                    "identity PG at {location}: {:?}",
                    std::mem::discriminant(&error)
                ),
            }
        }
        if let Some(db) = error.as_database_error()
            && matches!(db.code().as_deref(), Some("23505" | "40001" | "40P01"))
        {
            return Self::Conflict;
        }
        // Never expose SQL parameters, connection strings or bearer tokens.
        Self::Storage
    }
}
type Result<T> = std::result::Result<T, IdentityError>;

/// Resolve account group choices in the caller's authenticated transaction.
/// Any explicit assignment, including a disabled one, overrides the default.
/// Callers still intersect these names with their current published catalogue.
pub(crate) async fn routing_group_names_in_transaction(
    c: &mut PgConnection,
    user: i64,
) -> Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "WITH assignments AS (SELECT group_name,enabled FROM core_identity.user_routing_groups WHERE user_id=$1) SELECT group_name FROM assignments WHERE enabled UNION ALL SELECT 'default'::text WHERE NOT EXISTS(SELECT FROM assignments) ORDER BY group_name",
    )
    .bind(user)
    .fetch_all(c)
    .await?)
}
pub(crate) async fn routing_group_allowed_in_transaction(
    c: &mut PgConnection,
    user: i64,
    group: &str,
) -> Result<bool> {
    Ok(routing_group_names_in_transaction(c, user)
        .await?
        .iter()
        .any(|candidate| candidate == group))
}

#[derive(Clone)]
pub struct IdentityStore {
    pool: PgPool,
    registration_enabled: bool,
    turnstile: Option<crate::config::turnstile_config::Turnstile>,
    password_register_enabled: bool,
    oauth_register_enabled: bool,
    oauth_registration_disabled_methods: Vec<String>,
    registration_email_domains: Option<Vec<String>>,
    registration_email_verification_required: bool,
    password_slots: std::sync::Arc<tokio::sync::Semaphore>,
    google: Option<std::sync::Arc<GoogleOAuth>>,
    external: std::collections::BTreeMap<ExternalProvider, std::sync::Arc<ExternalOAuth>>,
    telegram: Option<std::sync::Arc<TelegramLogin>>,
    federated: Option<std::sync::Arc<federated::FederatedAuth>>,
    dashboard_routing: Option<std::sync::Arc<crate::routing::Router>>,
    dashboard_image_prices: Option<std::sync::Arc<crate::billing::image_price::ImagePriceConfig>>,
    commerce_scope_enabled: bool,
    financial_profile_enabled: bool,
    account_links_enabled: bool,
    api_key_encryption_key: Option<std::sync::Arc<[u8]>>,
    mfa_keys: Option<std::sync::Arc<mfa::MfaKeyring>>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CredentialKind {
    Session,
    ApiKey,
}
#[derive(Debug, Serialize)]
pub struct Principal {
    pub credential_id: i64,
    pub credential_kind: CredentialKind,
    pub user_id: i64,
    pub platform_level: i16,
    pub owner: Account,
    pub funding_accounts: Vec<Account>,
    /// Stable storage identity. A public user/team ID is not this account ID.
    pub owner_account_id: i64,
    pub funding_account_ids: Vec<i64>,
    #[serde(skip)]
    user_version: i64,
}
impl Principal {
    /// Immutable issuing generation, after current authority was revalidated.
    pub(crate) fn credential_generation(&self) -> i64 {
        self.user_version
    }
}
/// Returned once. Deliberately no Debug implementation.
#[derive(Serialize)]
pub struct IssuedCredential {
    pub id: i64,
    pub secret: String,
}

fn digest(secret: &str) -> Result<Vec<u8>> {
    if !(32..=256).contains(&secret.len())
        || !secret
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
    {
        return Err(IdentityError::Unauthorized);
    }
    Ok(Sha256::digest(secret.as_bytes()).to_vec())
}
fn new_secret(prefix: &str) -> Result<String> {
    let mut bytes = [0_u8; 32];
    SysRng
        .try_fill_bytes(&mut bytes)
        .map_err(|_| IdentityError::Storage)?;
    let secret = format!("{prefix}{}", crate::hex_codec::encode(bytes));
    Ok(secret)
}
fn valid_ttl(ttl: i64, maximum: i64) -> Result<()> {
    if ttl <= 0 || ttl > maximum {
        Err(IdentityError::Invalid)
    } else {
        Ok(())
    }
}
fn role_text(role: TeamRole) -> Result<&'static str> {
    match role {
        TeamRole::Admin => Ok("admin"),
        TeamRole::Member => Ok("member"),
        TeamRole::Owner => Err(IdentityError::Invalid),
    }
}
fn parse_role(role: &str) -> Result<TeamRole> {
    match role {
        "admin" => Ok(TeamRole::Admin),
        "member" => Ok(TeamRole::Member),
        _ => Err(IdentityError::Storage),
    }
}
pub(crate) async fn audit(
    c: &mut PgConnection,
    actor: &Principal,
    action: &str,
    target: Value,
) -> Result<()> {
    sqlx::query("INSERT INTO core_identity.audit(actor_user_id,credential_id,action,target) VALUES ($1,$2,$3,$4)")
        .bind(actor.user_id).bind(actor.credential_id).bind(action).bind(target).execute(c).await?;
    Ok(())
}

async fn new_account(c: &mut PgConnection, kind: &str) -> Result<i64> {
    let id: i64 =
        sqlx::query_scalar("INSERT INTO core_identity.accounts(kind) VALUES ($1) RETURNING id")
            .bind(kind)
            .fetch_one(&mut *c)
            .await?;
    sqlx::query("INSERT INTO core_billing.account_policies(account_id) VALUES ($1)")
        .bind(id)
        .execute(c)
        .await?;
    Ok(id)
}
async fn native_account(c: &mut PgConnection, account: Account) -> Result<i64> {
    let sql = match account.kind {
        AccountKind::Personal => {
            "SELECT a.id FROM core_identity.accounts a JOIN core_identity.users u ON u.personal_account_id=a.id WHERE u.id=$1 AND a.active AND u.active FOR SHARE OF a,u"
        }
        AccountKind::Team => {
            "SELECT a.id FROM core_identity.accounts a JOIN core_identity.teams t ON t.account_id=a.id WHERE t.id=$1 AND a.active AND t.active FOR SHARE OF a,t"
        }
    };
    sqlx::query_scalar(sql)
        .bind(account.id)
        .fetch_optional(c)
        .await?
        .ok_or(IdentityError::Forbidden)
}
async fn principal(c: &mut PgConnection, row: PgRow) -> Result<Principal> {
    principal_with_assurance_mode(c, row, mfa::AssuranceRead::Locked).await
}
async fn principal_with_assurance_mode(
    c: &mut PgConnection,
    row: PgRow,
    mode: mfa::AssuranceRead,
) -> Result<Principal> {
    let user_id: i64 = row.try_get("user_id")?;
    let id: i64 = row.try_get("id")?;
    if !admin_approval::key_continuity::generation_matches(
        c,
        id,
        &row.try_get::<String, _>("kind")?,
        row.try_get("user_version")?,
        row.try_get("current_user_version")?,
    )
    .await?
    {
        return Err(IdentityError::Unauthorized);
    }
    let owner_account_id: i64 = row.try_get("owner_account_id")?;
    let team_id: Option<i64> = row.try_get("team_id")?;
    let kind = match row.try_get::<String, _>("kind")?.as_str() {
        "session" => CredentialKind::Session,
        "api_key" => CredentialKind::ApiKey,
        _ => return Err(IdentityError::Storage),
    };
    if team_id.is_none() && owner_account_id != row.try_get::<i64, _>("personal_account_id")? {
        return Err(IdentityError::Storage);
    }
    if kind == CredentialKind::Session {
        mfa::require_session_assurance_in_mode(c, id, user_id, row.try_get("user_version")?, mode)
            .await?;
    }
    let owner = team_id.map_or(
        Account {
            kind: AccountKind::Personal,
            id: user_id,
        },
        |id| Account {
            kind: AccountKind::Team,
            id,
        },
    );
    let mut funding_accounts = Vec::new();
    let mut funding_account_ids = Vec::new();
    if kind == CredentialKind::ApiKey {
        let rows = sqlx::query("SELECT r.position,r.payer_account_id,a.kind,a.active,u.id AS personal_id,t.id AS team_id FROM core_identity.key_funding_rules r JOIN core_identity.accounts a ON a.id=r.payer_account_id LEFT JOIN core_identity.users u ON u.personal_account_id=a.id LEFT JOIN core_identity.teams t ON t.account_id=a.id WHERE r.credential_id=$1 ORDER BY r.position")
            .bind(id).fetch_all(&mut *c).await?;
        if rows.is_empty() || rows.len() > 16 {
            return Err(IdentityError::Storage);
        }
        for (position, rule) in rows.into_iter().enumerate() {
            if usize::try_from(rule.try_get::<i16, _>("position")?).ok() != Some(position) {
                return Err(IdentityError::Storage);
            }
            if !rule.try_get::<bool, _>("active")? {
                return Err(IdentityError::Forbidden);
            }
            let account = match rule.try_get::<String, _>("kind")?.as_str() {
                "personal" => Account {
                    kind: AccountKind::Personal,
                    id: rule.try_get("personal_id")?,
                },
                "team" => Account {
                    kind: AccountKind::Team,
                    id: rule.try_get("team_id")?,
                },
                _ => return Err(IdentityError::Storage),
            };
            funding_accounts.push(account);
            funding_account_ids.push(rule.try_get("payer_account_id")?);
        }
        let preference: Option<String> = row.try_get("personal_billing_preference")?;
        let preference: Option<BillingPreference> = preference
            .map(|text| {
                serde_json::from_value(Value::String(text)).map_err(|_| IdentityError::Storage)
            })
            .transpose()?;
        let policy = FundingPolicy {
            version: 1,
            account_order: Some(funding_accounts),
            personal_billing_preference: preference,
        };
        let grants: Vec<i64> = sqlx::query_scalar("SELECT g.team_id FROM core_identity.credential_grants g JOIN core_identity.teams t ON t.id=g.team_id JOIN core_identity.accounts a ON a.id=t.account_id LEFT JOIN core_identity.memberships m ON m.team_id=t.id AND m.user_id=$2 WHERE g.credential_id=$1 AND t.active AND a.active AND t.version=g.team_version AND ((t.owner_user_id=$2 AND g.membership_version=0) OR (t.owner_user_id<>$2 AND m.active AND m.can_spend AND m.version=g.membership_version))")
            .bind(id).bind(user_id).fetch_all(&mut *c).await?;
        funding_accounts = policy
            .resolve(owner, &grants.into_iter().collect())
            .map_err(|_| IdentityError::Forbidden)?;
    }
    Ok(Principal {
        credential_id: id,
        credential_kind: kind,
        user_id,
        platform_level: row.try_get("platform_level")?,
        owner,
        funding_accounts,
        owner_account_id,
        funding_account_ids,
        user_version: row.try_get("user_version")?,
    })
}
async fn authenticate(c: &mut PgConnection, secret: &str, write: bool) -> Result<Principal> {
    let suffix = if write {
        " FOR SHARE OF c,u,pa,own"
    } else {
        ""
    };
    let row = sqlx::query(sqlx::AssertSqlSafe(format!(
        "{AUTH} AND c.digest=$1{suffix}"
    )))
    .bind(digest(secret)?)
    .fetch_optional(&mut *c)
    .await?
    .ok_or(IdentityError::Unauthorized)?;
    let actor = principal_with_assurance_mode(
        c,
        row,
        if write {
            mfa::AssuranceRead::Locked
        } else {
            mfa::AssuranceRead::Snapshot
        },
    )
    .await?;
    network_policy::authorize_request_ip(c, actor.user_id).await?;
    Ok(actor)
}
/// Authenticate a caller against this transaction's read snapshot without
/// taking authority locks. This is for read-only views, never spending writes.
pub(crate) async fn authenticate_readonly_in_transaction(
    c: &mut PgConnection,
    secret: &str,
) -> Result<Principal> {
    authenticate(c, secret, false).await
}
/// Authenticate and hold current credential, user and account authority locks
/// in the caller's transaction. Financial writes must use this same transaction.
pub(crate) async fn authorize_in_transaction(
    c: &mut PgConnection,
    secret: &str,
) -> Result<Principal> {
    authenticate(c, secret, true).await
}
/// A current personal Session may use only an eligible account routing group.
/// This is a dedicated model authority, never an API-key compatibility adapter.
pub(crate) async fn authorize_assistant_model_in_transaction(
    c: &mut PgConnection,
    secret: &str,
    group: &str,
) -> Result<Principal> {
    let actor = session(c, secret).await?;
    if actor.owner.kind != AccountKind::Personal || actor.owner.id != actor.user_id {
        return Err(IdentityError::Forbidden);
    }
    if !routing_group_allowed_in_transaction(c, actor.user_id, group).await? {
        return Err(IdentityError::Forbidden);
    }
    Ok(actor)
}
pub(crate) async fn authorize_bounty_session_in_transaction(
    c: &mut PgConnection,
    actor: &Principal,
    secret: &str,
) -> Result<()> {
    if actor.platform_level >= 5 {
        authorize_admin_read_snapshot(c, secret)
            .await
            .map_err(|_| IdentityError::Forbidden)?;
    }
    if actor.credential_kind != CredentialKind::Session {
        return Err(IdentityError::Forbidden);
    }
    Ok(())
}
async fn session(c: &mut PgConnection, secret: &str) -> Result<Principal> {
    let actor = authorize_in_transaction(c, secret).await?;
    if actor.credential_kind != CredentialKind::Session {
        return Err(IdentityError::Forbidden);
    }
    Ok(actor)
}
async fn lock_team(c: &mut PgConnection, team_id: i64) -> Result<PgRow> {
    sqlx::query("SELECT t.owner_user_id,t.created_by_user_id,t.account_id,t.name,t.version FROM core_identity.teams t JOIN core_identity.accounts a ON a.id=t.account_id WHERE t.id=$1 AND t.active AND a.active FOR UPDATE OF t FOR SHARE OF a")
        .bind(team_id).fetch_optional(c).await?.ok_or(IdentityError::Forbidden)
}
async fn team_role(
    c: &mut PgConnection,
    team: &PgRow,
    team_id: i64,
    user_id: i64,
) -> Result<(TeamRole, i64)> {
    if team.try_get::<i64, _>("owner_user_id")? == user_id {
        return Ok((TeamRole::Owner, 0));
    }
    let row = sqlx::query("SELECT role,version FROM core_identity.memberships WHERE team_id=$1 AND user_id=$2 AND active")
        .bind(team_id).bind(user_id).fetch_optional(c).await?.ok_or(IdentityError::Forbidden)?;
    Ok((
        parse_role(&row.try_get::<String, _>("role")?)?,
        row.try_get("version")?,
    ))
}

impl IdentityStore {
    pub fn from_pool(pool: PgPool) -> Self {
        Self {
            pool,
            registration_enabled: false,
            turnstile: None,
            password_register_enabled: true,
            oauth_register_enabled: true,
            oauth_registration_disabled_methods: Vec::new(),
            registration_email_domains: None,
            registration_email_verification_required: false,
            password_slots: std::sync::Arc::new(tokio::sync::Semaphore::new(2)),
            google: None,
            external: std::collections::BTreeMap::new(),
            telegram: None,
            federated: None,
            dashboard_routing: None,
            dashboard_image_prices: None,
            commerce_scope_enabled: false,
            financial_profile_enabled: false,
            account_links_enabled: false,
            api_key_encryption_key: None,
            mfa_keys: None,
        }
    }
    pub async fn connect(url: &str) -> Result<Self> {
        Self::connect_with_max_connections(url, 8).await
    }
    /// The HTTP host uses a smaller pool; offline tools retain the existing limit.
    pub async fn connect_with_max_connections(url: &str, maximum: u32) -> Result<Self> {
        if !(1..=8).contains(&maximum) {
            return Err(IdentityError::Invalid);
        }
        let pool = PgPoolOptions::new()
            .max_connections(maximum)
            .min_connections(0)
            .idle_timeout(Some(Duration::from_secs(30)))
            .acquire_timeout(Duration::from_secs(3))
            .after_connect(|c, _| {
                Box::pin(async move {
                    sqlx::query("SET statement_timeout='5s'")
                        .execute(&mut *c)
                        .await?;
                    sqlx::query("SET idle_in_transaction_session_timeout='10s'")
                        .execute(&mut *c)
                        .await?;
                    Ok(())
                })
            })
            .connect(url)
            .await?;
        Ok(Self::from_pool(pool))
    }
    /// Offline development bootstrap, not registration or an old-user import.
    pub async fn bootstrap_user(&self, user_id: i64, level: i16) -> Result<IssuedCredential> {
        if user_id <= 0 || !(0..=6).contains(&level) {
            return Err(IdentityError::Invalid);
        }
        let secret = new_secret("lmms_")?;
        let mut tx = self.pool.begin().await?;
        auth::lock_registration(&mut tx).await?;
        let role = match level {
            6 => "superadmin",
            5 => "admin",
            _ => "user",
        };
        let account_id = new_account(&mut tx, "personal").await?;
        sqlx::query("INSERT INTO core_identity.users(id,personal_account_id,platform_role) VALUES ($1,$2,$3)")
            .bind(user_id).bind(account_id).bind(role).execute(&mut *tx).await?;
        sqlx::query("SELECT setval('core_identity.users_id_seq', GREATEST((SELECT last_value FROM core_identity.users_id_seq), $1))")
            .bind(user_id).execute(&mut *tx).await?;
        let id: i64 = sqlx::query_scalar("INSERT INTO core_identity.credentials(digest,kind,user_id,user_version,owner_account_id,expires_at) VALUES ($1,'session',$2,1,$3,clock_timestamp()+$4::bigint*interval '1 second') RETURNING id")
            .bind(digest(&secret)?).bind(user_id).bind(account_id).bind(SESSION_TTL).fetch_one(&mut *tx).await?;
        sqlx::query("INSERT INTO core_identity.user_profiles(user_id,username,display_name,password_login_allowed) VALUES ($1,$2,$2,FALSE)")
            .bind(user_id).bind(format!("native_{user_id}")).execute(&mut *tx).await?;
        mfa::primary(&mut tx, user_id)
            .await?
            .persist(&mut tx, id)
            .await?;
        let actor = authenticate(&mut tx, &secret, false).await?;
        audit(
            &mut tx,
            &actor,
            "user.bootstrap",
            json!({"user_id":user_id,"account_id":account_id}),
        )
        .await?;
        tx.commit().await?;
        Ok(IssuedCredential { id, secret })
    }
    /// Read-only control-plane identity for work that survives browser access
    /// refresh. The binding is derived only after current Core authorization,
    /// in the same snapshot; callers never supply a browser family identifier.
    pub async fn authorize_with_session_binding(
        &self,
        secret: &str,
    ) -> Result<(Principal, String)> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .execute(&mut *tx)
            .await?;
        let actor = authenticate(&mut tx, secret, false).await?;
        let binding = if actor.credential_kind == CredentialKind::Session {
            let browser_sid: Option<String> = sqlx::query_scalar(
                "SELECT sid FROM core_identity.web_sessions WHERE current_credential_id=$1 AND user_id=$2 AND user_version=$3",
            )
            .bind(actor.credential_id)
            .bind(actor.user_id)
            .bind(actor.credential_generation())
            .fetch_optional(&mut *tx)
            .await?;
            let mut hash = Sha256::new();
            hash.update(b"lmm-core-session-binding-v1\0");
            hash.update(actor.user_id.to_be_bytes());
            hash.update(actor.credential_generation().to_be_bytes());
            if let Some(sid) = browser_sid {
                hash.update(b"\0browser\0");
                hash.update(sid.as_bytes());
            } else {
                hash.update(b"\0credential\0");
                hash.update(actor.credential_id.to_be_bytes());
            }
            format!("v1:{}", crate::hex_codec::encode(hash.finalize()))
        } else {
            String::new()
        };
        tx.commit().await?;
        Ok((actor, binding))
    }

    pub async fn authorize(&self, secret: &str) -> Result<Principal> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .execute(&mut *tx)
            .await?;
        let actor = authenticate(&mut tx, secret, false).await?;
        tx.commit().await?;
        Ok(actor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn invalid_connection_limit_is_rejected_without_connecting() {
        assert!(matches!(
            IdentityStore::connect_with_max_connections("unused", 0).await,
            Err(IdentityError::Invalid)
        ));
        assert!(matches!(
            IdentityStore::connect_with_max_connections("unused", 9).await,
            Err(IdentityError::Invalid)
        ));
    }
    #[test]
    fn secrets_are_random_bounded_and_not_normalized() {
        let first = new_secret("lmmk_").unwrap();
        let second = new_secret("lmmk_").unwrap();
        assert_eq!(first.len(), 69);
        assert_ne!(digest(&first).unwrap(), digest(&second).unwrap());
        assert_ne!(
            digest(&first).unwrap(),
            digest(&first.to_uppercase()).unwrap()
        );
        assert_eq!(
            digest(&format!(" {first}")),
            Err(IdentityError::Unauthorized)
        );
        assert_eq!(digest(&"a".repeat(257)), Err(IdentityError::Unauthorized));
        assert_eq!(valid_ttl(0, MAX_TTL), Err(IdentityError::Invalid));
        assert_eq!(valid_ttl(MAX_TTL + 1, MAX_TTL), Err(IdentityError::Invalid));
    }
}

mod email_authority;
pub mod email_business;
pub(crate) mod email_notice;
