---
outline: deep
---

# Hyprland

The **Configuration** page (<kbd>Ctrl</kbd> + <kbd>2</kbd>) sets Hyprland options without touching `hyprland.lua`. Changes apply immediately, and the search box filters every section at once. Hover a setting's name to read what it does. A number field's − and + buttons and the <kbd>↑</kbd> and <kbd>↓</kbd> keys move it by one step, sized for the setting (pixels by 1, opacity by 0.05, delays by 50 ms), and apply at once. A value you type applies when you press <kbd>Enter</kbd> or leave the field.

<img src="/images/config-light.webp" alt="Configuration page" class="screenshot light-only">
<img src="/images/config-dark.webp" alt="Configuration page" class="screenshot dark-only">

| Section | Settings |
| --- | --- |
| **General** | Border size and grab area, gaps (in, out, floating, workspaces), the layout (Dwindle, Master, Scrolling, or Monocle), tearing, and floating-window snapping. |
| **Decoration** | Corner rounding, opacity, dimming, blur and Hyprland's blur variants (frost, acrylic, aurora, and more), shadows, glow, motion blur, and animations. |
| **Layouts** | Single-window aspect ratio, and every option of the Dwindle, Master, and Scrolling layouts. |
| **Keyboard** | Layout (set system-wide through `localectl`, so Omarchy's own layout logic applies), Num Lock on start, keybinds by symbol, repeat rate and delay. |
| **Mouse** | Sensitivity and acceleration, scrolling, and how the pointer changes focus. |
| **Touchpad** | Tapping, clicking, and scrolling. |
| **Groups** | Window grouping behaviour and the group bar. |
| **Cursor** | Hiding, warping, and zooming the pointer. |
| **Windows** | Focus, workspaces, moving focus, and keybind and drag behaviour. |
| **Window Rules** | Visual rule builder for floating, opacity, size, workspace, and matching rules, plus a live running-window inspector to inspect open windows. |
| **System** | Adaptive sync and direct scanout, HDR, display wake, the not-responding dialog, and XWayland. |

## Omarchy settings

Below the Hyprland pages, the list continues with Omarchy's own settings. These read and write through Omarchy's scripts and files, so a change here is the same as the matching entry of Omarchy's menu, and there is no reset button because nothing is stored twice.

| Page | Settings |
| --- | --- |
| **Appearance** | Window corners and transparency, no gaps, square single window, full-screen desktop, animations, the default workspace layout, the icon set, background intros, and the About and screensaver logos. See [Appearance](/configuring/appearance). |
| **Lock & Idle** | Seconds before the screensaver and the lock, stay awake, screensaver on or off, Suspend in the system menu, and a Lock button. |
| **Power** | The power profile on power and on battery, the battery percentage in the bar, the battery's charge limit, the hybrid GPU switch, and hibernation. |
| **Notifications** | Do not disturb and crash capture. |
| **Default Apps** | The browser, terminal, editor, and dictation; only installed browsers, terminals, and editors are offered, and picking a dictation app installs it. |
| **Fonts** | The monospace font and the text size for the shell, GTK apps, and terminals. |
| **Displays** | Visual **Monitors** layout canvas, plus the focused monitor's resolution, rotation, and scale, night light and its temperature, and the laptop display. |
| **Devices** | Touchpad, touchscreen, what the keyboard's top row sends (media keys or F1 to F12), and Bluetooth. |
| **Network** | The Wi-Fi radio and band, the DNS provider, custom DNS servers, and the computer's name. |
| **Security** | Fingerprint, FIDO2 key, passwordless sudo, passwordless login, Secure Boot, the SSH server and agent, and sudoless Docker each show whether they are set up and open Omarchy's terminal to set them up or remove them. **Git Identity** sets the name and email on your commits. |
| **Updates & Resets** | The package channel, the kernel that boots by default, a snapshot, firmware updates, restarts of audio, Wi-Fi, Bluetooth, the trackpad, and the shell, and resets of the Hyprland, shell, dock, night light, and tmux configs. |
| **Bar** | Show the bar, its position, its background (solid, glass, or none), and its widgets: which, where, in what order, and each one's settings. See [Bar, Dock, and Plugins](./shell). |
| **Dock** | When the dock shows, its position and background, and the pinned apps in order. |
| **Plugins** | Every shell plugin on or off; add one from git, update or remove one you added. |
| **Region** | The language, how dates and numbers are written (**Formats**, type to search), the timezone and **Automatic Time**, and the edition (global or China). |

Pages show only what applies to this machine: laptop-only rows appear on laptops, the fingerprint row when a reader is present, the charge limit when the battery supports one, **Top Row** when Linux sets your keyboard's Fn lock, **Passwordless Login** when your disk is encrypted, and **Show Suspend** and **Hibernation** unless Omarchy turned sleep off. Settings that need your password or a confirmation open in Omarchy's floating terminal, the same as from the menu. Changing the timezone, automatic time, the top row, or the edition asks for your password there; the language, formats, kernel, and DNS ask on screen when they need it.

The **Displays** rows work on the monitor that has focus, the same as Omarchy's monitor keys. A resolution you pick runs at the fastest refresh rate the monitor offers at that size, and Omarchy remembers resolution, rotation, and scale for that monitor.

When you pick **Custom DNS**, you type your servers in the terminal. The **DNS** row then reads **Custom**.

## Settings you changed

Every setting starts at the value Omarchy gives it, or the value your own `looknfeel.lua` and `input.lua` set. When you change one, a reset button <span class="icon-inline icon-inline-rotate-ccw"></span> appears next to it. Its tooltip shows the value Omarchy uses, and clicking it puts the setting back under Omarchy's control. Setting a value back by hand does the same.

Settings you have not changed keep following Omarchy, so an Omarchy update that changes a default reaches you.

Omarchy's own toggles on the **Appearance** page override Hyprland fields while they are on: **No Gaps** (gaps, border, and rounding), **Square Single Window** (the single-window aspect ratio), and **No Animations** (animations, blur, and shadows). The fields they override are disabled while the toggle is on. See [Toggles that override Hyprland settings](/configuring/appearance#toggles-that-override-hyprland-settings).

The page leaves out Hyprland options that do nothing on Omarchy (the default wallpaper and splash, workspace swipe without a gesture, swallowing without a pattern), options that would break it (auto reload, lock-screen recovery, permission enforcement), and driver and debugging knobs.

## How it works

Omarchist keeps only the settings you changed, in `~/.config/omarchist/hyprland/state.json`, and writes them as `hl.config` calls into `~/.config/hypr/omarchist.lua`, which your `hyprland.lua` loads after Omarchy's defaults and toggles. The first time Omarchist runs, it ensures `require("hypr.omarchist")` appears in your `hyprland.lua` **after** `require("default.hypr.toggles")`, so Omarchy defaults and toggles form the baseline while your explicit Omarchist overrides always take precedence. It never changes anything else in your own config files.

To know what a setting goes back to, Omarchist evaluates your `hyprland.lua` with a stub of Hyprland's `hl` API and records every `hl.config` call except its own file, the same way the Keybinds page reads your keybinds. This needs the `lua` interpreter, which Omarchy installs.

Omarchist 1.x stored the whole configuration, which pinned Omarchy's values in `omarchist.lua`. On first start, Omarchist 2 keeps only the settings that differ from what Omarchy and Hyprland set, and leaves the old file next to the new one as `state.json.legacy`.
