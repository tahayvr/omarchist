use std::collections::HashMap;
use std::path::PathBuf;

use crate::system::themes::color_extractor::extract_palette;
use crate::system::themes::theme_file_ops::{
    Background, BackgroundKind, Clip, LOOP_EXTENSION, VIDEO_EXTENSIONS, add_background_image,
    list_backgrounds, remove_background_image, remove_clip, reorder_background, set_clip,
};
use crate::system::themes::theme_generator::colors_from_palette;
use crate::system::themes::theme_management::update_theme;
use crate::system::themes::thumbnails;
use crate::types::themes::ColorsConfig;
use crate::ui::app_events::{AppEvent, emit};
use crate::ui::dialogs::confirm_dialog::{ConfirmDialog, open_confirm_dialog};
use crate::ui::heading;
use crate::ui::notify;
use crate::ui::theme_edit_page::shared::{IMAGE_EXTENSIONS, focus_section, tab_container};
use anyhow;
use gpui::*;
use gpui_component::{
    ActiveTheme, Disableable, Icon, Selectable, Sizable,
    attachment::{
        Attachment, AttachmentActions, AttachmentContent, AttachmentDescription, AttachmentMedia,
        AttachmentTitle,
    },
    button::{Button, ButtonVariants},
    h_flex,
    label::Label,
    v_flex,
};

pub enum BackgroundsTabEvent {
    PaletteExtracted {
        colors: ColorsConfig,
        is_light_theme: bool,
    },
}

impl EventEmitter<BackgroundsTabEvent> for BackgroundsTab {}

/// Both cases of every video extension: the portal's filters are
/// case-sensitive globs.
fn video_filter() -> Vec<String> {
    VIDEO_EXTENSIONS
        .iter()
        .flat_map(|ext| [ext.to_string(), ext.to_uppercase()])
        .collect()
}

/// Resolves background list + cached 640px thumbnails off the UI thread so
/// GPUI never decodes multi-megabyte 4K/8K RGBA wallpapers directly.
fn load_backgrounds_with_thumbnails(
    theme_name: &str,
    is_system: bool,
) -> crate::error::Result<(Vec<Background>, HashMap<PathBuf, PathBuf>)> {
    let backgrounds = list_backgrounds(theme_name, is_system)?;
    let previews = build_preview_map(&backgrounds);
    Ok((backgrounds, previews))
}

fn build_preview_map(backgrounds: &[Background]) -> HashMap<PathBuf, PathBuf> {
    let Some(base_dir) = thumbnails::thumbs_dir() else {
        return HashMap::new();
    };
    // Kept in a dedicated subfolder so `ThemesPage`'s top-level thumbnail prune
    // never removes non-primary wallpaper thumbnails while the studio is open.
    let studio_dir = base_dir.join("backgrounds");
    let mut map = HashMap::with_capacity(backgrounds.len());
    for bg in backgrounds {
        if bg.kind != BackgroundKind::Video {
            let thumb = thumbnails::thumbnail(&bg.path, &studio_dir);
            map.insert(bg.path.clone(), thumb);
        }
    }
    map
}

