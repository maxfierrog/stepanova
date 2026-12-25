//! What the server's command line refuses.

use std::fs;
use std::process::Command;

use tempfile::tempdir;

#[test]
fn a_library_with_a_vault_is_not_served_without_it() {
    let dir = tempdir().unwrap();
    let vault = dir.path().join("vault");
    fs::create_dir_all(&vault).unwrap();
    let held =
        r#"{"keeper":"one","turn":1,"place":"s3:https://a:b@host/kept"}"#;
    fs::write(vault.join("held"), held).unwrap();
    let ran = Command::new(env!("CARGO_BIN_EXE_stepanova-server"))
        .args(["serve", "--address", "127.0.0.1:0", "--dir"])
        .arg(dir.path())
        .env_remove("STEPANOVA_VAULT")
        .output()
        .unwrap();
    assert!(!ran.status.success());
    let why = String::from_utf8(ran.stderr).unwrap();
    assert!(
        why.contains("copy") && why.contains("vault/held"),
        "{why}"
    );
    assert!(
        why.contains("***@host/kept"),
        "no password: {why}"
    );
    assert!(
        !dir.path()
            .join("server.db")
            .exists(),
        "nothing begun"
    );
}
