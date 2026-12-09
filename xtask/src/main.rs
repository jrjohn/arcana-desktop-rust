//! `cargo xtask layers` — fail when a crate depends on a layer it must not see.
//!
//! The allow-list below IS the architecture. A new workspace crate that is not listed fails the
//! check, so the rule cannot silently fall behind the code (idea borrowed from photocraft).

use std::collections::BTreeMap;
use std::process::ExitCode;

/// crate -> workspace crates it may depend on. External crates are only checked for `egui`/`eframe`.
fn allowed() -> BTreeMap<&'static str, &'static [&'static str]> {
    BTreeMap::from([
        ("arcana-core", &[][..]),
        ("arcana-domain", &["arcana-core"][..]),
        ("arcana-data", &["arcana-core", "arcana-domain"][..]),
        ("arcana-sync", &["arcana-core", "arcana-data"][..]),
        ("arcana-plugin-api", &["arcana-core"][..]),
        (
            "arcana-plugin-host",
            &["arcana-core", "arcana-plugin-api", "arcana-plugin-wasm"][..],
        ),
        // wasm: the third-party sandbox sees only core; the host maps manifest permissions
        // onto its `Grants` (M5).
        ("arcana-plugin-wasm", &["arcana-core"][..]),
        (
            "arcana-infra",
            &[
                "arcana-core",
                "arcana-domain",
                "arcana-data",
                "arcana-sync",
                "arcana-plugin-api",
                "arcana-plugin-host",
            ][..],
        ),
        // ui: view models work on domain entities and validators (M4). M5: the shell draws
        // plugin contributions (menus, views, the plugin manager) from the plugin host. It
        // must NOT see any plugin crate: plugin document tabs come in through
        // `plugin_document::PluginDocumentFactory`, registered by the app.
        (
            "arcana-ui",
            &[
                "arcana-core",
                "arcana-domain",
                "arcana-infra",
                "arcana-plugin-api",
                "arcana-plugin-host",
            ][..],
        ),
        // app: the composition root wires infra services and the database before handing
        // them to the shell (M4).
        // app: the composition root also links the built-in plugins and registers them.
        (
            "arcana-app",
            &["arcana-ui", "arcana-infra", "arcana-plugin-flowchart"][..],
        ),
        (
            "arcana-plugin-flowchart",
            &["arcana-core", "arcana-plugin-api"][..],
        ),
        ("xtask", &[][..]),
    ])
}

/// Only these crates may pull in the GUI toolkit; everything below the UI layer stays headless.
const GUI_ALLOWED: &[&str] = &["arcana-ui", "arcana-app", "arcana-plugin-flowchart"];
const GUI_CRATES: &[&str] = &[
    "egui",
    "eframe",
    "egui_dock",
    "egui_kittest",
    "egui-phosphor",
    "rfd",
];

/// Only the data layer talks to the database driver; services reach storage through repositories.
const DB_ALLOWED: &[&str] = &["arcana-data"];
const DB_CRATES: &[&str] = &["sqlx"];

/// Only the composition root may link a plugin crate (anything under `plugins/`): the shell
/// and every layer below it reach plugins through the plugin host / plugin-document contracts.
const PLUGIN_LINKERS: &[&str] = &["arcana-app"];

fn plugin_crates(members: &[&cargo_metadata::Package]) -> Vec<String> {
    members
        .iter()
        .filter(|p| {
            p.manifest_path
                .components()
                .any(|c| c.as_str() == "plugins")
        })
        .map(|p| p.name.to_string())
        .collect()
}

fn check(meta: &cargo_metadata::Metadata) -> Vec<String> {
    let rules = allowed();
    let members: Vec<_> = meta.workspace_packages();
    let names: Vec<&str> = members.iter().map(|p| p.name.as_str()).collect();
    let plugins = plugin_crates(&members);
    let mut errors = Vec::new();
    for pkg in &members {
        let name = pkg.name.as_str();
        let Some(ok) = rules.get(name) else {
            errors.push(format!(
                "{name}: not in the layer table (xtask/src/main.rs) — add it"
            ));
            continue;
        };
        for dep in &pkg.dependencies {
            let d = dep.name.as_str();
            if names.contains(&d) && !ok.contains(&d) {
                errors.push(format!("{name} -> {d}: dependency direction not allowed"));
            }
            if plugins.iter().any(|p| p == d) && !PLUGIN_LINKERS.contains(&name) {
                errors.push(format!(
                    "{name} -> {d}: only the composition root may link a plugin crate"
                ));
            }
            if GUI_CRATES.contains(&d) && !GUI_ALLOWED.contains(&name) {
                errors.push(format!(
                    "{name} -> {d}: only the UI layer may depend on the GUI toolkit"
                ));
            }
            if DB_CRATES.contains(&d) && !DB_ALLOWED.contains(&name) {
                errors.push(format!(
                    "{name} -> {d}: only the data layer may depend on the database driver"
                ));
            }
        }
    }
    errors
}

fn main() -> ExitCode {
    let cmd = std::env::args().nth(1).unwrap_or_default();
    if cmd != "layers" {
        eprintln!("usage: cargo xtask layers");
        return ExitCode::from(2);
    }
    let meta = match cargo_metadata::MetadataCommand::new().no_deps().exec() {
        Ok(m) => m,
        Err(e) => {
            eprintln!("cargo metadata failed: {e}");
            return ExitCode::from(2);
        }
    };
    let errors = check(&meta);
    if errors.is_empty() {
        println!("layers: OK ({} crates)", meta.workspace_packages().len());
        ExitCode::SUCCESS
    } else {
        for e in &errors {
            eprintln!("layers: {e}");
        }
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta() -> cargo_metadata::Metadata {
        cargo_metadata::MetadataCommand::new()
            .manifest_path(concat!(env!("CARGO_MANIFEST_DIR"), "/../Cargo.toml"))
            .no_deps()
            .exec()
            .unwrap()
    }

    /// The same check CI runs, as a test: `cargo test --workspace` fails on a regression too.
    #[test]
    fn workspace_layers_hold() {
        assert_eq!(check(&meta()), Vec::<String>::new());
    }

    /// The UI shell must not link a plugin crate (it did before plugin documents existed).
    #[test]
    fn ui_does_not_depend_on_any_plugin_crate() {
        let m = meta();
        let members = m.workspace_packages();
        let plugins = plugin_crates(&members);
        assert!(plugins.iter().any(|p| p == "arcana-plugin-flowchart"));
        let ui = members
            .iter()
            .find(|p| p.name.as_str() == "arcana-ui")
            .unwrap();
        for d in &ui.dependencies {
            assert!(!plugins.contains(&d.name), "arcana-ui -> {}", d.name);
        }
        assert!(!allowed()["arcana-ui"].contains(&"arcana-plugin-flowchart"));
    }
}
