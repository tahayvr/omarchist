// Keycap-style chips for a chord: [Super] + [Shift] + [K].
//
// Uses `Kbd::label` so Hyprland keeps Linux "Super" naming while sharing
// gpui-component's exact keycap styling everywhere in the app.
use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::{ActiveTheme, h_flex, kbd::Kbd};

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
    let count = labels.len();

    h_flex()
        .gap_1()
        .items_center()
        .flex_wrap()
        .children(labels.iter().enumerate().flat_map(|(ix, label)| {
            let chip = Kbd::label(label.clone())
                .when(muted, |k| k.text_color(theme.muted_foreground))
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
