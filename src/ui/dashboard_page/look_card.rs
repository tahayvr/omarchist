//! The Dashboard's Look card: the wallpaper, theme, palette, icon set and
//! font the desktop has now, with the two things done most often from
//! here: the next wallpaper, and another theme.
use std::path::PathBuf;
use std::process::{Command, Stdio};

use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::{
    ActiveTheme, Disableable, Icon, Sizable,
    button::{Button, ButtonVariants},
    h_flex,
    skeleton::Skeleton,
    v_flex,
};
use gpui_kit::TestSupportExt;

use crate::shell::theme_sh_commands::theme_color_all;
use crate::system::omarchy_paths::{current_theme_dir, current_theme_name_file, omarchy_state_dir};
use crate::system::themes::theme_file_ops::is_omarchist_theme;
use crate::system::themes::utils::dir_to_title;
use crate::ui::app_events::{AppEvent, emit};
use crate::ui::app_view::ActivePage;
use crate::ui::color_utils::hex_to_hsla;
use crate::ui::dashboard_page::card::{self, Head, Link};
use crate::ui::dashboard_page::dashboard_view::card_width;
use crate::ui::dialogs::theme_picker_dialog::open_theme_picker;
use crate::ui::notify;
use crate::ui::palette::Area;
use crate::ui::text::selectable;
use crate::ui::themes_page::theme_card::open_duplicate_theme_dialog;

/// The palette keys shown as swatches, in this order.
const SWATCHES: &[&str] = &[
    "background",
    "foreground",
    "accent",
    "red",
    "yellow",
    "green",
    "cyan",
    "blue",
    "magenta",
];

const VIDEO_EXTENSIONS: &[&str] = &["mp4", "m4v", "mov", "webm", "mkv", "avi"];

/// What the desktop looks like now.
#[derive(Debug, Clone, Default, PartialEq)]
struct Look {
    /// The theme's folder name.
    theme: Option<String>,
    /// "Dark" or "Light", when the theme says.
    mode: Option<&'static str>,
    /// `(key, #rrggbb)` for each swatch the theme resolves.
    palette: Vec<(String, String)>,
    background: Option<PathBuf>,
    /// What the card draws for a still background: a small copy of it.
    shown_background: Option<PathBuf>,
    icons: Option<String>,
    font: Option<String>,
    /// Omarchist made the theme, so the Theme Designer can open it.
    editable: bool,
}

fn line_of(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .filter(|text| !text.is_empty())
}

/// The swatches and the mode out of `omarchy-theme-color --all`'s
/// `key<TAB>value` lines.
pub(crate) fn palette_of(resolved: &str) -> (Vec<(String, String)>, Option<&'static str>) {
    let value = |key: &str| {
        resolved.lines().find_map(|line| {
            let (k, v) = line.split_once('\t')?;
            (k.trim() == key).then(|| v.trim().to_string())
        })
    };
    let palette = SWATCHES
        .iter()
        .filter_map(|key| Some((key.to_string(), value(key)?)))
        .filter(|(_, hex)| hex.starts_with('#'))
        .collect();
    let mode = match value("mode").or_else(|| value("theme_type")).as_deref() {
        Some("light") => Some("Light"),
        Some("dark") => Some("Dark"),
        _ => None,
    };
    (palette, mode)
}

fn load() -> Look {
    let theme = current_theme_name_file()
        .and_then(|file| std::fs::read_to_string(file).ok())
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty());
    let (palette, mode) = current_theme_dir()
        .map(|dir| dir.join("colors.toml"))
        .filter(|file| file.is_file())
        .and_then(|file| theme_color_all(&file).ok())
        .map(|resolved| palette_of(&resolved))
        .unwrap_or_default();
    let background = omarchy_state_dir()
        .map(|dir| dir.join("current").join("background"))
        .and_then(|link| std::fs::canonicalize(link).ok())
        .filter(|path| path.is_file());
    // The card is a few hundred pixels wide; a 4K wallpaper decoded at its
    // own size would be kept in memory for the whole session.
    let shown_background = background
        .as_deref()
        .filter(|path| !is_video(path))
        .map(crate::system::themes::thumbnails::background_thumbnail);
    Look {
        editable: theme.as_deref().is_some_and(is_omarchist_theme),
        theme,
        mode,
        palette,
        background,
        shown_background,
        icons: line_of("omarchy-icons-current", &[]),
        font: line_of("omarchy-font-current", &[]),
    }
}

