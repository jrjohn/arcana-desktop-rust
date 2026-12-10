//! What the status bar says about replication (pure: state in, label parts out).

use arcana_infra::sync::{SyncService, SyncState};

/// Status-bar sync indicator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncStatus {
    pub icon: &'static str,
    /// Localization key of the state.
    pub key: &'static str,
    /// Local changes not yet delivered (0 hides the count).
    pub pending: u64,
}

/// The indicator for `sync` (`None` = sync not configured: the app is local-only).
#[must_use]
pub fn sync_status(sync: Option<&dyn SyncService>) -> SyncStatus {
    let Some(s) = sync else {
        return SyncStatus {
            icon: "💾",
            key: "status.syncLocalOnly",
            pending: 0,
        };
    };
    let (icon, key) = match s.state() {
        SyncState::Idle => ("🔄", "status.synced"),
        SyncState::Syncing => ("⏳", "status.syncing"),
        SyncState::Offline => ("⚠", "status.syncOffline"),
        SyncState::Error => ("❌", "status.syncError"),
    };
    SyncStatus {
        icon,
        key,
        pending: s.pending_cached(),
    }
}
