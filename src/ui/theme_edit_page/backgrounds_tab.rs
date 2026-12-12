use crate::system::themes::theme_file_ops::{
    Background, BackgroundKind, Clip, LOOP_EXTENSION, VIDEO_EXTENSIONS, add_background_image,
    list_backgrounds, remove_background_image, remove_clip, set_clip,
};
use crate::ui::app_events::{AppEvent, emit};
use crate::ui::dialogs::confirm_dialog::{ConfirmDialog, open_confirm_dialog};
use crate::ui::heading;
use crate::ui::theme_edit_page::shared::{IMAGE_EXTENSIONS, focus_section, tab_container};
use anyhow;
use gpui::*;
use gpui_component::{
    ActiveTheme, Icon, Selectable, Sizable,
    attachment::{
        Attachment, AttachmentActions, AttachmentContent, AttachmentDescription, AttachmentMedia,
        AttachmentTitle,
    },
    button::{Button, ButtonVariants},
    h_flex,
    label::Label,
    v_flex,
};

/// Both cases of every video extension: the portal's filters are
/// case-sensitive globs.
fn video_filter() -> Vec<String> {
    VIDEO_EXTENSIONS
        .iter()
        .flat_map(|ext| [ext.to_string(), ext.to_uppercase()])
        .collect()
}

pub struct BackgroundsTab {
    theme_name: String,
    is_system_theme: bool,
    backgrounds: Vec<Background>,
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
            backgrounds: Vec::new(),
            is_loading: true,
            scroll: scroll.clone(),
        };

        tab.load_images(cx);

        tab
    }

    fn load_images(&mut self, cx: &mut Context<Self>) {
        self.is_loading = true;

        match list_backgrounds(&self.theme_name, self.is_system_theme) {
            Ok(backgrounds) => self.backgrounds = backgrounds,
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
                    let mut all: Vec<String> =
                        IMAGE_EXTENSIONS.iter().map(|e| e.to_string()).collect();
                    all.extend(video_filter());
                    rfd::FileDialog::new()
                        .add_filter("Images and videos", &all)
                        .add_filter("Images", IMAGE_EXTENSIONS)
                        .add_filter("Videos", &video_filter())
                        .set_title("Select backgrounds")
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
                                "Added {} backgrounds. Not added: {}",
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

    /// Picks a video and makes it the still's intro or loop.
    fn pick_clip(&mut self, still: String, clip: Clip, cx: &mut Context<Self>) {
        let theme_name = self.theme_name.clone();
        cx.spawn(async move |this, cx| {
            let picked = cx
                .background_spawn(async move {
                    let (name, extensions) = match clip {
                        Clip::Intro => ("Videos", video_filter()),
                        Clip::Loop => (
                            "MP4 videos",
                            vec![LOOP_EXTENSION.to_string(), LOOP_EXTENSION.to_uppercase()],
                        ),
                    };
                    rfd::FileDialog::new()
                        .add_filter(name, &extensions)
                        .set_title(format!("Select the {}", clip.noun()))
                        .pick_file()
                })
                .await;
            let Some(source) = picked else {
                return;
            };
            let result = cx
                .background_spawn(async move { set_clip(&theme_name, &still, clip, &source) })
                .await;
            this.update(cx, |this, cx| {
                if let Err(e) = result {
                    emit(
                        cx,
                        AppEvent::Error(format!("Could not set the {}: {e}", clip.noun())),
                    );
                }
                this.load_images(cx);
            })
            .ok();
        })
        .detach();
    }

    /// The clip button: adds a clip the still lacks, removes (after asking)
    /// one it has.
    fn toggle_clip(
        &mut self,
        still: String,
        clip: Clip,
        has: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !has {
            self.pick_clip(still, clip, cx);
            return;
        }
        let tab = cx.entity().downgrade();
        let title = match clip {
            Clip::Intro => "Remove this intro?",
            Clip::Loop => "Remove this loop?",
        };
        open_confirm_dialog(
            ConfirmDialog {
                title,
                message: format!("The {} of {still} is deleted from the theme.", clip.noun()),
                confirm_label: "Remove",
                danger: true,
            },
            move |_, cx| {
                tab.update(cx, |tab, cx| {
                    if let Err(e) = remove_clip(&tab.theme_name, &still, clip) {
                        emit(
                            cx,
                            AppEvent::Error(format!("Could not remove the {}: {e}", clip.noun())),
                        );
                    }
                    tab.load_images(cx);
                })
                .ok();
            },
            window,
            cx,
        );
    }

    /// Asks first: the file was copied into the theme, so the source may be
    /// gone, and the button sits where a slipped click lands.
    fn confirm_delete_image(&self, filename: String, window: &mut Window, cx: &mut Context<Self>) {
        let tab = cx.entity().downgrade();
        let clips = self
            .backgrounds
            .iter()
            .find(|b| b.filename == filename)
            .map(|b| (b.intro.is_some(), b.loop_clip.is_some()));
        let message = match clips {
            Some((true, true)) => {
                format!("{filename}, its intro and its loop are deleted from the theme.")
            }
            Some((true, false)) => format!("{filename} and its intro are deleted from the theme."),
            Some((false, true)) => format!("{filename} and its loop are deleted from the theme."),
            _ => format!("{filename} is deleted from the theme."),
        };
        open_confirm_dialog(
            ConfirmDialog {
                title: "Remove this background?",
                message,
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
                self.backgrounds.retain(|b| b.filename != filename);
            }
            Err(e) => emit(
                cx,
                AppEvent::Error(format!("Could not remove the background: {e}")),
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

    /// One background's card: a still's picture, or a film icon for a video
    /// (gpui draws no video); a still carries its intro and loop buttons,
    /// and names the clips it has under its file name.
    fn card(&self, ix: usize, background: &Background, cx: &mut Context<Self>) -> AnyElement {
        let filename = background.filename.clone();
        let media = match background.kind {
            BackgroundKind::Video => AttachmentMedia::new().child(
                Icon::new(Icon::empty())
                    .path("icons/film.svg")
                    .size_8()
                    .text_color(cx.theme().muted_foreground),
            ),
            _ => AttachmentMedia::new().src(background.path.clone()),
        };
        let clips: Vec<&str> = [
            background.intro.as_ref().map(|_| "Intro"),
            background.loop_clip.as_ref().map(|_| "Loop"),
        ]
        .into_iter()
        .flatten()
        .collect();
        let mut content = AttachmentContent::new().title(AttachmentTitle::new(filename.clone()));
        if !clips.is_empty() {
            content = content.description(AttachmentDescription::new(clips.join(", ")));
        }

        let mut card = Attachment::new()
            .id(("bg-image", ix))
            .axis(Axis::Vertical)
            .large()
            .media(media)
            .content(content)
            .tooltip(filename.clone());

        if background.kind == BackgroundKind::Still {
            let clip_button = |clip: Clip, has: bool, icon: &'static str| {
                let still = filename.clone();
                let (add, remove) = match clip {
                    Clip::Intro => ("Add an intro", "Remove the intro"),
                    Clip::Loop => ("Add a loop", "Remove the loop"),
                };
                Button::new((
                    match clip {
                        Clip::Intro => "bg-intro",
                        Clip::Loop => "bg-loop",
                    },
                    ix,
                ))
                .xsmall()
                .icon(Icon::new(Icon::empty()).path(icon))
                .selected(has)
                .tooltip(if has { remove } else { add })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.toggle_clip(still.clone(), clip, has, window, cx);
                }))
            };
            card = card.actions(
                AttachmentActions::new()
                    .child(clip_button(
                        Clip::Intro,
                        background.intro.is_some(),
                        "icons/film.svg",
                    ))
                    .child(clip_button(
                        Clip::Loop,
                        background.loop_clip.is_some(),
                        "icons/repeat.svg",
                    )),
            );
        }

        card.on_remove(cx.listener(move |this, _, window, cx| {
            this.confirm_delete_image(filename.clone(), window, cx);
        }))
        .into_any_element()
    }
}

