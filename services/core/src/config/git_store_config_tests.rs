//! Typed, opt-in financial configuration. These tests do not touch a database.
use super::*;
#[test]
fn git_store_paths_are_typed_absolute_and_require_the_database() {
    let empty = parse_core_file(b"version=1\n").unwrap();
    assert!(!empty.contains_key("LMM_CORE_GIT_STORE_CONFIG_FILE"));
    let prefix = "version=1\n[database]\nurl_file='/nonexistent-gitstore/database'\n";
    let block = "[git_store]\nconfig_file='/nonexistent-gitstore/policy.toml'\ntoken_file='/nonexistent-gitstore/token'\n";
    let settings = parse_core_file(format!("{prefix}{block}").as_bytes()).unwrap();
    assert_eq!(
        settings["LMM_CORE_GIT_STORE_CONFIG_FILE"],
        OsString::from("/nonexistent-gitstore/policy.toml")
    );
    assert_eq!(
        settings["LMM_CORE_GIT_STORE_TOKEN_FILE"],
        OsString::from("/nonexistent-gitstore/token")
    );
    assert!(parse_core_file(format!("version=1\n{block}").as_bytes()).is_err());
    for bad in ["relative-policy", "/tmp/../policy", "/tmp/./policy"] {
        assert!(parse_core_file(format!("{prefix}[git_store]\nconfig_file='{bad}'\ntoken_file='/nonexistent-gitstore/token'\n").as_bytes()).is_err());
    }
    assert!(parse_core_file(format!("{prefix}{block}fee_basis_points=500\n").as_bytes()).is_err());
}