/// Each input file as (path, inode, modification time, length).
type Inputs = Vec<Option<(PathBuf, u64, Option<std::time::SystemTime>, u64)>>;

/// What `load` reads, as stats and a link: the theme's name and colours,
/// the background, the icon set (`omarchy-icons-current` reads its state
/// file) and the font (`omarchy-font-current` asks fontconfig, which the
/// user's `fonts.conf` decides). The poll compares this and runs the three
/// scripts only after something changed.
fn inputs() -> Inputs {
    use std::os::unix::fs::MetadataExt;
    let current = omarchy_state_dir().map(|dir| dir.join("current"));
    let mut files: Vec<Option<PathBuf>> = vec![
        current_theme_name_file(),
        current_theme_dir().map(|dir| dir.join("colors.toml")),
        current.as_ref().map(|dir| dir.join("icons.name")),
        dirs::home_dir().map(|home| home.join(".config/fontconfig/fonts.conf")),
    ];
    // The background is a link that is pointed elsewhere.
    files.push(
        current
            .map(|dir| dir.join("background"))
            .and_then(|link| std::fs::canonicalize(link).ok()),
    );
    files
        .into_iter()
        .map(|file| {
            let file = file?;
            let meta = std::fs::metadata(&file).ok()?;
            Some((file, meta.ino(), meta.modified().ok(), meta.len()))
        })
        .collect()
}

fn is_video(path: &std::path::Path) -> bool {
    path.extension()
        .map(|ext| ext.to_string_lossy().to_lowercase())
        .is_some_and(|ext| VIDEO_EXTENSIONS.contains(&ext.as_str()))
}

/// A background's name as people say it: "2-sunset-drive.mp4" is
/// "Sunset drive", the number that orders a theme's backgrounds dropped.
pub(crate) fn background_name(path: &std::path::Path) -> String {
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_default();
    let words = stem
        .trim_start_matches(|c: char| c.is_ascii_digit())
        .trim_start_matches(['-', '_', ' ', '.'])
        .replace(['-', '_'], " ");
    let words = words.trim();
    let words = if words.is_empty() { stem.trim() } else { words };
    let mut chars = words.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().collect::<String>() + chars.as_str())
        .unwrap_or_default()
}

pub struct LookCard {
    look: Look,
    loaded: bool,
    /// What the shown look was read from (`inputs`).
    inputs: Inputs,
    /// A read is on its way.
    reading: bool,
    /// Set while the next background is being switched in.
    switching: bool,
}

