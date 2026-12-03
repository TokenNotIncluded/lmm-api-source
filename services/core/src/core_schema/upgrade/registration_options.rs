//! Exact Core90 -> Core91 registration policy.
use super::*;
pub(super) const PROCEDURE: &str = "core-registration-options-v1";
const TARGET: &str = include_str!("registration_options_target.json");
const ENGINE: suffix::Suffix = suffix::Suffix {
    hooks: &registry::REGISTRATION_OPTIONS,
    procedure: PROCEDURE,
    predecessor_count: 90,
    target_count: 91,
    predecessor_manifest: "794c2b5a3caeb8743b851c57397126025bf39fb5caa9feca3e6bf8e199a12685",
    predecessor_catalog: "a353c4c192eb528737e9e4c3ed9e635935251cd64432eec6d1f883ac77e1890a",
    target_json: TARGET,
    receipt: "core_meta.registration_options_upgrades",
};
fn captured() -> Result<(), UpgradeError> {
    let target: serde_json::Value =
        serde_json::from_str(TARGET).map_err(|_| UpgradeError::Storage)?;
    if !target["manifest_sha256"].as_str().is_some_and(digest_hex)
        || !target["catalog_sha256"].as_str().is_some_and(digest_hex)
    {
        return Err(reject("REGISTRATION_OPTIONS_TARGET_NOT_CAPTURED"));
    }
    Ok(())
}
pub(super) fn validate(r: &UpgradeRequest) -> Result<(), UpgradeError> {
    captured()?;
    ENGINE.validate(r)
}
pub(super) fn authorize_target() -> Result<(), UpgradeError> {
    captured()?;
    if COMPONENTS.get(90).map(|v| v.0) != Some("registration-options") {
        return Err(reject("REGISTRATION_OPTIONS_COMPONENT_CHANGED"));
    }
    ENGINE.authorize_target()
}
pub(super) async fn connected(
    c: &mut PgConnection,
    r: &UpgradeRequest,
) -> Result<UpgradeReport, UpgradeError> {
    captured()?;
    ENGINE.connected(c, r).await
}
pub(super) async fn grant_runtime(c: &mut PgConnection, role: &str) -> Result<(), UpgradeError> {
    let (identity, console): (bool, bool) = sqlx::query_as(
        "SELECT has_schema_privilege($1,'core_identity','USAGE'),
                has_schema_privilege($1,'core_console','USAGE')
                    AND has_function_privilege($1,'core_console.lock_public_options()','EXECUTE')",
    )
    .bind(role)
    .fetch_one(&mut *c)
    .await?;
    let role = quote(role);
    for (granted, function) in [
        (identity, "core_identity.read_registration_policy()"),
        (console, "core_console.write_registration_policy(jsonb)"),
    ] {
        if granted {
            let sql = format!("GRANT EXECUTE ON FUNCTION {function} TO {role}");
            sqlx::raw_sql(sqlx::AssertSqlSafe(sql.as_str()))
                .execute(&mut *c)
                .await?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "registration_options_tests.rs"]
mod tests;
