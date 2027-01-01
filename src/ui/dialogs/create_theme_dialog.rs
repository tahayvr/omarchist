use std::path::PathBuf;

use crate::ui::app_events::{AppEvent, emit};
use anyhow;
use gpui::*;
use gpui_component::{
    ActiveTheme, Icon, IconName, WindowExt,
    button::{Button, ButtonVariants},
    h_flex,
    separator::Separator,
    v_flex,
};

use crate::system::themes::theme_management::{
    create_theme_from_defaults, generate_unique_theme_name, slugify_theme_name, unique_theme_name,
};
use crate::ui::app_view::ActivePage;
use crate::ui::dialogs::theme_creation_progress_dialog::open_theme_creation_progress_dialog;
use crate::ui::focus;
use crate::ui::notify;
use crate::ui::theme_edit_page::shared::IMAGE_EXTENSIONS;
pub fn open_create_theme_dialog(window: &mut Window, cx: &mut App) {
    let body_focus = cx.focus_handle();
    let trap_focus = body_focus.clone();
    window.open_dialog(cx, move |dialog, window, cx| {
        dialog
            .title("New theme")
            .w(crate::ui::focus::dialog_width(640., window))
            .overlay(true)
            .keyboard(true)
            .close_button(true)
            .overlay_closable(true)
            .child(
                focus::dialog_body("create-theme-dialog", &trap_focus, |_, _| {}).child(
                    h_flex()
                        .h(px(320.))
                        .child(
                            // Left Column - Create from Image
                            v_flex()
                                .flex_1()
                                .h_full()
                                .p_4()
                                .gap_4()
                                .items_center()
                                .justify_center()
                                .child(
                                    Icon::new(Icon::empty())
                                        .path("icons/image.svg")
                                        .size(px(24.))
                                        .text_color(cx.theme().muted_foreground),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("Automatically based on an image"),
                                )
                                .child(
                                    Button::new("from-image-btn")
                                        .primary()
                                        .label("Select image")
                                        .cursor_pointer()
                                        .on_click(|_, window, cx| {
                                            window.close_dialog(cx);
                                            open_image_picker(window, cx);
                                        }),
                                ),
                        )
                        .child(Separator::vertical().color(cx.theme().border))
                        .child(
                            // Right Column - Create Manually
                            v_flex()
                                .flex_1()
                                .h_full()
                                .p_4()
                                .gap_4()
                                .items_center()
                                .justify_center()
                                .child(
                                    Icon::new(IconName::Palette)
                                        .size(px(24.))
                                        .text_color(cx.theme().muted_foreground),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("Manually from scratch"),
                                )
                                .child(
                                    Button::new("from-scratch-btn")
                                        .primary()
                                        .label("Create manually")
                                        .cursor_pointer()
                                        .on_click(|_, window, cx| {
                                            window.close_dialog(cx);
                                            let handle = window.window_handle();
                                            cx.spawn(async move |cx| {
                                                let result = cx
                                                    .background_spawn(async {
                                                        let theme_name =
                                                            generate_unique_theme_name();
                                                        create_theme_from_defaults(&theme_name)
                                                    })
                                                    .await;
                                                handle
                                                    .update(cx, |_, window, cx| match result {
                                                        Ok(created_theme_name) => {
                                                            notify::success(
                                                                window,
                                                                format!(
                                                                    "Created '{created_theme_name}'"
                                                                ),
                                                                cx,
                                                            );
                                                            emit(cx, AppEvent::RefreshThemes);
                                                            emit(
                                                                cx,
                                                                AppEvent::Navigate(
                                                                    ActivePage::ThemeEdit(
                                                                        created_theme_name,
                                                                    ),
                                                                ),
                                                            );
                                                            cx.refresh_windows();
                                                        }
                                                        Err(e) => {
                                                            notify::error(
                                                                window,
                                                                format!(
                                                                    "Could not create the theme: {e}"
                                                                ),
                                                                cx,
                                                            );
                                                        }
                                                    })
                                                    .ok();
                                            })
                                            .detach();
                                        }),
                                ),
                        ),
                ),
            )
    });
    focus::focus_first_in(&body_focus, window, cx);
}

fn open_image_picker(window: &mut Window, cx: &mut App) {
    let window_handle = window.window_handle();

    cx.spawn(async move |cx| {
        let result = cx
            .background_spawn(async move {
                rfd::FileDialog::new()
                    .add_filter("Images", IMAGE_EXTENSIONS)
                    .set_title("Select an image for theme creation")
                    .pick_file()
            })
            .await;

        if let Some(path) = result {
            let _ = window_handle.update(cx, |_view, window, cx| {
                process_image_and_create_theme(window, cx, path);
            });
        }

        Ok::<_, anyhow::Error>(())
    })
    .detach();
}

fn process_image_and_create_theme(window: &mut Window, cx: &mut App, image_path: PathBuf) {
    // Theme folder name from the image's file stem, made safe and unique.
    let theme_name = image_path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(slugify_theme_name)
        .map(|base| unique_theme_name(&base))
        .unwrap_or_else(generate_unique_theme_name);

    open_theme_creation_progress_dialog(theme_name, image_path, window, cx);
}