impl LookCard {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut card = Self {
            look: Look::default(),
            loaded: false,
            inputs: Vec::new(),
            reading: false,
            switching: false,
        };
        card.refresh(cx);
        card
    }

    /// Reads the look again: a visit, Ctrl+R, a new background.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.read(None, cx);
    }

    /// For the Dashboard's poll: reads the look again only when a file it
    /// comes from changed.
    pub fn poll(&mut self, cx: &mut Context<Self>) {
        if self.loaded {
            self.read(Some(self.inputs.clone()), cx);
        } else {
            self.refresh(cx);
        }
    }

    fn read(&mut self, known: Option<Inputs>, cx: &mut Context<Self>) {
        if self.reading {
            return;
        }
        self.reading = true;
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_spawn(async move {
                    let inputs = inputs();
                    if known.as_ref() == Some(&inputs) {
                        return None;
                    }
                    Some((inputs, load()))
                })
                .await;
            this.update(cx, |this, cx| {
                this.reading = false;
                let Some((inputs, look)) = read else {
                    return;
                };
                this.inputs = inputs;
                if this.look != look || !this.loaded {
                    this.look = look;
                    this.loaded = true;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Omarchy's own next-background command, then a fresh read.
    fn next_background(&mut self, cx: &mut Context<Self>) {
        if self.switching {
            return;
        }
        self.switching = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async {
                    let started = std::time::Instant::now();
                    let output = Command::new("omarchy-theme-bg-next")
                        .stdin(Stdio::null())
                        .output();
                    crate::system::logging::ran(
                        log::Level::Info,
                        &["omarchy-theme-bg-next"],
                        &output,
                        started,
                    );
                    match output {
                        Ok(out) if out.status.success() => Ok(()),
                        Ok(out) => Err(String::from_utf8_lossy(&out.stderr).trim().to_string()),
                        Err(e) => Err(e.to_string()),
                    }
                })
                .await;
            this.update(cx, |this, cx| {
                this.switching = false;
                if let Err(e) = result {
                    emit(
                        cx,
                        AppEvent::Error(format!("Could not change the background: {e}")),
                    );
                }
                this.refresh(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn picture(&self, height: Pixels, cx: &App) -> AnyElement {
        let theme = cx.theme();
        let frame = div()
            .w_full()
            .h(height)
            .overflow_hidden()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .bg(theme.muted);
        match &self.look.background {
            Some(path) if !is_video(path) => frame
                .child(
                    img(self.look.shown_background.clone().unwrap_or(path.clone()))
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                )
                .into_any_element(),
            other => frame
                .flex()
                .items_center()
                .justify_center()
                .gap_2()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(
                    Icon::new(Icon::empty())
                        .path(if other.is_some() {
                            "icons/video.svg"
                        } else {
                            "icons/image.svg"
                        })
                        .size_4(),
                )
                .child(
                    div().min_w_0().truncate().child(match other {
                        Some(path) => selectable(
                            "look-background-name",
                            format!("Video: {}", background_name(path)),
                        )
                        .into_any_element(),
                        None => "No background".into_any_element(),
                    }),
                )
                .into_any_element(),
        }
    }
}

impl Render for LookCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Wide enough for the picture beside the theme (two columns of
        // the page), or the picture above it.
        let width = card_width(2, window, cx);
        let side_by_side = width >= px(560.);
        let picture_width = ((width - px(40.)) * 0.46).clamp(px(200.), px(360.));
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let border = theme.border;
        let look = &self.look;
        let name = look.theme.as_deref().map(dir_to_title).unwrap_or_else(|| {
            if self.loaded {
                "No theme".into()
            } else {
                "Reading…".into()
            }
        });

        let swatches = h_flex().gap_1().flex_wrap().children(
            look.palette
                .iter()
                .filter_map(|(key, hex)| Some((key, hex, hex_to_hsla(hex)?)))
                .map(|(key, hex, color)| {
                    let hex_copy = hex.clone();
                    let tip = format!("{} · {} — click to copy", key.replace('_', " "), hex);
                    div()
                        .id(SharedString::from(format!("look-swatch-{key}")))
                        .size_6()
                        .rounded(theme.radius)
                        .border_1()
                        .border_color(border)
                        .bg(color)
                        .cursor_pointer()
                        .tooltip(move |window, cx| {
                            gpui_component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                        })
                        .on_click(move |_, window, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(hex_copy.clone()));
                            notify::info(window, format!("Copied {hex_copy}"), cx);
                        })
                }),
        );

        let edit_target = look.theme.clone().filter(|_| look.editable);
        let dup_target = look.theme.clone().filter(|_| !look.editable).map(|dir| {
            let title = dir_to_title(&dir);
            (dir, title)
        });
        let details = v_flex()
            .flex_1()
            .min_w_0()
            .gap_3()
            .child(
                h_flex().gap_2().items_baseline().flex_wrap().child(
                    div()
                        .id("look-theme")
                        .test_support()
                        .when(side_by_side, |this| this.text_xl())
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(selectable("look-theme-name", name)),
                ),
            )
            .when(!look.palette.is_empty(), |this| this.child(swatches))
            .child(
                v_flex()
                    .text_sm()
                    .children(look.mode.map(|mode| {
                        h_flex()
                            .gap_3()
                            .justify_between()
                            .child(div().text_color(muted).child("Mode"))
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .child(
                                        Icon::new(Icon::empty())
                                            .path(if mode == "Light" {
                                                "icons/sun.svg"
                                            } else {
                                                "icons/moon.svg"
                                            })
                                            .size_3p5()
                                            .text_color(muted),
                                    )
                                    .child(selectable("look-mode", mode)),
                            )
                    }))
                    .children(look.icons.clone().map(|icons| {
                        h_flex()
                            .gap_3()
                            .justify_between()
                            .child(div().flex_none().text_color(muted).child("Icons"))
                            .child(
                                div()
                                    .min_w_0()
                                    .text_right()
                                    .child(selectable("look-icons", icons)),
                            )
                    }))
                    .children(look.font.clone().map(|font| {
                        h_flex()
                            .gap_3()
                            .justify_between()
                            .child(div().flex_none().text_color(muted).child("Font"))
                            .child(
                                div()
                                    .min_w_0()
                                    .text_right()
                                    .child(selectable("look-font", font)),
                            )
                    })),
            )
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        Button::new("look-change-theme")
                            .label("Change theme")
                            .icon(Icon::new(Icon::empty()).path("icons/palette.svg"))
                            .small()
                            .primary()
                            .cursor_pointer()
                            .on_click(|_, window, cx| open_theme_picker(window, cx)),
                    )
                    .child(
                        Button::new("look-next-background")
                            .label("Next background")
                            .small()
                            .outline()
                            .loading(self.switching)
                            .disabled(look.theme.is_none())
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| this.next_background(cx))),
                    )
                    .children(edit_target.map(|theme_name| {
                        Button::new("look-edit-theme")
                            .label("Edit theme")
                            .small()
                            .outline()
                            .cursor_pointer()
                            .on_click(move |_, _, cx| {
                                emit(
                                    cx,
                                    AppEvent::Navigate(ActivePage::ThemeEdit(theme_name.clone())),
                                )
                            })
                    }))
                    .children(dup_target.map(|(dir, title)| {
                        Button::new("look-duplicate-theme")
                            .label("Duplicate…")
                            .small()
                            .outline()
                            .cursor_pointer()
                            .on_click(move |_, window, cx| {
                                open_duplicate_theme_dialog(dir.clone(), title.clone(), window, cx);
                            })
                    })),
            );
        let body = if !self.loaded {
            h_flex()
                .p_4()
                .gap_5()
                .items_start()
                .when(side_by_side, |this| {
                    this.child(
                        Skeleton::new()
                            .w(picture_width)
                            .h(picture_width * (9. / 16.))
                            .flex_none(),
                    )
                })
                .child(
                    v_flex()
                        .flex_1()
                        .gap_3()
                        .child(Skeleton::new().w(px(160.)).h(px(22.)))
                        .child(Skeleton::new().w(px(220.)).h(px(24.)))
                        .child(Skeleton::new().w_full().h(px(16.)))
                        .child(Skeleton::new().w(px(200.)).h(px(28.))),
                )
                .into_any_element()
        } else if side_by_side {
            h_flex()
                .p_4()
                .gap_5()
                .items_start()
                .child(
                    div()
                        .w(picture_width)
                        .flex_none()
                        .child(self.picture(picture_width * (9. / 16.), cx)),
                )
                .child(details)
                .into_any_element()
        } else {
            v_flex()
                .p_4()
                .gap_3()
                .child(self.picture(px(150.), cx))
                .child(details)
                .into_any_element()
        };

        card::frame(
            Head {
                id: "dashboard-look",
                icon: "icons/palette.svg",
                title: "Look",
                accent: Area::Themes.accent(cx),
                note: None,
                link: Some(Link::Page("Themes", ActivePage::Themes)),
            },
            body,
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{background_name, palette_of};

    #[test]
    fn a_background_is_named_without_its_order_number() {
        assert_eq!(
            background_name(Path::new("/t/backgrounds/2-sunset-drive.mp4")),
            "Sunset drive"
        );
        assert_eq!(
            background_name(Path::new("ocean_waves.webm")),
            "Ocean waves"
        );
        assert_eq!(background_name(Path::new("1.png")), "1");
    }

    #[test]
    fn the_palette_is_the_named_swatches_in_order_and_the_mode() {
        let resolved = "accent\t#33A1FF\nbackground\t#0F0F19\nmode\tdark\nred\t#FF3366\nmuted\t#888888\nforeground\tnone\n";
        let (palette, mode) = palette_of(resolved);
        assert_eq!(
            palette,
            vec![
                ("background".to_string(), "#0F0F19".to_string()),
                ("accent".to_string(), "#33A1FF".to_string()),
                ("red".to_string(), "#FF3366".to_string()),
            ]
        );
        assert_eq!(mode, Some("Dark"));
        assert_eq!(palette_of("").1, None);
    }
}
