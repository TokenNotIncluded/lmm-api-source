//! Public `lmm` client codec. Persisted authorization belongs to the issuer.
//! OAuth secrets are independent of the existing native credential generator.
use super::*;
use crate::identity::oauth_client_registry::is_registered_id;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rand::TryRng as _;
use rand::rngs::SysRng;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use zeroize::Zeroizing;

pub(super) const CLIENT: &str = "lmm";
/// Public model providers use the ordinary PKCE wire format and separate grants.
pub const PROVIDER_CLIENTS: &[(&str, &str)] = &[
    ("lmm-dsh", "LMM DSH"),
    ("lmm-opencode", "LMM OpenCode"),
    ("lmm-codewhale", "LMM CodeWhale"),
    ("lmm-vscode", "LMM VS Code"),
    ("lmm-zed", "LMM Zed"),
];
fn is_provider_client(client: &str) -> bool {
    PROVIDER_CLIENTS.iter().any(|(id, _)| *id == client)
}
pub(super) const MANAGED_CLIENT: &str = "lmm-cc-switch";
pub(super) const MAGPIE_CLIENT: &str = "lmm-magpie";
pub(super) fn managed_application(client: &str) -> Option<&'static str> {
    match client {
        MANAGED_CLIENT => Some("cc-switch"),
        MAGPIE_CLIENT => Some("magpie"),
        _ => None,
    }
}
pub(super) fn is_managed_client(client: &str) -> bool {
    managed_application(client).is_some()
}
const MAX_GROUPS: usize = 64;
pub(super) const MAX_WALLET_SNAPSHOT_BUDGET: i64 = 9_007_199_254_740_991;
const OPENCODE_CLIENT: &str = "lmm-opencode";

/// Historical model-source identity, independent of current issuance settings.
pub(super) fn is_model_client(client: &str) -> bool {
    client == "lmm-pi" || is_provider_client(client) || is_managed_client(client)
}

