//! The LMM account owns its handle. The stable user ID remains the account key.
use super::{IdentityError, IdentityStore, Result, audit, auth, session};
use chrono::{DateTime, Utc};
use serde::{Serialize, Serializer};
use serde_json::json;
use sqlx::{PgConnection, Row};

const CHANGED: &str = "dashboard.handle.changed";
const CHOICE_REQUIRED: &str = "dashboard.handle.choice_required";
const RESERVED: &[&str] = &[
    "admin",
    "administrator",
    "api",
    "auth",
    "bin",
    "daemon",
    "default",
    "github",
    "guest",
    "help",
    "http",
    "https",
    "login",
    "logout",
    "mcp",
    "nobody",
    "null",
    "oauth",
    "operator",
    "portal",
    "root",
    "server",
    "setup",
    "ssmcp",
    "ssmcpd",
    "staff",
    "support",
    "system",
    "undefined",
    "user",
    "users",
    "www",
];

#[derive(Serialize)]
pub(crate) struct HandleStatus {
    pub handle: String,
    pub needs_setup: bool,
    #[serde(serialize_with = "serialize_deadline")]
    pub next_change_at: Option<DateTime<Utc>>,
}

fn serialize_deadline<S: Serializer>(
    deadline: &Option<DateTime<Utc>>,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    deadline
        .as_ref()
        .map(DateTime::to_rfc3339)
        .serialize(serializer)
}

pub(crate) fn normalize(input: &str) -> Result<String> {
    let bytes = input.as_bytes();
    if !(3..=20).contains(&bytes.len())
        || !bytes[0].is_ascii_alphabetic()
        || !bytes[bytes.len() - 1].is_ascii_alphanumeric()
        || !bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
    {
        return Err(IdentityError::Invalid);
    }
    let name = input.to_ascii_lowercase();
    if RESERVED.contains(&name.as_str()) || name.starts_with("gh-") || name.starts_with("github-") {
        return Err(IdentityError::Invalid);
    }
    Ok(name)
}

pub(super) async fn require_choice(connection: &mut PgConnection, user: i64) -> Result<()> {
    sqlx::query("INSERT INTO core_identity.audit(actor_user_id,action,target) VALUES ($1,$2,'{}')")
        .bind(user)
        .bind(CHOICE_REQUIRED)
        .execute(connection)
        .await?;
    Ok(())
}

pub(crate) async fn status(connection: &mut PgConnection, user: i64) -> Result<HandleStatus> {
    let row = sqlx::query(
        "SELECT p.username, a.action, CASE WHEN a.action=$2 THEN
            ((a.created_at AT TIME ZONE 'UTC') + interval '1 month') AT TIME ZONE 'UTC'
          END AS next_change_at
         FROM core_identity.user_profiles p
         LEFT JOIN LATERAL (
             SELECT action,created_at FROM core_identity.audit
             WHERE actor_user_id=p.user_id AND action IN ($2,$3) ORDER BY id DESC LIMIT 1
         ) a ON true
         WHERE p.user_id=$1",
    )
    .bind(user)
    .bind(CHANGED)
    .bind(CHOICE_REQUIRED)
    .fetch_one(connection)
    .await?;
    let handle = row.try_get::<String, _>("username")?;
    let action = row.try_get::<Option<String>, _>("action")?;
    Ok(HandleStatus {
        needs_setup: action.as_deref() == Some(CHOICE_REQUIRED),
        handle,
        next_change_at: row.try_get("next_change_at")?,
    })
}

impl IdentityStore {
    pub(crate) async fn dashboard_handle(&self, secret: &str) -> Result<HandleStatus> {
        let mut tx = self.pool.begin().await?;
        let actor = session(&mut tx, secret).await?;
        let profile = status(&mut tx, actor.user_id).await?;
        tx.commit().await?;
        Ok(profile)
    }

    pub(crate) async fn set_dashboard_handle(
        &self,
        secret: &str,
        input: &str,
    ) -> Result<HandleStatus> {
        let handle = normalize(input)?;
        let mut tx = self.pool.begin().await?;
        let actor = session(&mut tx, secret).await?;
        auth::lock_registration(&mut tx).await?;
        sqlx::query("SELECT user_id FROM core_identity.user_profiles WHERE user_id=$1 FOR UPDATE")
            .bind(actor.user_id)
            .fetch_one(&mut *tx)
            .await?;
        let profile = status(&mut tx, actor.user_id).await?;
        let changed = profile.handle != handle;
        if changed {
            let blocked: bool = sqlx::query_scalar(
                "SELECT COALESCE($1::timestamptz > clock_timestamp(),false) OR EXISTS (
                     SELECT FROM core_identity.user_profiles WHERE user_id<>$2 AND
                       (lower(username)=$3 OR (email_login_allowed AND lower(btrim(email))=$3))
                 )",
            )
            .bind(profile.next_change_at)
            .bind(actor.user_id)
            .bind(&handle)
            .fetch_one(&mut *tx)
            .await?;
            if blocked {
                return Err(IdentityError::Conflict);
            }
            sqlx::query("UPDATE core_identity.user_profiles SET username=$2 WHERE user_id=$1")
                .bind(actor.user_id)
                .bind(&handle)
                .execute(&mut *tx)
                .await?;
        }
        if changed || profile.needs_setup {
            audit(
                &mut tx,
                &actor,
                CHANGED,
                json!({"from":profile.handle,"to":handle}),
            )
            .await?;
        }
        let profile = status(&mut tx, actor.user_id).await?;
        tx.commit().await?;
        Ok(profile)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[sqlx::test(migrations = false)]
    async fn first_choice_and_rename_limit_are_bound_to_the_account(pool: sqlx::PgPool) {
        crate::core_schema::init(&pool).await.unwrap();
        let store = IdentityStore::from_pool(pool.clone());
        let account = store.bootstrap_user(31, 0).await.unwrap();
        let other = store.bootstrap_user(32, 0).await.unwrap();
        {
            let mut connection = pool.acquire().await.unwrap();
            require_choice(&mut connection, 31).await.unwrap();
        }
        assert!(
            store
                .dashboard_handle(&account.secret)
                .await
                .unwrap()
                .needs_setup
        );
        let (left, right) = tokio::join!(
            store.set_dashboard_handle(&account.secret, "First-Handle"),
            store.set_dashboard_handle(&account.secret, "Second-Handle"),
        );
        let (winner, rejected) = if left.is_ok() {
            (left, right)
        } else {
            (right, left)
        };
        assert!(matches!(rejected, Err(IdentityError::Conflict)));
        let winner = winner.unwrap();
        assert!(!winner.needs_setup && winner.next_change_at.is_some());
        assert_eq!(winner.handle, winner.handle.to_ascii_lowercase());
        assert!(
            store
                .set_dashboard_handle(&account.secret, &winner.handle)
                .await
                .is_ok()
        );
        assert!(matches!(
            store
                .set_dashboard_handle(&other.secret, &winner.handle.to_ascii_uppercase())
                .await,
            Err(IdentityError::Conflict)
        ));
    }
}
