//! Composition root (C# `App.OnLaunched` + `ConfigureServices`): database in the app data
//! directory, wired services, demo data on first run, network monitor.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use arcana_infra::network::{ProbeNetworkMonitor, TcpProbe};
use arcana_infra::security::TokenServiceOptions;
use arcana_infra::sync::{ConflictStrategy, FileSyncTransport, SyncSetup};
use arcana_infra::wiring::{ArcanaConfig, ArcanaServices};
use arcana_infra::{AppError, AppResult, ErrorCode};

/// How often the network probe runs.
pub const NETWORK_PROBE_INTERVAL: Duration = Duration::from_secs(30);

/// Where the app keeps its files.
#[derive(Debug, Clone)]
pub struct AppPaths {
    pub data_dir: PathBuf,
}

impl AppPaths {
    /// C# `<local app data>/Arcana`.
    #[must_use]
    pub fn default_location() -> Self {
        Self {
            data_dir: arcana_infra::settings::app_data_dir(),
        }
    }

    #[must_use]
    pub fn database_url(&self) -> String {
        arcana_infra::wiring::sqlite_url(&self.data_dir.join("data").join("arcana.db"))
    }
}

/// A fresh random token key per run: the desktop app issues no long-lived tokens, and the
/// M3 rule is that the key is never derived from guessable machine data.
#[must_use]
pub fn config(dir: &Path) -> ArcanaConfig {
    let mut key = uuid::Uuid::new_v4().as_bytes().to_vec();
    key.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    ArcanaConfig {
        token_key: key,
        token_options: TokenServiceOptions::default(),
        settings_path: dir.join("preferences.json"),
        app_settings_path: dir.join("settings.json"),
    }
}

/// Environment: shared sync folder. Unset = local-only.
pub const SYNC_DIR_ENV: &str = "ARCANA_SYNC_DIR";
/// Environment: seconds between background sync rounds (default [`DEFAULT_SYNC_INTERVAL`]).
pub const SYNC_INTERVAL_ENV: &str = "ARCANA_SYNC_INTERVAL_SECS";
pub const DEFAULT_SYNC_INTERVAL: Duration = Duration::from_secs(30);
/// Environment: how concurrent edits are resolved (see [`conflict_strategy`]).
pub const SYNC_CONFLICTS_ENV: &str = "ARCANA_SYNC_CONFLICTS";

/// The strategy named by [`SYNC_CONFLICTS_ENV`]; unset or unknown = field-level merge. A custom
/// rule is code: pass [`SyncSetup::with_resolver`] instead.
#[must_use]
pub fn conflict_strategy(name: Option<&str>) -> ConflictStrategy {
    match name.map(str::trim) {
        Some("last-writer") => ConflictStrategy::LastWriterWins,
        Some("first-writer") => ConflictStrategy::FirstWriterWins,
        Some("keep-both") => ConflictStrategy::KeepBoth,
        None | Some("" | "field-level") => ConflictStrategy::FieldLevelMerge,
        Some(other) => {
            tracing::warn!("{SYNC_CONFLICTS_ENV}={other} is not known; using field-level");
            ConflictStrategy::FieldLevelMerge
        }
    }
}

fn io_err(e: &std::io::Error) -> AppError {
    AppError::data(ErrorCode::FileAccessDenied, e.to_string())
}

/// This replica's node id, created once and kept in `<data>/sync/node-id`.
///
/// # Errors
/// The file cannot be read or written.
pub fn node_id(data_dir: &Path) -> AppResult<String> {
    let path = data_dir.join("sync").join("node-id");
    if let Ok(id) = std::fs::read_to_string(&path)
        && !id.trim().is_empty()
    {
        return Ok(id.trim().to_owned());
    }
    std::fs::create_dir_all(data_dir.join("sync")).map_err(|e| io_err(&e))?;
    let id = uuid::Uuid::new_v4().to_string();
    std::fs::write(&path, &id).map_err(|e| io_err(&e))?;
    Ok(id)
}