/// Configured at startup; never inferred from a request or forwarding header.
#[derive(Clone)]
pub struct LmmProfile {
    issuer: String,
    resource: String,
    groups: BTreeSet<String>,
    pi_max_credits: Option<i64>,
    provider_max_credits: BTreeMap<String, i64>,
    opencode_wallet_snapshot_budget: bool,
    managed_max_credits: Option<i64>,
    magpie_max_credits: Option<i64>,
    isolated_loopback_test: bool,
}
impl LmmProfile {
    pub fn new(issuer: &str, groups: Vec<String>) -> Result<Self> {
        Self::build(issuer, groups, false)
    }
    /// Explicit test-only profile. The host must also enforce loopback binding,
    /// synthetic upstreams, isolated credentials and a fresh isolated database.
    /// This constructor does not relax the production `new` profile.
    pub fn isolated_loopback_test(issuer: &str, groups: Vec<String>) -> Result<Self> {
        Self::build(issuer, groups, true)
    }
    fn build(issuer: &str, groups: Vec<String>, isolated_loopback_test: bool) -> Result<Self> {
        let url = reqwest::Url::parse(issuer).map_err(|_| IdentityError::Invalid)?;
        let valid_transport = if isolated_loopback_test {
            url.scheme() == "http"
                && matches!(url.host_str(), Some("127.0.0.1" | "[::1]"))
                && url
                    .port()
                    .is_some_and(|port| (49152..=65535).contains(&port) && port != 50837)
        } else {
            url.scheme() == "https" && url.domain().is_some() && url.port().is_none()
        };
        if issuer.len() > 256
            || !valid_transport
            || !url.username().is_empty()
            || url.password().is_some()
            || url.path() != "/"
            || url.query().is_some()
            || url.fragment().is_some()
            || url.origin().ascii_serialization() != issuer
            || groups.is_empty()
            || groups.len() > MAX_GROUPS
        {
            return Err(IdentityError::Invalid);
        }
        let mut allowed = BTreeSet::new();
        for group in groups {
            group_scope(&group)?;
            if !allowed.insert(group) {
                return Err(IdentityError::Invalid);
            }
        }
        Ok(Self {
            issuer: issuer.into(),
            resource: format!("{issuer}/api/oauth2"),
            groups: allowed,
            pi_max_credits: None,
            provider_max_credits: BTreeMap::new(),
            opencode_wallet_snapshot_budget: false,
            managed_max_credits: None,
            magpie_max_credits: None,
            isolated_loopback_test,
        })
    }
    pub fn is_isolated_loopback_test(&self) -> bool {
        self.isolated_loopback_test
    }
    /// Public metadata marker. A local HTTP issuer must never resemble production.
    pub fn deployment_contract(&self) -> &'static str {
        if self.isolated_loopback_test {
            "isolated-loopback-test-v1"
        } else {
            "production-https-v1"
        }
    }
    /// Explicit server ceiling, never a user privilege or default enabled client.
    pub fn with_pi_budget_limit(mut self, maximum: i64) -> Result<Self> {
        if !(1..=9_007_199_254_740_991).contains(&maximum) {
            return Err(IdentityError::Invalid);
        }
        self.pi_max_credits = Some(maximum);
        Ok(self)
    }
    pub fn pi_budget_limit(&self) -> Option<i64> {
        self.pi_max_credits
    }
    /// Each public provider is disabled until its own finite ceiling is configured.
    pub fn with_provider_budget_limit(mut self, client: &str, maximum: i64) -> Result<Self> {
        if !is_provider_client(client) || !(1..=9_007_199_254_740_991).contains(&maximum) {
            return Err(IdentityError::Invalid);
        }
        self.provider_max_credits.insert(client.to_owned(), maximum);
        Ok(self)
    }
    /// Explicit policy for this one already-enabled client.
    pub fn with_opencode_wallet_snapshot_budget(mut self) -> Result<Self> {
        if self.model_budget_limit(OPENCODE_CLIENT).is_none() {
            return Err(IdentityError::Invalid);
        }
        self.opencode_wallet_snapshot_budget = true;
        Ok(self)
    }
    pub(super) fn uses_wallet_snapshot_budget(&self, client: &str) -> bool {
        client == OPENCODE_CLIENT && self.opencode_wallet_snapshot_budget
    }
    pub fn with_managed_budget_limit(mut self, maximum: i64) -> Result<Self> {
        if !(1..=9_007_199_254_740_991).contains(&maximum) {
            return Err(IdentityError::Invalid);
        }
        self.managed_max_credits = Some(maximum);
        Ok(self)
    }
    pub fn with_magpie_budget_limit(mut self, maximum: i64) -> Result<Self> {
        if !(1..=9_007_199_254_740_991).contains(&maximum) {
            return Err(IdentityError::Invalid);
        }
        self.magpie_max_credits = Some(maximum);
        Ok(self)
    }
    /// Configured ceiling only; this is not application-backend readiness.
    pub fn model_budget_limit(&self, client: &str) -> Option<i64> {
        match client {
            "lmm-pi" => self.pi_max_credits,
            MANAGED_CLIENT => self.managed_max_credits,
            MAGPIE_CLIENT => self.magpie_max_credits,
            _ => self.provider_max_credits.get(client).copied(),
        }
    }
    pub(super) fn validate_model_budget(&self, client: &str, budget: Option<i64>) -> Result<i64> {
        let configured = self
            .model_budget_limit(client)
            .ok_or(IdentityError::Forbidden)?;
        // Wallet-snapshot issuance already verifies the approved finite amount.
        // Delegation checks that persisted amount, never recalculates or raises it.
        let maximum = if self.uses_wallet_snapshot_budget(client) {
            MAX_WALLET_SNAPSHOT_BUDGET
        } else {
            configured
        };
        match budget {
            Some(value) if (1..=maximum).contains(&value) => Ok(value),
            _ => Err(IdentityError::Unauthorized),
        }
    }
    pub(super) fn binding(&self, client: &str, resource: &str) -> Result<()> {
        if (client != CLIENT
            && !is_registered_id(client)
            && !is_managed_client(client)
            && !(is_model_client(client) && self.model_budget_limit(client).is_some()))
            || resource != self.resource
        {
            return Err(IdentityError::Unauthorized);
        }
        Ok(())
    }
    pub fn issuer(&self) -> &str {
        &self.issuer
    }
    pub fn resource(&self) -> &str {
        &self.resource
    }
    pub(super) fn allows_group(&self, group: &str) -> bool {
        self.groups.contains(group)
    }
    pub fn validate_authorization(
        &self,
        input: AuthorizationRequest,
    ) -> Result<AuthorizationRequest> {
        // Registered and managed clients have additional persisted bindings.
        if is_managed_client(&input.client_id) || is_registered_id(&input.client_id) {
            return Err(IdentityError::Invalid);
        }
        self.validate_request(input)
    }
    pub(super) fn validate_managed_authorization(
        &self,
        input: AuthorizationRequest,
    ) -> Result<AuthorizationRequest> {
        if !is_managed_client(&input.client_id)
            || self.model_budget_limit(&input.client_id).is_none()
        {
            return Err(IdentityError::Forbidden);
        }
        self.validate_request(input)
    }
    pub(super) fn validate_registered_authorization(
        &self,
        input: AuthorizationRequest,
    ) -> Result<AuthorizationRequest> {
        if !is_registered_id(&input.client_id) {
            return Err(IdentityError::Invalid);
        }
        self.validate_request(input)
    }

    fn validate_request(&self, input: AuthorizationRequest) -> Result<AuthorizationRequest> {
        self.binding(&input.client_id, &input.resource)?;
        if input.response_type != "code"
            || input.code_challenge_method != "S256"
            || input.state.is_empty()
            || input.state.len() > 256
            || input.state.chars().any(char::is_control)
        {
            return Err(IdentityError::Invalid);
        }
        let registered = is_registered_id(&input.client_id);
        if !registered {
            super::redirect(&input.redirect_uri)?;
        }
        let mut scopes: Vec<_> = input.scope.split(' ').collect();
        scopes.sort_unstable();
        let unique: BTreeSet<_> = scopes.iter().copied().collect();
        let valid = if registered {
            registered_oidc_scopes(&scopes)
        } else if input.client_id == CLIENT {
            scopes == ["balance:read", "catalog:read"]
        } else if is_managed_client(&input.client_id) {
            scopes
                == [
                    "balance:read",
                    "catalog:read",
                    "models:invoke",
                    "usage:read",
                ]
        } else {
            scopes.len() <= super::SCOPES.len()
                && scopes.len() == unique.len()
                && [
                    "catalog:read",
                    "balance:read",
                    "usage:read",
                    "models:invoke",
                ]
                .iter()
                .all(|s| unique.contains(s))
                && scopes.iter().all(|s| super::SCOPES.contains(s))
        };
        if !valid {
            return Err(IdentityError::Forbidden);
        }
        canonical(&input.code_challenge, "")?;
        Pkce::required()
            .challenge(
                Some("S256".into()),
                Some(input.code_challenge.clone().into()),
            )
            .map_err(|_| IdentityError::Invalid)?;
        Ok(input)
    }
}

