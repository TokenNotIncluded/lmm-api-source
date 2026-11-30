//! Persistence and policy for developer-registered clients.
use super::{IdentityError, IdentityStore, Result, session};
use rand::{TryRng as _, rngs::SysRng};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, Row, postgres::PgRow};

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ClientKind {
    Native,
    Web,
}

impl ClientKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Web => "web",
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NewClient {
    pub(crate) name: String,
    pub(crate) kind: ClientKind,
    pub(crate) redirect_uris: Vec<String>,
}

#[derive(Serialize)]
pub(crate) struct RegisteredClient {
    pub(crate) client_id: String,
    pub(crate) owner_user_id: Option<i64>,
    pub(crate) name: String,
    pub(crate) kind: String,
    pub(crate) redirect_uris: Vec<String>,
    pub(crate) enabled: bool,
}

fn project(row: PgRow) -> Result<RegisteredClient> {
    Ok(RegisteredClient {
        client_id: row.try_get("id")?,
        owner_user_id: row.try_get("owner_user_id")?,
        name: row.try_get("name")?,
        kind: row.try_get("kind")?,
        redirect_uris: row.try_get("redirect_uris")?,
        enabled: row.try_get("enabled")?,
    })
}

pub(crate) const SCHEMA: &str = include_str!("../../schema/oauth_client_registry.sql");

impl NewClient {
    fn validate(&mut self) -> Result<()> {
        self.name = self.name.trim().to_owned();
        if self.name.is_empty()
            || self.name.len() > 128
            || self.name.chars().any(char::is_control)
            || !(1..=10).contains(&self.redirect_uris.len())
        {
            return Err(IdentityError::Invalid);
        }
        for (index, value) in self.redirect_uris.iter().enumerate() {
            validate_redirect(self.kind, value)?;
            if self.redirect_uris[..index].contains(value) {
                return Err(IdentityError::Invalid);
            }
        }
        Ok(())
    }
}

fn validate_redirect(kind: ClientKind, value: &str) -> Result<()> {
    let url = reqwest::Url::parse(value).map_err(|_| IdentityError::Invalid)?;
    if value.len() > 256
        || url.as_str() != value
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.query_pairs().any(|(name, _)| {
            matches!(
                name.as_ref(),
                "code" | "state" | "iss" | "error" | "error_description" | "error_uri"
            )
        })
    {
        return Err(IdentityError::Invalid);
    }
    match kind {
        ClientKind::Web if url.scheme() == "https" && url.domain().is_some() => Ok(()),
        ClientKind::Native
            if url.scheme() == "http"
                && matches!(url.host_str(), Some("127.0.0.1" | "[::1]"))
                && url.port().is_none()
                && url.query().is_none() =>
        {
            Ok(())
        }
        _ => Err(IdentityError::Invalid),
    }
}

pub(crate) fn is_registered_id(id: &str) -> bool {
    id.strip_prefix("lmm_app_").is_some_and(|tail| {
        tail.len() == 64
            && tail
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    })
}

fn matches_redirect(kind: ClientKind, templates: &[String], redirect: &str) -> bool {
    match kind {
        ClientKind::Web => templates.iter().any(|template| template == redirect),
        ClientKind::Native => {
            let Ok(mut url) = reqwest::Url::parse(redirect) else {
                return false;
            };
            if redirect.len() > 256
                || url.as_str() != redirect
                || url.port().is_none_or(|port| port == 0)
            {
                return false;
            }
            url.set_port(None).is_ok() && templates.iter().any(|template| template == url.as_str())
        }
    }
}

/// Lock an active registration in the caller's authorization transaction.
/// A simultaneous disable must win before the next authorization or token write.
pub(crate) async fn require_active_client(
    connection: &mut PgConnection,
    id: &str,
    redirect: Option<&str>,
) -> Result<String> {
    if !is_registered_id(id) {
        return Err(IdentityError::Unauthorized);
    }
    let row = sqlx::query(
        "SELECT name,kind,redirect_uris FROM core_oauth_registry.clients
         WHERE id=$1 AND disabled_at IS NULL FOR SHARE",
    )
    .bind(id)
    .fetch_optional(connection)
    .await?
    .ok_or(IdentityError::Unauthorized)?;
    let kind = match row.try_get::<&str, _>("kind")? {
        "native" => ClientKind::Native,
        "web" => ClientKind::Web,
        _ => return Err(IdentityError::Storage),
    };
    if let Some(redirect) = redirect {
        let templates: Vec<String> = row.try_get("redirect_uris")?;
        if !matches_redirect(kind, &templates, redirect) {
            return Err(IdentityError::Unauthorized);
        }
    }
    Ok(row.try_get("name")?)
}

