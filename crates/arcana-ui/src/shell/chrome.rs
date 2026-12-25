//! Drawing the shell: menu bar + command search, side navigation, dock, floating windows,
//! status bar, dialogs and toasts (C# `MainWindow.xaml`).

use std::time::Instant;

use egui::{Align, Color32, Layout, RichText, Ui, ViewportBuilder, ViewportCommand, ViewportId};
use egui_dock::{DockArea, Style};

use super::tabs::{Viewer, ViewerOutput, tab_ui};
use super::{Dialog, Shell};
use crate::commands::{CommandId, CommandRegistry};
use crate::effect::NoticeLevel;
use crate::l10n;
use crate::nav::routes;
use crate::theme;
use crate::widgets::ViewCx;

/// Side navigation: (section id, icon, label key, command); `None` rows are headers.
const NAV_TOP: &[(&str, &str, &str, Option<CommandId>)] = &[
    (routes::HOME, "🏠", "nav.home", Some(CommandId::Home)),
    ("", "", "nav.header.business", None),
    (
        routes::CUSTOMER_LIST,
        "👥",
        "nav.customers",
        Some(CommandId::CustomerList),
    ),
    (
        routes::PRODUCT_LIST,
        "📦",
        "nav.products",
        Some(CommandId::ProductList),
    ),
    (
        routes::ORDER_LIST,
        "📄",
        "nav.orders",
        Some(CommandId::OrderList),
    ),
    ("", "", "nav.header.reports", None),
    // C# `SalesReportPage` has no page behind it.
    ("SalesReportPage", "📚", "nav.reports", None),
];

const NAV_BOTTOM: &[(&str, &str, &str, Option<CommandId>)] = &[
    (
        routes::PLUGIN_MANAGER,
        "🔌",
        "nav.plugins",
        Some(CommandId::PluginManager),
    ),
    // C# `SyncPage` has no page behind it and there is no sync server (PORTING_PLAN §4).
    ("SyncPage", "🔄", "nav.sync", None),
    (
        routes::SETTINGS,
        "⚙",
        "nav.settings",
        Some(CommandId::Settings),
    ),
];

impl Shell {
    fn palette(&self, ctx: &egui::Context) -> theme::Palette {
        theme::palette(
            theme::find(&self.vm.theme_id),
            self.vm.accent,
            ctx.theme() == egui::Theme::Dark,
        )
    }

