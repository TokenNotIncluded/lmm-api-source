//! Durable native-browser issuer, isolated from the unissued Pi fixture adapter.
use super::protocol::{self, AuthorizationRequest, LmmProfile, TokenRequest, TokenWire};
use super::*;
use crate::identity::oauth_client_registry::{is_registered_id, require_active_client};
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Clone)]
pub struct LmmIssuer {
    pub(super) oidc_keys: Option<std::sync::Arc<super::oidc::OidcSigningKeys>>,
    pub(super) registered_profile: bool,
    pub(super) identity: IdentityStore,
    pub(super) profile: LmmProfile,
    pub(super) access_ttl: i64,
    pub(super) family_ttl: i64,
    pub(super) managed_keys: Option<std::sync::Arc<super::managed::ManagedRecoveryKeys>>,
    pub(super) catalog_surface: Option<std::sync::Arc<crate::model_http::CatalogSurface>>,
}
/// Server-rendered ceremony material only. Never Debug or a login credential.
pub struct ConsentPage {
    pub openid: bool,
    pub share_handle: bool,
    pub binding: String,
    pub csrf: String,
    pub expires_at: i64,
    pub account: Option<String>,
    pub client_id: String,
    /// Canonical loopback callback from the validated authorization request.
    pub redirect_uri: String,
    pub maximum_budget_credits: Option<i64>,
    pub budget_uses_wallet_snapshot: bool,
    pub groups: Vec<String>,
    pub installation_id: Option<String>,
    pub display_label: Option<String>,
}
pub struct AuthorizationRedirect {
    pub uri: String,
}

/// Redacted browser-grant inventory for the signed-in account. Token values
/// and token digests never leave Core; the family id is only a revocation
/// handle bound again to the caller's current browser session.
#[derive(Serialize)]
pub struct BrowserGrantSummary {
    pub id: String,
    pub client_id: String,
    pub purpose: String,
    pub scopes: Vec<String>,
    pub budget_credits: Option<i64>,
    pub created_at: i64,
    pub expires_at: i64,
    pub revoked_at: Option<i64>,
    pub active: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub managed_application: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub installation_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_label: Option<String>,
}

impl LmmIssuer {
    pub async fn open(
        identity: IdentityStore,
        profile: LmmProfile,
        access_ttl: i64,
        family_ttl: i64,
    ) -> Result<Self> {
        valid_ttl(access_ttl, 86400)?;
        valid_ttl(family_ttl, 31536000)?;
        let mut tx = transaction(&identity.pool).await?;
        IdentityStore::check_schema_connection(&mut tx).await?;
        let r=sqlx::query("SELECT version,ddl_fingerprint,catalog_fingerprint FROM core_oauth.contract WHERE singleton")
            .fetch_one(&mut *tx).await?;
        let oauth_catalog = r.try_get::<Vec<u8>, _>("catalog_fingerprint")?;
        if r.try_get::<i32, _>("version")? != 1
            || r.try_get::<Vec<u8>, _>("ddl_fingerprint")?
                != Sha256::digest(SCHEMA.as_bytes()).to_vec()
            || oauth_catalog != catalog(&mut tx).await?
        {
            return Err(IdentityError::Storage);
        }
        // Require explicit installation of the new issuer relations. Startup
        // only checks; it never creates tables or repairs stored fingerprints.
        sqlx::query("SELECT binding_digest FROM core_oauth.authorization_requests LIMIT 0")
            .execute(&mut *tx)
            .await?;
        sqlx::query("SELECT digest FROM core_oauth.authorization_codes LIMIT 0")
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(Self {
            identity,
            profile,
            access_ttl,
            family_ttl,
            catalog_surface: None,
            managed_keys: None,
            oidc_keys: None,
            registered_profile: crate::hex_codec::encode(oauth_catalog)
                == crate::ssmcp_relay::PROFILE_OAUTH_CATALOG_SHA256,
        })
    }
    /// Only server startup can obtain the opaque validated gateway surface.
    pub fn with_catalog_surface(
        mut self,
        surface: std::sync::Arc<crate::model_http::CatalogSurface>,
    ) -> Self {
        self.catalog_surface = Some(surface);
        self
    }
    pub(crate) async fn rate_limit(&self, peer: &str) -> Result<bool> {
        self.identity
            .auth_rate_limit("oauth2_native_peer", peer, 60)
            .await
    }
    pub fn profile(&self) -> &LmmProfile {
        &self.profile
    }

