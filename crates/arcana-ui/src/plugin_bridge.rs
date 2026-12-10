//! Translates what plugins queued (navigation, shell commands, window requests) into
//! [`ShellAction`]s. This is the decision logic; the shell view only applies the actions.

use arcana_infra::plugin_runtime::PluginRuntime;
use arcana_plugin_api::{MessageLevel, WindowRequest, WindowService as _};

use crate::commands::{CommandId, CommandRegistry};
use crate::effect::{Notice, NoticeLevel, Text};
use crate::nav::{NavRequest, PluginNavRequest as PluginNav, Route};
use crate::plugin_document::PluginDocuments;

/// One thing the shell must do in response to a plugin request.
#[derive(Debug)]
pub enum ShellAction {
    Navigate(NavRequest),
    Notify(Notice),
    Back,
    Close,
    Execute(CommandId),
    Confirm(ConfirmRequest),
    Status { id: String, text: Option<String> },
}

/// A plugin's yes/no question for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmRequest {
    pub title: String,
    pub message: String,
    /// Command executed with `true`/`false` when the user answers.
    pub reply_command: Option<String>,
}

type Param = Option<Box<dyn std::any::Any + Send>>;

/// Resolve a plugin route id (plus its parameter) to a shell route: a registered plugin
/// document first, then the shell's own routes.
#[must_use]
pub fn route_for(
    route_id: &str,
    parameter: Option<&Box<dyn std::any::Any + Send>>,
    documents: &PluginDocuments,
) -> Option<Route> {
    if let Some(factory) = documents.find(route_id) {
        return Some(Route::PluginDocument {
            route_id: route_id.to_owned(),
            arg: factory.encode_arg(parameter.map(AsRef::as_ref)),
        });
    }
    Route::from_id(route_id)
}

fn developing() -> ShellAction {
    ShellAction::Notify(Notice::new(
        NoticeLevel::Info,
        Text::Key("common.developing"),
    ))
}

fn open(route_id: &str, parameter: &Param, documents: &PluginDocuments) -> ShellAction {
    route_for(route_id, parameter.as_ref(), documents).map_or_else(developing, |r| {
        ShellAction::Navigate(NavRequest::new_tab(r))
    })
}

fn within_tab(
    route_id: &str,
    parameter: &Param,
    documents: &PluginDocuments,
) -> Option<ShellAction> {
    route_for(route_id, parameter.as_ref(), documents)
        .map(|r| ShellAction::Navigate(NavRequest::within_tab(r)))
}

/// The action for one plugin navigation request (`None` = nothing to do).
#[must_use]
pub fn nav_action(req: PluginNav, documents: &PluginDocuments) -> Option<ShellAction> {
    match req {
        PluginNav::Open {
            route_id,
            parameter,
        } => Some(open(&route_id, &parameter, documents)),
        PluginNav::WithinTab {
            route_id,
            parameter,
        } => within_tab(&route_id, &parameter, documents),
        PluginNav::Back => Some(ShellAction::Back),
        PluginNav::Forward => None,
        PluginNav::Close => Some(ShellAction::Close),
    }
}

fn notice_level(level: MessageLevel) -> NoticeLevel {
    match level {
        MessageLevel::Info => NoticeLevel::Info,
        MessageLevel::Warning => NoticeLevel::Warning,
        MessageLevel::Error => NoticeLevel::Error,
    }
}

/// The action for one plugin window request.
#[must_use]
pub fn window_action(req: WindowRequest) -> ShellAction {
    match req {
        WindowRequest::Confirm {
            title,
            message,
            reply_command,
        } => ShellAction::Confirm(ConfirmRequest {
            title,
            message,
            reply_command,
        }),
        WindowRequest::StatusBar { id, text } => ShellAction::Status { id, text },
        WindowRequest::Message { level, message, .. } => {
            ShellAction::Notify(Notice::new(notice_level(level), Text::Raw(message)))
        }
    }
}

/// Drain every plugin queue, in order: navigation, shell commands, window requests.
pub fn drain(rt: &PluginRuntime, documents: &PluginDocuments) -> Vec<ShellAction> {
    let mut out: Vec<ShellAction> = rt
        .nav
        .drain()
        .into_iter()
        .filter_map(|r| nav_action(PluginNav::from(r), documents))
        .collect();
    out.extend(
        rt.take_shell_commands()
            .iter()
            .filter_map(|n| CommandRegistry::by_name(n))
            .map(ShellAction::Execute),
    );
    out.extend(rt.window.drain().into_iter().map(window_action));
    out
}