    /// Draw one frame of the whole application.
    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.vm.executor().set_repaint_context(&ctx);
        if self.vm.theme_dirty {
            theme::apply(&ctx, theme::find(&self.vm.theme_id), self.vm.accent);
            self.vm.theme_dirty = false;
        }
        self.pump();
        self.pump_plugins();
        self.sync_contributions();
        for cmd in super::shortcuts::take_shortcuts(&ctx) {
            self.execute(cmd);
        }
        if self.vm.exit_requested {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            self.vm.exit_requested = false;
        }
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.vm.fullscreen));
        let now = Instant::now();
        self.vm.toasts.retain(|t| t.until > now);
        if !self.vm.toasts.is_empty() || self.vm.executor().in_flight() > 0 {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }

        let palette = self.palette(&ctx);
        let strings = self.vm.services().localization.clone();
        let doc_views = self.doc_views.clone();
        let cx = ViewCx {
            l10n: l10n::Strings::new(strings.as_ref()),
            palette,
            documents: &doc_views,
        };

        egui::Panel::top("menu_bar").show(ui, |ui| self.menu_bar(ui, &cx));
        if self.vm.statusbar_visible {
            egui::Panel::bottom("status_bar").show(ui, |ui| self.status_bar(ui, &cx));
        }
        egui::Panel::left("side_nav")
            .resizable(false)
            .exact_size(if self.vm.sidebar_open { 240.0 } else { 48.0 })
            .frame(egui::Frame::new().fill(palette.pane).inner_margin(8))
            .show(ui, |ui| self.side_nav(ui, &cx));
        let mut out = ViewerOutput::default();
        egui::CentralPanel::default().show(ui, |ui| {
            let mut viewer = Viewer {
                tabs: &mut self.vm.tabs,
                cx,
                out: ViewerOutput::default(),
            };
            DockArea::new(&mut self.dock)
                .style(Style::from_egui(ui.style().as_ref()))
                .show_leaf_collapse_buttons(false)
                .show_leaf_close_all_buttons(false)
                .show_inside(ui, &mut viewer);
            out = viewer.out;
            if self.vm.tabs.is_empty() {
                ui.centered_and_justified(|ui| ui.label(cx.t("common.noDocuments")));
            }
        });
        self.floating_windows(&ctx, &cx, &mut out);
        self.dialogs(&ctx, &cx);
        self.toasts_overlay(&ctx, &cx);
        self.apply_viewer(out);
    }

    fn apply_viewer(&mut self, out: ViewerOutput) {
        for (tab, msg) in out.messages {
            self.send(tab, msg);
        }
        for tab in out.back {
            self.back(tab);
        }
        for tab in out.pop_out {
            self.pop_out(tab);
        }
        for tab in out.close {
            self.close_tab(tab, false);
        }
    }

    fn menu_node(&self, ui: &mut Ui, node: &super::plugins::MenuNode, run: &mut Vec<String>) {
        for child in &node.children {
            let m = &child.item;
            if m.is_separator {
                ui.separator();
            } else if !child.children.is_empty() {
                ui.menu_button(&m.title, |ui| self.menu_node(ui, child, run));
            } else {
                let mut b = egui::Button::new(&m.title);
                if let Some(s) = &m.shortcut {
                    b = b.shortcut_text(s);
                }
                let enabled = m
                    .command
                    .as_deref()
                    .is_some_and(|c| self.plugin_command_enabled(c));
                if ui.add_enabled(enabled, b).clicked() {
                    if let Some(c) = &m.command {
                        run.push(c.clone());
                    }
                    ui.close();
                }
            }
        }
    }

    /// Menu bar built from the plugin `MenuRegistry` (C# `MainWindow.BuildMenus`).
    fn menu_bar(&mut self, ui: &mut Ui, cx: &ViewCx<'_>) {
        let mut run_named = Vec::new();
        let mut run = Vec::new();
        let tree = self.plugin_menu();
        egui::MenuBar::new().ui(ui, |ui| {
            ui.label(RichText::new(cx.t("app.name")).strong());
            for node in &tree {
                ui.menu_button(&node.item.title, |ui| {
                    self.menu_node(ui, node, &mut run_named);
                });
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.command_search(ui, cx, &mut run);
                // C# `QuickActionsFlyout` (title bar) + module page flyouts.
                let quick = self.contributed(arcana_plugin_api::MenuLocation::QuickAccess, None);
                if !quick.is_empty()
                    && let Some(c) = Self::contribution_menu(
                        ui,
                        &format!("⚡ {}", cx.t("home.quickActions")),
                        &quick,
                    )
                {
                    run_named.push(c);
                }
                if let Some(module) = self
                    .focused_route()
                    .as_ref()
                    .and_then(super::plugins::module_of)
                {
                    let items = self.contributed(
                        arcana_plugin_api::MenuLocation::ModuleQuickAccess,
                        Some(module),
                    );
                    if !items.is_empty()
                        && let Some(c) =
                            Self::contribution_menu(ui, &format!("▾ {}", cx.t("ui.module")), &items)
                    {
                        run_named.push(c);
                    }
                }
            });
        });
        for name in run_named {
            self.run_plugin_command(&name);
        }
        for cmd in run {
            self.execute(cmd);
        }
    }

    fn command_search(&mut self, ui: &mut Ui, cx: &ViewCx<'_>, run: &mut Vec<CommandId>) {
        let r = ui.add(
            egui::TextEdit::singleline(&mut self.search)
                .hint_text(cx.t("search.placeholder"))
                .desired_width(300.0)
                .id_salt("command_search"),
        );
        if self.vm.focus_search {
            r.request_focus();
            self.vm.focus_search = false;
        }
        let hits = CommandRegistry::search(&self.search, |c| cx.t(c.label_key));
        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            if let Some(first) = hits.first() {
                run.push(*first);
            }
            self.search.clear();
        }
        if !hits.is_empty() && r.has_focus() {
            egui::Area::new(egui::Id::new("command_hits"))
                .fixed_pos(r.rect.left_bottom())
                .order(egui::Order::Foreground)
                .show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        for id in hits.iter().take(8) {
                            if ui
                                .button(cx.t(CommandRegistry::get(*id).label_key))
                                .clicked()
                            {
                                run.push(*id);
                            }
                        }
                    });
                });
        }
    }

    fn nav_item(
        &mut self,
        ui: &mut Ui,
        cx: &ViewCx<'_>,
        row: &(&str, &str, &str, Option<CommandId>),
        active: &str,
    ) {
        let (section, icon, key, cmd) = *row;
        let Some(cmd) = cmd else {
            if icon.is_empty() {
                ui.add_space(8.0);
                if self.vm.sidebar_open {
                    ui.label(RichText::new(cx.t(key)).strong());
                }
            } else {
                let text = if self.vm.sidebar_open {
                    format!("{icon}  {}", cx.t(key))
                } else {
                    icon.to_owned()
                };
                ui.add_enabled(false, egui::Button::new(text).frame(false))
                    .on_disabled_hover_text(cx.t("common.developing"));
            }
            return;
        };
        let text = if self.vm.sidebar_open {
            format!("{icon}  {}", cx.t(key))
        } else {
            icon.to_owned()
        };
        let selected = section == active;
        let r = ui.add_sized(
            [ui.available_width(), 32.0],
            egui::Button::selectable(selected, RichText::new(text).size(15.0))
                .frame_when_inactive(false),
        );
        if r.clicked() {
            self.execute(cmd);
        }
    }

    fn contributed_nav_item(&mut self, ui: &mut Ui, item: &super::plugins::Contribution) {
        let icon = super::plugins::icon_glyph(item.icon.as_deref());
        let text = if self.vm.sidebar_open {
            format!("{icon}  {}", item.title)
        } else {
            icon.to_owned()
        };
        let r = ui
            .add_sized(
                [ui.available_width(), 32.0],
                egui::Button::selectable(false, RichText::new(text).size(15.0))
                    .frame_when_inactive(false),
            )
            .on_hover_text(&item.title);
        if r.clicked()
            && let Some(c) = &item.command
        {
            self.run_plugin_command(c);
        }
    }

    /// A drop-down of contributed items; returns the command picked.
    fn contribution_menu(
        ui: &mut Ui,
        label: &str,
        items: &[super::plugins::Contribution],
    ) -> Option<String> {
        let mut picked = None;
        ui.menu_button(label, |ui| {
            for item in items {
                if item.separator_before {
                    ui.separator();
                }
                let icon = super::plugins::icon_glyph(item.icon.as_deref());
                if ui
                    .add_enabled(
                        item.command.is_some(),
                        egui::Button::new(format!("{icon}  {}", item.title)),
                    )
                    .clicked()
                {
                    picked.clone_from(&item.command);
                    ui.close();
                }
            }
        });
        picked
    }

    fn side_nav(&mut self, ui: &mut Ui, cx: &ViewCx<'_>) {
        let active_route = self.focused_route();
        let active_owned = active_route
            .as_ref()
            .map_or_else(String::new, |r| r.nav_section().to_owned());
        let active = active_owned.as_str();
        ui.with_layout(Layout::top_down(Align::Min), |ui| {
            ui.horizontal(|ui| {
                let back_enabled = self.is_enabled(CommandId::Back);
                if ui
                    .add_enabled(back_enabled, egui::Button::new("←").frame(false))
                    .clicked()
                {
                    self.execute(CommandId::Back);
                }
            });
            let tip = if self.vm.sidebar_open {
                "tooltip.closeNavigation"
            } else {
                "tooltip.openNavigation"
            };
            if ui
                .add(egui::Button::new("☰").frame(false))
                .on_hover_text(cx.t(tip))
                .clicked()
            {
                self.execute(CommandId::ToggleSidebar);
            }
            ui.add_space(8.0);
            let existing: Vec<&str> = NAV_TOP
                .iter()
                .chain(NAV_BOTTOM)
                .map(|r| r.0)
                .filter(|s| !s.is_empty())
                .collect();
            let tree = super::plugins::function_tree(
                &self
                    .vm
                    .services()
                    .plugins
                    .host
                    .services
                    .menus
                    .all_menu_items(),
                &existing,
            );
            for row in NAV_TOP {
                if row.2 == "nav.header.reports" && !tree.is_empty() {
                    // C# `BuildFunctionTree`: separator + contributed items before Reports.
                    ui.separator();
                    for item in &tree {
                        self.contributed_nav_item(ui, item);
                    }
                }
                self.nav_item(ui, cx, row, active);
            }
            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                for row in NAV_BOTTOM.iter().rev() {
                    self.nav_item(ui, cx, row, active);
                }
            });
        });
    }

    fn status_bar(&mut self, ui: &mut Ui, cx: &ViewCx<'_>) {
        let mut dismiss_font = false;
        ui.horizontal(|ui| {
            let busy = self.vm.executor().in_flight() > 0;
            ui.label(if busy {
                cx.t("status.syncing")
            } else {
                cx.t("status.ready")
            });
            for text in self.vm.status_items.values() {
                ui.separator();
                ui.label(text);
            }
            if self.font_warning {
                ui.separator();
                ui.colored_label(
                    Color32::from_rgb(230, 140, 0),
                    format!("⚠ {}", cx.t("status.noCjkFont")),
                );
                if ui.small_button("✕").clicked() {
                    dismiss_font = true;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(chrono::Local::now().format("%Y/%m/%d %H:%M:%S").to_string());
                let status = crate::shell_vm::sync_status(self.vm.services().sync.as_deref());
                let mut text = format!("{} {}", status.icon, cx.t(status.key));
                if status.pending > 0 {
                    text.push_str(" · ");
                    text.push_str(&cx.tw("status.syncPending", &[status.pending.to_string()]));
                }
                if status.conflicts > 0 {
                    text.push_str(" · ");
                    let n = status.conflicts.to_string();
                    text.push_str(&cx.tw("status.syncConflicts", &[n]));
                }
                let details = crate::shell_vm::sync_details(
                    self.vm.services().sync.as_deref(),
                    &cx.t("status.syncConflictHint"),
                );
                let label = ui.label(text);
                if !details.is_empty() {
                    label.on_hover_text(details);
                }
                let online = self.vm.services().network.is_online();
                let (icon, key) = if online {
                    ("📶", "status.online")
                } else {
                    ("⚠", "status.offline")
                };
                ui.label(format!("{icon} {}", cx.t(key)));
            });
        });
        if dismiss_font {
            self.font_warning = false;
        }
    }

    fn floating_windows(&mut self, ctx: &egui::Context, cx: &ViewCx<'_>, out: &mut ViewerOutput) {
        let mut dock_back = Vec::new();
        for tab_id in self.vm.floating.clone() {
            let Some(tab) = self.vm.tabs.get_mut(&tab_id) else {
                continue;
            };
            let title = tab.page.title(cx);
            let vid = ViewportId::from_hash_of(("floating", tab_id.0));
            let builder = ViewportBuilder::default()
                .with_title(format!("{title} — Arcana"))
                .with_inner_size([960.0, 720.0]);
            let mut closed = false;
            ctx.show_viewport_immediate(vid, builder, |ui, _class| {
                egui::Panel::top(egui::Id::new(("float_bar", tab_id.0))).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&title).strong());
                        if ui
                            .button(cx.t("common.dockBack"))
                            .on_hover_text(cx.t("common.dockBackTooltip"))
                            .clicked()
                        {
                            dock_back.push(tab_id);
                        }
                    });
                });
                egui::CentralPanel::default().show(ui, |ui| tab_ui(ui, tab, cx, out));
                if ui.ctx().input(|i| i.viewport().close_requested()) {
                    closed = true;
                }
            });
            if closed {
                dock_back.push(tab_id);
            }
        }
        for t in dock_back {
            self.dock_back(t);
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context, cx: &ViewCx<'_>) {
        let Some(d) = self.vm.dialog.clone() else {
            return;
        };
        let (title, body, ok) = dialog_text(&d, cx);
        let cancel = (!matches!(d, Dialog::About)).then(|| cx.t("common.cancel"));
        let mut answer = None;
        egui::Modal::new(egui::Id::new("shell_dialog")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.heading(title);
            ui.label(body);
            ui.add_space(8.0);
            answer = ui.horizontal(|ui| dialog_buttons(ui, ok, cancel)).inner;
        });
        if let Some(a) = answer {
            self.answer_dialog(a);
        }
    }

    fn toasts_overlay(&self, ctx: &egui::Context, cx: &ViewCx<'_>) {
        if self.vm.toasts.is_empty() {
            return;
        }
        egui::Area::new(egui::Id::new("toasts"))
            .anchor(egui::Align2::RIGHT_BOTTOM, [-16.0, -40.0])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                for t in &self.vm.toasts {
                    toast(ui, &t.notice, cx);
                    ui.add_space(4.0);
                }
            });
    }
}

