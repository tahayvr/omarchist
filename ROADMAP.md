# Omarchist Roadmap (Omarchy v4.6+)

Strategic backlog of high-leverage features tailored to **Omarchy v4.6.3+** (unified **Quickshell** shell via `shell.json`, modular bar/dock, QML plugins, animated wallpaper `intros/`/`loops/`, and Lua Hyprland config `~/.config/hypr/hyprland.lua`).

Focus: make Omarchist the **visual studio, safety net, and automation layer** for Omarchy without duplicating what Quickshell already owns (e.g., `Super+Space` launcher).

---

## 1. Desktop Profiles, Snapshots & Time-Travel Rollback
*Highest daily impact — turns siloed settings into switchable, reversible setups.*

- [ ] **Atomic Profiles** (*Work*, *Docked*, *Battery/Travel*, *Minimal*, *Gaming*): bundle active Theme + Hyprland overrides (`state.json`) + Monitor layout + `shell.json` bar/dock layout + Keybinds (`keybinds.json`) into named presets that switch in one click.
- [ ] **Flow-Triggered Profile Switching**: allow Flows to switch Profiles automatically (e.g., plugging in an external monitor switches to *Docked*, dropping on battery switches to *Battery*).
- [ ] **Change History & `Diff` Drawer**: snapshot every write to `omarchist.lua`, `shell.json`, and theme `colors.toml`; surface a drawer using GPUI Kit's `Diff` widget with one-click Undo/Rollback.
- [ ] **Portable Setup Sync**: export/import the entire Omarchist setup (themes, flows, profiles, overrides) as a signed archive or Git-backed dotfiles repo for fast machine migration.

**Key touchpoints:** `src/system/hyprland_config/`, `src/system/shell_config.rs`, `src/system/keybinds/overrides.rs`, `src/system/themes/`, `src/ui/dialogs/`.

---

## 2. Deep Quickshell Integration
*Feel native to Omarchy v4 by living inside the Quickshell bar instead of duplicating the launcher.*

- [ ] **Rich Bar Widget Popover (`tahayvr.omarchist`)**: evolve `defaults/plugin/tahayvr.omarchist/BarWidget.qml` into a native QML popup card showing pinned Flows (with live progress/cancel), active Profile switcher, and quick Theme/Wallpaper switcher without opening the full GPUI window. Remember to bump `defaults/plugin/tahayvr.omarchist/manifest.json` on every QML change.
- [ ] **Drag-and-Drop Bar & Dock Zone Editor**: upgrade `bar_layout.rs` / `dock_pins.rs` into a visual zone editor (drag widgets across left/center/right bar zones and dock pins, edit plugin schema properties live).
- [ ] **Community Quickshell Plugin Browser**: browse, inspect QML code/permissions, install, enable/disable, and update plugins under `~/.config/omarchy/plugins/`.

**Key touchpoints:** `defaults/plugin/tahayvr.omarchist/`, `src/system/bar_widget.rs`, `src/system/shell_config.rs`, `src/ui/config_page/shell_views/bar_layout.rs`.

---

## 3. Live Visual Studios with Real Safety Nets
*Bring "see it before you commit" preview and instant rollback to the trickiest Hyprland areas.*

- [ ] **Monitor Canvas Drag-and-Drop + 15s Auto-Revert**: true pointer drag-and-drop monitor positioning with edge snapping, plus live apply guarded by a **15-second "Keep these display settings?" countdown** so a bad resolution/scale can never strand you.
- [ ] **Window Rules "Pick a Window"**: click-to-capture crosshair (querying `hyprctl -j clients`) that auto-fills `class`, `title`, size, float, opacity, and workspace from any open window.
- [ ] **Live Rule Match Indicators**: show badges on each rule indicating which *currently open* windows match it right now.
- [ ] **Side-by-Side Keybind Conflict Resolver**: when chords collide, present both bindings side-by-side with one-click *Keep Omarchy default* / *Keep mine* / *Rebind* from both the `Conflicts` filter and the Dashboard conflict notice.

