//! The built-in `FlowChart` plugin, registered by the composition root, opens as a document
//! tab in the real shell (the shell itself does not link the `FlowChart` crate).

use std::sync::Arc;
use std::time::Duration;

use arcana_app::plugins::flowchart::FlowChartDocument;
use arcana_infra::network::{ProbeNetworkMonitor, StaticProbe};
use arcana_infra::security::TokenServiceOptions;
use arcana_infra::wiring::{ArcanaConfig, ArcanaServices};
use arcana_ui::nav::Route;
use arcana_ui::pages::Page;
use arcana_ui::{Shell, UiServices};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

const WAIT: Duration = Duration::from_secs(10);

struct Env {
    _rt: tokio::runtime::Runtime,
    _dir: tempfile::TempDir,
}

fn harness() -> (Harness<'static, Shell>, Env) {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let config = ArcanaConfig {
        token_key: b"kittest-key-0123456789abcdefghij".to_vec(),
        token_options: TokenServiceOptions::default(),
        settings_path: dir.path().join("prefs.json"),
        app_settings_path: dir.path().join("settings.json"),
    };
    let svc = rt.block_on(async {
        let s = ArcanaServices::in_memory(config).await.unwrap();
        arcana_infra::seed::seed_demo_data(&s).await.unwrap();
        s
    });
    let ui = UiServices::from_arcana(
        &svc,
        Arc::new(ProbeNetworkMonitor::new(StaticProbe(true))),
        dir.path(),
        arcana_app::plugins::builtin_plugins(),
    );
    ui.app_settings.set_language_code("en-US");
    let mut shell = Shell::new(ui, rt.handle().clone());
    shell.set_document_views(arcana_app::plugins::document_views());
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, shell: &mut Shell| shell.show(ui), shell);
    settle(&mut h);
    (h, Env { _rt: rt, _dir: dir })
}

/// Let async tasks finish and the UI catch up.
fn settle(h: &mut Harness<'_, Shell>) {
    for _ in 0..3 {
        h.run_steps(2);
        h.state_mut().settle(WAIT);
    }
    h.run_steps(2);
}

fn open_menu(h: &mut Harness<'_, Shell>, path: &[&str]) {
    for (i, label) in path.iter().enumerate() {
        if i == 0 {
            h.get_by_role_and_label(egui::accesskit::Role::Button, label)
                .click();
        } else {
            // Sub-menu buttons carry a "⏵" suffix and open on click/hover.
            h.get_by_label(&format!("{label} ⏵")).click();
        }
        h.run_steps(4);
    }
}

#[test]
fn flowchart_opens_from_tools_menu_and_edits_with_undo() {
    let (mut h, _env) = harness();
    open_menu(&mut h, &["Tools", "FlowChart"]);
    h.get_by_label("New FlowChart").click();
    settle(&mut h);
    assert!(matches!(
        h.state().focused_route(),
        Some(Route::PluginDocument { ref route_id, .. }) if route_id == "FlowChartEditorPage"
    ));
    let tab = h.state().focused_tab().unwrap();
    let nodes = |h: &mut Harness<'_, Shell>| match h.state_mut().page_mut(tab) {
        Some(Page::PluginDocument(d)) => d
            .doc
            .as_any_mut()
            .downcast_mut::<FlowChartDocument>()
            .unwrap()
            .vm
            .editor
            .state
            .diagram
            .nodes
            .len(),
        other => panic!("{other:?}"),
    };
    assert_eq!(nodes(&mut h), 0);
    h.get_by_label("Rectangle").click();
    h.run_steps(2);
    assert_eq!(nodes(&mut h), 1);
    h.get_by_label("Undo").click();
    h.run_steps(2);
    assert_eq!(nodes(&mut h), 0);
}

#[test]
fn flowchart_quick_action_is_contributed_and_opens_a_tab() {
    let (mut h, _env) = harness();
    let tree = arcana_ui::plugin_menu::function_tree(
        &h.state()
            .services()
            .plugins
            .host
            .services
            .menus
            .all_menu_items(),
        &["OrderListPage"],
    );
    assert!(
        tree.iter()
            .any(|c| c.command.as_deref() == Some("flowchart.new"))
    );
    let before = h.state().tabs().len();
    h.state_mut().run_plugin_command("flowchart.new");
    settle(&mut h);
    assert_eq!(h.state().tabs().len(), before + 1);
}
