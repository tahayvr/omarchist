use crate::system::themes::theme_file_ops::{delete_theme, open_theme_folder};
use crate::system::themes::theme_management::{
    duplicate_theme, is_theme_name_taken, slugify_theme_name,
};
use crate::types::themes::{ThemeEntry, ThemeOrigin};
use crate::ui::app_events::{AppEvent, emit};
use crate::ui::app_view::ActivePage;
use crate::ui::color_utils::hex_to_hsla;
use crate::ui::dialogs::confirm_dialog::{ConfirmDialog, open_confirm_dialog};
use crate::ui::focus;
use crate::ui::notify;
use crate::ui::palette::Area;
use crate::ui::text::selectable;
use crate::ui::theme_apply::apply_theme;
use gpui::prelude::*;
use gpui::*;
use gpui_component::{
    ActiveTheme, Icon, IconName, Sizable, WindowExt,
    button::*,
    h_flex,
    input::{Input, InputEvent, InputState},
    menu::DropdownMenu,
    menu::PopupMenuItem,
    v_flex,
};
use std::path::PathBuf;

pub struct DuplicateThemeDialog {
    source_dir: String,
    name_input: Entity<InputState>,
    body_focus: FocusHandle,
    _subscription: Subscription,
}

impl DuplicateThemeDialog {
    fn new(
        source_dir: String,
        source_title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let default_name = format!("{source_title} copy");
        let name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Theme name")
                .default_value(default_name)
        });
        let subscription = cx.subscribe_in(
            &name_input,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.submit(window, cx);
                }
            },
        );
        Self {
            source_dir,
            name_input,
            body_focus: cx.focus_handle(),
            _subscription: subscription,
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw_name = self.name_input.read(cx).value().trim().to_string();
        if !raw_name.chars().any(|c| c.is_ascii_alphanumeric()) {
            notify::error(
                window,
                "Give the theme a name with at least one letter or digit",
                cx,
            );
            return;
        }
        let slug = slugify_theme_name(&raw_name);
        match is_theme_name_taken(&slug) {
            Ok(true) => {
                notify::error(window, format!("A theme named '{slug}' already exists"), cx);
                return;
            }
            Err(e) => {
                notify::error(window, format!("Could not duplicate the theme: {e}"), cx);
                return;
            }
            Ok(false) => {}
        }

        let source_dir = self.source_dir.clone();
        window.close_dialog(cx);
        let handle = window.window_handle();
        cx.spawn(async move |_this, cx| {
            let result = cx
                .background_spawn(async move { duplicate_theme(&source_dir, &raw_name) })
                .await;
            handle
                .update(cx, |_, window, cx| match result {
                    Ok(new_slug) => {
                        notify::success(window, format!("Created '{new_slug}'"), cx);
                        emit(cx, AppEvent::RefreshThemes);
                        emit(cx, AppEvent::Navigate(ActivePage::ThemeEdit(new_slug)));
                    }
                    Err(e) => {
                        notify::error(window, format!("Could not duplicate the theme: {e}"), cx);
                    }
                })
                .ok();
        })
        .detach();
    }
}

impl Render for DuplicateThemeDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        focus::dialog_body(
            "duplicate-theme-dialog",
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
                        .child(div().text_sm().child("New theme name"))
                        .child(
                            Input::new(&self.name_input)
                                .id("duplicate-theme-name")
                                .small()
                                .cleanable(true),
                        ),
                )
                .child(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("duplicate-theme-cancel")
                                .outline()
                                .small()
                                .label("Cancel")
                                .cursor_pointer()
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("duplicate-theme-submit")
                                .primary()
                                .small()
                                .label("Duplicate")
                                .cursor_pointer()
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.submit(window, cx)),
                                ),
                        ),
                ),
        )
    }
}

pub fn open_duplicate_theme_dialog(
    source_dir: String,
    source_title: String,
    window: &mut Window,
    cx: &mut App,
) -> Entity<DuplicateThemeDialog> {
    let title_heading = format!("Duplicate '{source_title}'");
    let dialog = cx.new(|cx| DuplicateThemeDialog::new(source_dir, source_title, window, cx));
    let view = dialog.clone();
    let input = dialog.read(cx).name_input.clone();
    window.open_dialog(cx, move |d, window, _| {
        d.title(title_heading.clone())
            .w(focus::dialog_width(480., window))
            .overlay(true)
            .keyboard(true)
            .close_button(true)
            .overlay_closable(true)
            .child(view.clone())
    });
    input.update(cx, |input, cx| input.focus(window, cx));
    let focus_input = input.clone();
    window.on_next_frame(move |window, cx| {
        focus_input.update(cx, |input, cx| input.focus(window, cx));
    });
    dialog
}

#[derive(IntoElement)]
pub struct ThemeCard {
    theme: ThemeEntry,
    image_height: Pixels,
    index: usize,
    is_focused: bool,
}