**Key touchpoints:** `src/ui/config_page/shell_views/monitors.rs`, `src/ui/config_page/shell_views/window_rules.rs`, `src/ui/keybinds_page/`.

---

## 4. Theme Foundry for Omarchy v4
*Build specifically around `colors.toml`, Omarchy's generated `icon_*` roles, and animated wallpapers.*

- [ ] **Full Omarchy Quickshell Preview**: expand `ColorsTab`'s live preview to render realistic Quickshell surfaces — top bar, workspace dock with generated `icon_*` app icons, notification card, terminal ANSI output, and code editor syntax — updating live on every tweak.
- [ ] **Color Harmony Generator + Auto-Contrast Repair**: generate a complete palette from a single seed color or wallpaper (Analogous / Complementary / Triad / Monochrome) with a one-click **WCAG AA/AAA contrast repair** that nudges foreground, muted, and selection shades automatically.
- [ ] **Animated Wallpaper Clip Studio**: built-in `ffmpeg`-powered trimming/conversion right inside `BackgroundsTab` to turn short videos into properly sized Omarchy `intros/` and `loops/` clips.
- [ ] **Community Theme Gallery**: browse, preview, and fork community themes (duplicating into editable Omarchist themes) without manually pasting Git URLs.

**Key touchpoints:** `src/system/themes/`, `src/ui/theme_edit_page/colors_tab.rs`, `src/ui/theme_edit_page/backgrounds_tab.rs`, `src/ui/themes_page/`.

---

## 5. Self-Healing "Fix It For Me" System Health
*Upgrade `Needs Attention` from passive alerts to one-click inline remediation.*

- [ ] **Inline Auto-Remediation Actions**: attach direct **Fix** actions to attention rows:
  - Restore `require("hypr.omarchist")` after `require("default.hypr.toggles")`
  - Prune stale keybind overrides
  - Install missing Flow dependencies
  - Repair broken active wallpaper symlink
- [ ] **Diagnostics & Crash Drawer**: surface `hyprctl configerrors`, recent `coredumpctl` crashes, and Omarchy update changelogs with one-click anonymized bug-report export (respecting `src/system/logging.rs` redaction rules).

**Key touchpoints:** `src/ui/dashboard_page/attention_card.rs`, `src/system/config/hypr_setup.rs`, `src/system/logging.rs`.

---

## 6. Event-Driven Flows & Frame-1 Instant Feel
*Deepen automation triggers and eliminate startup flicker.*

- [ ] **Richer OS Event Triggers**: trigger Flows on monitor hotplug, Wi-Fi SSID change, AC/battery switch, Bluetooth device connect, theme change, and Omarchy hooks (`~/.config/omarchy/hooks/`).
- [ ] **Flow Dry-Run / Preview Mode**: show resolved variables and commands before executing any Flow.
- [ ] **Automation Activity Timeline**: chronological log of when automations fired, what triggered them, and outcome/duration.
- [ ] **Zero-Flash Warm Start**: cache the last Dashboard / Theme / Keybinds snapshot to disk so Frame 1 paints real data immediately with zero `Skeleton` flicker, then reconciles live state in the background.
- [ ] **Clickable Dashboard Telemetry & Workspaces**: clicking CPU/Memory sparklines expands top processes + battery wattage/time-remaining; add a compact live **Workspaces** strip (click to jump/focus).

**Key touchpoints:** `src/system/flows/`, `src/ui/flows_page/`, `src/ui/dashboard_page/system_card.rs`, `src/ui/dashboard_page/dashboard_view.rs`.

---

## Suggested Starting Order
1. **#1 Profiles + Change History / `Diff` Rollback**
2. **#2 Rich Quickshell Bar Popover + Visual Bar/Dock/Plugin Studio**
3. **#3 Monitor 15s Rollback + Window Picker + Keybind Conflict Resolver**
4. **#4 Theme Foundry (Quickshell Preview, Contrast Repair, Clip Studio)**
5. **#5 Self-Healing System Health & Diagnostics**
6. **#6 Event-Driven Flows & Warm Start**
