//! View side of plugin documents ([`crate::plugin_document`]): how a plugin's document tab is
//! drawn. Registered by the composition root with [`crate::Shell::set_document_views`].

use std::any::Any;
use std::sync::Arc;

use crate::plugin_document::DocMsg;
use crate::widgets::ViewCx;

/// Draws the documents of one plugin route.
pub trait PluginDocumentView: Send + Sync {
    /// Same route id as the matching `PluginDocumentFactory`.
    fn route_id(&self) -> &'static str;
    /// Tab title of `doc` (the concrete document behind `PluginDocument::as_any`).
    fn title(&self, doc: &dyn Any, cx: &ViewCx<'_>) -> String;
    /// Draw `doc`; returns the messages the user produced.
    fn show(&self, doc: &mut dyn Any, ui: &mut egui::Ui, cx: &ViewCx<'_>) -> Vec<DocMsg>;
    /// Fonts the view needs (icon fonts).
    fn install_fonts(&self, _fonts: &mut egui::FontDefinitions) {}
}

/// The registered document views.
#[derive(Clone, Default)]
pub struct PluginDocumentViews(Arc<Vec<Arc<dyn PluginDocumentView>>>);

impl PluginDocumentViews {
    #[must_use]
    pub fn new(views: Vec<Arc<dyn PluginDocumentView>>) -> Self {
        Self(Arc::new(views))
    }

    #[must_use]
    pub fn find(&self, route_id: &str) -> Option<&Arc<dyn PluginDocumentView>> {
        self.0.iter().find(|v| v.route_id() == route_id)
    }

    /// Let every view add its fonts.
    pub fn install_fonts(&self, fonts: &mut egui::FontDefinitions) {
        for v in self.0.iter() {
            v.install_fonts(fonts);
        }
    }
}

impl std::fmt::Debug for PluginDocumentViews {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list()
            .entries(self.0.iter().map(|v| v.route_id()))
            .finish()
    }
}
