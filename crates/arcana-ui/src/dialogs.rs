//! Native file dialogs switch (shared by pages and plugin documents).

/// Environment switch: `ARCANA_NATIVE_DIALOGS=0` always uses the path prompt.
pub const NATIVE_DIALOGS_ENV: &str = "ARCANA_NATIVE_DIALOGS";

/// Whether native (rfd) dialogs may be shown.
#[must_use]
pub fn native_dialogs_enabled() -> bool {
    std::env::var(NATIVE_DIALOGS_ENV).map_or(true, |v| v != "0")
}
