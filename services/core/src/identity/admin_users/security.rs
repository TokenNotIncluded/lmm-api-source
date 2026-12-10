//! Administrator account suspension and credential recovery for ordinary users.
//! These operations use the existing identity generation and audit transaction.
use super::{AdminUsersStore, ProfileError};
use crate::identity::{self, CredentialKind};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, State, rejection::JsonRejection},
    http::{HeaderMap, header},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, Row};

const CONTRACT: &str = "core.admin-user-security.v1";
type Result<T> = std::result::Result<T, ProfileError>;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SecurityAction {
    Disable,
    Enable,
    ResetMfa,
    ResetPassword,
    RevokeCredentials,
}
impl SecurityAction {
    fn audit_name(self) -> &'static str {
        match self {
            Self::Disable => "admin.user.disable",
            Self::Enable => "admin.user.enable",
            Self::ResetMfa => "admin.user.mfa.reset",
            Self::ResetPassword => "admin.user.password.reset",
            Self::RevokeCredentials => "admin.user.credentials.revoke",
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecurityRequest {
    pub expected_auth_version: String,
    pub action: SecurityAction,
    pub reason: String,
    #[serde(default)]
    pub public_reason: Option<String>,
}
impl SecurityRequest {
    fn validate(&self) -> Result<i64> {
        let value = &self.expected_auth_version;
        if value.is_empty()
            || value.starts_with('0')
            || value.len() > 19
            || !value.bytes().all(|b| b.is_ascii_digit())
            || self.reason.trim().is_empty()
            || self.reason.len() > 1000
            || self.reason.chars().any(char::is_control)
            || self.public_reason.as_ref().is_some_and(|reason| {
                self.action != SecurityAction::Disable
                    || reason.trim().is_empty()
                    || reason.len() > 1000
                    || reason.chars().any(char::is_control)
            })
        {
            return Err(ProfileError::Invalid);
        }
        let version = value.parse::<i64>().map_err(|_| ProfileError::Invalid)?;
        if version <= 0 || version == i64::MAX {
            return Err(ProfileError::Invalid);
        }
        Ok(version)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PasswordResetRequest {
    expected_auth_version: String,
    reason: String,
    password: String,
}

#[derive(Debug, Serialize)]
pub struct SecuritySnapshot {
    pub contract: &'static str,
    pub user_id: String,
    pub auth_version: String,
    pub active: bool,
    pub account_active: bool,
    pub mfa_enabled: bool,
}
#[derive(Serialize)]
pub struct SecurityUpdate {
    pub changed: bool,
    pub user: SecuritySnapshot,
}

pub(super) async fn target(c: &mut PgConnection, id: i64, lock: bool) -> Result<SecuritySnapshot> {
    if id <= 0 {
        return Err(ProfileError::Invalid);
    }
    let suffix = if lock { " FOR UPDATE OF u" } else { "" };
    let row = sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT u.auth_version,u.active,u.platform_role,a.active AS account_active,
         EXISTS(SELECT 1 FROM core_identity.mfa_factors f WHERE f.user_id=u.id AND f.enabled) AS mfa_enabled,
         EXISTS(SELECT 1 FROM core_identity.privileged_import_facts p WHERE p.user_id=u.id) AS imported_admin
         FROM core_identity.users u JOIN core_identity.accounts a ON a.id=u.personal_account_id
         WHERE u.id=$1{suffix}"
    )))
    .bind(id)
    .fetch_optional(&mut *c)
    .await?
    .ok_or(ProfileError::NotFound)?;
    // Imported privileged activation stays with the offline approval executor.
    // Admins cannot recover another administrator through a generic user action.
    if row.try_get::<String, _>("platform_role")? != "user"
        || row.try_get::<bool, _>("imported_admin")?
    {
        return Err(ProfileError::Forbidden);
    }
    Ok(SecuritySnapshot {
        contract: CONTRACT,
        user_id: id.to_string(),
        auth_version: row.try_get::<i64, _>("auth_version")?.to_string(),
        active: row.try_get("active")?,
        account_active: row.try_get("account_active")?,
        mfa_enabled: row.try_get("mfa_enabled")?,
    })
}

impl AdminUsersStore {
    pub async fn user_security(&self, secret: &str, id: i64) -> Result<SecuritySnapshot> {
        let mut tx = self.begin().await?;
        Self::authorize(&mut tx, secret).await?;
        let snapshot = target(&mut tx, id, false).await?;
        tx.commit().await?;
        Ok(snapshot)
    }

    pub async fn update_user_security(
        &self,
        secret: &str,
        id: i64,
        input: &SecurityRequest,
    ) -> Result<SecurityUpdate> {
        self.write_user_security(secret, id, input, None).await
    }

