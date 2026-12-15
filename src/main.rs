use gpui::{App, AppContext, WindowOptions};
use gpui_component::{Root, TitleBar};
use omarchist::cli::{CliArgs, ViewOption};
use omarchist::system::config::config_setup;
use omarchist::system::config::hypr_setup;
use omarchist::system::instance;
use omarchist::system::logging;
use omarchist::system::omarchy_paths;
use omarchist::system::ui_theme_watcher;
use omarchist::ui::app_events::{self, AppEvent, AppEvents};
use omarchist::ui::app_view::ActivePage;
use omarchist::ui::menu::app_menu;
use omarchist::{CombinedAssets, MainTitleBar, MainWindowView, OmarchyUpdates};
use std::process::ExitCode;

/// The page to open: `--view` wins, then the startup page set in Settings
/// (or the page shown last), then the Dashboard. `--view settings` and
/// `--view omarchy` open their dialog over the startup page.
fn cli_args_to_active_page(args: &CliArgs, settings: &config_setup::SettingsSchema) -> ActivePage {
    match args.view {
        Some(ViewOption::Dashboard) => ActivePage::Dashboard,
        Some(ViewOption::Config) => ActivePage::Configuration,
        Some(ViewOption::Keybinds) => ActivePage::Keybinds,
        Some(ViewOption::Flows) => ActivePage::Flows,
        Some(ViewOption::Software) => ActivePage::Software,
        Some(ViewOption::About) => ActivePage::About,
        Some(ViewOption::Themes) => {
            if let Some(ref theme_name) = args.theme {
                ActivePage::ThemeEdit(theme_name.clone())
            } else {
                ActivePage::Themes
            }
        }
        Some(ViewOption::Settings | ViewOption::Omarchy) | None => {
            let name = match settings.settings.startup_page.as_str() {
                "last" => settings.metadata.last_page.as_deref().unwrap_or("themes"),
                name => name,
            };
            ActivePage::from_view_name(name).unwrap_or(ActivePage::Dashboard)
        }
    }
}

/// Saves the "Look" in Settings and applies it: a forced light or dark
/// mode, or `omarchy` to follow the desktop theme again.
fn set_theme_mode(mode: &str, cx: &mut App) {
    let mode = mode.to_string();
    if let Err(e) = config_setup::update_settings(move |s| s.theme_mode = mode.clone()) {
        log::error!("Failed to save the appearance setting: {e}");
    }
    ui_theme_watcher::apply_ui_theme(cx);
    cx.refresh_windows();
}

/// Answers other launches over the instance socket: brings the window
/// forward and navigates to the requested page.
fn serve_open_requests(listener: std::os::unix::net::UnixListener, cx: &mut App) {
    let listener = std::sync::Arc::new(listener);
    cx.spawn(async move |cx| {
        loop {
            let accepting = listener.clone();
            let request = match cx
                .background_spawn(async move { instance::accept(&accepting) })
                .await
            {
                instance::Accepted::Request(request) => request,
                // A peer that sent nothing usable must not stop the server,
                // or every later launch opens another window.
                instance::Accepted::Rejected => continue,
                instance::Accepted::Gone => break,
            };
            // A stop is answered without the window coming forward: the
            // bar widget and `flow stop` ask for one.
            if let Some(id) = request.stop {
                omarchist::system::flows::running::stop_local(&id);
                continue;
            }
            let dialog = match request.view.as_deref() {
                Some("settings") => Some(AppEvent::OpenSettings),
                Some("omarchy") => Some(AppEvent::OpenOmarchy),
                _ => None,
            };
            let page = match (request.view.as_deref(), request.theme) {
                (Some("themes"), Some(theme)) => Some(ActivePage::ThemeEdit(theme)),
                (Some(view), _) => ActivePage::from_view_name(view),
                (None, _) => None,
            };
            cx.update(|cx| {
                if let Some(page) = page {
                    app_events::emit(cx, AppEvent::Navigate(page));
                }
                if let Some(dialog) = dialog {
                    app_events::emit(cx, dialog);
                }
                for window in cx.windows() {
                    let _ = window.update(cx, |_, window, _| window.activate_window());
                }
            });
        }
    })
    .detach();
}