/// Sync configuration from the environment values: a shared folder (`ARCANA_SYNC_DIR`) gives
/// a [`FileSyncTransport`]; none gives `None` (local-only).
///
/// # Errors
/// The node id file cannot be created.
pub fn sync_setup(
    data_dir: &Path,
    sync_dir: Option<PathBuf>,
    interval_secs: Option<&str>,
    conflicts: Option<&str>,
) -> AppResult<Option<SyncSetup>> {
    let Some(shared) = sync_dir.filter(|p| !p.as_os_str().is_empty()) else {
        return Ok(None);
    };
    let interval = interval_secs
        .and_then(|s| s.trim().parse::<u64>().ok())
        .filter(|s| *s > 0)
        .map_or(DEFAULT_SYNC_INTERVAL, Duration::from_secs);
    let transport = FileSyncTransport::new(shared, data_dir.join("sync").join("cursors.json"));
    let setup = SyncSetup::new(node_id(data_dir)?, Arc::new(transport), interval);
    Ok(Some(setup.with_strategy(conflict_strategy(conflicts))))
}

/// Open the database, wire services (plus sync when `sync` is set), seed demo data if the
/// database is empty and sync is off. With sync on, a fresh replica starts empty and receives
/// data from the others: seeding every replica would create the same customer codes under
/// different sync ids.
///
/// # Errors
/// Directory creation, database or seeding failure.
pub async fn bootstrap_with(
    paths: &AppPaths,
    sync: Option<SyncSetup>,
) -> AppResult<ArcanaServices> {
    std::fs::create_dir_all(paths.data_dir.join("data")).map_err(|e| io_err(&e))?;
    let mut services = ArcanaServices::open(&paths.database_url(), config(&paths.data_dir)).await?;
    match sync {
        Some(setup) => {
            services = services.with_sync(setup);
            if let Some(h) = &services.sync {
                tracing::info!(
                    "sync on: node {}, conflicts {}",
                    h.replica.node_id(),
                    h.replica.strategy()
                );
                h.service.start().await?;
            }
        }
        None => {
            if arcana_infra::seed::seed_demo_data(&services).await? {
                tracing::info!("seeded demo data");
            }
        }
    }
    Ok(services)
}

/// [`bootstrap_with`] configured from the environment ([`SYNC_DIR_ENV`],
/// [`SYNC_INTERVAL_ENV`], [`SYNC_CONFLICTS_ENV`]).
///
/// # Errors
/// See [`bootstrap_with`] and [`sync_setup`].
pub async fn bootstrap_from_env(paths: &AppPaths) -> AppResult<ArcanaServices> {
    let setup = sync_setup(
        &paths.data_dir,
        std::env::var_os(SYNC_DIR_ENV).map(PathBuf::from),
        std::env::var(SYNC_INTERVAL_ENV).ok().as_deref(),
        std::env::var(SYNC_CONFLICTS_ENV).ok().as_deref(),
    )?;
    bootstrap_with(paths, setup).await
}

