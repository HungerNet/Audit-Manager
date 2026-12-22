//! Finds out which panel the extension is built into, because older ones lack some features.
//!
//! Sets `panel_1_3` for panel 1.3.0 and newer, which have teams, admin API keys, and the prompt
//! that confirms a sign-in again.

use std::{env, fs, path::Path};

fn main() {
    println!("cargo::rustc-check-cfg=cfg(panel_1_3)");

    // Extensions are installed at `backend-extensions/<identifier>` in the panel's workspace.
    let manifest = Path::new(&env::var("CARGO_MANIFEST_DIR").expect("cargo sets this"))
        .join("../../Cargo.toml");
    println!("cargo::rerun-if-changed={}", manifest.display());
    println!("cargo::rerun-if-changed=build.rs");

    // Guessing could silently drop a safety prompt, so an unreadable version stops the build.
    let version = fs::read_to_string(&manifest)
        .ok()
        .and_then(|manifest| panel_version(&manifest))
        .unwrap_or_else(|| panic!("no panel version found in {}", manifest.display()));
    if version >= (1, 3) {
        println!("cargo::rustc-cfg=panel_1_3");
    }
}

/// Reads major and minor of `workspace.package.version`, under either way of nesting its key.
fn panel_version(manifest: &str) -> Option<(u64, u64)> {
    let mut section = "";
    let version = manifest.lines().find_map(|line| {
        let line = line.trim();
        if let Some(name) = line.strip_prefix('[') {
            section = name.trim_end_matches(']');
        }
        let (key, value) = line.split_once('=')?;
        (format!("{section}.{}", key.trim()) == "workspace.package.version")
            .then(|| value.split('"').nth(1))?
    })?;
    let mut parts = version.split('.').map(|part| part.parse().ok());

    Some((parts.next()??, parts.next()??))
}
