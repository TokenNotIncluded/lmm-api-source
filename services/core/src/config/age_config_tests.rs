//! No production DB, credential, environment mutation or network is needed.
use super::*;

#[test]
fn age_master_uses_a_typed_absolute_secret_path_and_requires_identity_database() {
    let minimal = parse_core_file(b"version=1\n").unwrap();
    assert!(!minimal.contains_key("LMM_CORE_AGE_MASTER_KEY_FILE"));
    let database = "version=1\n[database]\nurl_file='/nonexistent-age-test/database'\n";
    let valid =
        format!("{database}[identity]\nage_master_key_file='/nonexistent-age-test/age-master'\n");
    let settings = parse_core_file(valid.as_bytes()).unwrap();
    assert_eq!(
        settings["LMM_CORE_AGE_MASTER_KEY_FILE"],
        OsString::from("/nonexistent-age-test/age-master")
    );
    for setting in [
        "age_master_key_file='relative-key'",
        "age_master_key_file='/tmp/../age-master'",
        "age_master_key_file='/tmp/./age-master'",
        "age_master_key='do-not-print-test-secret'",
    ] {
        let error =
            parse_core_file(format!("{database}[identity]\n{setting}\n").as_bytes()).unwrap_err();
        assert!(!error.to_string().contains("do-not-print-test-secret"));
    }
    assert!(
        parse_core_file(
            b"version=1\n[identity]\nage_master_key_file='/nonexistent-age-test/age-master'\n"
        )
        .is_err()
    );
}

#[cfg(unix)]
#[test]
fn age_master_file_reuses_private_regular_file_permissions() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let directory = env::temp_dir().join(format!(
        "lmm-age-master-test-{}-{}",
        std::process::id(),
        rand::random::<u64>()
    ));
    fs::create_dir(&directory).unwrap();
    fs::set_permissions(&directory, fs::Permissions::from_mode(0o700)).unwrap();
    let path = directory.join("master");
    fs::write(&path, [17_u8; 32]).unwrap();
    for mode in [0o400, 0o600] {
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        assert_eq!(private_file(&path, 32).unwrap().len(), 32);
    }
    for mode in [0o640, 0o644, 0o666] {
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        assert!(private_file(&path, 32).is_err());
    }
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    let link = directory.join("linked-master");
    symlink(&path, &link).unwrap();
    assert!(private_file(&link, 32).is_err());
    fs::write(&path, [17_u8; 33]).unwrap();
    assert!(private_file(&path, 32).is_err());
    fs::remove_dir_all(directory).unwrap();
}
