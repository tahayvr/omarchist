---
outline: deep
---

# Appearance

The **Appearance** page is the first page under **Omarchy** on the Configuration page (<kbd>Ctrl</kbd> + <kbd>2</kbd>). It holds what Omarchy's own **Appearance** menu sets, besides the theme, the background, and the font (you pick those on the [Themes](/theming/) page) and the bar and dock (on their own pages).

Every row runs Omarchy's own script for it, so a change here is the same as picking the entry in Omarchy's menu, and the page follows a change you make from the menu or a keybind while it is open. Omarchist stores none of these values itself, so there is no reset button.

## Windows

| Setting | What it does | Omarchy's script |
| --- | --- | --- |
| **Window Corners** | **Theme** keeps the corners the theme sets. **Sharp** and **Rounded** override them for every theme. | `omarchy-hyprland-corners` |
| **Window Transparency** | **Opaque** makes every window solid, **Transparent** is Omarchy's usual look, and **Glassy** makes every window see-through over a frosted blur. Changing it restarts your terminals so they pick it up. | `omarchy-hyprland-window-transparency` |
| **No Gaps** | Removes the gaps, the borders, and the rounding. | `omarchy-hyprland-toggle window-no-gaps` |
| **Square Single Window** | Keeps a window that is alone on a workspace square, instead of stretched across a wide screen. | `omarchy-hyprland-toggle single-window-aspect-ratio` |
| **Full-Screen Desktop** | Hides the bar and removes the gaps together. It is on when both are. | `omarchy-toggle-fullscreen-desktop` |

## Motion

| Setting | What it does | Omarchy's script |
| --- | --- | --- |
| **No Animations** | Turns off animations, blur, and shadows, for a machine that draws without a GPU, such as a virtual machine. On such a machine Omarchy turns them off by itself, and this switch shows that. | `omarchy-toggle-animations` |

## Workspaces

| Setting | What it does | Omarchy's script |
| --- | --- | --- |
| **Default Layout** | **Tiling**, **Floating**, or **Scrolling** for every workspace that has no layout of its own. A workspace with windows on it keeps the layout it has, so changing the default never rearranges your work. | `omarchy-hyprland-workspace-layout-default` |

The default layout wins over the **Layout** setting on the Hyprland **General** page.

## Icons and backgrounds

| Setting | What it does | Omarchy's script |
| --- | --- | --- |
| **Icon Set** | The set of app icons, drawn in your theme's colors. **Original** shows every app's own icon. Sets you add to `~/.config/omarchy/icons/` appear in the list. | `omarchy-icons-set` |
| **Background Intros** | Plays a video background's intro before its loop. | `omarchy-theme-bg-intro` |

## Branding

The About window and the screensaver each show a logo drawn in text. For each one you can:

- **Edit…** the text in your default editor.
- **Choose…** a PNG or SVG image, which Omarchy turns into text.
- **Restore** Omarchy's own logo.

## Toggles that override Hyprland settings

**No Gaps**, **Square Single Window**, and **No Animations** are Omarchy toggles. Omarchy loads them after the settings you change on the Hyprland pages, so while one is on, it decides the values it sets. The Hyprland rows it overrides are disabled while it is on:

| Toggle | Disables these Hyprland rows |
| --- | --- |
| **No Gaps** | Border Size, Gaps In, Gaps Out (General), Rounding (Decoration) |
| **Square Single Window** | Aspect Ratio Width and Height (Layouts) |
| **No Animations** | Blur, Shadows, Animations (Decoration) |

**Window Corners** and **Window Transparency** override Hyprland settings too: **Sharp** sets the rounding to 0, **Rounded** sets the rounding and its power, and **Glassy** sets the blur's size, passes, and look. Those rows stay enabled, but while one of these choices is on, Omarchy's value is the one Hyprland uses.

Switch the toggle off, or pick **Theme** corners or **Transparent** windows, to let your own Hyprland settings apply again.