    async fn reset_user_password(
        &self,
        secret: &str,
        id: i64,
        input: PasswordResetRequest,
    ) -> Result<SecurityUpdate> {
        let request = SecurityRequest {
            expected_auth_version: input.expected_auth_version,
            action: SecurityAction::ResetPassword,
            reason: input.reason,
            public_reason: None,
        };
        request.validate()?;
        identity::auth::password_policy(&input.password)?;
        // Authorize before Argon2. Recheck the actor and the target generation
        // in the write transaction after hashing.
        let before = self.user_security(secret, id).await?;
        if before.auth_version != request.expected_auth_version {
            return Err(ProfileError::Conflict);
        }
        let hash = self.identity.hash_password(input.password).await?;
        self.write_user_security(secret, id, &request, Some(hash))
            .await
    }

    async fn write_user_security(
        &self,
        secret: &str,
        id: i64,
        input: &SecurityRequest,
        password_hash: Option<String>,
    ) -> Result<SecurityUpdate> {
        let expected = input.validate()?;
        if (input.action == SecurityAction::ResetPassword) != password_hash.is_some() {
            return Err(ProfileError::Invalid);
        }
        let mut tx = self.identity.pool.begin().await?;
        sqlx::query("SET LOCAL statement_timeout='5s'")
            .execute(&mut *tx)
            .await?;
        sqlx::query("SET LOCAL lock_timeout='500ms'")
            .execute(&mut *tx)
            .await?;
        let actor = identity::authorize_in_transaction(&mut tx, secret).await?;
        if actor.credential_kind != CredentialKind::Session || actor.user_id == id {
            return Err(ProfileError::Forbidden);
        }
        // Includes the complete imported-admin permission policy check while
        // the current Session, user, account and factor locks remain held.
        Self::authorize(&mut tx, secret).await?;
        let before = target(&mut tx, id, true).await?;
        if before.auth_version != input.expected_auth_version {
            return Err(ProfileError::Conflict);
        }
        if input.action == SecurityAction::Enable && !before.account_active {
            return Err(ProfileError::Forbidden);
        }
        let changed = match input.action {
            SecurityAction::Disable => before.active,
            SecurityAction::Enable => !before.active,
            SecurityAction::ResetMfa
            | SecurityAction::ResetPassword
            | SecurityAction::RevokeCredentials => true,
        };
        if changed {
            if let Some(hash) = password_hash {
                let canonical = format!("web_{}", &identity::new_secret("")?[..32]);
                sqlx::query(
                    "INSERT INTO core_identity.password_logins(login_name,user_id,password_hash)
                     VALUES ($1,$2,$3)
                     ON CONFLICT (user_id) DO UPDATE SET password_hash=EXCLUDED.password_hash",
                )
                .bind(canonical)
                .bind(id)
                .bind(hash)
                .execute(&mut *tx)
                .await?;
                let profile_email: String = sqlx::query_scalar(
                    "SELECT email FROM core_identity.user_profiles WHERE user_id=$1 FOR UPDATE NOWAIT",
                )
                .bind(id)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or(ProfileError::Invalid)?;
                let email = identity::email::EmailAddress::parse(&profile_email).ok();
                let profile = sqlx::query(
                    r#"UPDATE core_identity.user_profiles pr SET legacy_bcrypt_allowed=FALSE,
                         password_login_allowed=TRUE,
                         email_login_allowed=pr.email_login_allowed OR (
                             $2::text IS NOT NULL
                             AND lower(btrim(pr.email) COLLATE "C")=$2
                             AND NOT EXISTS (
                                 SELECT 1 FROM core_identity.user_profiles other
                                 WHERE other.user_id<>pr.user_id AND (
                                     lower(btrim(other.email) COLLATE "C")=$2
                                     OR lower(other.username COLLATE "C")=$2))
                             AND NOT EXISTS (
                                 SELECT 1 FROM core_identity.email_addresses e
                                 WHERE (e.user_id=pr.user_id OR e.email_key=$2)
                                     AND (e.user_id IS DISTINCT FROM pr.user_id
                                         OR e.email_key<>$2 OR e.state='conflict'
                                         OR e.email_version<>pr.email_version)))
                     WHERE pr.user_id=$1"#,
                )
                .bind(id)
                .bind(email.as_ref().map(identity::email::EmailAddress::as_str))
                .execute(&mut *tx)
                .await?;
                if profile.rows_affected() != 1 {
                    return Err(ProfileError::Invalid);
                }
            }
            if input.action == SecurityAction::ResetMfa {
                sqlx::query("UPDATE core_identity.mfa_factors SET enabled=FALSE,revision=revision+1,key_id=NULL,encrypted_secret=NULL,last_used_step=NULL,failed_attempts=0,locked_until=NULL WHERE user_id=$1")
                    .bind(id).execute(&mut *tx).await?;
                sqlx::query("UPDATE core_identity.mfa_backup_codes SET consumed_at=COALESCE(consumed_at,clock_timestamp()) WHERE user_id=$1")
                    .bind(id).execute(&mut *tx).await?;
                sqlx::query("UPDATE core_identity.mfa_enrollments SET revoked_at=COALESCE(revoked_at,clock_timestamp()) WHERE user_id=$1 AND consumed_at IS NULL")
                    .bind(id).execute(&mut *tx).await?;
                sqlx::query("UPDATE core_identity.mfa_challenges SET consumed_at=COALESCE(consumed_at,clock_timestamp()) WHERE user_id=$1")
                    .bind(id).execute(&mut *tx).await?;
                sqlx::query("UPDATE core_identity.user_profiles SET second_factor_required=FALSE WHERE user_id=$1")
                    .bind(id).execute(&mut *tx).await?;
            }
            let active = match input.action {
                SecurityAction::Disable => false,
                SecurityAction::Enable => true,
                _ => before.active,
            };
            // The profile trigger may already have advanced the generation.
            // Either way every old Session and API key stays invalid forever.
            sqlx::query("UPDATE core_identity.users SET active=$2,auth_version=GREATEST(auth_version,$3) WHERE id=$1")
                .bind(id).bind(active).bind(expected + 1).execute(&mut *tx).await?;
            sqlx::query("UPDATE core_identity.credentials SET revoked_at=clock_timestamp() WHERE user_id=$1 AND revoked_at IS NULL")
                .bind(id).execute(&mut *tx).await?;
            sqlx::query("UPDATE core_identity.web_sessions SET revoked_at=clock_timestamp() WHERE user_id=$1 AND revoked_at IS NULL")
                .bind(id).execute(&mut *tx).await?;
            identity::audit(
                &mut tx,
                &actor,
                input.action.audit_name(),
                serde_json::json!({
                    "user_id": id, "previous_auth_version": input.expected_auth_version,
                    "reason": input.reason.trim(), "active": active,
                    "auth_version": (expected + 1).to_string(),
                    "public_reason": input.public_reason.as_ref().map(|reason| reason.trim())
                }),
            )
            .await?;
        }
        let user = target(&mut tx, id, false).await?;
        tx.commit().await?;
        Ok(SecurityUpdate { changed, user })
    }
}

pub(super) fn bearer(headers: &HeaderMap) -> Result<&str> {
    let mut values = headers.get_all(header::AUTHORIZATION).iter();
    let raw = values
        .next()
        .ok_or(ProfileError::Unauthorized)?
        .to_str()
        .map_err(|_| ProfileError::Unauthorized)?;
    if values.next().is_some() {
        return Err(ProfileError::Unauthorized);
    }
    let (scheme, secret) = raw.split_once(' ').ok_or(ProfileError::Unauthorized)?;
    if !scheme.eq_ignore_ascii_case("Bearer") {
        return Err(ProfileError::Unauthorized);
    }
    Ok(secret)
}
pub(super) fn routes() -> Router<AdminUsersStore> {
    Router::new()
        .route("/core/v1/admin/user-security/{id}", get(read))
        .route("/core/v1/admin/user-security/{id}/actions", post(update))
        .route(
            "/core/v1/admin/user-security/{id}/password",
            post(reset_password),
        )
        .layer(DefaultBodyLimit::max(4096))
}
async fn reset_password(
    State(store): State<AdminUsersStore>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    input: std::result::Result<Json<PasswordResetRequest>, JsonRejection>,
) -> Result<Json<SecurityUpdate>> {
    let Json(input) = input.map_err(|_| ProfileError::Invalid)?;
    Ok(Json(
        store
            .reset_user_password(bearer(&headers)?, id, input)
            .await?,
    ))
}

async fn read(
    State(store): State<AdminUsersStore>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<SecuritySnapshot>> {
    Ok(Json(store.user_security(bearer(&headers)?, id).await?))
}
async fn update(
    State(store): State<AdminUsersStore>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    input: std::result::Result<Json<SecurityRequest>, JsonRejection>,
) -> Result<Json<SecurityUpdate>> {
    let secret = bearer(&headers)?;
    let Json(input) = input.map_err(|_| ProfileError::Invalid)?;
    Ok(Json(store.update_user_security(secret, id, &input).await?))
}

#[cfg(test)]
#[path = "security_tests.rs"]
mod tests;