    /// List only browser-issued grant families owned by the current web
    /// session's personal account. Native bearer secrets are never returned.
    pub async fn browser_grants(&self, cookie: &str) -> Result<Vec<BrowserGrantSummary>> {
        let mut tx = transaction(&self.identity.pool).await?;
        let identity = BrowserAuth::oauth_identity_in_transaction(&mut tx, cookie).await?;
        // CLI-only installations have no authority over optional managed bindings.
        let (managed_columns, managed_join) = if self.managed_keys.is_some() {
            (
                "b.application AS managed_application,b.installation_id,b.display_label",
                "LEFT JOIN core_oauth.managed_family_bindings b ON b.family_id=f.id",
            )
        } else {
            (
                "NULL::text AS managed_application,NULL::text AS installation_id,NULL::text AS display_label",
                "",
            )
        };
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT f.id,f.client_id,f.purpose,f.scopes,f.budget_credits,
                    extract(epoch FROM f.created_at)::bigint AS created_at,
                    extract(epoch FROM f.expires_at)::bigint AS expires_at,
                    extract(epoch FROM f.revoked_at)::bigint AS revoked_at,
                    f.revoked_at IS NULL AND f.expires_at>clock_timestamp() AS active,
                    {managed_columns}
             FROM core_oauth.families f
             {managed_join}
             WHERE f.user_id=$1 AND f.owner_account_id=$2 AND f.user_version=$3
               AND f.issuance_kind='browser'
             ORDER BY active DESC, f.created_at DESC
             LIMIT 100"
        )))
        .bind(identity.user)
        .bind(identity.account)
        .bind(identity.version)
        .fetch_all(&mut *tx)
        .await?;
        let mut grants = Vec::with_capacity(rows.len());
        for row in rows {
            grants.push(BrowserGrantSummary {
                id: row.try_get("id")?,
                client_id: row.try_get("client_id")?,
                purpose: row.try_get("purpose")?,
                scopes: row.try_get("scopes")?,
                budget_credits: row.try_get("budget_credits")?,
                created_at: row.try_get("created_at")?,
                expires_at: row.try_get("expires_at")?,
                revoked_at: row.try_get("revoked_at")?,
                active: row.try_get("active")?,
                managed_application: row.try_get("managed_application")?,
                installation_id: row.try_get("installation_id")?,
                display_label: row.try_get("display_label")?,
            });
        }
        tx.commit().await?;
        Ok(grants)
    }

    /// Revoke one browser grant family after re-binding the handle to the
    /// caller's current personal session and account version.
    pub async fn revoke_browser_grant(&self, cookie: &str, family_id: &str) -> Result<()> {
        protocol::stored_handle(family_id, "lmm_gr_")?;
        let mut tx = transaction(&self.identity.pool).await?;
        let identity = BrowserAuth::oauth_identity_in_transaction(&mut tx, cookie).await?;
        let family = sqlx::query(
            "SELECT id FROM core_oauth.families
             WHERE id=$1 AND user_id=$2 AND owner_account_id=$3 AND user_version=$4
               AND issuance_kind='browser' FOR UPDATE",
        )
        .bind(family_id)
        .bind(identity.user)
        .bind(identity.account)
        .bind(identity.version)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(IdentityError::Unauthorized)?;
        sqlx::query(
            "UPDATE core_oauth.families SET revoked_at=COALESCE(revoked_at,clock_timestamp()) WHERE id=$1",
        )
        .bind(family.try_get::<String, _>("id")?)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Revoke every browser-issued grant owned by the current personal
    /// session. This is the emergency control for a suspected credential leak.
    pub async fn revoke_all_browser_grants(&self, cookie: &str) -> Result<u64> {
        self.revoke_browser_client(cookie, None).await
    }

    /// Revoke all of this user's families for one client, including disabled
    /// clients. Client registration controls issuance, never revocation.
    pub async fn revoke_browser_client_grants(&self, cookie: &str, client: &str) -> Result<u64> {
        if client.is_empty() || client.len() > 256 || client.chars().any(char::is_control) {
            return Err(IdentityError::Invalid);
        }
        self.revoke_browser_client(cookie, Some(client)).await
    }

    async fn revoke_browser_client(&self, cookie: &str, client: Option<&str>) -> Result<u64> {
        let mut tx = transaction(&self.identity.pool).await?;
        let identity = BrowserAuth::oauth_identity_in_transaction(&mut tx, cookie).await?;
        let result = sqlx::query(
            "UPDATE core_oauth.families
             SET revoked_at=COALESCE(revoked_at,clock_timestamp())
             WHERE user_id=$1 AND owner_account_id=$2 AND user_version=$3
               AND issuance_kind='browser' AND revoked_at IS NULL
               AND ($4::text IS NULL OR client_id=$4)",
        )
        .bind(identity.user)
        .bind(identity.account)
        .bind(identity.version)
        .bind(client)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(result.rows_affected())
    }
    pub async fn begin(&self, request: AuthorizationRequest) -> Result<ConsentPage> {
        let request = self.profile.validate_authorization(request)?;
        let mut tx = transaction(&self.identity.pool).await?;
        let page = self.pending(&mut tx, &request, None, &[], None).await?;
        tx.commit().await?;
        Ok(page)
    }
    pub(super) async fn pending(
        &self,
        c: &mut PgConnection,
        request: &AuthorizationRequest,
        identity: Option<&browser::grants::OAuthBrowserIdentity>,
        groups: &[String],
        predecessor: Option<&str>,
    ) -> Result<ConsentPage> {
        let binding = protocol::secret("")?;
        let csrf = protocol::secret("")?;
        let display_label = if is_registered_id(&request.client_id) {
            Some(require_active_client(c, &request.client_id, Some(&request.redirect_uri)).await?)
        } else {
            None
        };
        let mut granted = Vec::new();
        if identity.is_some() && is_registered_id(&request.client_id) {
            granted = request.scope.split(' ').map(str::to_owned).collect();
        } else if identity.is_some() {
            granted = vec!["catalog:read".into(), "balance:read".into()];
            if protocol::is_model_client(&request.client_id) {
                granted.extend(["usage:read".into(), "models:invoke".into()]);
            }
            for group in groups {
                granted.push(protocol::group_scope(group)?);
            }
        }
        let expires=sqlx::query_scalar("INSERT INTO core_oauth.authorization_requests(binding_digest,csrf_digest,client_id,issuer,resource,redirect_uri,state,pkce_challenge,requested_scopes,user_id,owner_account_id,user_version,sid,granted_scopes) SELECT $1,$2,$14,$3,$4,$5,$6,$7,$15,$8,$9,$10,$11,$12 WHERE $13::bytea IS NULL OR EXISTS(SELECT 1 FROM core_oauth.authorization_requests WHERE binding_digest=$13 AND consumed_at IS NOT NULL AND expires_at>clock_timestamp()) RETURNING floor(extract(epoch FROM expires_at))::bigint")
            .bind(digest(&binding)?).bind(digest(&csrf)?).bind(self.profile.issuer()).bind(self.profile.resource())
            .bind(&request.redirect_uri).bind(&request.state).bind(&request.code_challenge)
            .bind(identity.map(|v|v.user)).bind(identity.map(|v|v.account)).bind(identity.map(|v|v.version))
            .bind(identity.map(|v|v.sid.as_str())).bind(granted)
            .bind(predecessor.map(digest).transpose()?).bind(&request.client_id).bind(request.scope.split(' ').map(str::to_owned).collect::<Vec<_>>()).fetch_optional(&mut *c).await?
            .ok_or(IdentityError::Unauthorized)?;
        let maximum_budget_credits = if protocol::is_model_client(&request.client_id) {
            self.browser_budget_ceiling(c, &request.client_id, identity.map(|actor| actor.user))
                .await?
        } else {
            None
        };
        let account = if let Some(identity) = identity {
            Some(
                sqlx::query_scalar(
                    "SELECT username FROM core_identity.user_profiles WHERE user_id=$1",
                )
                .bind(identity.user)
                .fetch_one(c)
                .await?,
            )
        } else {
            None
        };
        Ok(ConsentPage {
            openid: false,
            share_handle: request.scope.split(' ').any(|scope| scope == "profile"),
            binding,
            csrf,
            expires_at: expires,
            account,
            client_id: request.client_id.clone(),
            redirect_uri: request.redirect_uri.clone(),
            maximum_budget_credits,
            budget_uses_wallet_snapshot: self
                .profile
                .uses_wallet_snapshot_budget(&request.client_id),
            groups: groups.to_vec(),
            installation_id: None,
            display_label,
        })
    }
    async fn browser_budget_ceiling(
        &self,
        c: &mut PgConnection,
        client: &str,
        user: Option<i64>,
    ) -> Result<Option<i64>> {
        let configured = self.profile.model_budget_limit(client);
        let (true, Some(user), Some(_)) = (
            self.profile.uses_wallet_snapshot_budget(client),
            user,
            configured,
        ) else {
            return Ok(configured);
        };
        // Native personal session is verified by the caller. The wallet quota
        // excludes holds and accounts for debt; core-charging can spend sales
        // credits. This read does not reserve or charge anything.
        let available = match crate::financial_profile::read_wallet(c, user).await {
            Ok(wallet) => wallet.quota,
            Err(crate::financial_profile::ProfileError::Unavailable) => 0,
            Err(_) => return Err(IdentityError::Storage),
        };
        Ok(Some(
            available.clamp(0, protocol::MAX_WALLET_SNAPSHOT_BUDGET),
        ))
    }

    pub(super) async fn consume(
        &self,
        c: &mut PgConnection,
        binding: &str,
        csrf: &str,
    ) -> Result<PgRow> {
        protocol::canonical(binding, "")?;
        protocol::canonical(csrf, "")?;
        let row=sqlx::query("UPDATE core_oauth.authorization_requests SET consumed_at=clock_timestamp() WHERE binding_digest=$1 AND csrf_digest=$2 AND consumed_at IS NULL AND expires_at>clock_timestamp() RETURNING *")
            .bind(digest(binding)?).bind(digest(csrf)?).fetch_optional(&mut *c).await?.ok_or(IdentityError::Unauthorized)?;
        let client: String = row.try_get("client_id")?;
        if is_registered_id(&client) {
            require_active_client(c, &client, Some(&row.try_get::<String, _>("redirect_uri")?))
                .await?;
        }
        self.profile.binding(
            &row.try_get::<String, _>("client_id")?,
            &row.try_get::<String, _>("resource")?,
        )?;
        if row.try_get::<String, _>("issuer")? != self.profile.issuer() {
            return Err(IdentityError::Unauthorized);
        }
        Ok(row)
    }
    fn request(row: &PgRow) -> Result<AuthorizationRequest> {
        Ok(AuthorizationRequest {
            response_type: "code".into(),
            client_id: row.try_get("client_id")?,
            redirect_uri: row.try_get("redirect_uri")?,
            scope: row.try_get::<Vec<String>, _>("requested_scopes")?.join(" "),
            resource: row.try_get("resource")?,
            code_challenge: row.try_get("pkce_challenge")?,
            code_challenge_method: "S256".into(),
            state: row.try_get("state")?,
        })
    }
    pub async fn continue_authorization(
        &self,
        binding: &str,
        csrf: &str,
        cookie: Option<&str>,
    ) -> Result<ConsentPage> {
        let mut tx = transaction(&self.identity.pool).await?;
        let row = self.consume(&mut tx, binding, csrf).await?;
        if row.try_get::<Option<i64>, _>("user_id")?.is_some() {
            tx.commit().await?;
            return Err(IdentityError::Unauthorized);
        }
        let original = Self::request(&row)?;
        let request = if protocol::is_managed_client(&original.client_id) {
            self.require_managed_issuance(&original.client_id)?;
            self.profile.validate_managed_authorization(original)?
        } else if is_registered_id(&original.client_id) {
            self.profile.validate_registered_authorization(original)?
        } else {
            self.profile.validate_authorization(original)?
        };
        let identity = match cookie {
            Some(cookie) => match BrowserAuth::oauth_identity_in_transaction(&mut tx, cookie).await
            {
                Ok(identity) => Some(identity),
                Err(IdentityError::Unauthorized | IdentityError::Forbidden) => None,
                Err(error) => return Err(error),
            },
            None => None,
        };
        let groups = if let Some(identity) = &identity {
            let result = if is_registered_id(&request.client_id) {
                Self::current_identity(&mut tx, identity.user, identity.account, identity.version)
                    .await
                    .map(|()| Vec::new())
            } else if protocol::is_model_client(&request.client_id) {
                self.current_model_groups(
                    &mut tx,
                    identity.user,
                    identity.account,
                    identity.version,
                )
                .await
            } else {
                self.current_groups(&mut tx, identity.user, identity.account, identity.version)
                    .await
            };
            match result {
                Ok(groups) => groups,
                Err(error @ (IdentityError::Unauthorized | IdentityError::Forbidden)) => {
                    tx.commit().await?;
                    return Err(error);
                }
                Err(error) => return Err(error),
            }
        } else {
            Vec::new()
        };
        // The original flow may expire while the browser family is locked.
        // The final INSERT, rather than a prior bool, decides whether renewal
        // is still allowed. Consume remains durable on this functional refusal.
        let mut page = match self
            .pending(&mut tx, &request, identity.as_ref(), &groups, Some(binding))
            .await
        {
            Ok(page) => page,
            Err(error @ IdentityError::Unauthorized) => {
                tx.commit().await?;
                return Err(error);
            }
            Err(error) => return Err(error),
        };
        if protocol::is_managed_client(&request.client_id) {
            self.copy_managed_authorization(&mut tx, binding, &mut page)
                .await?;
        }
        self.copy_oidc_request(&mut tx, binding, &mut page).await?;
        tx.commit().await?;
        Ok(page)
    }
    pub async fn consent(
        &self,
        binding: &str,
        csrf: &str,
        cookie: Option<&str>,
        allow: bool,
    ) -> Result<AuthorizationRedirect> {
        self.consent_with_budget(binding, csrf, cookie, allow, None)
            .await
    }
    pub async fn consent_with_budget(
        &self,
        binding: &str,
        csrf: &str,
        cookie: Option<&str>,
        allow: bool,
        budget_credits: Option<i64>,
    ) -> Result<AuthorizationRedirect> {
        let mut tx = transaction(&self.identity.pool).await?;
        let row = self.consume(&mut tx, binding, csrf).await?;
        let Some(cookie) = cookie else {
            tx.commit().await?;
            return Err(IdentityError::Unauthorized);
        };
        let identity = match BrowserAuth::oauth_identity_in_transaction(&mut tx, cookie).await {
            Ok(identity) => identity,
            Err(error @ (IdentityError::Unauthorized | IdentityError::Forbidden)) => {
                tx.commit().await?;
                return Err(error);
            }
            Err(error) => return Err(error),
        };
        if row.try_get::<Option<i64>, _>("user_id")? != Some(identity.user)
            || row.try_get::<Option<i64>, _>("owner_account_id")? != Some(identity.account)
            || row.try_get::<Option<i64>, _>("user_version")? != Some(identity.version)
            || row.try_get::<Option<String>, _>("sid")?.as_deref() != Some(identity.sid.as_str())
        {
            tx.commit().await?;
            return Err(IdentityError::Unauthorized);
        }
        let client: String = row.try_get("client_id")?;
        if protocol::is_managed_client(&client) {
            self.require_managed_issuance(&client)?;
        }
        let authority = if is_registered_id(&client) {
            Self::current_identity(&mut tx, identity.user, identity.account, identity.version)
                .await
                .map(|()| Vec::new())
        } else if protocol::is_model_client(&client) {
            self.current_model_groups(&mut tx, identity.user, identity.account, identity.version)
                .await
        } else {
            self.current_groups(&mut tx, identity.user, identity.account, identity.version)
                .await
        };
        let current = match authority {
            Ok(groups) => groups,
            Err(error @ (IdentityError::Unauthorized | IdentityError::Forbidden)) => {
                tx.commit().await?;
                return Err(error);
            }
            Err(error) => return Err(error),
        };
        let scopes: Vec<String> = row.try_get("granted_scopes")?;
        let (purpose, budget) = if protocol::is_model_client(&client) {
            let maximum = self
                .browser_budget_ceiling(&mut tx, &client, allow.then_some(identity.user))
                .await?
                .ok_or(IdentityError::Forbidden)?;
            if allow && budget_credits.is_none_or(|v| v <= 0 || v > maximum) {
                tx.commit().await?;
                return Err(IdentityError::Invalid);
            }
            ("normal_model", if allow { budget_credits } else { None })
        } else {
            if budget_credits.is_some() {
                tx.commit().await?;
                return Err(IdentityError::Invalid);
            }
            ("read_only", None)
        };
        let groups = scope_groups(&scopes)?;
        if groups.iter().any(|group| !current.contains(group)) {
            tx.commit().await?;
            return Err(IdentityError::Forbidden);
        }
        // Recheck after identity/policy locks; a flow that expires while waiting
        // cannot mint a family, code or even a successful denial callback.
        let flow_live: bool = sqlx::query_scalar("SELECT expires_at>clock_timestamp() FROM core_oauth.authorization_requests WHERE binding_digest=$1")
            .bind(digest(binding)?).fetch_one(&mut *tx).await?;
        if !flow_live {
            tx.commit().await?;
            return Err(IdentityError::Unauthorized);
        }
        let mut redirect = reqwest::Url::parse(&row.try_get::<String, _>("redirect_uri")?)
            .map_err(|_| IdentityError::Storage)?;
        if allow {
            let family = new_secret("lmm_gr_")?;
            let inserted: Option<String> = sqlx::query_scalar("INSERT INTO core_oauth.families(id,user_id,owner_account_id,user_version,issuer,resource,client_id,scopes,issuance_kind,purpose,budget_credits,created_at,expires_at) SELECT $1,$2,$3,$4,$5,$6,$10,$7,'browser',$11,$12,statement_timestamp(),statement_timestamp()+make_interval(secs=>$8::double precision) FROM core_oauth.authorization_requests WHERE binding_digest=$9 AND consumed_at IS NOT NULL AND expires_at>clock_timestamp() RETURNING id")
                .bind(&family).bind(identity.user).bind(identity.account).bind(identity.version).bind(self.profile.issuer()).bind(self.profile.resource()).bind(&scopes).bind(self.family_ttl).bind(digest(binding)?).bind(&client).bind(purpose).bind(budget).fetch_optional(&mut *tx).await?;
            if inserted.is_none() {
                tx.commit().await?;
                return Err(IdentityError::Unauthorized);
            }
            if protocol::is_managed_client(&client) {
                self.bind_managed_family(&mut tx, &family, binding).await?;
            }
            self.bind_oidc_family(&mut tx, binding, &family, &identity.sid)
                .await?;
            let code = protocol::secret("lmm_oc_")?;
            sqlx::query("INSERT INTO core_oauth.authorization_codes(digest,family_id,user_id,owner_account_id,user_version,consent_version,issuer,resource,client_id,redirect_uri,state,pkce_challenge,scopes,expires_at) SELECT $1,id,user_id,owner_account_id,user_version,consent_version,issuer,resource,client_id,$2,$3,$4,$5,LEAST(expires_at,statement_timestamp()+interval '120 seconds') FROM core_oauth.families WHERE id=$6")
                .bind(digest(&code)?).bind(row.try_get::<String,_>("redirect_uri")?).bind(row.try_get::<String,_>("state")?).bind(row.try_get::<String,_>("pkce_challenge")?).bind(&scopes).bind(family).execute(&mut *tx).await?;
            redirect.query_pairs_mut().append_pair("code", &code);
        } else {
            redirect
                .query_pairs_mut()
                .append_pair("error", "access_denied");
        }
        redirect
            .query_pairs_mut()
            .append_pair("state", &row.try_get::<String, _>("state")?)
            .append_pair("iss", self.profile.issuer());
        tx.commit().await?;
        Ok(AuthorizationRedirect {
            uri: redirect.into(),
        })
    }
    pub(super) async fn current_model_groups(
        &self,
        c: &mut PgConnection,
        user: i64,
        account: i64,
        version: i64,
    ) -> Result<Vec<String>> {
        self.current_groups(c, user, account, version).await
    }
    async fn current_identity(
        c: &mut PgConnection,
        user: i64,
        account: i64,
        version: i64,
    ) -> Result<()> {
        let live: Option<bool> = sqlx::query_scalar("SELECT u.active AND a.active AND a.kind='personal' AND u.auth_version=$3 AND u.personal_account_id=$2 FROM core_identity.users u JOIN core_identity.accounts a ON a.id=u.personal_account_id WHERE u.id=$1 FOR SHARE OF u,a NOWAIT")
            .bind(user).bind(account).bind(version).fetch_optional(c).await.map_err(auth::password_change_error)?;
        if live != Some(true) {
            return Err(IdentityError::Unauthorized);
        }
        Ok(())
    }

    pub(super) async fn current_groups(
        &self,
        c: &mut PgConnection,
        user: i64,
        account: i64,
        version: i64,
    ) -> Result<Vec<String>> {
        Self::current_identity(c, user, account, version).await?;
        // Routing policy revocations advance the locked user generation.
        let candidates = crate::identity::routing_group_names_in_transaction(c, user).await?;
        let enabled: Vec<String> = if let Some(router) = &self.identity.dashboard_routing {
            candidates
                .iter()
                .filter(|group| router.catalog(group).is_ok())
                .cloned()
                .collect()
        } else {
            let version: Option<i64> = sqlx::query_scalar(
                "SELECT config_version FROM public.routing_active_release WHERE singleton",
            )
            .fetch_optional(&mut *c)
            .await?;
            let version = version.ok_or(IdentityError::Forbidden)?;
            sqlx::query_scalar(
                "SELECT name FROM public.routing_groups WHERE version=$1 AND enabled ORDER BY name",
            )
            .bind(version)
            .fetch_all(c)
            .await?
        };
        let allowed: Vec<String> = candidates
            .into_iter()
            .filter(|g| {
                self.profile.allows_group(g)
                    && enabled.contains(g)
                    && protocol::group_scope(g).is_ok()
            })
            .collect();
        if allowed.is_empty() {
            return Err(IdentityError::Forbidden);
        }
        Ok(allowed)
    }
    pub(super) async fn live(
        &self,
        c: &mut PgConnection,
        f: &PgRow,
        version: i64,
    ) -> Result<Vec<String>> {
        self.profile.binding(
            &f.try_get::<String, _>("client_id")?,
            &f.try_get::<String, _>("resource")?,
        )?;
        if f.try_get::<String, _>("issuer")? != self.profile.issuer()
            || f.try_get::<String, _>("issuance_kind")? != "browser"
            || !matches!(
                f.try_get::<String, _>("purpose")?.as_str(),
                "read_only" | "normal_model" | "honeypot_only"
            )
            || f.try_get::<i64, _>("consent_version")? != version
        {
            return Err(IdentityError::Unauthorized);
        }
        let client: String = f.try_get("client_id")?;
        if protocol::is_managed_client(&client) {
            self.validate_managed_family_binding(c, f).await?;
            self.profile
                .validate_model_budget(&client, f.try_get("budget_credits")?)?;
        }
        let current = if is_registered_id(&client) {
            self.oidc_keys.as_ref().ok_or(IdentityError::Forbidden)?;
            require_active_client(c, &client, None).await?;
            Self::current_identity(
                c,
                f.try_get("user_id")?,
                f.try_get("owner_account_id")?,
                f.try_get("user_version")?,
            )
            .await?;
            Vec::new()
        } else if protocol::is_model_client(&client) {
            self.current_model_groups(
                c,
                f.try_get("user_id")?,
                f.try_get("owner_account_id")?,
                f.try_get("user_version")?,
            )
            .await?
        } else {
            self.current_groups(
                c,
                f.try_get("user_id")?,
                f.try_get("owner_account_id")?,
                f.try_get("user_version")?,
            )
            .await?
        };
        let live:bool=sqlx::query_scalar("SELECT revoked_at IS NULL AND expires_at>clock_timestamp() FROM core_oauth.families WHERE id=$1")
            .bind(f.try_get::<String,_>("id")?).fetch_one(c).await?;
        if !live {
            return Err(IdentityError::Unauthorized);
        }
        let snapshot = scope_groups(&f.try_get::<Vec<String>, _>("scopes")?)?;
        let groups: Vec<String> = snapshot
            .into_iter()
            .filter(|g| current.contains(g))
            .collect();
        if groups.is_empty() && !is_registered_id(&client) {
            return Err(IdentityError::Forbidden);
        }
        Ok(groups)
    }
    pub(super) async fn issue(
        &self,
        c: &mut PgConnection,
        f: &PgRow,
        scopes: &[String],
    ) -> Result<TokenWire> {
        scope_groups(scopes)?;
        let access = protocol::secret("lmm_at_")?;
        let refresh = protocol::secret("lmm_rt_")?;
        let id: String = f.try_get("id")?;
        let version: i64 = f.try_get("consent_version")?;
        let expires=sqlx::query_scalar("INSERT INTO core_oauth.access_tokens(id,digest,family_id,consent_version,scopes,created_at,expires_at) SELECT $1,$2,id,$3,$4,statement_timestamp(),LEAST(expires_at,statement_timestamp()+make_interval(secs=>$5::double precision)) FROM core_oauth.families WHERE id=$6 RETURNING ceil(extract(epoch FROM expires_at-clock_timestamp()))::bigint")
            .bind(new_secret("lmm_ac_")?).bind(digest(&access)?).bind(version).bind(scopes).bind(self.access_ttl).bind(&id).fetch_one(&mut *c).await?;
        sqlx::query("INSERT INTO core_oauth.refresh_tokens(digest,family_id,consent_version,scopes,expires_at) SELECT $1,id,$2,$3,expires_at FROM core_oauth.families WHERE id=$4")
            .bind(digest(&refresh)?).bind(version).bind(scopes).bind(id).execute(c).await?;
        TokenWire::from_bundle(TokenBundle {
            access_token: access,
            refresh_token: refresh,
            expires_in: expires,
            scopes: scopes.to_vec(),
        })
    }
    pub async fn token(&self, input: TokenRequest) -> Result<TokenWire> {
        match input {
            TokenRequest::Code {
                client_id,
                code,
                redirect,
                verifier,
            } => self.exchange(&client_id, &code, &redirect, &verifier).await,
            TokenRequest::Refresh {
                client_id,
                refresh,
                scope,
            } => self.refresh(&client_id, &refresh, scope.as_deref()).await,
        }
    }
    async fn exchange(
        &self,
        client: &str,
        code: &str,
        redirect: &str,
        verifier: &str,
    ) -> Result<TokenWire> {
        protocol::canonical(code, "lmm_oc_")?;
        if !is_registered_id(client) {
            super::redirect(redirect)?;
        }
        let hash = digest(code)?;
        let mut tx = transaction(&self.identity.pool).await?;
        let id: String = sqlx::query_scalar(
            "SELECT family_id FROM core_oauth.authorization_codes WHERE digest=$1",
        )
        .bind(&hash)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(IdentityError::Unauthorized)?;
        let f = family(&mut tx, &id, true).await?;
        let code=sqlx::query("SELECT *,consumed_at IS NULL AND expires_at>clock_timestamp() AS live FROM core_oauth.authorization_codes WHERE digest=$1 FOR UPDATE")
            .bind(&hash).fetch_one(&mut *tx).await?;
        self.profile.binding(
            &code.try_get::<String, _>("client_id")?,
            &code.try_get::<String, _>("resource")?,
        )?;
        if code.try_get::<String, _>("client_id")? != client
            || f.try_get::<String, _>("client_id")? != client
            || !code.try_get::<bool, _>("live")?
            || code.try_get::<String, _>("redirect_uri")? != redirect
            || code.try_get::<String, _>("issuer")? != self.profile.issuer()
            || code.try_get::<i64, _>("user_id")? != f.try_get::<i64, _>("user_id")?
            || code.try_get::<i64, _>("owner_account_id")?
                != f.try_get::<i64, _>("owner_account_id")?
            || code.try_get::<i64, _>("user_version")? != f.try_get::<i64, _>("user_version")?
        {
            return Err(IdentityError::Unauthorized);
        }
        pkce(
            &code.try_get::<String, _>("pkce_challenge")?,
            Some("S256"),
            Some(verifier),
        )?;
        if is_registered_id(client) {
            require_active_client(&mut tx, client, Some(redirect)).await?;
        }
        let current = self
            .live(&mut tx, &f, code.try_get("consent_version")?)
            .await?;
        let scopes: Vec<String> = code.try_get("scopes")?;
        let family_scopes: Vec<String> = f.try_get("scopes")?;
        if !scope_subset_is_current(&scopes, &family_scopes, &current)? {
            return Err(IdentityError::Forbidden);
        }
        sqlx::query("UPDATE core_oauth.authorization_codes SET consumed_at=clock_timestamp() WHERE digest=$1 AND consumed_at IS NULL AND expires_at>clock_timestamp() RETURNING digest")
            .bind(hash).fetch_optional(&mut *tx).await?.ok_or(IdentityError::Unauthorized)?;
        let mut issued = self.issue(&mut tx, &f, &scopes).await?;
        self.issue_oidc(&mut tx, &f, &mut issued, true).await?;
        tx.commit().await?;
        Ok(issued)
    }
    async fn refresh(&self, client: &str, refresh: &str, scope: Option<&str>) -> Result<TokenWire> {
        protocol::canonical(refresh, "lmm_rt_")?;
        let hash = digest(refresh)?;
        let mut tx = transaction(&self.identity.pool).await?;
        let id: String =
            sqlx::query_scalar("SELECT family_id FROM core_oauth.refresh_tokens WHERE digest=$1")
                .bind(&hash)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or(IdentityError::Unauthorized)?;
        let f = family(&mut tx, &id, true).await?;
        // Validate binding before any replay mutation, including expired lineage.
        self.profile.binding(
            &f.try_get::<String, _>("client_id")?,
            &f.try_get::<String, _>("resource")?,
        )?;
        if f.try_get::<String, _>("issuer")? != self.profile.issuer()
            || f.try_get::<String, _>("client_id")? != client
        {
            return Err(IdentityError::Unauthorized);
        }
        let token=sqlx::query("SELECT *,consumed_at IS NOT NULL AS consumed FROM core_oauth.refresh_tokens WHERE digest=$1 FOR UPDATE").bind(&hash).fetch_one(&mut *tx).await?;
        if token.try_get::<bool, _>("consumed")? {
            sqlx::query("UPDATE core_oauth.families SET revoked_at=COALESCE(revoked_at,clock_timestamp()) WHERE id=$1").bind(id).execute(&mut *tx).await?;
            tx.commit().await?;
            return Err(IdentityError::Unauthorized);
        }
        let current = self
            .live(&mut tx, &f, token.try_get("consent_version")?)
            .await?;
        let (openid, native_scope) = if is_registered_id(client) {
            if scope.is_some_and(|value| {
                !protocol::registered_oidc_scopes(&value.split(' ').collect::<Vec<_>>())
            }) || self.oidc_keys.is_none()
            {
                return Err(IdentityError::Forbidden);
            }
            (true, scope.map(str::to_owned))
        } else {
            self.oidc_refresh_scope(&mut tx, refresh, scope).await?
        };
        let scope = native_scope.as_deref();
        let previous: Vec<String> = token.try_get("scopes")?;
        let selected: Vec<String> = scope
            .map(|s| s.split(' ').map(str::to_owned).collect())
            .unwrap_or(previous.clone());
        if !is_registered_id(client)
            && !scope_groups(&selected)?
                .iter()
                .any(|group| current.contains(group))
        {
            return Err(IdentityError::Forbidden);
        }
        let allowed: Vec<String> = f.try_get("scopes")?;
        if selected
            .iter()
            .any(|s| !previous.contains(s) || !allowed.contains(s))
        {
            return Err(IdentityError::Forbidden);
        }
        sqlx::query("UPDATE core_oauth.families SET scopes=$2 WHERE id=$1")
            .bind(&id)
            .bind(&selected)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE core_oauth.refresh_tokens SET consumed_at=clock_timestamp() WHERE digest=$1 AND consumed_at IS NULL AND expires_at>clock_timestamp() RETURNING digest")
            .bind(hash).fetch_optional(&mut *tx).await?.ok_or(IdentityError::Unauthorized)?;
        let mut issued = self.issue(&mut tx, &f, &selected).await?;
        self.issue_oidc(&mut tx, &f, &mut issued, openid).await?;
        tx.commit().await?;
        Ok(issued)
    }
    pub async fn revoke(&self, token: &str) -> Result<()> {
        self.revoke_for_client(protocol::CLIENT, token).await
    }
    pub async fn revoke_for_client(&self, client: &str, token: &str) -> Result<()> {
        // Revocation stays available if the operator disables new model issuance.
        // Exact configured issuer/resource/client binding is checked below.
        if client != protocol::CLIENT
            && !protocol::is_model_client(client)
            && !is_registered_id(client)
        {
            return Err(IdentityError::Invalid);
        }
        let table = if token.starts_with("lmm_at_") {
            protocol::canonical(token, "lmm_at_")?;
            "access_tokens"
        } else {
            protocol::canonical(token, "lmm_rt_")?;
            "refresh_tokens"
        };
        let mut tx = transaction(&self.identity.pool).await?;
        let id: Option<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT family_id FROM core_oauth.{table} WHERE digest=$1"
        )))
        .bind(digest(token)?)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(id) = id {
            let f = family(&mut tx, &id, true).await?;
            if f.try_get::<String, _>("resource")? != self.profile.resource() {
                return Err(IdentityError::Unauthorized);
            }
            if f.try_get::<String, _>("issuer")? != self.profile.issuer()
                || f.try_get::<String, _>("client_id")? != client
            {
                return Err(IdentityError::Unauthorized);
            }
            sqlx::query("UPDATE core_oauth.families SET revoked_at=COALESCE(revoked_at,clock_timestamp()) WHERE id=$1").bind(id).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(())
    }
}
/// Shared subset predicate only. Selection/shrinking and replay policy remain
/// with each caller; ordinary refresh deliberately keeps its existing policy.
pub(super) fn scope_subset_is_current(
    scopes: &[String],
    allowed: &[String],
    current_groups: &[String],
) -> Result<bool> {
    Ok(!scopes.iter().any(|scope| !allowed.contains(scope))
        && !scope_groups(scopes)?
            .iter()
            .any(|group| !current_groups.contains(group)))
}

pub(super) fn scope_groups(scopes: &[String]) -> Result<Vec<String>> {
    if protocol::registered_oidc_scopes(scopes) {
        return Ok(Vec::new());
    }
    if scopes.is_empty() || scopes.len() > 68 {
        return Err(IdentityError::Invalid);
    }
    let mut unique = BTreeSet::new();
    let mut groups = Vec::new();
    let mut read = false;
    for scope in scopes {
        if !unique.insert(scope) {
            return Err(IdentityError::Invalid);
        }
        if matches!(
            scope.as_str(),
            "catalog:read" | "balance:read" | "usage:read" | "models:invoke"
        ) {
            read = true;
        } else {
            groups.push(protocol::decode_group(scope)?);
        }
    }
    if !read || groups.is_empty() {
        return Err(IdentityError::Forbidden);
    }
    Ok(groups)
}
