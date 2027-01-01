# Omarchist — Developer Guide

## Build, Test & Lint

```bash
cargo check --profile dev-fast     # Fast typecheck with optimized deps
cargo run --profile dev-fast       # Day-to-day run (`just run`)
cargo test                         # Full unit + headless UI test suite
cargo test --lib                   # Unit tests + live Omarchy/Hyprland audits
cargo test --test keyboard_nav     # Headless keyboard & dialog tests
cargo test --test flows_ui         # Headless flow editor & catalog tests
cargo test --test software_ui      # Headless software store tests
cargo test --profile dev-fast --test frame_cost -- --ignored --nocapture
cargo clippy
cargo fmt
```

## Tech Stack & Pinning

- **Rust:** Edition 2024, Toolchain `1.100.0` (`rust-toolchain.toml`, required by GPUI Kit macros using `str::trim_prefix`).
- **UI:** `gpui = "=0.3.0"`, `gpui_platform = "=0.3.0"` (`wayland`, `x11`), and GPUI Kit `=1.0.0` (`gpui-component`, `gpui-base`, `gpui-kit`, `gpui-kit-assets`). Every `gpui*` crate is pinned with `=` and must be bumped together to match `gpui-base`'s exact dependency versions.
- **Target OS:** Omarchy Linux v4 (Quattro), `4.6+` (latest upstream `omacom/omarchy` `v4.6.3`; `$OMARCHY_PATH`, default `/usr/share/omarchy`; canonical paths live in `src/system/omarchy_paths.rs`). Runs a unified **Quickshell** (QtQuick/QML) shell (`shell.json`, modular bar, dock, launcher, notifications, OSD, lock/idle, wallpaper, QML plugins) — **no Waybar, Walker, Mako, SwayOSD, hyprlock, hypridle, or swaybg** — and Lua Hyprland config (`~/.config/hypr/hyprland.lua`).

## Configuration Directories

Never mix these two directories:
- **`~/.config/omarchy/`** — Owned by Omarchy OS (`themes/`, `shell.json`, `plugins/`, `hooks/`, `extensions/`). Stock themes in `$OMARCHY_PATH/themes/` and git-cloned community themes (`.git` present) are read-only in Omarchist; users customize them by duplicating into a new Omarchist theme (`omarchist.json` present, no `.git`).
- **`~/.config/omarchist/`** — Owned by Omarchist (`settings.json`, `hyprland/state.json`, `hyprland/keybinds.json`, `flows/*.toml`, `templates/*.flow.toml`). Always use `dirs::home_dir().join(".config")` (never `dirs::config_dir()`), and write all owned state files through `src/system/fs.rs::write_atomic`. `defaults/omarchist/settings.json` must match `SettingsConfig::default()`.

## Core Architectural Rules

1. **Module Layout & Errors**:
   - Use named parent files (`src/ui.rs`, `src/system.rs`), never `mod.rs`.
   - Imports order: `std`, external crates, `crate::`.
   - Fallible `system/` and `shell/` code returns `crate::error::Result<T>` (`src/error.rs` `thiserror` enum; spell out `crate::error::Result<T>` when `gpui::*` is in scope). Never `Result<T, String>`.
   - Never log user-typed secrets, flow variable values, clipboard/selection contents, or prompt answers (`src/system/logging.rs`).

2. **State, Events & Render Purity**:
   - Cross-component events go through the `AppEvents` global (`src/ui/app_events.rs`: `emit` / `emit_async`), drained by `MainWindowView`.
   - Only the window root wraps `MainWindowView` in `gpui_component::Root`; pages are plain `AnyView`s created lazily on first visit.
   - Keep `Render::render` pure and fast: never perform filesystem I/O, spawn subprocesses, create `Entity` subscriptions, or call `.update(...)` on child entities inside `render()`.
   - Virtualize scrollable card/row collections with `gpui::list` (`ListState`) or `DataTable`, pre-fold search strings on load, and route wallpaper previews through `src/system/themes/thumbnails.rs` (GPUI decodes raw images at native 4K/8K resolution and retains them).
   - Run background tasks on `cx.background_spawn` (not `smol::unblock`) so headless tests can drive the executor deterministically; gate live polling loops on `ui::visibility::window_shown(cx)` and start background loops only from `main.rs`.

