use crate::system::themes::theme_file_ops::{
    add_background_image, list_background_images, remove_background_image,
};
use crate::ui::app_events::{AppEvent, emit};
use crate::ui::dialogs::confirm_dialog::{ConfirmDialog, open_confirm_dialog};
use crate::ui::heading;
use crate::ui::theme_edit_page::shared::{IMAGE_EXTENSIONS, focus_section, tab_container};
use anyhow;
use gpui::*;
use gpui_component::{
    ActiveTheme, Sizable,
    attachment::{Attachment, AttachmentContent, AttachmentMedia, AttachmentTitle},
    button::{Button, ButtonVariants},
    h_flex,
    label::Label,
    v_flex,
};
use std::path::PathBuf;

#[derive(Clone)]
pub struct BackgroundImage {
    pub path: PathBuf,
    pub filename: String,
}

pub struct BackgroundsTab {
    theme_name: String,
    is_system_theme: bool,
    images: Vec<BackgroundImage>,
    is_loading: bool,
    scroll: ScrollHandle,
}

impl BackgroundsTab {
    pub fn new(
        theme_name: String,
        is_system_theme: bool,
        scroll: &ScrollHandle,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut tab = Self {
            theme_name: theme_name.clone(),
            is_system_theme,
            images: Vec::new(),
            is_loading: true,
            scroll: scroll.clone(),
        };

        tab.load_images(cx);

        tab
    }

    fn load_images(&mut self, cx: &mut Context<Self>) {
        self.is_loading = true;

        match list_background_images(&self.theme_name, self.is_system_theme) {
            Ok(paths) => {
                self.images = paths
                    .into_iter()
                    .filter_map(|path| {
                        path.file_name().map(|name| BackgroundImage {
                            path: path.clone(),
                            filename: name.to_string_lossy().to_string(),
                        })
                    })
                    .collect();
            }
            Err(e) => emit(
                cx,
                AppEvent::Error(format!("Could not load the backgrounds: {e}")),
            ),
        }

        self.is_loading = false;
        cx.notify();
    }

    fn add_images(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let theme_name = self.theme_name.clone();
        let is_system_theme = self.is_system_theme;

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    rfd::FileDialog::new()
                        .add_filter("Images", IMAGE_EXTENSIONS)
                        .set_title("Select Background Images")
                        .pick_files()
                })
                .await;

            if let Some(paths) = result {
                this.update(cx, |this, cx| {
                    this.is_loading = true;
                    cx.notify();
                })
                .ok();
                // Copying wallpapers is slow enough to freeze the window.
                let (added_count, errors) = cx
                    .background_spawn(async move {
                        let mut added_count = 0;
                        let mut errors = Vec::new();
                        for path in &paths {
                            match add_background_image(&theme_name, is_system_theme, path) {
                                Ok(_) => added_count += 1,
                                Err(e) => errors.push(format!("{}: {}", path.display(), e)),
                            }
                        }
                        (added_count, errors)
                    })
                    .await;

                let _ = this.update(cx, |this, cx| {
                    this.load_images(cx);

                    if !errors.is_empty() {
                        emit(
                            cx,
                            AppEvent::Warning(format!(
                                "Added {} images. Not added: {}",
                                added_count,
                                errors.join("; ")
                            )),
                        );
                    }
                });
            }

            Ok::<_, anyhow::Error>(())
        })
        .detach();
    }

    /// Asks first: the file was copied into the theme, so the source may be
    /// gone, and the button sits where a slipped click lands.
    fn confirm_delete_image(&self, filename: String, window: &mut Window, cx: &mut Context<Self>) {
        let tab = cx.entity().downgrade();
        open_confirm_dialog(
            ConfirmDialog {
                title: "Remove this background?",
                message: format!("{filename} is deleted from the theme."),
                confirm_label: "Remove",
                danger: true,
            },
            move |window, cx| {
                tab.update(cx, |tab, cx| tab.delete_image(&filename, window, cx))
                    .ok();
            },
            window,
            cx,
        );
    }

    fn delete_image(&mut self, filename: &str, _window: &mut Window, cx: &mut Context<Self>) {
        match remove_background_image(&self.theme_name, self.is_system_theme, filename) {
            Ok(()) => {
                self.images.retain(|img| img.filename != filename);
            }
            Err(e) => emit(
                cx,
                AppEvent::Error(format!("Could not remove the image: {e}")),
            ),
        }

        cx.notify();
    }

    fn images_per_row(&self, window: &mut Window) -> usize {
        // Each image card is approximately 170px wide (150px image + padding)
        // Calculate how many fit in the current window width
        let window_width_f32: f32 = window.viewport_size().width.into();
        let window_width = window_width_f32 as usize;
        let card_width = 170;
        let min_cards = 2;
        let max_cards = 6;

        ((window_width / card_width).max(min_cards)).min(max_cards)
    }
}

impl Render for BackgroundsTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let images = self.images.clone();
        let is_loading = self.is_loading;
        let images_per_row = self.images_per_row(window);

        tab_container()
            .child(focus_section(
                "backgrounds-header",
                &self.scroll,
                h_flex()
                    .items_center()
                    .justify_between()
                    .child(heading::section("Background images", cx))
                    .child(
                        Button::new("add-images-btn")
                            .label("Add images")
                            .primary()
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.add_images(window, cx);
                            })),
                    ),
            ))
            .child(focus_section(
                "backgrounds-grid",
                &self.scroll,
                if is_loading {
                    v_flex()
                        .p_8()
                        .items_center()
                        .child(Label::new("Loading…").text_color(cx.theme().muted_foreground))
                        .into_any_element()
                } else if images.is_empty() {
                    v_flex()
                        .p_8()
                        .gap_4()
                        .items_center()
                        .child(
                            div()
                                .size_16()
                                .bg(cx.theme().muted)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(Label::new("🖼️").text_2xl()),
                        )
                        .child(
                            Label::new("No background images")
                                .text_color(cx.theme().muted_foreground),
                        )
                        .into_any_element()
                } else {
                    let mut grid = v_flex().gap_6();
                    let mut image_index: usize = 0;

                    for row_images in images.chunks(images_per_row) {
                        let mut row = h_flex().gap_6();

                        for image in row_images {
                            let filename = image.filename.clone();
                            let path = image.path.clone();
                            let current_index = image_index;
                            image_index += 1;

                            row = row.child(
                                Attachment::new()
                                    .id(("bg-image", current_index))
                                    .axis(Axis::Vertical)
                                    .large()
                                    .media(AttachmentMedia::new().src(path))
                                    .content(
                                        AttachmentContent::new()
                                            .title(AttachmentTitle::new(filename.clone())),
                                    )
                                    .tooltip(filename.clone())
                                    .on_remove(cx.listener(move |this, _, window, cx| {
                                        this.confirm_delete_image(filename.clone(), window, cx);
                                    })),
                            );
                        }
                        grid = grid.child(row);
                    }
                    grid.into_any_element()
                },
            ))
    }
}
