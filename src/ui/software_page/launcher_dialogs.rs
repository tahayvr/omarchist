//! Native GPUI dialogs for creating and removing Omarchy Web Apps and TUI
//! desktop launchers (`omarchy-webapp-install`, `omarchy-webapp-remove`,
//! `omarchy-tui-install`, `omarchy-tui-remove`).
use std::process::{Command, Stdio};
use std::rc::Rc;

use gpui::*;
use gpui_component::{
    ActiveTheme, Sizable as _, WindowExt,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputState},
    menu::{DropdownMenu, PopupMenuItem},
    v_flex,
};

use crate::system::apps::invalidate_apps_cache;
use crate::system::software_catalog::clean_error_output;
use crate::ui::focus;
use crate::ui::notify;

const DEFAULT_TUI_ICON: &str = "utilities-terminal";

/// Window placement style passed as the 3rd argument to `omarchy-tui-install`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TuiWindowStyle {
    Floating,
    Tiled,
}

impl TuiWindowStyle {
    pub fn label(self) -> &'static str {
        match self {
            Self::Floating => "Floating",
            Self::Tiled => "Tiled",
        }
    }

    pub fn cli_arg(self) -> &'static str {
        match self {
            Self::Floating => "float",
            Self::Tiled => "tile",
        }
    }
}

/// Validates a launcher `.desktop` stem the same way Omarchy's installers do.
pub fn validate_launcher_name(raw: &str, kind: &str) -> std::result::Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!("Give the {kind} a name first"));
    }
    if trimmed.contains('/') || trimmed == "." || trimmed == ".." {
        return Err(format!(
            "The {kind} name cannot contain '/' or be '.' or '..'"
        ));
    }
    Ok(trimmed.to_string())
}

/// Normalizes and validates an HTTP(S) web app URL, matching `omarchy-webapp-install`.
pub fn validate_webapp_url(raw: &str) -> std::result::Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Enter a URL for the web app".to_string());
    }
    if trimmed.chars().any(char::is_whitespace) {
        return Err("The web app URL must not contain spaces".to_string());
    }
    let has_scheme = trimmed
        .split_once(':')
        .is_some_and(|(scheme, _)| {
            let mut chars = scheme.chars();
            chars.next().is_some_and(|c| c.is_ascii_alphabetic())
                && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
        });
    let normalized = if has_scheme {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };
    let lower = normalized.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
        .ok_or_else(|| "The web app URL must start with http:// or https://".to_string())?;
    if rest.is_empty() || rest.starts_with('/') {
        return Err("Enter a valid host in the web app URL".to_string());
    }
    Ok(normalized)
}

/// Runs a non-interactive launcher helper (`omarchy-webapp-*` / `omarchy-tui-*`)
/// and extracts any stderr/stdout failure detail on non-zero exit. Blocking.
pub fn run_launcher_command(program: &str, args: &[&str]) -> std::result::Result<(), String> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Failed to run {program}: {e}"))?;
    invalidate_apps_cache();
    if output.status.success() {
        return Ok(());
    }
    let detail = clean_error_output(&output.stderr)
        .or_else(|| clean_error_output(&output.stdout))
        .unwrap_or_else(|| match output.status.code() {
            Some(code) => format!("{program} exited with code {code}"),
            None => format!("{program} was interrupted"),
        });
    Err(detail)
}

fn field_label(label: &'static str, cx: &App) -> Div {
    div()
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(cx.theme().muted_foreground)
        .child(label)
}

struct NewWebAppDialog {
    body_focus: FocusHandle,
    name_input: Entity<InputState>,
    url_input: Entity<InputState>,
    icon_input: Entity<InputState>,
    on_submit: Rc<dyn Fn(String, String, String, &mut Window, &mut App)>,
}

impl NewWebAppDialog {
    fn new(
        on_submit: impl Fn(String, String, String, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name_input = cx.new(|cx| InputState::new(window, cx).placeholder("Linear"));
        let url_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("https://linear.app"));
        let icon_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Leave empty to fetch the site's icon")
        });
        Self {
            body_focus: cx.focus_handle(),
            name_input,
            url_input,
            icon_input,
            on_submit: Rc::new(on_submit),
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = match validate_launcher_name(&self.name_input.read(cx).value(), "web app") {
            Ok(name) => name,
            Err(msg) => {
                notify::error(window, msg, cx);
                return;
            }
        };
        let url = match validate_webapp_url(&self.url_input.read(cx).value()) {
            Ok(url) => url,
            Err(msg) => {
                notify::error(window, msg, cx);
                return;
            }
        };
        let icon = self.icon_input.read(cx).value().trim().to_string();
        let cb = self.on_submit.clone();
        window.close_dialog(cx);
        cb(name, url, icon, window, cx);
    }
}

