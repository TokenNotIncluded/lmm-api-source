//! Exact Core89 to Core90 owner procedure.
use super::*;

pub(super) const PROCEDURE: &str = "core-oauth-client-registry-v1";
const TARGET: &str = include_str!("oauth_client_registry_target.json");
const ENGINE: suffix::Suffix = suffix::Suffix {
    hooks: &registry::OAUTH_CLIENT_REGISTRY,
    procedure: PROCEDURE,
    predecessor_count: 89,
    target_count: 90,
    predecessor_manifest: "dfc42987b04dbe74b72141bf7cf0f0d5b390a39fa7de882a54fd271f45d5d7eb",
    predecessor_catalog: "a4825031e086ae9bcc9da22ac8f03bf87163bc87e446ba4b6712fa25d337d319",
    target_json: TARGET,
    receipt: "core_meta.oauth_client_registry_upgrades",
};

#[derive(Deserialize)]
struct Capture {
    manifest_sha256: String,
    catalog_sha256: String,
    raw_schema_sha256: String,
    oauth_predecessor_catalog_sha256: String,
    oauth_catalog_sha256: String,
}

fn capture() -> Result<Capture, UpgradeError> {
    let target: Capture = serde_json::from_str(TARGET).map_err(|_| UpgradeError::Storage)?;
    if COMPONENTS.get(89).map(|value| value.0) != Some("oauth-client-registry")
        || hex(Sha256::digest(COMPONENTS[89].1)) != target.raw_schema_sha256
        || !digest_hex(&target.oauth_predecessor_catalog_sha256)
        || !digest_hex(&target.oauth_catalog_sha256)
    {
        return Err(reject("OAUTH_CLIENT_REGISTRY_CAPTURE_MISMATCH"));
    }
    Ok(target)
}

pub(super) fn captured_target() -> Result<(String, String), UpgradeError> {
    let target = capture()?;
    if !digest_hex(&target.manifest_sha256) || !digest_hex(&target.catalog_sha256) {
        return Err(reject("OAUTH_CLIENT_REGISTRY_TARGET_NOT_CAPTURED"));
    }
    Ok((target.manifest_sha256, target.catalog_sha256))
}

pub(super) fn validate(request: &UpgradeRequest) -> Result<(), UpgradeError> {
    capture()?;
    ENGINE.validate(request)
}

pub(super) fn authorize_target() -> Result<(), UpgradeError> {
    capture()?;
    ENGINE.authorize_target()
}

pub(super) async fn connected(
    connection: &mut PgConnection,
    request: &UpgradeRequest,
) -> Result<UpgradeReport, UpgradeError> {
    capture()?;
    ENGINE.connected(connection, request).await
}

pub(super) async fn advance_oauth_contract(
    connection: &mut PgConnection,
    expected_data: &mut BTreeMap<String, Vec<u8>>,
) -> Result<(), UpgradeError> {
    let target = capture()?;
    provider_clients::advance_oauth_contract_to(
        connection,
        expected_data,
        &target.oauth_predecessor_catalog_sha256,
        &target.oauth_catalog_sha256,
    )
    .await
}

pub(in crate::core_schema) async fn check_oauth_contract(
    connection: &mut PgConnection,
) -> Result<(), crate::identity::IdentityError> {
    use crate::identity::{IdentityError, grants};
    let target = capture().map_err(|_| IdentityError::Storage)?;
    let actual: Vec<u8> = sqlx::query_scalar(
        "SELECT catalog_fingerprint FROM core_oauth.contract WHERE singleton AND version=1 AND ddl_fingerprint=$1",
    )
    .bind(Sha256::digest(grants::SCHEMA).to_vec())
    .fetch_one(&mut *connection)
    .await?;
    let accepted = hex(&actual);
    if (accepted != target.oauth_catalog_sha256
        && accepted != crate::ssmcp_relay::PROFILE_OAUTH_CATALOG_SHA256)
        || grants::catalog(connection).await? != actual
    {
        return Err(IdentityError::Storage);
    }
    Ok(())
}

pub(super) async fn grant_runtime(
    connection: &mut PgConnection,
    role: &str,
) -> Result<(), UpgradeError> {
    let role = quote(role);
    let grants = format!(
        "GRANT USAGE ON SCHEMA core_oauth_registry TO {role};
         GRANT SELECT, INSERT ON core_oauth_registry.clients TO {role};
         GRANT UPDATE (disabled_at, disabled_by) ON core_oauth_registry.clients TO {role};"
    );
    sqlx::raw_sql(sqlx::AssertSqlSafe(grants.as_str()))
        .execute(connection)
        .await?;
    Ok(())
}
