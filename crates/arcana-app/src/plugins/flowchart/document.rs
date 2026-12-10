//! The `FlowChart` editor as a [`PluginDocument`] plus its factory.

use std::any::Any;

use arcana_plugin_flowchart::plugin::EditorArgs;
use arcana_ui::effect::Effect;
use arcana_ui::plugin_document::{DocMsg, DocTask, PluginDocument, PluginDocumentFactory};
use arcana_ui::shell::plugin_document_view::PluginDocumentView;
use arcana_ui::widgets::ViewCx;

use super::{FlowMode, Input, Task, ViewModel, run};

/// Route id the `FlowChart` plugin navigates to (C# `NavGraph.Routes.FlowChart`).
pub const ROUTE_ID: &str = "FlowChartEditorPage";

fn encode(mode: &FlowMode) -> String {
    match mode {
        FlowMode::New => "new".into(),
        FlowMode::Sample => "sample".into(),
        FlowMode::OpenDialog => "open-dialog".into(),
        FlowMode::Open(p) => format!("open:{p}"),
    }
}

fn decode(arg: Option<&str>) -> FlowMode {
    match arg {
        Some("sample") => FlowMode::Sample,
        Some("open-dialog") => FlowMode::OpenDialog,
        Some(a) if a.starts_with("open:") => FlowMode::Open(a["open:".len()..].to_owned()),
        _ => FlowMode::New,
    }
}

fn tasks(fx: Vec<Effect<Task>>) -> Vec<Effect<DocTask>> {
    fx.into_iter()
        .map(|e| e.map(|t| DocTask::new(async move { DocMsg::new(run(t).await) })))
        .collect()
}

/// An open editor tab.
#[derive(Debug, Default)]
pub struct FlowChartDocument {
    pub vm: ViewModel,
}

impl PluginDocument for FlowChartDocument {
    fn on(&mut self, msg: DocMsg) -> Vec<Effect<DocTask>> {
        match msg.get::<Input>() {
            Some(i) => tasks(self.vm.on(i.clone())),
            None => vec![],
        }
    }

    fn is_dirty(&self) -> bool {
        self.vm.editor.state.modified
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// Draws [`FlowChartDocument`] tabs.
#[derive(Debug, Default)]
pub struct FlowChartDocumentView;

impl PluginDocumentView for FlowChartDocumentView {
    fn route_id(&self) -> &'static str {
        ROUTE_ID
    }

    fn title(&self, doc: &dyn Any, cx: &ViewCx<'_>) -> String {
        let name = doc
            .downcast_ref::<FlowChartDocument>()
            .map_or_else(String::new, |d| d.vm.editor.state.diagram.name.clone());
        format!("{} — {name}", cx.t("flowchart.editor"))
    }

    fn show(&self, doc: &mut dyn Any, ui: &mut egui::Ui, cx: &ViewCx<'_>) -> Vec<DocMsg> {
        let Some(d) = doc.downcast_mut::<FlowChartDocument>() else {
            return vec![];
        };
        super::show(ui, &mut d.vm, cx)
            .into_iter()
            .map(DocMsg::new)
            .collect()
    }

    fn install_fonts(&self, fonts: &mut egui::FontDefinitions) {
        arcana_plugin_flowchart::ui::add_icon_font(fonts);
    }
}

/// Factory registered for [`ROUTE_ID`].
#[derive(Debug, Default)]
pub struct FlowChartDocuments;

impl PluginDocumentFactory for FlowChartDocuments {
    fn route_id(&self) -> &'static str {
        ROUTE_ID
    }

    fn encode_arg(&self, parameter: Option<&(dyn Any + Send)>) -> Option<String> {
        let mode = match parameter.and_then(|p| p.downcast_ref::<EditorArgs>()) {
            Some(EditorArgs::Sample) => FlowMode::Sample,
            Some(EditorArgs::OpenDialog) => FlowMode::OpenDialog,
            Some(EditorArgs::Open(p)) => FlowMode::Open(p.clone()),
            Some(EditorArgs::New) | None => FlowMode::New,
        };
        Some(encode(&mode))
    }

    fn open(&self, arg: Option<&str>) -> (Box<dyn PluginDocument>, Vec<Effect<DocTask>>) {
        let (vm, fx) = ViewModel::new(&decode(arg));
        (Box::new(FlowChartDocument { vm }), tasks(fx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn args_round_trip_through_the_route() {
        let f = FlowChartDocuments;
        for (args, mode) in [
            (EditorArgs::New, FlowMode::New),
            (EditorArgs::Sample, FlowMode::Sample),
            (EditorArgs::OpenDialog, FlowMode::OpenDialog),
            (
                EditorArgs::Open("/a b.afc".into()),
                FlowMode::Open("/a b.afc".into()),
            ),
        ] {
            let p: Box<dyn Any + Send> = Box::new(args);
            let arg = f.encode_arg(Some(p.as_ref()));
            assert_eq!(decode(arg.as_deref()), mode);
        }
        assert_eq!(decode(None), FlowMode::New);
    }

    #[test]
    fn sample_document_opens_with_nodes_and_is_clean() {
        let (mut doc, fx) = FlowChartDocuments.open(Some("sample"));
        assert_eq!(fx.len(), 0);
        let d = doc
            .as_any_mut()
            .downcast_mut::<FlowChartDocument>()
            .unwrap();
        assert_ne!(d.vm.editor.state.diagram.nodes.len(), 0);
    }
}