impl ThemeCard {
    pub fn new(theme: ThemeEntry, image_height: Pixels, index: usize) -> Self {
        Self {
            theme,
            image_height,
            index,
            is_focused: false,
        }
    }

    pub fn focused(mut self, focused: bool) -> Self {
        self.is_focused = focused;
        self
    }

    pub fn set_image_height(&mut self, height: Pixels) {
        self.image_height = height;
    }

    pub fn set_focused(&mut self, focused: bool) {
        self.is_focused = focused;
    }

    /// The folder name `omarchy-theme-set` takes.
    pub fn theme_dir(&self) -> String {
        self.theme.dir.clone()
    }

    /// Opens the Theme Designer for editable themes.
    pub fn edit(&self, cx: &mut App) {
        if self.theme.origin.is_editable() {
            emit(
                cx,
                AppEvent::Navigate(ActivePage::ThemeEdit(self.theme.dir.clone())),
            );
        }
    }

    pub fn open_folder(&self) {
        let is_system = matches!(self.theme.origin, ThemeOrigin::System);
        let _ = open_theme_folder(&self.theme.dir, is_system);
    }

    /// Asks before deleting; system themes cannot be deleted.
    pub fn confirm_delete(&self, window: &mut Window, cx: &mut App) {
        if self.theme.origin.is_deletable() {
            confirm_delete_theme(&self.theme, window, cx);
        }
    }
}

pub(crate) fn confirm_delete_theme(theme: &ThemeEntry, window: &mut Window, cx: &mut App) {
    let dir = theme.dir.clone();
    let title = theme.title.clone();
    let is_system = matches!(theme.origin, crate::types::themes::ThemeOrigin::System);
    let message = if theme.applied {
        format!(
            "\"{title}\" is the theme Omarchy is running. Deleting it removes all of its files \
             and leaves Omarchy on a theme that no longer exists until you apply another. This \
             cannot be undone."
        )
    } else {
        format!("Delete \"{title}\" and all of its files? This cannot be undone.")
    };
    open_confirm_dialog(
        ConfirmDialog {
            title: "Delete this theme?",
            message,
            confirm_label: "Delete",
            danger: true,
        },
        move |window, cx| {
            let handle = window.window_handle();
            let dir = dir.clone();
            let title = title.clone();
            cx.spawn(async move |cx| {
                // Removing a folder of wallpapers takes long enough to stall
                // a frame.
                let result = cx
                    .background_spawn(async move { delete_theme(&dir, is_system) })
                    .await;
                handle
                    .update(cx, |_, window, cx| match result {
                        Ok(()) => {
                            notify::success(window, format!("Deleted '{title}'"), cx);
                            emit(cx, AppEvent::RefreshThemes);
                        }
                        Err(e) => {
                            notify::error(window, format!("Could not delete '{title}': {e}"), cx)
                        }
                    })
                    .ok();
            })
            .detach();
        },
        window,
        cx,
    );
}

/// A small outlined label next to the title.
fn badge(text: &'static str, color: Hsla, radius: Pixels) -> Div {
    div()
        .px_1p5()
        .py_0p5()
        .rounded(radius)
        .border_1()
        .border_color(color.opacity(0.4))
        .text_xs()
        .text_color(color)
        .child(text)
}

fn color_palette_display(colors: &crate::types::themes::ThemeColors) -> Div {
    let all_colors = [
        (&colors.primary.background, "bg"),
        (&colors.terminal.black, "black"),
        (&colors.terminal.red, "red"),
        (&colors.terminal.green, "green"),
        (&colors.terminal.yellow, "yellow"),
        (&colors.terminal.blue, "blue"),
        (&colors.terminal.magenta, "magenta"),
        (&colors.terminal.cyan, "cyan"),
        (&colors.terminal.white, "white"),
        (&colors.primary.foreground, "fg"),
    ];

    let mut row = h_flex().gap_1().items_center().justify_center();
    for (hex, _name) in &all_colors {
        if let Some(color) = hex_to_hsla(hex) {
            row = row.child(div().w(px(16.)).h(px(120.)).bg(color));
        }
    }
    row
}

impl RenderOnce for ThemeCard {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let border_color = if self.is_focused {
            theme.ring
        } else {
            theme.border
        };
        let card_bg = if self.is_focused {
            theme.secondary
        } else {
            theme.background
        };