/// Extractors must preserve duplicate/unknown-field errors; these are not maps.
/// No Debug: state, code verifier and credentials must not enter diagnostics.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthorizationRequest {
    pub response_type: String,
    pub client_id: String,
    pub redirect_uri: String,
    pub scope: String,
    pub resource: String,
    pub code_challenge: String,
    pub code_challenge_method: String,
    pub state: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TokenForm {
    pub grant_type: String,
    pub client_id: String,
    pub resource: String,
    pub code: Option<String>,
    pub redirect_uri: Option<String>,
    pub code_verifier: Option<String>,
    pub refresh_token: Option<String>,
    pub scope: Option<String>,
}
pub enum TokenRequest {
    Code {
        client_id: String,
        code: String,
        redirect: String,
        verifier: String,
    },
    Refresh {
        client_id: String,
        refresh: String,
        scope: Option<String>,
    },
}
impl TokenForm {
    pub fn validate(self, profile: &LmmProfile) -> Result<TokenRequest> {
        if is_managed_client(&self.client_id) {
            return Err(IdentityError::Invalid);
        }
        profile.binding(&self.client_id, &self.resource)?;
        match self.grant_type.as_str() {
            "authorization_code" if self.refresh_token.is_none() && self.scope.is_none() => {
                let code = self.code.ok_or(IdentityError::Invalid)?;
                let redirect = self.redirect_uri.ok_or(IdentityError::Invalid)?;
                let verifier = self.code_verifier.ok_or(IdentityError::Invalid)?;
                canonical(&code, "lmm_oc_")?;
                if !is_registered_id(&self.client_id) {
                    super::redirect(&redirect)?;
                }
                if !(43..=128).contains(&verifier.len())
                    || !verifier
                        .bytes()
                        .all(|v| v.is_ascii_alphanumeric() || b"-._~".contains(&v))
                {
                    return Err(IdentityError::Invalid);
                }
                Ok(TokenRequest::Code {
                    client_id: self.client_id,
                    code,
                    redirect,
                    verifier,
                })
            }
            "refresh_token"
                if self.code.is_none()
                    && self.redirect_uri.is_none()
                    && self.code_verifier.is_none() =>
            {
                let refresh = self.refresh_token.ok_or(IdentityError::Invalid)?;
                canonical(&refresh, "lmm_rt_")?;
                if self.scope.as_ref().is_some_and(|s| {
                    s.is_empty() || s.len() > 8192 || s.chars().any(char::is_control)
                }) {
                    return Err(IdentityError::Invalid);
                }
                Ok(TokenRequest::Refresh {
                    client_id: self.client_id,
                    refresh,
                    scope: self.scope,
                })
            }
            _ => Err(IdentityError::Invalid),
        }
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RevokeForm {
    pub client_id: String,
    pub token: String,
    pub token_type_hint: Option<String>,
}
impl RevokeForm {
    pub fn validate(&self) -> Result<()> {
        if (self.client_id != CLIENT
            && !is_model_client(&self.client_id)
            && !is_registered_id(&self.client_id))
            || self
                .token_type_hint
                .as_ref()
                .is_some_and(|s| s != "access_token" && s != "refresh_token")
        {
            return Err(IdentityError::Invalid);
        }
        if self.token.starts_with("lmm_at_") {
            canonical(&self.token, "lmm_at_")?;
        } else {
            canonical(&self.token, "lmm_rt_")?;
        }
        Ok(())
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContinueForm {
    pub csrf: String,
    pub ui_locale: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConsentForm {
    pub csrf: String,
    pub ui_locale: Option<String>,
    pub decision: String,
    pub budget_credits: Option<String>,
}

#[derive(Serialize)]
pub struct TokenWire {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id_token: Option<String>,
    pub access_token: String,
    pub refresh_token: String,
    pub token_type: &'static str,
    pub expires_in: i64,
    pub scope: String,
}
impl TokenWire {
    pub(super) fn from_bundle(bundle: TokenBundle) -> Result<Self> {
        canonical(&bundle.access_token, "lmm_at_")?;
        canonical(&bundle.refresh_token, "lmm_rt_")?;
        valid_ttl(bundle.expires_in, 86400)?;
        Ok(Self {
            id_token: None,
            access_token: bundle.access_token,
            refresh_token: bundle.refresh_token,
            token_type: "Bearer",
            expires_in: bundle.expires_in,
            scope: bundle.scopes.join(" "),
        })
    }
}

/// Persisted grant/access handles use lowercase hex, independently of bearer codecs.
pub(super) fn registered_oidc_scopes<S: AsRef<str>>(scopes: &[S]) -> bool {
    match scopes {
        [a] => a.as_ref() == "openid",
        [a, b] => matches!(
            (a.as_ref(), b.as_ref()),
            ("openid", "profile") | ("profile", "openid")
        ),
        _ => false,
    }
}

pub(super) fn stored_handle(value: &str, prefix: &str) -> Result<()> {
    let raw = value
        .strip_prefix(prefix)
        .ok_or(IdentityError::Unauthorized)?;
    if raw.len() != 64
        || !raw
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(IdentityError::Unauthorized);
    }
    Ok(())
}

pub(super) fn canonical(value: &str, prefix: &str) -> Result<Vec<u8>> {
    let raw = value
        .strip_prefix(prefix)
        .ok_or(IdentityError::Unauthorized)?;
    if raw.len() != 43 {
        return Err(IdentityError::Unauthorized);
    }
    let decoded = URL_SAFE_NO_PAD
        .decode(raw)
        .map_err(|_| IdentityError::Unauthorized)?;
    if decoded.len() != 32 || URL_SAFE_NO_PAD.encode(&decoded) != raw {
        return Err(IdentityError::Unauthorized);
    }
    Ok(decoded)
}
pub(super) fn secret(prefix: &str) -> Result<String> {
    let mut bytes = Zeroizing::new([0u8; 32]);
    SysRng
        .try_fill_bytes(&mut *bytes)
        .map_err(|_| IdentityError::Storage)?;
    Ok(format!("{prefix}{}", URL_SAFE_NO_PAD.encode(*bytes)))
}
pub(super) fn group_scope(group: &str) -> Result<String> {
    if !crate::routing::valid_group_name(group) {
        return Err(IdentityError::Invalid);
    }
    Ok(format!(
        "group:{}",
        URL_SAFE_NO_PAD.encode(group.as_bytes())
    ))
}
pub(super) fn decode_group(value: &str) -> Result<String> {
    let raw = value.strip_prefix("group:").ok_or(IdentityError::Invalid)?;
    let bytes = URL_SAFE_NO_PAD
        .decode(raw)
        .map_err(|_| IdentityError::Invalid)?;
    if URL_SAFE_NO_PAD.encode(&bytes) != raw {
        return Err(IdentityError::Invalid);
    }
    let group = String::from_utf8(bytes).map_err(|_| IdentityError::Invalid)?;
    group_scope(&group)?;
    Ok(group)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn model_identity_is_stable_while_issuance_ceilings_are_explicit() {
        for client in ["lmm-pi", MANAGED_CLIENT] {
            assert!(is_model_client(client));
        }
        for client in [CLIENT, "lmm-cc-switch ", "LMM-CC-SWITCH", "unknown"] {
            assert!(!is_model_client(client));
        }
        let profile =
            LmmProfile::new("https://issuer.example.test", vec!["allowed".into()]).unwrap();
        assert!(profile.binding(MANAGED_CLIENT, profile.resource()).is_ok());
        assert!(profile.model_budget_limit(MANAGED_CLIENT).is_none());
        let profile = profile
            .with_pi_budget_limit(7)
            .unwrap()
            .with_managed_budget_limit(11)
            .unwrap();
        assert_eq!(profile.pi_budget_limit(), Some(7));
        assert_eq!(profile.model_budget_limit("lmm-pi"), Some(7));
        assert_eq!(profile.model_budget_limit(MANAGED_CLIENT), Some(11));
        assert_eq!(profile.model_budget_limit(CLIENT), None);
        assert!(profile.clone().with_managed_budget_limit(0).is_err());
    }
    #[test]
    fn public_provider_issuance_requires_its_own_finite_ceiling() {
        let base = LmmProfile::new("https://issuer.example.test", vec!["allowed".into()]).unwrap();
        for (client, _) in PROVIDER_CLIENTS {
            assert!(is_model_client(client));
            assert!(base.binding(client, base.resource()).is_err());
            let profile = base.clone().with_provider_budget_limit(client, 70).unwrap();
            assert_eq!(profile.model_budget_limit(client), Some(70));
            assert!(profile.binding(client, profile.resource()).is_ok());
            for (other, _) in PROVIDER_CLIENTS {
                if other != client {
                    assert!(profile.binding(other, profile.resource()).is_err());
                }
            }
            for budget in [None, Some(0), Some(71)] {
                assert!(profile.validate_model_budget(client, budget).is_err());
            }
            assert_eq!(profile.validate_model_budget(client, Some(70)).unwrap(), 70);
            for maximum in [0, 9_007_199_254_740_992] {
                assert!(
                    base.clone()
                        .with_provider_budget_limit(client, maximum)
                        .is_err()
                );
            }
        }
        for client in ["unknown", "lmm-pi", "lmm-cc-switch", "lmm-dsh "] {
            assert!(base.clone().with_provider_budget_limit(client, 70).is_err());
        }
    }
    #[test]
    fn wallet_snapshot_is_an_opt_in_for_opencode_and_remains_finite() {
        let base = LmmProfile::new("https://issuer.example.test", vec!["allowed".into()]).unwrap();
        assert!(base.clone().with_opencode_wallet_snapshot_budget().is_err());
        let base = base
            .with_provider_budget_limit("lmm-opencode", 50)
            .unwrap()
            .with_provider_budget_limit("lmm-dsh", 70)
            .unwrap();
        assert!(
            base.validate_model_budget("lmm-opencode", Some(225))
                .is_err()
        );
        let opted_in = base.with_opencode_wallet_snapshot_budget().unwrap();
        for approved in [1, 40, 225] {
            assert_eq!(
                opted_in
                    .validate_model_budget("lmm-opencode", Some(approved))
                    .unwrap(),
                approved
            );
        }
        for invalid in [
            None,
            Some(0),
            Some(-1),
            Some(MAX_WALLET_SNAPSHOT_BUDGET + 1),
        ] {
            assert!(
                opted_in
                    .validate_model_budget("lmm-opencode", invalid)
                    .is_err()
            );
        }
        assert!(!opted_in.uses_wallet_snapshot_budget("lmm-dsh"));
        assert!(
            opted_in
                .validate_model_budget("lmm-dsh", Some(71))
                .is_err()
        );
    }
    #[test]
    fn stored_handles_preserve_hex_contract_without_accepting_bearer_aliases() {
        for prefix in ["lmm_gr_", "lmm_ac_"] {
            let handle = format!("{prefix}{}", "ab09".repeat(16));
            assert!(stored_handle(&handle, prefix).is_ok());
            assert!(canonical(&handle, prefix).is_err());
            for invalid in [
                format!("{prefix}{}", "a".repeat(63)),
                format!("{prefix}{}", "a".repeat(65)),
                format!("{prefix}{}", "A".repeat(64)),
                format!("{prefix}{}g", "a".repeat(63)),
                format!("{prefix}{}", "é".repeat(32)),
                handle.replacen(prefix, "lmm_at_", 1),
                secret(prefix).unwrap(),
            ] {
                assert_eq!(
                    stored_handle(&invalid, prefix),
                    Err(IdentityError::Unauthorized)
                );
            }
        }
        for prefix in ["lmm_at_", "lmm_rt_"] {
            let bearer = secret(prefix).unwrap();
            assert_eq!(canonical(&bearer, prefix).unwrap().len(), 32);
            assert!(stored_handle(&bearer, prefix).is_err());
            assert!(canonical(&format!("{prefix}{}", "a".repeat(64)), prefix).is_err());
        }
    }
    #[test]
    fn canonical_cli_tokens_and_group_scopes_reject_aliases() {
        let token = secret("lmm_at_").unwrap();
        assert_eq!(canonical(&token, "lmm_at_").unwrap().len(), 32);
        for bad in [
            format!("{token}="),
            format!("lmm_at_{}", "a".repeat(64)),
            token.replacen("lmm_at_", "lmms_", 1),
        ] {
            assert!(
                canonical(&bad, "lmm_at_").is_err(),
                "noncanonical token accepted"
            );
        }
        assert!(decode_group("group:ZGVmYXVsdA==").is_err());
        assert!(group_scope("").is_err());
        assert!(group_scope("bad\nname").is_err());
        for control in ['\u{7f}', '\u{80}', '\u{85}', '\u{9f}'] {
            assert!(group_scope(&control.to_string()).is_err());
        }
        for name in ["中文", "🦀"] {
            assert_eq!(decode_group(&group_scope(name).unwrap()).unwrap(), name);
        }
        assert_eq!(
            decode_group(&group_scope("default").unwrap()).unwrap(),
            "default"
        );
    }
    #[test]
    fn unicode_group_scope_round_trips_exact_bytes_without_normalization() {
        for group in [
            "国产[Kimi/Deepseek/GLM]",
            "官key",
            &"🦀".repeat(64),
            "é",
            "e\u{301}",
        ] {
            let encoded = group_scope(group).unwrap();
            assert!(encoded.is_ascii());
            assert_eq!(decode_group(&encoded).unwrap().as_bytes(), group.as_bytes());
        }
        assert_ne!(group_scope("é").unwrap(), group_scope("e\u{301}").unwrap());
        for bad in ["group:admin", "bad,name", " whitespace", "a\u{202e}b"] {
            assert!(group_scope(bad).is_err());
        }
    }
    #[test]
    fn production_profile_rejects_issuer_downgrade_and_implicit_groups() {
        for issuer in [
            "http://api.lmm.best",
            "https://127.0.0.1",
            "https://api.lmm.best:443",
            "https://API.lmm.best",
            "https://api.lmm.best/",
        ] {
            assert!(
                LmmProfile::new(issuer, vec!["default".into()]).is_err(),
                "invalid issuer accepted"
            );
        }
        assert!(LmmProfile::new("https://api.lmm.best", vec![]).is_err());
        assert!(
            LmmProfile::new(
                "https://api.lmm.best",
                vec!["default".into(), "default".into()]
            )
            .is_err()
        );
        assert!(LmmProfile::new("https://api.lmm.best", vec!["default".into()]).is_ok());
    }
    #[test]
    fn isolated_loopback_profile_is_explicit_numeric_dynamic_and_separate() {
        for origin in ["http://127.0.0.1:54321", "http://[::1]:54321"] {
            assert!(LmmProfile::new(origin, vec!["default".into()]).is_err());
            let p = LmmProfile::isolated_loopback_test(origin, vec!["default".into()]).unwrap();
            assert!(p.is_isolated_loopback_test());
            assert_eq!(p.deployment_contract(), "isolated-loopback-test-v1");
            assert_eq!(p.resource(), format!("{origin}/api/oauth2"));
        }
        for origin in [
            "http://localhost:54321",
            "http://127.0.0.2:54321",
            "http://0.0.0.0:54321",
            "http://192.0.2.1:54321",
            "https://example.test",
            "http://127.0.0.1",
            "http://127.0.0.1:443",
            "http://127.0.0.1:18080",
            "http://127.0.0.1:18081",
            "http://127.0.0.1:47399",
            "http://127.0.0.1:50837",
            "http://127.0.0.1:54321/",
            "http://user@127.0.0.1:54321",
            "http://127.0.0.1:54321?x=1",
            "http://127.0.0.1:54321#x",
        ] {
            assert!(
                LmmProfile::isolated_loopback_test(origin, vec!["default".into()]).is_err(),
                "accepted {origin}"
            );
        }
        let production =
            LmmProfile::new("https://api.example.test", vec!["default".into()]).unwrap();
        assert!(!production.is_isolated_loopback_test());
        assert_eq!(production.deployment_contract(), "production-https-v1");
    }
}
