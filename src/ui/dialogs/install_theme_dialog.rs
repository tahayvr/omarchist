//! Installing a community theme from a git URL, and updating the installed
//! ones, through Omarchy's own `omarchy-theme-install` and
//! `omarchy-theme-update`. Both run off the UI thread; the Themes page is
//! refreshed when they end.
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::*;
use gpui_component::{
    Sizable, WindowExt,
    button::{Button, ButtonVariants},
    h_flex,
    input::{Input, InputState},
    v_flex,
};

use crate::system::themes::community;
use crate::ui::app_events::{AppEvent, emit};
use crate::ui::focus;
use crate::ui::notify;

/// One install or update at a time: both clone into the same folder and
/// end by refreshing the same grid.
static BUSY: AtomicBool = AtomicBool::new(false);

/// Whether an install or an update is running.
pub fn is_busy() -> bool {
    BUSY.load(Ordering::SeqCst)
}

pub struct InstallThemeDialog {
    url: Entity<InputState>,
    body_focus: FocusHandle,
}

impl InstallThemeDialog {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            url: cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("https://github.com/owner/omarchy-name-theme.git")
            }),
            body_focus: cx.focus_handle(),
        }
    }

    /// Checks the address, and only then closes the dialog and installs:
    /// a refusal is an error toast with the dialog left open.
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.url.read(cx).value().trim().to_string();
        let checked = community::theme_name_from_url(&url).and_then(|name| {
            let themes = crate::system::omarchy_paths::user_themes_dir()
                .ok_or(crate::error::Error::UnknownDirectory("themes"))?;
            community::check_install_target(&themes, &name)?;
            Ok(name)
        });
        let name = match checked {
            Ok(name) => name,
            Err(e) => {
                notify::error(window, format!("Could not install the theme: {e}"), cx);
                return;
            }
        };
        if is_busy() {
            notify::warning(window, "A theme is already being installed or updated", cx);
            return;
        }
        window.close_dialog(cx);
        install_theme(url, name, window, cx);
    }
}

impl Render for InstallThemeDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        focus::dialog_body(
            "install-theme-dialog",
            &self.body_focus,
            move |window, cx| {
                view.update(cx, |this, cx| this.submit(window, cx));
            },
        )
        .child(
            v_flex()
                .gap_4()
                .child(
                    v_flex()
                        .gap_1p5()
                        .child(div().text_sm().child("Git repository"))
                        .child(Input::new(&self.url).id("install-theme-url").small()),
                )
                .child(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("install-theme-cancel")
                                .outline()
                                .small()
                                .label("Cancel")
                                .cursor_pointer()
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("install-theme-submit")
                                .primary()
                                .small()
                                .label("Install")
                                .cursor_pointer()
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.submit(window, cx)),
                                ),
                        ),
                ),
        )
    }
}

pub fn open_install_theme_dialog(window: &mut Window, cx: &mut App) -> Entity<InstallThemeDialog> {
    let dialog = cx.new(|cx| InstallThemeDialog::new(window, cx));
    let view = dialog.clone();
    let url = dialog.read(cx).url.clone();
    window.open_dialog(cx, move |d, window, _| {
        d.title("Install a theme")
            .w(focus::dialog_width(520., window))
            .overlay(true)
            .keyboard(true)
            .close_button(true)
            .overlay_closable(true)
            .child(view.clone())
    });
    url.update(cx, |input, cx| input.focus(window, cx));
    dialog
}

/// Runs `omarchy-theme-install` (which also applies the theme) and says how
/// it went.
fn install_theme(url: String, name: String, window: &mut Window, cx: &mut App) {
    BUSY.store(true, Ordering::SeqCst);
    notify::info(window, format!("Installing '{name}'…"), cx);
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        let result = cx
            .background_spawn(async move { community::install(&url) })
            .await;
        BUSY.store(false, Ordering::SeqCst);
        handle
            .update(cx, |_, window, cx| {
                match result {
                    Ok(name) => notify::success(window, format!("Installed '{name}'"), cx),
                    Err(e) => {
                        notify::error(window, format!("Could not install the theme: {e}"), cx)
                    }
                }
                emit(cx, AppEvent::RefreshThemes);
            })
            .ok();
    })
    .detach();
}

/// Pulls every installed community theme with `omarchy-theme-update`.
pub fn update_themes(window: &mut Window, cx: &mut App) {
    let count = community::git_themes().len();
    if count == 0 {
        notify::info(window, "No installed themes to update", cx);
        return;
    }
    if is_busy() {
        notify::warning(window, "A theme is already being installed or updated", cx);
        return;
    }
    BUSY.store(true, Ordering::SeqCst);
    notify::info(
        window,
        if count == 1 {
            "Updating 1 theme…".to_string()
        } else {
            format!("Updating {count} themes…")
        },
        cx,
    );
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        let result = cx
            .background_spawn(async move { community::update_all() })
            .await;
        BUSY.store(false, Ordering::SeqCst);
        handle
            .update(cx, |_, window, cx| {
                match result {
                    Ok(()) => notify::success(window, "Updated the installed themes", cx),
                    Err(e) => {
                        notify::error(window, format!("Could not update the themes: {e}"), cx)
                    }
                }
                emit(cx, AppEvent::RefreshThemes);
            })
            .ok();
    })
    .detach();
}
