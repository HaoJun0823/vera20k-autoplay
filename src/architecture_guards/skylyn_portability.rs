//! Guard the initial dependency-free SkyLyn contract slice.
//! If the core later needs portable dependencies, explicitly review and
//! replace this narrow guard with a dependency-closure policy.
use std::fs;

#[test]
fn portable_skylyn_core_has_no_dependencies_or_platform_build_script() {
    let root = super::repo_root().join("crates/skylyn-core");
    let manifest = fs::read_to_string(root.join("Cargo.toml")).expect("SkyLyn manifest");
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('[') {
            assert!(
                matches!(line, "[package]" | "[lints]"),
                "unreviewed SkyLyn manifest table: {line}"
            );
        }
        if let Some((key, _)) = line.split_once('=') {
            assert_ne!(key.trim().trim_matches('"').trim_matches('\''), "build",
                "unreviewed SkyLyn build script");
        }
    }
    assert!(!root.join("build.rs").exists(), "SkyLyn must not run a build script");
    let lib = fs::read_to_string(root.join("src/lib.rs")).expect("SkyLyn crate root");
    assert!(lib.lines().any(|line| line.trim() == "#![no_std]"));
    assert!(lib.lines().any(|line| line.trim() == "#![forbid(unsafe_code)]"));
}