/// All plugin-contributed menu items currently registered.
#[must_use]
pub fn menu_items(rt: &PluginRuntime) -> Vec<arcana_plugin_api::MenuItemDefinition> {
    rt.host.services.menus.all_menu_items()
}

/// Revision of the plugin menu registry (changes when contributions change).
#[must_use]
pub fn menu_revision(rt: &PluginRuntime) -> u64 {
    rt.host.services.menus.revision()
}

/// Whether a plugin menu command is enabled. Shell commands not overridden by a plugin follow
/// `shell_enabled`, as do Undo/Redo/Save; plugin-only commands are enabled when registered.
#[must_use]
pub fn command_enabled(
    rt: &PluginRuntime,
    name: &str,
    shell_enabled: impl Fn(CommandId) -> bool,
) -> bool {
    let has = rt.host.services.commands.has_command(name);
    match CommandRegistry::by_name(name) {
        Some(cmd) if !has => shell_enabled(cmd),
        Some(cmd @ (CommandId::Undo | CommandId::Redo | CommandId::Save)) => shell_enabled(cmd),
        _ => has,
    }
}

/// What running a plugin menu command resolved to.
pub enum CommandOutcome {
    /// A plugin command ran (`Some` notice when it failed).
    Plugin(Option<Notice>),
    /// A built-in shell command the shell must execute.
    Shell(CommandId),
    /// Nothing handles it yet.
    Developing(Notice),
}

/// Run `name` through the plugin command service, or say which shell command it maps to.
#[must_use]
pub fn run_command(rt: &PluginRuntime, name: &str) -> CommandOutcome {
    let commands = &rt.host.services.commands;
    if commands.has_command(name) {
        CommandOutcome::Plugin(
            commands
                .execute(name, Vec::new())
                .err()
                .map(|e| Notice::error(e.to_user_message())),
        )
    } else if let Some(cmd) = CommandRegistry::by_name(name) {
        CommandOutcome::Shell(cmd)
    } else {
        CommandOutcome::Developing(Notice::new(
            NoticeLevel::Info,
            Text::Key("common.developing"),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plugin document factory that records the parameter it was handed.
    struct Note;
    impl crate::plugin_document::PluginDocumentFactory for Note {
        fn route_id(&self) -> &'static str {
            "NotePage"
        }
        fn encode_arg(&self, p: Option<&(dyn std::any::Any + Send)>) -> Option<String> {
            p.and_then(|p| p.downcast_ref::<String>()).cloned()
        }
        fn open(
            &self,
            _arg: Option<&str>,
        ) -> (
            Box<dyn crate::plugin_document::PluginDocument>,
            Vec<crate::effect::Effect<crate::plugin_document::DocTask>>,
        ) {
            unreachable!("not opened in these tests")
        }
    }

    fn docs() -> PluginDocuments {
        PluginDocuments::new(vec![std::sync::Arc::new(Note)])
    }

    #[test]
    fn registered_plugin_route_carries_its_encoded_arg() {
        let p: Box<dyn std::any::Any + Send> = Box::new("sample".to_owned());
        assert_eq!(
            route_for("NotePage", Some(&p), &docs()),
            Some(Route::PluginDocument {
                route_id: "NotePage".into(),
                arg: Some("sample".into()),
            })
        );
        assert_eq!(
            route_for("NotePage", None, &PluginDocuments::default()),
            None
        );
        assert_eq!(
            route_for("SettingsPage", None, &docs()),
            Some(Route::Settings)
        );
        assert_eq!(route_for("ProductCategoriesPage", None, &docs()), None);
    }

    #[test]
    fn unknown_route_notifies_and_forward_is_ignored() {
        let d = docs();
        let open = PluginNav::Open {
            route_id: "Nope".into(),
            parameter: None,
        };
        assert!(matches!(nav_action(open, &d), Some(ShellAction::Notify(_))));
        assert!(nav_action(PluginNav::Forward, &d).is_none());
        let within = PluginNav::WithinTab {
            route_id: "Nope".into(),
            parameter: None,
        };
        assert!(nav_action(within, &d).is_none());
    }

    #[test]
    fn window_requests_map_to_actions() {
        let s = window_action(WindowRequest::StatusBar {
            id: "x".into(),
            text: None,
        });
        assert!(matches!(s, ShellAction::Status { text: None, .. }));
    }
}
