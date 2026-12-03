//! Shared registration capability for public catalogs and account creation.
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use std::collections::BTreeMap;

use super::{IdentityError, Result};

pub(crate) const OPTION_KEYS: [&str; 4] = [
    "RegisterEnabled",
    "PasswordRegisterEnabled",
    "OAuthRegisterEnabled",
    "RegistrationDisabledMethods",
];

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RegistrationSettings {
    pub enabled: bool,
    pub email: bool,
    pub oauth: bool,
    pub disabled_methods: Vec<String>,
}

impl RegistrationSettings {
    pub fn oauth_policy(&self) -> OAuthRegistrationPolicy<'_> {
        OAuthRegistrationPolicy {
            enabled: self.enabled && self.oauth,
            disabled_methods: &self.disabled_methods,
        }
    }

    pub fn password_allowed(&self) -> bool {
        self.enabled && self.email
    }

    pub fn values(&self) -> BTreeMap<String, String> {
        OPTION_KEYS
            .map(str::to_owned)
            .into_iter()
            .zip([
                self.enabled.to_string(),
                self.email.to_string(),
                self.oauth.to_string(),
                self.disabled_methods.join(","),
            ])
            .collect()
    }

    pub fn update(&mut self, key: &str, value: &str) -> Result<()> {
        match key {
            "RegisterEnabled" => self.enabled = boolean(value)?,
            "PasswordRegisterEnabled" => self.email = boolean(value)?,
            "OAuthRegisterEnabled" => self.oauth = boolean(value)?,
            "RegistrationDisabledMethods" => {
                self.disabled_methods = if value.trim().is_empty() {
                    Vec::new()
                } else {
                    value
                        .split(',')
                        .map(|value| value.trim().to_owned())
                        .collect()
                };
                if self.disabled_methods.len() > 256
                    || self
                        .disabled_methods
                        .iter()
                        .any(|method| !valid_method(method))
                {
                    return Err(IdentityError::Invalid);
                }
                self.disabled_methods.sort();
                self.disabled_methods.dedup();
            }
            _ => return Err(IdentityError::Invalid),
        }
        Ok(())
    }

    pub async fn effective(
        connection: &mut PgConnection,
        fallback: Self,
        verified_email_configured: bool,
    ) -> Result<Self> {
        if !available(connection, false).await? {
            return Ok(fallback);
        }
        let value: Option<sqlx::types::Json<Self>> =
            sqlx::query_scalar("SELECT core_identity.read_registration_policy()")
                .fetch_one(connection)
                .await?;
        Ok(value.map_or(fallback, |value| {
            let mut settings = value.0;
            settings.email &= verified_email_configured;
            settings
        }))
    }
}

pub(crate) async fn available(connection: &mut PgConnection, write: bool) -> Result<bool> {
    let (schema, signature, arguments) = if write {
        ("core_console", "write_registration_policy", 1i16)
    } else {
        ("core_identity", "read_registration_policy", 0i16)
    };
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM pg_catalog.pg_proc p
             JOIN pg_catalog.pg_namespace n ON n.oid=p.pronamespace
             WHERE n.nspname=$1 AND p.proname=$2 AND p.pronargs=$3
             AND has_schema_privilege(n.oid,'USAGE') AND has_function_privilege(p.oid,'EXECUTE'))",
    )
    .bind(schema)
    .bind(signature)
    .bind(arguments)
    .fetch_one(connection)
    .await?)
}

pub(crate) async fn lock(connection: &mut PgConnection) -> Result<()> {
    super::auth::lock_registration(connection).await
}

fn boolean(value: &str) -> Result<bool> {
    value.parse().map_err(|_| IdentityError::Invalid)
}

pub(crate) struct OAuthRegistrationPolicy<'a> {
    pub enabled: bool,
    pub disabled_methods: &'a [String],
}

impl OAuthRegistrationPolicy<'_> {
    pub(crate) fn allows(&self, method: &str) -> bool {
        self.enabled
            && !self
                .disabled_methods
                .iter()
                .any(|disabled| disabled == method)
    }

    pub(crate) fn allows_federated(&self, id: i64, kind: &str, slug: &str) -> bool {
        self.allows(kind)
            && self.allows(&format!("federated:{id}"))
            && (kind != "custom_oauth" || self.allows(&format!("custom:{slug}")))
    }
}