        v_flex()
            .w_full()
            .border_1()
            .border_color(border_color)
            .rounded(theme.radius)
            .bg(card_bg)
            .child(
                div()
                    .p_3()
                    .bg(theme.background)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(theme.foreground)
                                    .text_sm()
                                    .font_weight(FontWeight::BOLD)
                                    .child(selectable(
                                        ("theme-title", self.index),
                                        self.theme.title.clone(),
                                    )),
                            )
                            .when(self.theme.applied, |row| {
                                row.child(badge("Applied", theme.green, theme.radius))
                            })
                            .child(badge(
                                self.theme.origin.badge_text(),
                                // A theme made here wears the Themes colour;
                                // the others are simply labelled.
                                match self.theme.origin {
                                    ThemeOrigin::Omarchist => Area::Themes.accent(cx),
                                    _ => theme.muted_foreground,
                                },
                                theme.radius,
                            )),
                    )
                    .child({
                        let is_editable = self.theme.origin.is_editable();
                        let is_deletable = self.theme.origin.is_deletable();
                        let is_system = matches!(self.theme.origin, ThemeOrigin::System);
                        let theme_dir_clone = self.theme.dir.clone();
                        let theme_title_clone = self.theme.title.clone();
                        let theme_entry = self.theme.clone();
                        Button::new(("menu", self.index))
                            .icon(IconName::EllipsisVertical)
                            .xsmall()
                            .ghost()
                            .cursor_pointer()
                            .dropdown_menu(move |menu, _, _cx| {
                                let theme_dir_open = theme_dir_clone.clone();
                                let theme_dir_edit = theme_dir_clone.clone();
                                let theme_dir_dup = theme_dir_clone.clone();
                                let theme_title_dup = theme_title_clone.clone();
                                let theme_to_delete = theme_entry.clone();
                                menu.item(PopupMenuItem::new("Open Folder").on_click(
                                    move |_event, _window, _cx| {
                                        let _ = open_theme_folder(&theme_dir_open, is_system);
                                    },
                                ))
                                .when(is_editable, |this| {
                                    this.item(PopupMenuItem::new("Edit Theme").on_click(
                                        move |_event, _window, cx| {
                                            emit(
                                                cx,
                                                AppEvent::Navigate(ActivePage::ThemeEdit(
                                                    theme_dir_edit.clone(),
                                                )),
                                            );
                                        },
                                    ))
                                })
                                .item(PopupMenuItem::new("Duplicate…").on_click(
                                    move |_event, window, cx| {
                                        open_duplicate_theme_dialog(
                                            theme_dir_dup.clone(),
                                            theme_title_dup.clone(),
                                            window,
                                            cx,
                                        );
                                    },
                                ))
                                .when(is_deletable, |this| {
                                    this.separator().item(
                                        PopupMenuItem::new("Delete Theme").on_click(
                                            move |_event, window, cx| {
                                                confirm_delete_theme(&theme_to_delete, window, cx);
                                            },
                                        ),
                                    )
                                })
                            })
                    }),
            )
            .child(div().h(px(1.)).bg(theme.border))
            .child(
                // Image 16:9 aspect ratio
                div()
                    .w_full()
                    .h(self.image_height)
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(theme.muted)
                    .overflow_hidden()
                    .when(!self.theme.image.is_empty(), |this| {
                        let path = PathBuf::from(&self.theme.image);
                        // Image fills the 16:9 container
                        this.child(img(path).w_full().h_full().object_fit(ObjectFit::Cover))
                    })
                    .when(self.theme.image.is_empty(), |this| {
                        this.when_some(self.theme.colors.as_ref(), |this, colors| {
                            this.child(color_palette_display(colors))
                        })
                        .when(self.theme.colors.is_none(), |this| {
                            this.child(
                                div()
                                    .text_color(theme.muted_foreground)
                                    .text_sm()
                                    .font_weight(FontWeight::BOLD)
                                    .child(selectable(
                                        ("theme-title-fallback", self.index),
                                        self.theme.title.clone(),
                                    )),
                            )
                        })
                    }),
            )
            .child(div().h(px(1.)).bg(theme.border))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .p_3()
                    .bg(theme.background)
                    .child({
                        if self.theme.origin.is_editable() {
                            let theme_dir = self.theme.dir.clone();
                            Button::new(("edit", self.index))
                                .label("Edit")
                                .small()
                                .ghost()
                                .cursor_pointer()
                                .on_click(move |_event, _window, cx| {
                                    emit(
                                        cx,
                                        AppEvent::Navigate(ActivePage::ThemeEdit(
                                            theme_dir.clone(),
                                        )),
                                    );
                                })
                        } else {
                            let theme_dir = self.theme.dir.clone();
                            let theme_title = self.theme.title.clone();
                            Button::new(("duplicate", self.index))
                                .label("Duplicate…")
                                .small()
                                .outline()
                                .icon(Icon::new(Icon::empty()).path("icons/copy.svg"))
                                .cursor_pointer()
                                .on_click(move |_event, window, cx| {
                                    open_duplicate_theme_dialog(
                                        theme_dir.clone(),
                                        theme_title.clone(),
                                        window,
                                        cx,
                                    );
                                })
                        }
                    })
                    .child({
                        let dir = self.theme.dir.clone();
                        let index = self.index;
                        Button::new(("apply", index))
                            .label("Apply")
                            .small()
                            .primary()
                            .cursor_pointer()
                            .on_click(move |_event, window, cx| {
                                apply_theme(dir.clone(), window, cx);
                            })
                    }),
            )
    }
}
