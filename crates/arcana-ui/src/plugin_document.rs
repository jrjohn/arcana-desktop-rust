//! Document tabs contributed by plugins, without the shell knowing any plugin crate.
//!
//! A plugin that brings its own editor (the built-in `FlowChart` editor is one) registers a
//! [`PluginDocumentFactory`] (view-model side, here) and a
//! [`crate::shell::plugin_document_view::PluginDocumentView`] (view side) under its route id;
//! the composition root (`arcana-app`) passes the factories in [`BuiltinPlugins`] to
//! [`crate::UiServices::from_arcana`] and the views to [`crate::Shell::set_document_views`].
//! The shell opens such a route as [`crate::nav::Route::PluginDocument`] and drives the
//! document through the type-erased [`PluginDocument`] trait: the view returns opaque
//! [`DocMsg`]s, the document turns them into [`Effect`]s, and [`DocTask`]s run on the async
//! executor with their result coming back as another [`DocMsg`]. `arcana-ui` therefore has no dependency on any
//! plugin crate (enforced by `cargo xtask layers`).

use std::any::Any;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use arcana_plugin_api::Plugin;

use crate::effect::Effect;

/// An opaque message a plugin document sends to itself (a view input or a task result).
#[derive(Clone)]
pub struct DocMsg(Arc<dyn Any + Send + Sync>);

impl DocMsg {
    pub fn new<T: Any + Send + Sync>(value: T) -> Self {
        Self(Arc::new(value))
    }

    /// The message as `T`, when it is one.
    #[must_use]
    pub fn get<T: Any>(&self) -> Option<&T> {
        self.0.downcast_ref::<T>()
    }
}

impl PartialEq for DocMsg {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl std::fmt::Debug for DocMsg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DocMsg")
    }
}

type Job = Pin<Box<dyn Future<Output = DocMsg> + Send>>;

/// An async job of a plugin document; runs once.
#[derive(Clone)]
pub struct DocTask(Arc<Mutex<Option<Job>>>);

impl DocTask {
    pub fn new(job: impl Future<Output = DocMsg> + Send + 'static) -> Self {
        Self(Arc::new(Mutex::new(Some(Box::pin(job)))))
    }

    /// Run the job; `None` when it already ran.
    pub async fn run(self) -> Option<DocMsg> {
        let job = self.0.lock().ok().and_then(|mut j| j.take())?;
        Some(job.await)
    }
}

impl PartialEq for DocTask {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl std::fmt::Debug for DocTask {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DocTask")
    }
}

/// One open plugin document (a tab): its view-model side. Its view draws it through
/// [`Self::as_any_mut`].
pub trait PluginDocument: Send {
    /// Handle a message.
    fn on(&mut self, msg: DocMsg) -> Vec<Effect<DocTask>>;
    /// Unsaved changes (closing asks first).
    fn is_dirty(&self) -> bool {
        false
    }
    /// The concrete document (for its view and for tests).
    fn as_any(&self) -> &dyn Any;
    /// The concrete document, mutable.
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

/// Opens documents for one plugin route.
pub trait PluginDocumentFactory: Send + Sync {
    /// The route id plugins navigate to (e.g. `FlowChartEditorPage`).
    fn route_id(&self) -> &'static str;
    /// Turn a plugin navigation parameter into a cloneable route argument.
    fn encode_arg(&self, _parameter: Option<&(dyn Any + Send)>) -> Option<String> {
        None
    }
    /// Open a document for `arg` with its initial effects.
    fn open(&self, arg: Option<&str>) -> (Box<dyn PluginDocument>, Vec<Effect<DocTask>>);
}

/// The registered document factories.
#[derive(Clone, Default)]
pub struct PluginDocuments(Arc<Vec<Arc<dyn PluginDocumentFactory>>>);

impl PluginDocuments {
    #[must_use]
    pub fn new(factories: Vec<Arc<dyn PluginDocumentFactory>>) -> Self {
        Self(Arc::new(factories))
    }

    #[must_use]
    pub fn find(&self, route_id: &str) -> Option<&Arc<dyn PluginDocumentFactory>> {
        self.0.iter().find(|f| f.route_id() == route_id)
    }
}

impl std::fmt::Debug for PluginDocuments {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list()
            .entries(self.0.iter().map(|x| x.route_id()))
            .finish()
    }
}

/// Built-in plugins the composition root links in: their [`Plugin`] instances (activated by
/// the plugin runtime) and their document factories.
#[derive(Default)]
pub struct BuiltinPlugins {
    pub plugins: Vec<Box<dyn Plugin>>,
    pub documents: PluginDocuments,
}

impl std::fmt::Debug for BuiltinPlugins {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BuiltinPlugins")
            .field("plugins", &self.plugins.len())
            .field("documents", &self.documents)
            .finish()
    }
}