impl Render for NewWebAppDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let border = cx.theme().border;
        let view = cx.entity();
        focus::dialog_body("new-webapp-dialog", &self.body_focus, move |window, cx| {
            view.update(cx, |this, cx| this.submit(window, cx));
        })
        .child(
            v_flex()
                .gap_3()
                .child(
                    v_flex()
                        .gap_1()
                        .child(field_label("Name", cx))
                        .child(Input::new(&self.name_input).id("webapp-name-input").small()),
                )
                .child(
                    v_flex()
                        .gap_1()
                        .child(field_label("URL", cx))
                        .child(Input::new(&self.url_input).id("webapp-url-input").small()),
                )
                .child(
                    v_flex()
                        .gap_1()
                        .child(field_label("Icon URL or file path (optional)", cx))
                        .child(Input::new(&self.icon_input).id("webapp-icon-input").small()),
                )
                .child(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .pt_2()
                        .border_t_1()
                        .border_color(border)
                        .child(
                            Button::new("webapp-cancel")
                                .outline()
                                .label("Cancel")
                                .cursor_pointer()
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("webapp-submit")
                                .primary()
                                .label("Create web app")
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.submit(window, cx);
                                })),
                        ),
                ),
        )
    }
}

/// Opens the native GPUI "New web app" dialog.
pub fn open_new_webapp_dialog(
    on_done: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let on_done = Rc::new(on_done);
    let dialog = cx.new(|cx| {
        let on_done = on_done.clone();
        NewWebAppDialog::new(
            move |name, url, icon, window, cx| {
                notify::info(window, format!("Creating web app '{name}'…"), cx);
                let on_done = on_done.clone();
                window
                    .spawn(cx, async move |cx| {
                        let run_name = name.clone();
                        let result = cx
                            .background_executor()
                            .spawn(async move {
                                run_launcher_command(
                                    "omarchy-webapp-install",
                                    &[&run_name, &url, &icon],
                                )
                            })
                            .await;
                        cx.update(|window, cx| {
                            on_done(window, cx);
                            match result {
                                Ok(()) => notify::success(
                                    window,
                                    format!("Created web app '{name}'"),
                                    cx,
                                ),
                                Err(err) => notify::error(
                                    window,
                                    format!("Could not create web app '{name}': {err}"),
                                    cx,
                                ),
                            }
                        })
                        .ok();
                    })
                    .detach();
            },
            window,
            cx,
        )
    });
    let body_focus = dialog.read(cx).body_focus.clone();
    let view = dialog.clone();
    window.open_dialog(cx, move |d, window, _| {
        d.title("New web app")
            .w(focus::dialog_width(480., window))
            .overlay(true)
            .keyboard(true)
            .close_button(true)
            .overlay_closable(false)
            .child(view.clone())
    });
    focus::focus_first_in(&body_focus, window, cx);
}

struct NewTuiAppDialog {
    body_focus: FocusHandle,
    name_input: Entity<InputState>,
    command_input: Entity<InputState>,
    window_style: TuiWindowStyle,
    icon_input: Entity<InputState>,
    on_submit: Rc<dyn Fn(String, String, TuiWindowStyle, String, &mut Window, &mut App)>,
}

impl NewTuiAppDialog {
    fn new(
        on_submit: impl Fn(String, String, TuiWindowStyle, String, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name_input = cx.new(|cx| InputState::new(window, cx).placeholder("LazyDocker"));
        let command_input = cx.new(|cx| InputState::new(window, cx).placeholder("lazydocker"));
        let icon_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(DEFAULT_TUI_ICON));
        Self {
            body_focus: cx.focus_handle(),
            name_input,
            command_input,
            window_style: TuiWindowStyle::Floating,
            icon_input,
            on_submit: Rc::new(on_submit),
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = match validate_launcher_name(&self.name_input.read(cx).value(), "TUI app") {
            Ok(name) => name,
            Err(msg) => {
                notify::error(window, msg, cx);
                return;
            }
        };
        let command = self.command_input.read(cx).value().trim().to_string();
        if command.is_empty() {
            notify::error(window, "Enter the command to run", cx);
            return;
        }
        let raw_icon = self.icon_input.read(cx).value().trim().to_string();
        let icon = if raw_icon.is_empty() {
            DEFAULT_TUI_ICON.to_string()
        } else {
            raw_icon
        };
        let style = self.window_style;
        let cb = self.on_submit.clone();
        window.close_dialog(cx);
        cb(name, command, style, icon, window, cx);
    }
}

impl Render for NewTuiAppDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let border = cx.theme().border;
        let view = cx.entity();
        let style_view = cx.entity();
        let current_style = self.window_style;

