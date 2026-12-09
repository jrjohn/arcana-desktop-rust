//! Built-in plugins linked into the app. Registering them here, at the composition root,
//! keeps the UI shell (`arcana-ui`) free of any plugin crate: it only knows the plugin host
//! and the plugin-document contract.

pub mod flowchart;

use std::sync::Arc;

use arcana_plugin_flowchart::plugin::FlowChartPlugin;
use arcana_ui::plugin_document::{BuiltinPlugins, PluginDocuments};
use arcana_ui::shell::plugin_document_view::PluginDocumentViews;

/// The built-in plugins and their document tabs.
#[must_use]
pub fn builtin_plugins() -> BuiltinPlugins {
    BuiltinPlugins {
        plugins: vec![Box::new(FlowChartPlugin::default())],
        documents: PluginDocuments::new(vec![Arc::new(flowchart::FlowChartDocuments)]),
    }
}

/// How the built-in plugins' document tabs are drawn (pass to `Shell::set_document_views`).
#[must_use]
pub fn document_views() -> PluginDocumentViews {
    PluginDocumentViews::new(vec![Arc::new(flowchart::FlowChartDocumentView)])
}