impl Render for BackgroundsTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_loading = self.is_loading;
        let images_per_row = self.images_per_row(window);

        let grid = if is_loading {
            v_flex()
                .p_8()
                .items_center()
                .child(Label::new("Loading…").text_color(cx.theme().muted_foreground))
                .into_any_element()
        } else if self.backgrounds.is_empty() {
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
                .child(Label::new("No backgrounds").text_color(cx.theme().muted_foreground))
                .into_any_element()
        } else {
            let backgrounds = self.backgrounds.clone();
            let mut grid = v_flex().gap_6();
            for (row_ix, row_items) in backgrounds.chunks(images_per_row).enumerate() {
                let row = h_flex()
                    .gap_6()
                    .flex_wrap()
                    .children(row_items.iter().enumerate().map(|(ix, background)| {
                        self.card(row_ix * images_per_row + ix, background, cx)
                    }));
                grid = grid.child(row);
            }
            grid.into_any_element()
        };

        tab_container()
            .child(focus_section(
                "backgrounds-header",
                &self.scroll,
                h_flex()
                    .items_center()
                    .justify_between()
                    .child(heading::section("Backgrounds", cx))
                    .child(
                        Button::new("add-images-btn")
                            .label("Add backgrounds")
                            .small()
                            .primary()
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.add_images(window, cx);
                            })),
                    ),
            ))
            .child(focus_section("backgrounds-grid", &self.scroll, grid))
    }
}