        focus::dialog_body("new-tui-dialog", &self.body_focus, move |window, cx| {
            view.update(cx, |this, cx| this.submit(window, cx));
        })
        .child(
            v_flex()
                .gap_3()
                .child(
                    v_flex()
                        .gap_1()
                        .child(field_label("Name", cx))
                        .child(Input::new(&self.name_input).id("tui-name-input").small()),
                )
                .child(
                    v_flex()
                        .gap_1()
                        .child(field_label("Command", cx))
                        .child(
                            Input::new(&self.command_input)
                                .id("tui-command-input")
                                .small(),
                        ),
                )
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .gap_3()
                        .flex_wrap()
                        .child(div().text_sm().child("Window style"))
                        .child(
                            Button::new("tui-window-style")
                                .small()
                                .outline()
                                .dropdown_caret(true)
                                .label(current_style.label())
                                .cursor_pointer()
                                .dropdown_menu(move |menu, _, _| {
                                    [TuiWindowStyle::Floating, TuiWindowStyle::Tiled]
                                        .into_iter()
                                        .fold(menu, |menu, style| {
                                            let view = style_view.clone();
                                            menu.item(
                                                PopupMenuItem::new(style.label())
                                                    .checked(current_style == style)
                                                    .on_click(move |_, _, cx| {
                                                        view.update(cx, |this, cx| {
                                                            this.window_style = style;
                                                            cx.notify();
                                                        });
                                                    }),
                                            )
                                        })
                                }),
                        ),
                )
                .child(
                    v_flex()
                        .gap_1()
                        .child(field_label("Icon URL or icon name (optional)", cx))
                        .child(Input::new(&self.icon_input).id("tui-icon-input").small()),
                )
                .child(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .pt_2()
                        .border_t_1()
                        .border_color(border)
                        .child(
                            Button::new("tui-cancel")
                                .outline()
                                .label("Cancel")
                                .cursor_pointer()
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("tui-submit")
                                .primary()
                                .label("Create TUI app")
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.submit(window, cx);
                                })),
                        ),
                ),
        )
    }
}

/// Opens the native GPUI "New TUI app" dialog.
pub fn open_new_tui_dialog(
    on_done: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let on_done = Rc::new(on_done);
    let dialog = cx.new(|cx| {
        let on_done = on_done.clone();
        NewTuiAppDialog::new(
            move |name, command, style, icon, window, cx| {
                notify::info(window, format!("Creating TUI app '{name}'…"), cx);
                let on_done = on_done.clone();
                window
                    .spawn(cx, async move |cx| {
                        let run_name = name.clone();
                        let result = cx
                            .background_executor()
                            .spawn(async move {
                                run_launcher_command(
                                    "omarchy-tui-install",
                                    &[&run_name, &command, style.cli_arg(), &icon],
                                )
                            })
                            .await;
                        cx.update(|window, cx| {
                            on_done(window, cx);
                            match result {
                                Ok(()) => notify::success(
                                    window,
                                    format!("Created TUI app '{name}'"),
                                    cx,
                                ),
                                Err(err) => notify::error(
                                    window,
                                    format!("Could not create TUI app '{name}': {err}"),
                                    cx,
                                ),
                            }
                        })
                        .ok();
                    })
                    .detach();
            },
            window,
            cx,
        )
    });
    let body_focus = dialog.read(cx).body_focus.clone();
    let view = dialog.clone();
    window.open_dialog(cx, move |d, window, _| {
        d.title("New TUI app")
            .w(focus::dialog_width(480., window))
            .overlay(true)
            .keyboard(true)
            .close_button(true)
            .overlay_closable(false)
            .child(view.clone())
    });
    focus::focus_first_in(&body_focus, window, cx);
}

#[cfg(test)]
mod tests {
    use super::{validate_launcher_name, validate_webapp_url};

    #[test]
    fn validates_launcher_names() {
        assert_eq!(
            validate_launcher_name("  Linear  ", "web app").unwrap(),
            "Linear"
        );
        assert!(validate_launcher_name("   ", "web app").is_err());
        assert!(validate_launcher_name("foo/bar", "web app").is_err());
        assert!(validate_launcher_name("..", "TUI app").is_err());
    }

    #[test]
    fn normalizes_and_validates_webapp_urls() {
        assert_eq!(
            validate_webapp_url("linear.app/team").unwrap(),
            "https://linear.app/team"
        );
        assert_eq!(
            validate_webapp_url("http://localhost:3000").unwrap(),
            "http://localhost:3000"
        );
        assert!(validate_webapp_url("").is_err());
        assert!(validate_webapp_url("https://bad url.com").is_err());
        assert!(validate_webapp_url("javascript:alert(1)").is_err());
        assert!(validate_webapp_url("file:///etc/passwd").is_err());
    }
}
