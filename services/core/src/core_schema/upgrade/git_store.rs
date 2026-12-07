//! Exact Core92 -> Core93, including the four supported optional relay catalogs.
use super::*;
#[cfg(test)]
mod capture;
pub(super) const PROCEDURE: &str = "core-git-store-v1";
const TARGET: &str = include_str!("git_store_target.json");
const OPTIONAL_TARGETS: &str = include_str!("git_store_optional_targets.json");
const PREDECESSOR: &str = "e81f7782d46c47ea759d53fbc9aa9035ed4bbcd059451a1916b04adfe98c4162";
const OPTIONAL_PREDECESSORS: [&str; 4] = [
    "66aee14647300d30230620647940bf795b9b3fcbfb9f988e2ca1895da310ed80",
    "2dbc57089d030ea464301d49867c02b19f174b0c87540fc180284da9c4d25c69",
    "442deeb19e8bdd2086fdbf1e513aae7bcc7ecbce4cd9ce142310d055bede8f01",
    "b3cb9b57f2adb549db8bb3fe1eb16284630cd7d231379ad256f275edafa4709b",
];
const ENGINE: suffix::Suffix = suffix::Suffix {
    hooks: &registry::GIT_STORE,
    procedure: PROCEDURE,
    predecessor_count: 92,
    target_count: 93,
    predecessor_manifest: "9c810c638b6a43cd03b439d5e93b2f4406723c7c41c5b0d734a3b8b410ea774c",
    predecessor_catalog: PREDECESSOR,
    target_json: TARGET,
    receipt: "core_meta.git_store_upgrades",
};
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OptionalTarget {
    predecessor_catalog_sha256: String,
    catalog_sha256: Option<String>,
}
fn optional_targets() -> Result<Vec<OptionalTarget>, UpgradeError> {
    let values: Vec<OptionalTarget> =
        serde_json::from_str(OPTIONAL_TARGETS).map_err(|_| UpgradeError::Storage)?;
    if values.len() != OPTIONAL_PREDECESSORS.len()
        || values
            .iter()
            .zip(OPTIONAL_PREDECESSORS)
            .any(|(value, prior)| {
                value.predecessor_catalog_sha256 != prior
                    || !value.catalog_sha256.as_deref().is_some_and(digest_hex)
            })
    {
        return Err(reject("GIT_STORE_OPTIONAL_TARGETS_NOT_CAPTURED"));
    }
    Ok(values)
}
pub(super) fn predecessor_literal(value: &str) -> Option<&'static str> {
    [PREDECESSOR]
        .into_iter()
        .chain(OPTIONAL_PREDECESSORS)
        .find(|expected| *expected == value)
}
pub(super) fn optional_successor(value: &str) -> Result<Option<String>, UpgradeError> {
    Ok(optional_targets()?
        .into_iter()
        .find(|entry| entry.predecessor_catalog_sha256 == value)
        .and_then(|entry| entry.catalog_sha256))
}
pub(in crate::core_schema) fn is_optional_successor(value: &str) -> bool {
    optional_targets().is_ok_and(|entries| {
        entries
            .iter()
            .any(|entry| entry.catalog_sha256.as_deref() == Some(value))
    })
}
fn captured() -> Result<(), UpgradeError> {
    let target: serde_json::Value =
        serde_json::from_str(TARGET).map_err(|_| UpgradeError::Storage)?;
    if !target["manifest_sha256"].as_str().is_some_and(digest_hex)
        || !target["catalog_sha256"].as_str().is_some_and(digest_hex)
    {
        return Err(reject("GIT_STORE_TARGET_NOT_CAPTURED"));
    }
    optional_targets()?;
    Ok(())
}
pub(super) fn validate(request: &UpgradeRequest) -> Result<(), UpgradeError> {
    captured()?;
    ENGINE.validate(request)
}
pub(super) fn authorize_target() -> Result<(), UpgradeError> {
    captured()?;
    if COMPONENTS.get(92).map(|component| component.0) != Some("git-store") {
        return Err(reject("GIT_STORE_COMPONENT_CHANGED"));
    }
    ENGINE.authorize_target()
}
pub(super) async fn connected(
    connection: &mut PgConnection,
    request: &UpgradeRequest,
) -> Result<UpgradeReport, UpgradeError> {
    captured()?;
    ENGINE.connected(connection, request).await
}
pub(super) async fn grant_runtime(
    connection: &mut PgConnection,
    runtime: &str,
) -> Result<(), UpgradeError> {
    sqlx::raw_sql(sqlx::AssertSqlSafe(
        include_str!("../../../schema/git_store_grants.sql")
            .replace(":\"runtime_role\"", &quote(runtime)),
    ))
    .execute(connection)
    .await?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn capture_pins_are_finite_and_old_optional_catalogs_never_authorize_core93() {
        for old in [PREDECESSOR].into_iter().chain(OPTIONAL_PREDECESSORS) {
            assert!(!is_optional_successor(old));
        }
        assert!(!is_optional_successor(&"ff".repeat(32)));
        let target: serde_json::Value = serde_json::from_str(TARGET).unwrap();
        if target["manifest_sha256"].is_null() || target["catalog_sha256"].is_null() {
            assert!(matches!(
                authorize_target(),
                Err(UpgradeError::Rejected("GIT_STORE_TARGET_NOT_CAPTURED"))
            ));
        }
    }
}
