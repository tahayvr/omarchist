// Keycap-style chips for a chord: [Super] + [Shift] + [K].
//
// gpui-component's `Kbd` labels the platform modifier "Win" on Linux, which
// is wrong for Hyprland, so chords get their own renderer.
use gpui::*;
use gpui_component::{ActiveTheme, h_flex};

use crate::system::keybinds::chord::{Chord, ModMask};
use crate::system::keybinds::keymap::chord_display_parts;

pub fn chord_chips(chord: &Chord, muted: bool, cx: &App) -> AnyElement {
    let labels: Vec<SharedString> = chord_display_parts(chord)
        .into_iter()
        .map(SharedString::from)
        .collect();
    chips(&labels, muted, cx)
}

/// Chips for modifiers only, used while the recorder waits for a key.
pub fn modifier_chips(mods: ModMask, cx: &App) -> AnyElement {
    let labels: Vec<SharedString> = mods
        .names()
        .into_iter()
        .map(|name| match name {
            "SUPER" => "Super".into(),
            "SHIFT" => "Shift".into(),
            "CTRL" => "Ctrl".into(),
            "ALT" => "Alt".into(),
            other => SharedString::from(other.to_string()),
        })
        .collect();
    chips(&labels, true, cx)
}

/// Chips for labels made ahead (the Keybinds table keeps each row's).
pub fn chips(labels: &[SharedString], muted: bool, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let text_color = if muted {
        theme.muted_foreground
    } else {
        theme.foreground
    };
    let count = labels.len();

    h_flex()
        .gap_1()
        .items_center()
        .flex_wrap()
        .children(labels.iter().enumerate().flat_map(|(ix, label)| {
            let chip = div()
                .px_1p5()
                .py_0p5()
                .min_w(px(22.))
                .text_center()
                .rounded(theme.radius)
                .border_1()
                .border_color(theme.border)
                .bg(theme.background)
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(text_color)
                .child(label.clone())
                .into_any_element();
            let separator = (ix + 1 < count).then(|| {
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("+")
                    .into_any_element()
            });
            std::iter::once(chip).chain(separator)
        }))
        .into_any_element()
}
