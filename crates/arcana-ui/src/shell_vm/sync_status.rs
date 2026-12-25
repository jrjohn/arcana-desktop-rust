//! What the status bar says about replication (pure: state in, label parts out).

use std::fmt::Write as _;

use arcana_infra::sync::{OpenConflict, SyncService, SyncState};
use serde_json::Value;

/// Status-bar sync indicator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncStatus {
    pub icon: &'static str,
    /// Localization key of the state.
    pub key: &'static str,
    /// Local changes not yet delivered (0 hides the count).
    pub pending: u64,
    /// Concurrent edits waiting for the user (0 hides the count).
    pub conflicts: u64,
}

/// The indicator for `sync` (`None` = sync not configured: the app is local-only).
#[must_use]
pub fn sync_status(sync: Option<&dyn SyncService>) -> SyncStatus {
    let Some(s) = sync else {
        return SyncStatus {
            icon: "💾",
            key: "status.syncLocalOnly",
            pending: 0,
            conflicts: 0,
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
        conflicts: s.open_conflicts().len() as u64,
    }
}

/// The indicator as shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncText {
    pub label: String,
    /// Tooltip; empty when there is nothing to explain.
    pub details: String,
}

/// The indicator's label and tooltip, localized with `t`.
#[must_use]
pub fn sync_text(sync: Option<&dyn SyncService>, t: impl Fn(&str) -> String) -> SyncText {
    let status = sync_status(sync);
    let mut label = format!("{} {}", status.icon, t(status.key));
    let counts = [
        ("status.syncPending", status.pending),
        ("status.syncConflicts", status.conflicts),
    ];
    for (key, n) in counts.into_iter().filter(|(_, n)| *n > 0) {
        label.push_str(" · ");
        label.push_str(&t(key).replace("{0}", &n.to_string()));
    }
    SyncText {
        label,
        details: sync_details(sync, &t("status.syncConflictHint")),
    }
}

/// What the indicator's tooltip says: why the last round failed, then `hint` and each open
/// conflict with the fields the versions disagree on. Empty when there is nothing to explain.
fn sync_details(sync: Option<&dyn SyncService>, hint: &str) -> String {
    let Some(s) = sync else {
        return String::new();
    };
    let conflicts = s.open_conflicts();
    let mut lines: Vec<String> = s.last_error().into_iter().collect();
    if !conflicts.is_empty() {
        lines.push(hint.to_owned());
        lines.extend(conflicts.iter().map(conflict_text));
    }
    lines.join("\n")
}

fn conflict_text(c: &OpenConflict) -> String {
    let code = c.versions.first().and_then(|v| v.values.get("code"));
    let mut text = format!("{} {}", c.entity_type, code.map_or_else(String::new, plain));
    for (field, sides) in c.differences() {
        let sides: Vec<String> = sides.into_iter().map(plain).collect();
        // Writing to a String cannot fail.
        let _ = write!(text, "\n  {field}: {}", sides.join(" | "));
    }
    text
}

/// A value without JSON quoting; a cleared field shows as `-`.
fn plain(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "-".to_owned(),
        other => other.to_string(),
    }
}
