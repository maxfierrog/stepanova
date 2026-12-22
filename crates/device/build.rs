//! Exports the device binary's symbols in its dynamic symbol table, so the
//! vendor e-paper engine binds to the interposed Qt constructor (see
//! `src/os/vendor.rs`), and names the commit it was built from, for About.

use std::env;
use std::process::Command;

fn main() {
    let target = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target == "linux" {
        println!("cargo:rustc-link-arg-bins=-Wl,--export-dynamic");
    }
    let commit = Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .unwrap_or_default();
    println!(
        "cargo:rustc-env=STEPANOVA_COMMIT={}",
        commit.trim()
    );
    println!("cargo:rerun-if-changed=../../.git/logs/HEAD");
    println!("cargo:rerun-if-changed=build.rs");
}