3. **Shortcuts, Focus & UI Conventions**:
   - Register every keybinding exclusively in `src/ui/shortcuts.rs` (`SHORTCUTS`). Never bind bare printable keys in contexts that can contain an `Input`.
   - GPUI `FocusHandle` is the sole focus source of truth (`src/ui/focus.rs`). Composites (sidebar, grids, step tree, tables) are a single tab stop with roving arrow keys; pages implement `focus_entry(&self, window, cx)`; dialogs use `focus::dialog_body` and `open_confirm_dialog`.
   - Dispatch actions on a specific `FocusHandle` (`this.focus_handle.dispatch_action(...)`), never `window.dispatch_action(...)`.
   - UI style: sentence case for controls/buttons/menus, uppercase section headings via `ui::heading::section`, semantic area accents via `ui::palette` (no hardcoded `rgb(..)`), `ui::toolbar` headers (320 px `SEARCH_WIDTH`), `ui::explain` hover cards instead of inline help prose, `ui::notify` bottom-right toasts instead of inline status messages, `ui::text::selectable` for displayed values, and sidebar-aware responsive layouts via `ui::breakpoints::content_width(window, cx)` at `<640`, `<768`, `<1024`, `>=1024` px (never hide overflow with `overflow_x_hidden()`).

## Subsystem Contracts

- **Themes (`src/system/themes/`, `src/ui/theme_edit_page/`)**:
  - `colors.toml` is the sole source of truth (`ColorsConfig` semantic keys + optional shades, splash, `icon_*` roles, and Hyprland border overrides); Omarchy's `omarchy-theme-set-templates` generates per-app configs.
  - Tabs save via `theme_management::update_theme(name, |t| ...)` under a per-theme lock. Re-applying the active theme uses `omarchy-theme-refresh` unless its active background symlink is broken.
- **Hyprland & Omarchy Config (`src/system/hyprland_config/`, `src/system/omarchy_settings.rs`, `src/ui/config_page/`)**:
  - Never parse or edit user Lua files other than idempotently ensuring `require("hypr.omarchist")` appears **after** `require("default.hypr.toggles")` in `~/.config/hypr/hyprland.lua` (`hypr_setup.rs`), so Omarchy defaults and toggles form the baseline while explicit Omarchist user overrides (`state.json` -> write-only `~/.config/hypr/omarchist.lua`) always take precedence.
  - Omarchy settings read/write through `Omarchy` scripts or `shell.json` (`Backing`), audited against installed binaries and `hyprctl descriptions -j`. Renamed upstream scripts are normalized through `src/system/omarchy_commands.rs`.
- **Keybinds (`src/system/keybinds/`, `src/ui/keybinds_page/`)**:
  - Evaluates `hyprland.lua` in a read-only `lua -E` sandbox (`scan.lua`, shared via `replay::SCAN_CACHE`).
  - User overrides live in `keybinds.json` (`overrides.rs`), validated against literal-only `hl.dsp.*` / `o.workspaces.*` calls before rendering into `omarchist.lua`. Keybinds emit Omarchy 4.6's zero-fork `hl.dsp.global("omarchy:...")` and `o.workspaces.*` forms via `Action::bind_dispatcher()`, while Flow steps use `Action::dispatcher()`.
  - Keystroke recording switches Hyprland into the `omarchist-recording` submap and resets it on blur, drop, startup, quit, and panic (`submap.rs`).
- **Flows & Bar Widget (`src/system/flows/`, `src/ui/flows_page/`, `defaults/plugin/tahayvr.omarchist/`)**:
  - Flows are `~/.config/omarchist/flows/<id>.toml`. Variable substitution (`vars.rs`) passes values via `OMARCHIST_VAR_n` env vars or escaped Lua string literals—never interpolated as executable code.
  - Third-party imports (`share.rs`) and catalog updates (`catalog.rs`, Ed25519 + SHA-256 verified) require user save/review before running.
  - Bump `defaults/plugin/tahayvr.omarchist/manifest.json` whenever `BarWidget.qml` changes so `bar_widget::ensure_current` updates user installs; add a cleanup step in `src/system/uninstall.rs` for any new file written outside `~/.config/omarchist`.

## Key Entry Points

- Startup & single-instance socket: `src/main.rs`, `src/cli.rs`, `src/system/instance.rs`
- Main window, lazy routing & Omnibox: `src/ui/app_view.rs`, `src/ui/dialogs/command_palette.rs`, `src/ui/shortcuts.rs`
- Dashboard: `src/ui/dashboard_page/`
- Themes & Designer: `src/system/themes/`, `src/ui/themes_page/`, `src/ui/theme_edit_page/`
- Configuration, Shell, Monitors & Window Rules: `src/system/hyprland_config/`, `src/system/shell_config.rs`, `src/ui/config_page/`
- Keybinds: `src/system/keybinds/`, `src/ui/keybinds_page/`
- Flows & Automations: `src/system/flows/`, `src/ui/flows_page/`
- Software Store: `src/system/software_catalog.rs`, `src/ui/software_page/`
