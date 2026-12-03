//! Writes to the bounded, auditable set of Core console settings.
//! Host TOML, credentials, model policy and payment rates are never setters.

use super::*;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Single {
    key: String,
    value: serde_json::Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Bulk {
    values: BTreeMap<String, String>,
    #[serde(default)]
    expected_values: Option<BTreeMap<String, String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Announcement {
    id: i64,
    content: String,
    #[serde(rename = "publishDate")]
    publish_date: String,
    #[serde(default)]
    extra: String,
    #[serde(default, rename = "mandatory")]
    _mandatory: bool,
    #[serde(default, rename = "ackRevision")]
    ack_revision: String,
    #[serde(default, rename = "type")]
    _kind: Option<AnnouncementKind>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum AnnouncementKind {
    Default,
    Ongoing,
    Success,
    Warning,
    Error,
}

enum Operation {
    Single,
    Bulk,
    Validate,
}

enum Error {
    Auth(IdentityError),
    Storage,
    CommitUnknown,
    Invalid(&'static str),
    Unsupported,
    Conflict,
}

impl From<sqlx::Error> for Error {
    fn from(_: sqlx::Error) -> Self {
        Self::Storage
    }
}

fn canonical(key: &str) -> Result<&str, Error> {
    match key {
        "Notice" => Ok("Notice"),
        "USDExchangeRate" => Ok("USDExchangeRate"),
        "IPAccessRoutingRules" => Ok("IPAccessRoutingRules"),
        "Announcements" | "console_setting.announcements" => Ok("console_setting.announcements"),
        key if OPTION_KEYS.contains(&key) => Ok(key),
        _ => Err(Error::Unsupported),
    }
}

fn normalize(values: BTreeMap<String, String>) -> Result<BTreeMap<String, String>, Error> {
    let mut normalized = BTreeMap::new();
    for (key, value) in values {
        let key = canonical(&key)?.to_owned();
        if normalized.get(&key).is_some_and(|old| old != &value) {
            return Err(Error::Invalid("Option aliases contain conflicting values"));
        }
        normalized.insert(key, value);
    }
    Ok(normalized)
}

fn validate_values(values: &BTreeMap<String, String>) -> Result<(), Error> {
    // @context-fold begin validate-public-option-content
    if values.is_empty() {
        return Err(Error::Invalid("At least one option is required"));
    }
    for (key, value) in values {
        if value.len() > 256 * 1024 {
            return Err(Error::Invalid("Option content exceeds 256 KiB"));
        }
        if key == "USDExchangeRate" && display_exchange_rate(value).is_none() {
            return Err(Error::Invalid(
                "Display exchange rate must be a finite number between 0.0001 and 1000000000",
            ));
        }
        if key == "IPAccessRoutingRules"
            && (value.contains('\0') || crate::edge_access::validate_policy(value).is_err())
        {
            return Err(Error::Invalid(
                "Invalid IP access rules; use valid rules up to 16 KiB, or fallback: direct to allow all regions",
            ));
        }
        if key != "console_setting.announcements" {
            continue;
        }
        let items: Vec<Announcement> = serde_json::from_str(value).map_err(|_| {
            Error::Invalid("Announcements must be a JSON array of announcement objects")
        })?;
        let mut ids = BTreeSet::new();
        for item in items {
            if item.id <= 0
                || !ids.insert(item.id)
                || item.content.trim().is_empty()
                || item.content.chars().count() > 500
                || item.extra.chars().count() > 100
                || item.ack_revision.len() > 32
                || !item
                    .ack_revision
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
                || chrono::DateTime::parse_from_rfc3339(&item.publish_date).is_err()
            {
                return Err(Error::Invalid(
                    "Invalid announcement ID, content or publication date",
                ));
            }
        }
    }
    Ok(())
    // @context-fold end validate-public-option-content
}

pub(super) async fn write(
    State(state): State<OptionsHttp>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    handle(state, headers, body, Operation::Single).await
}

pub(super) async fn bulk(
    State(state): State<OptionsHttp>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    handle(state, headers, body, Operation::Bulk).await
}

pub(super) async fn validate(
    State(state): State<OptionsHttp>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    handle(state, headers, body, Operation::Validate).await
}

async fn handle(state: OptionsHttp, headers: HeaderMap, body: Bytes, op: Operation) -> Response {
    match apply(&state, &headers, &body, op).await {
        Ok(body) => response(StatusCode::OK, body),
        Err(Error::Auth(error)) => auth_error(error),
        Err(error) => {
            let (status, code, message) = match error {
                Error::Storage => (
                    StatusCode::SERVICE_UNAVAILABLE,
                    "SYSTEM_OPTIONS_STORAGE_UNAVAILABLE",
                    "Settings could not be saved; no changes were committed",
                ),
                Error::CommitUnknown => (
                    StatusCode::SERVICE_UNAVAILABLE,
                    "SYSTEM_OPTIONS_COMMIT_UNKNOWN",
                    "The save result could not be confirmed; reload settings before saving again",
                ),
                Error::Unsupported => (
                    StatusCode::CONFLICT,
                    "SYSTEM_OPTION_NOT_WRITABLE",
                    "The server does not allow editing one or more of these settings",
                ),
                Error::Conflict => (
                    StatusCode::CONFLICT,
                    "SYSTEM_OPTIONS_CONFLICT",
                    "Settings changed since they were loaded; refresh before saving",
                ),
                Error::Invalid(message) => {
                    (StatusCode::BAD_REQUEST, "SYSTEM_OPTIONS_INVALID", message)
                }
                Error::Auth(_) => unreachable!(),
            };
            response(
                status,
                json!({"success":false,"code":code,"message":message}),
            )
        }
    }
}

async fn apply(
    state: &OptionsHttp,
    headers: &HeaderMap,
    body: &[u8],
    op: Operation,
) -> Result<serde_json::Value, Error> {
    let secret = bearer(headers).map_err(Error::Auth)?;
    let mut tx = state.pool.begin().await?;
    // Keep current session/user authority locked until settings AND audit commit.
    let actor = crate::identity::authorize_in_transaction(&mut tx, secret)
        .await
        .map_err(Error::Auth)?;
    if actor.credential_kind != CredentialKind::Session || actor.platform_level < 6 {
        return Err(Error::Auth(IdentityError::Forbidden));
    }
    let request = match op {
        Operation::Single => {
            let single: Single = serde_json::from_slice(body)
                .map_err(|_| Error::Invalid("Expected key and string value"))?;
            canonical(&single.key)?;
            let value = single
                .value
                .as_str()
                .ok_or(Error::Invalid("Options require string values"))?;
            Bulk {
                values: BTreeMap::from([(single.key, value.to_owned())]),
                expected_values: None,
            }
        }
        Operation::Bulk | Operation::Validate => serde_json::from_slice(body).map_err(|_| {
            Error::Invalid("Expected values and optional expected_values string maps")
        })?,
    };
    let values = normalize(request.values)?;
    validate_values(&values)?;
    let expected = request.expected_values.map(normalize).transpose()?;
    if expected
        .as_ref()
        .is_some_and(|map| map.keys().any(|key| !values.contains_key(key)))
    {
        return Err(Error::Invalid(
            "Expected values must refer to options being saved",
        ));
    }
    // Also serialize absent-row inserts and announcement aliases before CAS.
    sqlx::query("SELECT core_console.lock_public_options()")
        .execute(&mut *tx)
        .await?;
    let mut stored: BTreeMap<String, (String, i64)> = sqlx::query_as::<_, (String, String, i64)>(
        "SELECT key,value,revision FROM core_console.options
             WHERE key IN ('Notice','Announcements','console_setting.announcements','USDExchangeRate','IPAccessRoutingRules')",
    )
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .map(|(key, value, revision)| (key, (value, revision)))
    .collect();
    let mut registration_change = None;
    if values.keys().any(|key| OPTION_KEYS.contains(&key.as_str())) {
        let verified_email = state.identity.registration_email_verification_required();
        let registration_storage_error = |_| Error::Storage;
        if !registration_policy::available(&mut tx, true)
            .await
            .map_err(registration_storage_error)?
            || !registration_policy::available(&mut tx, false)
                .await
                .map_err(registration_storage_error)?
        {
            return Err(Error::Unsupported);
        }
        registration_policy::lock(&mut tx)
            .await
            .map_err(registration_storage_error)?;
        let current = RegistrationSettings::effective(
            &mut tx,
            state.runtime.registration_defaults(),
            verified_email,
        )
        .await
        .map_err(registration_storage_error)?;
        let revision: Option<i64> = sqlx::query_scalar(
            "SELECT revision FROM core_console.options WHERE key='IdentityRegistrationPolicyV1'",
        )
        .fetch_optional(&mut *tx)
        .await?;
        stored.extend(
            current
                .values()
                .into_iter()
                .map(|(key, value)| (key, (value, revision.unwrap_or(0)))),
        );
        let mut next = current.clone();
        for (key, value) in values
            .iter()
            .filter(|(key, _)| OPTION_KEYS.contains(&key.as_str()))
        {
            next.update(key, value)
                .map_err(|_| Error::Invalid("Invalid registration setting"))?;
        }
        if next.email && !verified_email {
            return Err(Error::Invalid(
                "Configure verified email delivery before enabling email registration",
            ));
        }
        if next != current {
            registration_change = Some(next);
        }
    }
    if let Some(expected) = expected {
        for (key, value) in expected {
            let current = stored.get(&key).or_else(|| {
                (key == "console_setting.announcements")
                    .then(|| stored.get("Announcements"))
                    .flatten()
            });
            let default = match key.as_str() {
                "Notice" | "USDExchangeRate" | "IPAccessRoutingRules" => "",
                _ => "[]",
            };
            if current.map_or(default, |(value, _)| value.as_str()) != value {
                return Err(Error::Conflict);
            }
        }
    }
    if matches!(op, Operation::Validate) {
        tx.rollback().await?;
        return Ok(json!({"success":true,"message":"Validated; no changes saved","saved":false}));
    }
    let mut changes = Vec::new();
    if let Some(settings) = registration_change {
        let revision: i64 = sqlx::query_scalar("SELECT core_console.write_registration_policy($1)")
            .bind(sqlx::types::Json(&settings))
            .fetch_one(&mut *tx)
            .await?;
        for (key, value) in settings.values() {
            let before = stored.get(&key);
            if before.is_some_and(|(old, _)| old != &value) {
                changes.push(json!({"key":key,"before":before,"after":[value,revision]}));
            }
        }
    }
    for (key, value) in values {
        if OPTION_KEYS.contains(&key.as_str()) {
            continue;
        }
        let keys: &[&str] = if key == "console_setting.announcements" {
            &["Announcements", "console_setting.announcements"]
        } else {
            &[key.as_str()]
        };
        for key in keys {
            if stored.get(*key).is_some_and(|(old, _)| old == &value) {
                continue;
            }
            let revision: i64 = if *key == "USDExchangeRate" {
                sqlx::query_scalar("SELECT core_console.write_display_exchange_rate($1)")
                    .bind(&value)
                    .fetch_one(&mut *tx)
                    .await?
            } else if *key == "IPAccessRoutingRules" {
                sqlx::query_scalar("SELECT core_console.write_ip_access_rules($1)")
                    .bind(&value)
                    .fetch_one(&mut *tx)
                    .await?
            } else {
                sqlx::query_scalar("SELECT core_console.write_public_option($1,$2)")
                    .bind(key)
                    .bind(&value)
                    .fetch_one(&mut *tx)
                    .await?
            };
            changes.push(json!({
                "key":key,"before":stored.get(*key),"after":[value,revision]
            }));
        }
    }
    if !changes.is_empty() {
        sqlx::query(
            "INSERT INTO core_identity.audit(actor_user_id,credential_id,action,target)
             VALUES ($1,$2,'console.options.update',$3)",
        )
        .bind(actor.user_id)
        .bind(actor.credential_id)
        .bind(json!({"changes":changes}))
        .execute(&mut *tx)
        .await?;
    }
    // A lost COMMIT acknowledgement does not prove rollback. Do not invite a
    // blind retry that could overwrite another administrator's later changes.
    tx.commit().await.map_err(|_| Error::CommitUnknown)?;
    Ok(json!({"success":true,"message":"Settings saved","saved":true}))
}

#[cfg(test)]
mod tests;