pub struct BackgroundsTab {
    theme_name: String,
    is_system_theme: bool,
    backgrounds: Vec<Background>,
    /// Source wallpaper path -> downscaled cached thumbnail path.
    previews: HashMap<PathBuf, PathBuf>,
    load_generation: u64,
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
            previews: HashMap::new(),
            load_generation: 0,
            is_loading: true,
            scroll: scroll.clone(),
        };

        tab.load_images(cx);

        tab
    }

    fn load_images(&mut self, cx: &mut Context<Self>) {
        self.load_generation = self.load_generation.wrapping_add(1);
        let generation = self.load_generation;
        self.is_loading = true;
        cx.notify();

        let theme_name = self.theme_name.clone();
        let is_system_theme = self.is_system_theme;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    load_backgrounds_with_thumbnails(&theme_name, is_system_theme)
                })
                .await;
            this.update(cx, |this, cx| {
                if this.load_generation != generation {
                    return;
                }
                match result {
                    Ok((backgrounds, previews)) => {
                        this.backgrounds = backgrounds;
                        this.previews = previews;
                    }
                    Err(e) => emit(
                        cx,
                        AppEvent::Error(format!("Could not load the backgrounds: {e}")),
                    ),
                }
                this.is_loading = false;
                cx.notify();
            })
            .ok();
        })
        .detach();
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
                    tab.remove_clip_async(still.clone(), clip, cx);
                })
                .ok();
            },
            window,
            cx,
        );
    }

    fn remove_clip_async(&mut self, still: String, clip: Clip, cx: &mut Context<Self>) {
        let theme_name = self.theme_name.clone();
        let is_system = self.is_system_theme;
        self.load_generation = self.load_generation.wrapping_add(1);
        let generation = self.load_generation;
        cx.spawn(async move |this, cx| {
            let (clip_res, loaded) = cx
                .background_spawn(async move {
                    let clip_res = remove_clip(&theme_name, &still, clip);
                    let loaded = load_backgrounds_with_thumbnails(&theme_name, is_system);
                    (clip_res, loaded)
                })
                .await;
            this.update(cx, |this, cx| {
                if let Err(e) = clip_res {
                    emit(
                        cx,
                        AppEvent::Error(format!("Could not remove the {}: {e}", clip.noun())),
                    );
                }
                if this.load_generation == generation {
                    match loaded {
                        Ok((backgrounds, previews)) => {
                            this.backgrounds = backgrounds;
                            this.previews = previews;
                        }
                        Err(e) => emit(
                            cx,
                            AppEvent::Error(format!("Could not load the backgrounds: {e}")),
                        ),
                    }
                    this.is_loading = false;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn confirm_extract_palette(
        &self,
        image_path: PathBuf,
        filename: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = cx.entity().downgrade();
        open_confirm_dialog(
            ConfirmDialog {
                title: "Extract palette from this image?",
                message: format!(
                    "Replace this theme's colors with a palette extracted from {filename}?"
                ),
                confirm_label: "Extract palette",
                danger: false,
            },
            move |window, cx| {
                tab.update(cx, |tab, cx| {
                    tab.extract_palette_from_image(
                        image_path.clone(),
                        filename.clone(),
                        window,
                        cx,
                    );
                })
                .ok();
            },
            window,
            cx,
        );
    }

    fn extract_palette_from_image(
        &mut self,
        image_path: PathBuf,
        filename: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let theme_name = self.theme_name.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let palette = extract_palette(&image_path)?;
                    let is_light = palette.is_light_theme;
                    let new_colors = colors_from_palette(&palette);
                    let mut saved_colors = new_colors.clone();
                    update_theme(&theme_name, |theme| {
                        // Preserve any existing Hyprland border overrides or unknown keys.
                        let mut merged = new_colors;
                        merged.hyprland_active_border = theme.colors.hyprland_active_border.clone();
                        merged.hyprland_inactive_border =
                            theme.colors.hyprland_inactive_border.clone();
                        merged.extra = theme.colors.extra.clone();
                        saved_colors = merged.clone();
                        theme.colors = merged;
                        theme.is_light_theme = is_light;
                    })?;
                    Ok::<(ColorsConfig, bool), crate::error::Error>((saved_colors, is_light))
                })
                .await;

            this.update_in(cx, |_, window, cx| match result {
                Ok((colors, is_light_theme)) => {
                    notify::success(window, format!("Extracted palette from '{filename}'"), cx);
                    cx.emit(BackgroundsTabEvent::PaletteExtracted {
                        colors,
                        is_light_theme,
                    });
                }
                Err(e) => {
                    notify::error(window, format!("Could not extract palette: {e}"), cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn move_background(&mut self, filename: String, target_index: usize, cx: &mut Context<Self>) {
        let theme_name = self.theme_name.clone();
        self.load_generation = self.load_generation.wrapping_add(1);
        let generation = self.load_generation;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let backgrounds = reorder_background(&theme_name, &filename, target_index)?;
                    let previews = build_preview_map(&backgrounds);
                    Ok::<_, crate::error::Error>((backgrounds, previews))
                })
                .await;
            this.update(cx, |this, cx| match result {
                Ok((backgrounds, previews)) => {
                    if this.load_generation == generation {
                        this.backgrounds = backgrounds;
                        this.previews = previews;
                        cx.notify();
                    }
                }
                Err(e) => emit(
                    cx,
                    AppEvent::Error(format!("Could not reorder the background: {e}")),
                ),
            })
            .ok();
        })
        .detach();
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
                tab.update(cx, |tab, cx| tab.delete_image(filename.clone(), window, cx))
                    .ok();
            },
            window,
            cx,
        );
    }

    fn delete_image(&mut self, filename: String, _window: &mut Window, cx: &mut Context<Self>) {
        let theme_name = self.theme_name.clone();
        let is_system = self.is_system_theme;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    remove_background_image(&theme_name, is_system, &filename).map(|()| filename)
                })
                .await;
            this.update(cx, |this, cx| match result {
                Ok(removed) => {
                    this.backgrounds.retain(|b| b.filename != removed);
                    cx.notify();
                }
                Err(e) => emit(
                    cx,
                    AppEvent::Error(format!("Could not remove the background: {e}")),
                ),
            })
            .ok();
        })
        .detach();
    }

    fn images_per_row(&self, window: &mut Window) -> usize {
        // Each image card is approximately 216px wide (192px card + 24px gap)
        // Calculate how many fit in the current window width
        let window_width_f32: f32 = window.viewport_size().width.into();
        let window_width = window_width_f32 as usize;
        let card_width = 216;
        let min_cards = 2;
        let max_cards = 6;

        ((window_width / card_width).max(min_cards)).min(max_cards)
    }

    /// One background's card: a still's thumbnail, or a film icon for a video
    /// (gpui draws no video); a still carries its intro, loop, and palette
    /// extraction buttons, and every background can be reordered.
    fn card(
        &self,
        ix: usize,
        total: usize,
        background: &Background,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let filename = background.filename.clone();
        let media = match background.kind {
            BackgroundKind::Video => AttachmentMedia::new().child(
                Icon::new(Icon::empty())
                    .path("icons/film.svg")
                    .size_8()
                    .text_color(cx.theme().muted_foreground),
            ),
            _ => {
                let preview = self
                    .previews
                    .get(&background.path)
                    .cloned()
                    .unwrap_or_else(|| background.path.clone());
                AttachmentMedia::new().src(preview)
            }
        };
        let clips: Vec<&str> = [
            background.intro.as_ref().map(|_| "Intro"),
            background.loop_clip.as_ref().map(|_| "Loop"),
        ]
        .into_iter()
        .flatten()
        .collect();
        let description = if !clips.is_empty() {
            clips.join(", ")
        } else if background.kind == BackgroundKind::Video {
            "Video".to_string()
        } else {
            "Still".to_string()
        };
        let content = AttachmentContent::new()
            .title(AttachmentTitle::new(filename.clone()))
            .description(AttachmentDescription::new(description));

        let mut actions = AttachmentActions::new();

        if total > 1 {
            let earlier_file = filename.clone();
            let later_file = filename.clone();
            let is_first = ix == 0;
            let is_last = ix + 1 >= total;

            actions = actions
                .child(
                    Button::new(("bg-move-earlier", ix))
                        .xsmall()
                        .icon(Icon::new(Icon::empty()).path("icons/arrow-up.svg"))
                        .disabled(is_first)
                        .tooltip(if is_first {
                            "Already first"
                        } else {
                            "Move earlier"
                        })
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.move_background(earlier_file.clone(), ix.saturating_sub(1), cx);
                        })),
                )
                .child(
                    Button::new(("bg-move-later", ix))
                        .xsmall()
                        .icon(Icon::new(Icon::empty()).path("icons/arrow-down.svg"))
                        .disabled(is_last)
                        .tooltip(if is_last {
                            "Already last"
                        } else {
                            "Move later"
                        })
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.move_background(later_file.clone(), ix + 1, cx);
                        })),
                );
        }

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
            let extract_path = background.path.clone();
            let extract_name = filename.clone();
            actions = actions
                .child(clip_button(
                    Clip::Intro,
                    background.intro.is_some(),
                    "icons/film.svg",
                ))
                .child(clip_button(
                    Clip::Loop,
                    background.loop_clip.is_some(),
                    "icons/repeat.svg",
                ))
                .child(
                    Button::new(("bg-extract", ix))
                        .xsmall()
                        .icon(Icon::new(Icon::empty()).path("icons/palette.svg"))
                        .tooltip("Extract palette")
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.confirm_extract_palette(
                                extract_path.clone(),
                                extract_name.clone(),
                                window,
                                cx,
                            );
                        })),
                );
        }

        let mut card = Attachment::new()
            .id(("bg-image", ix))
            .axis(Axis::Vertical)
            .large()
            .w(px(192.))
            .media(media)
            .content(content)
            .tooltip(filename.clone());

        if total > 1 || background.kind == BackgroundKind::Still {
            card = card.actions(actions);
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
                        .rounded(cx.theme().radius)
                        .bg(cx.theme().muted)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            Icon::new(Icon::empty())
                                .path("icons/image.svg")
                                .size_8()
                                .text_color(cx.theme().muted_foreground),
                        ),
                )
                .child(Label::new("No backgrounds").text_color(cx.theme().muted_foreground))
                .into_any_element()
        } else {
            let backgrounds = self.backgrounds.clone();
            let total = backgrounds.len();
            let mut grid = v_flex().gap_6();
            for (row_ix, row_items) in backgrounds.chunks(images_per_row).enumerate() {
                let row = h_flex().gap_6().flex_wrap().items_start().children(
                    row_items.iter().enumerate().map(|(ix, background)| {
                        self.card(row_ix * images_per_row + ix, total, background, cx)
                    }),
                );
                grid = grid.child(row);
            }
            grid.into_any_element()
        };

        tab_container()
            .child(focus_section(
                "backgrounds-header",
                &self.scroll,
                h_flex()
                    .flex_wrap()
                    .gap_2()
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