pub(crate) fn valid_method(method: &str) -> bool {
    matches!(
        method,
        "google"
            | "github"
            | "linuxdo"
            | "discord"
            | "telegram"
            | "oidc"
            | "wechat"
            | "custom_oauth"
    ) || method.strip_prefix("custom:").is_some_and(|slug| {
        !slug.is_empty()
            && slug.len() <= 64
            && slug
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    }) || method.strip_prefix("federated:").is_some_and(|raw| {
        raw.parse::<i64>()
            .is_ok_and(|id| id > 0 && id.to_string() == raw)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_methods_preserve_legacy_selectors_and_require_canonical_positive_ids() {
        for method in [
            "google",
            "github",
            "linuxdo",
            "discord",
            "telegram",
            "oidc",
            "wechat",
            "custom_oauth",
            "custom:example-login",
            "federated:1",
            "federated:9223372036854775807",
        ] {
            assert!(valid_method(method), "{method}");
        }
        assert!(valid_method(&format!("custom:{}", "a".repeat(64))));
        assert!(!valid_method(&format!("custom:{}", "a".repeat(65))));
        for method in [
            "",
            "unknown",
            "GOOGLE",
            "custom:",
            "custom:Example",
            "custom:非ASCII",
            "federated:0",
            "federated:-1",
            "federated:+1",
            "federated:01",
            "federated:",
            "federated:9223372036854775808",
            "federated:1.0",
        ] {
            assert!(!valid_method(method), "{method}");
        }
    }

    #[test]
    fn effective_global_gate_controls_every_registration_method() {
        for enabled in [false, true] {
            let policy = OAuthRegistrationPolicy {
                enabled,
                disabled_methods: &[],
            };
            assert_eq!(policy.allows("google"), enabled);
            assert_eq!(policy.allows_federated(42, "oidc", "oidc"), enabled);
            assert_eq!(policy.allows_federated(43, "wechat", "wechat"), enabled);
            assert_eq!(
                policy.allows_federated(44, "custom_oauth", "example"),
                enabled
            );
        }
    }

    #[test]
    fn exact_id_restriction_preserves_other_providers_and_builtin_methods() {
        let disabled = ["federated:42".into()];
        let policy = OAuthRegistrationPolicy {
            enabled: true,
            disabled_methods: &disabled,
        };
        for (kind, slug) in [
            ("oidc", "oidc"),
            ("wechat", "wechat"),
            ("custom_oauth", "example"),
        ] {
            assert!(!policy.allows_federated(42, kind, slug), "{kind}");
            assert!(policy.allows_federated(43, kind, slug), "{kind}");
        }
        assert!(policy.allows("google"));
    }

    #[test]
    fn kind_and_custom_slug_restrictions_preserve_their_scope() {
        let disabled = ["custom_oauth".into(), "oidc".into()];
        let policy = OAuthRegistrationPolicy {
            enabled: true,
            disabled_methods: &disabled,
        };
        assert!(!policy.allows_federated(42, "custom_oauth", "example"));
        assert!(!policy.allows_federated(43, "custom_oauth", "other"));
        assert!(!policy.allows_federated(44, "oidc", "oidc"));
        assert!(policy.allows_federated(45, "wechat", "wechat"));
        assert!(policy.allows("github"));

        let disabled = [
            "custom:example".into(),
            "custom:oidc".into(),
            "custom:wechat".into(),
        ];
        let policy = OAuthRegistrationPolicy {
            enabled: true,
            disabled_methods: &disabled,
        };
        assert!(!policy.allows_federated(42, "custom_oauth", "example"));
        assert!(policy.allows_federated(43, "custom_oauth", "other"));
        assert!(policy.allows_federated(44, "oidc", "oidc"));
        assert!(policy.allows_federated(45, "wechat", "wechat"));
    }

    #[test]
    fn combined_restrictions_apply_without_overriding_each_other() {
        let disabled = [
            "google".into(),
            "federated:42".into(),
            "custom:locked".into(),
            "oidc".into(),
        ];
        let policy = OAuthRegistrationPolicy {
            enabled: true,
            disabled_methods: &disabled,
        };
        assert!(!policy.allows("google"));
        assert!(policy.allows("github"));
        assert!(!policy.allows_federated(42, "custom_oauth", "other"));
        assert!(!policy.allows_federated(43, "custom_oauth", "locked"));
        assert!(policy.allows_federated(43, "custom_oauth", "other"));
        assert!(!policy.allows_federated(44, "oidc", "oidc"));
        assert!(policy.allows_federated(45, "wechat", "wechat"));
    }
}