/// Start the TCP-probe network monitor.
#[must_use]
pub fn network_monitor() -> Arc<ProbeNetworkMonitor> {
    let m = Arc::new(ProbeNetworkMonitor::new(TcpProbe::default()));
    if let Err(e) = m.start(NETWORK_PROBE_INTERVAL) {
        tracing::warn!("network monitor not started: {e}");
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_keys_are_random_and_paths_live_in_data_dir() {
        let a = config(Path::new("/x"));
        let b = config(Path::new("/x"));
        assert_eq!(a.token_key.len(), 32);
        assert_ne!(a.token_key, b.token_key);
        assert_eq!(a.app_settings_path, Path::new("/x/settings.json"));
        let p = AppPaths {
            data_dir: PathBuf::from("/d"),
        };
        assert_eq!(p.database_url(), "sqlite:///d/data/arcana.db");
        assert!(AppPaths::default_location().data_dir.ends_with("Arcana"));
    }

    #[test]
    fn bootstrap_creates_and_seeds_then_reuses() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths {
            data_dir: dir.path().to_path_buf(),
        };
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let svc = rt.block_on(bootstrap_from_env(&paths)).unwrap();
        let page = rt
            .block_on(
                svc.orders
                    .get_orders(&arcana_infra::PageRequest::new(1, 50)),
            )
            .unwrap();
        assert_eq!(page.total_count, 10);
        drop(svc);
        let again = rt.block_on(bootstrap_from_env(&paths)).unwrap();
        let page = rt
            .block_on(
                again
                    .orders
                    .get_orders(&arcana_infra::PageRequest::new(1, 50)),
            )
            .unwrap();
        assert_eq!(page.total_count, 10, "not seeded twice");
        let m = network_monitor();
        m.stop();
    }

    #[test]
    fn sync_setup_from_environment_values() {
        let dir = tempfile::tempdir().unwrap();
        assert!(sync_setup(dir.path(), None, None, None).unwrap().is_none());
        assert!(
            sync_setup(dir.path(), Some(PathBuf::new()), None, None)
                .unwrap()
                .is_none()
        );
        let shared = || Some(dir.path().join("shared"));
        let s = sync_setup(dir.path(), shared(), Some("5"), Some("keep-both"))
            .unwrap()
            .unwrap();
        assert_eq!(s.interval, Duration::from_secs(5));
        let again = sync_setup(dir.path(), shared(), Some("x"), None)
            .unwrap()
            .unwrap();
        assert_eq!(again.node_id, s.node_id, "node id is stable across starts");
        assert_eq!(again.interval, DEFAULT_SYNC_INTERVAL);
        let strategy = |s: &SyncSetup| {
            s.resolver
                .strategy_for::<arcana_infra::sync::EntityVersion>()
        };
        assert_eq!(strategy(&s), ConflictStrategy::KeepBoth);
        assert_eq!(strategy(&again), ConflictStrategy::FieldLevelMerge);
    }

    #[test]
    fn conflict_strategy_names() {
        for (name, expected) in [
            (None, ConflictStrategy::FieldLevelMerge),
            (Some("field-level"), ConflictStrategy::FieldLevelMerge),
            (Some(" last-writer "), ConflictStrategy::LastWriterWins),
            (Some("first-writer"), ConflictStrategy::FirstWriterWins),
            (Some("keep-both"), ConflictStrategy::KeepBoth),
            (Some("typo"), ConflictStrategy::FieldLevelMerge),
        ] {
            assert_eq!(conflict_strategy(name), expected, "{name:?}");
        }
    }

    /// The app's own bootstrap path: two app data dirs on one shared folder replicate a
    /// customer written on one into the other.
    #[test]
    fn two_bootstrapped_apps_replicate_through_the_shared_folder() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let shared = tempfile::tempdir().unwrap();
        let (d1, d2) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let open = |d: &Path| {
            let setup =
                sync_setup(d, Some(shared.path().to_path_buf()), Some("3600"), None).unwrap();
            let paths = AppPaths {
                data_dir: d.to_path_buf(),
            };
            rt.block_on(bootstrap_with(&paths, setup)).unwrap()
        };
        let (a, b) = (open(d1.path()), open(d2.path()));
        let none = arcana_infra::PageRequest::new(1, 50);
        assert_eq!(
            rt.block_on(a.customers.get_customers(&none))
                .unwrap()
                .total_count,
            0,
            "no demo seed with sync on"
        );
        rt.block_on(a.customers.create_customer(arcana_domain_customer("S1")))
            .unwrap();
        rt.block_on(a.sync.as_ref().unwrap().service.sync_now())
            .unwrap();
        rt.block_on(b.sync.as_ref().unwrap().service.sync_now())
            .unwrap();
        let got = rt.block_on(b.customers.get_customer_by_code("S1")).unwrap();
        assert_eq!(got.name, "Synced S1");
    }

    fn arcana_domain_customer(code: &str) -> arcana_infra::sync::Customer {
        arcana_infra::sync::Customer {
            code: code.into(),
            name: format!("Synced {code}"),
            is_active: true,
            ..arcana_infra::sync::Customer::default()
        }
    }
}