fn load_custom_fonts(cx: &mut App) {
    let font_data = match cx
        .asset_source()
        .load("fonts/JetBrainsMonoNerdFontMono-Regular.ttf")
    {
        Ok(Some(data)) => data,
        Ok(None) => {
            log::error!("Font file not found in assets");
            return;
        }
        Err(err) => {
            log::error!("Failed to load font: {}", err);
            return;
        }
    };

    if let Err(err) = cx.text_system().add_fonts(vec![font_data]) {
        log::error!("Failed to add font: {}", err);
    }
}

fn main() -> ExitCode {
    let cli_args = CliArgs::parse_args();
    let role = cli_args
        .command
        .as_ref()
        .map_or(logging::Role::App, |command| command.log_role());
    logging::init(role);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let started = format!(
        "Omarchist {} started{}{}",
        env!("CARGO_PKG_VERSION"),
        if args.is_empty() { "" } else { ": " },
        args.join(" ")
    );
    match role {
        logging::Role::App | logging::Role::Service => log::info!("{started}"),
        _ => log::debug!("{started}"),
    }

    // Subcommands such as `omarchist flow run` never open the window.
    if let Some(command) = &cli_args.command {
        return omarchist::cli::run_command(command);
    }

    // A running window takes the request instead of a second window opening.
    let request = instance::OpenRequest {
        stop: None,
        view: cli_args.view.map(|view| view.name().to_string()),
        theme: cli_args.theme.clone(),
    };
    if instance::forward(&request) {
        log::info!("handed the request to the running window");
        return ExitCode::SUCCESS;
    }
    // Own the socket before the window exists, so two launches in the same
    // instant cannot both open a window: the one that loses the bind hands
    // its request to the winner.
    let listener = match instance::listen() {
        instance::Listen::Bound(listener) => Some(listener),
        instance::Listen::Taken => {
            if instance::forward(&request) {
                return ExitCode::SUCCESS;
            }
            None
        }
        instance::Listen::Unavailable => None,
    };

    let app = gpui_platform::application().with_assets(CombinedAssets::new());

    app.run(move |cx| {
        if let Err(e) = config_setup::ensure_config() {
            log::error!("Failed to initialize config: {}", e);
        }
        let settings = config_setup::read_settings().unwrap_or_else(|e| {
            log::error!("Failed to read settings: {e}");
            config_setup::SettingsSchema {
                version: String::new(),
                settings: config_setup::SettingsConfig::default(),
                metadata: config_setup::Metadata::default(),
            }
        });
        let initial_page = cli_args_to_active_page(&cli_args, &settings);

        // On anything but Quattro the Hyprland hook and the bar plugin
        // would only damage a config they do not understand; the window
        // opens and says so instead.
        let quattro = omarchy_paths::is_quattro_installed();

        cx.set_global(AppEvents::default());
        // Nothing in the first frame needs the hook, so it is checked off
        // the UI thread. Every later write of `omarchist.lua` (a page's
        // save) takes the lock this one holds, so it cannot be undone.
        if quattro {
            cx.spawn(async move |cx| {
                let added = cx
                    .background_spawn(async { hypr_setup::ensure_hypr_source() })
                    .await;
                match added {
                    Ok(true) => {
                        log::info!("Added the omarchist require line to hyprland.lua");
                        // Needs attention may have read the file before.
                        app_events::emit_async(cx, AppEvent::RefreshDashboard);
                    }
                    Ok(false) => {}
                    Err(e) => log::error!("Failed to set up Hyprland config: {}", e),
                }
            })
            .detach();
        }
        // Drained with the first frame, once the window's dialog layer exists.
        match cli_args.view {
            Some(ViewOption::Settings) => app_events::emit(cx, AppEvent::OpenSettings),
            Some(ViewOption::Omarchy) => app_events::emit(cx, AppEvent::OpenOmarchy),
            _ => {}
        }
        if let Some(listener) = listener {
            serve_open_requests(listener, cx);
        }
        // The bar's layout says whether the widget is on, whatever the
        // setting last recorded (`omarchy bar` changes the layout too);
        // `ensure_current` reads it off the UI thread and does nothing
        // when the widget is not in the layout.
        if quattro {
            cx.spawn(async move |cx| {
                let refreshed = cx
                    .background_spawn(async { omarchist::system::bar_widget::ensure_current() })
                    .await;
                match refreshed {
                    Ok(Some(version)) => omarchist::ui::app_events::emit_async(
                        cx,
                        AppEvent::Success(format!("Bar widget updated to {version}")),
                    ),
                    Ok(None) => {}
                    Err(e) => omarchist::ui::app_events::emit_async(
                        cx,
                        AppEvent::Error(format!("Could not refresh the bar widget: {e}")),
                    ),
                }
            })
            .detach();
        }
        // Launcher entries, startup hooks and the automations service name
        // the binary; keep them pointing at this one.
        std::thread::spawn(|| {
            if let Ok(flows) = omarchist::system::flows::store::load_flows()
                && let Err(e) = omarchist::system::flows::launcher::refresh_all(&flows)
            {
                log::error!("Failed to refresh the flow launcher entries: {e}");
            }
            if let Err(e) = omarchist::system::flows::service::refresh() {
                log::error!("Failed to refresh the automations service: {e}");
            }
        });
        gpui_component::init(cx);
        omarchist::ui::toasts::install(cx);
        load_custom_fonts(cx);
        ui_theme_watcher::apply_ui_theme(cx);
        ui_theme_watcher::spawn_ui_theme_watcher(cx);

        // The menu's light/dark switch is the "Look" in Settings; the
        // page re-reads the file when shown, so the two never disagree.
        cx.on_action(|_: &app_menu::SwitchToLight, cx: &mut App| {
            set_theme_mode("light", cx);
        });
        cx.on_action(|_: &app_menu::SwitchToDark, cx: &mut App| {
            set_theme_mode("dark", cx);
        });
        cx.on_action(|_: &app_menu::FollowOmarchy, cx: &mut App| {
            set_theme_mode("omarchy", cx);
        });
        cx.on_action(|_: &app_menu::Quit, cx: &mut App| {
            cx.quit();
        });
        cx.on_action(|action: &app_menu::SelectFont, cx: &mut App| {
            let font_size_str = match action.0 {
                14 => "small",
                16 => "medium",
                18 => "large",
                _ => "medium",
            };
            if let Err(e) = config_setup::update_font_size(font_size_str) {
                log::error!("Failed to save font size setting: {}", e);
            }
            ui_theme_watcher::apply_font_size(cx);
            cx.refresh_windows();
        });
        cx.on_action(|_: &app_menu::ToggleSidebar, cx: &mut App| {
            app_events::emit(cx, AppEvent::ToggleSidebar);
        });

        // Never leave Hyprland stuck in the keystroke-recording submap: a
        // previous instance may have died while recording, a panic must
        // leave it before the abort, and quitting leaves it too. The
        // socket is removed on quit so the next launch opens its own window.
        omarchist::system::keybinds::submap::install_panic_hook();
        std::thread::spawn(omarchist::system::keybinds::submap::reset_on_startup);
        cx.on_app_quit(|_cx| {
            omarchist::system::keybinds::submap::leave_recording_submap();
            omarchist::ui::app_view::flush_last_page();
            instance::remove_socket();
            async {}
        })
        .detach();

        // Every app shortcut comes from the shortcuts table.
        cx.bind_keys(omarchist::ui::shortcuts::key_bindings());

        cx.spawn(async move |cx| {
            let window_options = WindowOptions {
                titlebar: Some(TitleBar::title_bar_options()),
                focus: true,
                show: true,
                // The headless test harness runs a second, sandboxed
                // instance under a class of its own, so its window rules
                // and keys never reach the user's window.
                app_id: Some(
                    std::env::var("OMARCHIST_APP_ID").unwrap_or_else(|_| "omarchist".into()),
                ),
                ..Default::default()
            };
            let window_handle = cx
                .open_window(window_options, move |window, cx| {
                    let title_bar = cx.new(MainTitleBar::new);
                    OmarchyUpdates::start_periodic(title_bar.read(cx).updates().clone(), cx);
                    let main_view = cx
                        .new(|cx| MainWindowView::new(title_bar, initial_page.clone(), window, cx));
                    // Background loops start here, never in a view, so a
                    // headless test window has none.
                    main_view.update(cx, |view, cx| {
                        view.watch_runs(cx);
                        view.watch_settings(window, cx);
                    });
                    cx.new(|cx| Root::new(main_view, window, cx))
                })
                .await?;

            window_handle.update(cx, |_view, window, _cx| {
                window.activate_window();
            })?;

            Ok::<_, anyhow::Error>(())
        })
        .detach();
    });
    ExitCode::SUCCESS
}
