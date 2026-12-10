//! The services the UI talks to, cloned into async tasks.

use std::path::Path;
use std::sync::Arc;

use arcana_infra::plugin_runtime::PluginRuntime;

use arcana_core::network::NetworkMonitor;
use arcana_domain::services::{CustomerService, OrderService, ProductService};
use arcana_infra::sync::SyncService;

use crate::plugin_document::{BuiltinPlugins, PluginDocuments};
use arcana_infra::wiring::ArcanaServices;
use arcana_infra::{AppSettingsService, LocalizationService, SettingsService};

/// Everything a page task may call. Cheap to clone (all `Arc`s).
#[derive(Clone)]
pub struct UiServices {
    pub orders: Arc<dyn OrderService>,
    pub customers: Arc<dyn CustomerService>,
    pub products: Arc<dyn ProductService>,
    pub localization: Arc<dyn LocalizationService>,
    pub app_settings: Arc<AppSettingsService>,
    pub settings: Arc<dyn SettingsService>,
    pub network: Arc<dyn NetworkMonitor>,
    pub plugins: PluginRuntime,
    /// Document tabs contributed by built-in plugins.
    pub documents: PluginDocuments,
    /// Replication status source; `None` = local-only (no sync configured).
    pub sync: Option<Arc<dyn SyncService>>,
}

impl std::fmt::Debug for UiServices {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("UiServices")
    }
}

impl UiServices {
    /// Take the UI-facing services out of the wired graph and start the plugin runtime
    /// (infra built-ins + the `builtins` the composition root links in, plus third-party
    /// plugins installed under `plugins_root`).
    #[must_use]
    pub fn from_arcana(
        s: &ArcanaServices,
        network: Arc<dyn NetworkMonitor>,
        plugins_root: &Path,
        builtins: BuiltinPlugins,
    ) -> Self {
        let plugins = PluginRuntime::start(
            &s.db,
            s.localization.clone(),
            plugins_root,
            builtins.plugins,
        );
        Self {
            plugins,
            documents: builtins.documents,
            orders: s.orders.clone(),
            customers: s.customers.clone(),
            products: s.products.clone(),
            localization: s.localization.clone(),
            app_settings: s.app_settings.clone(),
            settings: s.settings.clone(),
            network,
            sync: s.sync.as_ref().map(|h| h.service.clone()),
        }
    }
}