/// Heading, body and confirm-button label of a shell dialog.
fn dialog_text(d: &Dialog, cx: &ViewCx<'_>) -> (String, String, String) {
    match d {
        Dialog::Delete { label, .. } => (
            cx.t("common.delete"),
            cx.tw("ui.confirmDelete", std::slice::from_ref(label)),
            cx.t("common.delete"),
        ),
        Dialog::Discard { .. } | Dialog::CloseDirty { .. } => (
            cx.t("common.discardChanges"),
            cx.t("common.discardChangesMessage"),
            cx.t("common.discardChanges"),
        ),
        Dialog::PluginConfirm { title, message, .. } => {
            (title.clone(), message.clone(), cx.t("common.ok"))
        }
        Dialog::About => about_text(cx),
    }
}

fn about_text(cx: &ViewCx<'_>) -> (String, String, String) {
    let version = env!("CARGO_PKG_VERSION").to_owned();
    (
        cx.t("menu.help.about"),
        cx.tw("app.about.content", &[version]),
        cx.t("common.ok"),
    )
}

/// OK (and optional Cancel) buttons; returns the answer if one was clicked.
fn dialog_buttons(ui: &mut egui::Ui, ok: String, cancel: Option<String>) -> Option<bool> {
    if ui.button(ok).clicked() {
        return Some(true);
    }
    cancel
        .is_some_and(|c| ui.button(c).clicked())
        .then_some(false)
}

fn toast_color(level: NoticeLevel, cx: &ViewCx<'_>) -> Color32 {
    match level {
        NoticeLevel::Info => cx.palette.info,
        NoticeLevel::Success => cx.palette.success,
        NoticeLevel::Warning => Color32::from_rgb(230, 140, 0),
        NoticeLevel::Error => Color32::from_rgb(196, 43, 28),
    }
}

fn toast(ui: &mut egui::Ui, notice: &crate::effect::Notice, cx: &ViewCx<'_>) {
    egui::Frame::new()
        .fill(toast_color(notice.level, cx))
        .corner_radius(6)
        .inner_margin(10)
        .show(ui, |ui| {
            ui.label(RichText::new(cx.l10n.text(&notice.text)).color(Color32::WHITE));
        });
}