impl IdentityStore {
    pub(crate) async fn register_oauth_client(
        &self,
        secret: &str,
        mut input: NewClient,
        platform: bool,
    ) -> Result<RegisteredClient> {
        input.validate()?;
        let mut tx = self.pool.begin().await?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL SERIALIZABLE")
            .execute(&mut *tx)
            .await?;
        let actor = if platform {
            super::permissions::authorize_admin_read_locked(&mut tx, secret)
                .await
                .map_err(|_| IdentityError::Forbidden)?
        } else {
            session(&mut tx, secret).await?
        };
        let mut entropy = [0; 32];
        SysRng
            .try_fill_bytes(&mut entropy)
            .map_err(|_| IdentityError::Storage)?;
        let id = format!("lmm_app_{}", crate::hex_codec::encode(entropy));
        let client = project(sqlx::query(
            "INSERT INTO core_oauth_registry.clients(id,owner_user_id,created_by,name,kind,redirect_uris)
             VALUES ($1,$2,$3,$4,$5,$6)
             RETURNING id,owner_user_id,name,kind,redirect_uris,true AS enabled",
        )
        .bind(id)
        .bind((!platform).then_some(actor.user_id))
        .bind(actor.user_id)
        .bind(input.name)
        .bind(input.kind.as_str())
        .bind(input.redirect_uris)
        .fetch_one(&mut *tx)
        .await?)?;
        tx.commit().await?;
        Ok(client)
    }

    pub(crate) async fn list_oauth_clients(
        &self,
        secret: &str,
        platform: bool,
    ) -> Result<Vec<RegisteredClient>> {
        let mut tx = self.pool.begin().await?;
        let actor = if platform {
            super::permissions::authorize_admin_read_locked(&mut tx, secret)
                .await
                .map_err(|_| IdentityError::Forbidden)?
        } else {
            session(&mut tx, secret).await?
        };
        let clients = sqlx::query(
            "SELECT id,owner_user_id,name,kind,redirect_uris,disabled_at IS NULL AS enabled
             FROM core_oauth_registry.clients
             WHERE ($2 OR owner_user_id=$1)
             ORDER BY created_at DESC,id LIMIT 100",
        )
        .bind(actor.user_id)
        .bind(platform)
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .map(project)
        .collect::<Result<_>>()?;
        tx.commit().await?;
        Ok(clients)
    }

    pub(crate) async fn disable_oauth_client(
        &self,
        secret: &str,
        id: &str,
        platform: bool,
    ) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL SERIALIZABLE")
            .execute(&mut *tx)
            .await?;
        let actor = if platform {
            super::permissions::authorize_admin_read_locked(&mut tx, secret)
                .await
                .map_err(|_| IdentityError::Forbidden)?
        } else {
            session(&mut tx, secret).await?
        };
        let result = sqlx::query(
            "UPDATE core_oauth_registry.clients
             SET disabled_at=COALESCE(disabled_at,statement_timestamp()),disabled_by=COALESCE(disabled_by,$2)
             WHERE id=$1 AND ($3 OR owner_user_id=$2)",
        )
        .bind(id)
        .bind(actor.user_id)
        .bind(platform)
        .execute(&mut *tx)
        .await?;
        if result.rows_affected() == 0 {
            return Err(IdentityError::Forbidden);
        }
        tx.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_callback_requires_an_exact_path_and_host() {
        let web = vec!["https://example.org/login/callback?channel=desktop".into()];
        assert!(matches_redirect(ClientKind::Web, &web, &web[0]));
        assert!(!matches_redirect(
            ClientKind::Web,
            &web,
            "https://example.org/login/callback?channel=web"
        ));
        let native = vec!["http://127.0.0.1/callback".into()];
        assert!(matches_redirect(
            ClientKind::Native,
            &native,
            "http://127.0.0.1:54321/callback"
        ));
        for candidate in [
            "http://127.0.0.1/callback",
            "http://127.0.0.1:54321/other",
            "http://127.0.0.2:54321/callback",
            "http://127.0.0.1:54321/callback?state=x",
        ] {
            assert!(!matches_redirect(ClientKind::Native, &native, candidate));
        }
    }

    #[test]
    fn callback_registration_rejects_ambiguous_uri_forms() {
        assert!(validate_redirect(ClientKind::Web, "https://example.org/login/callback").is_ok());
        assert!(validate_redirect(ClientKind::Native, "http://127.0.0.1/callback").is_ok());
        assert!(validate_redirect(ClientKind::Native, "http://[::1]/callback").is_ok());
        for candidate in [
            "http://example.org/callback",
            "https://user@example.org/callback",
            "https://example.org/callback#fragment",
            "https://EXAMPLE.org/callback",
        ] {
            assert!(validate_redirect(ClientKind::Web, candidate).is_err());
        }
        for candidate in [
            "http://localhost/callback",
            "http://127.0.0.1:8080/callback",
            "http://127.0.0.1/callback?extra=1",
        ] {
            assert!(validate_redirect(ClientKind::Native, candidate).is_err());
        }
    }
}
