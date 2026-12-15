use crate::system::themes::theme_management::{rename_theme, update_theme};
use crate::types::themes::EditingTheme;
use crate::ui::app_events::{AppEvent, emit};
use crate::ui::focus::FocusableSwitch;
use crate::ui::theme_edit_page::shared::{focus_section, form_section, tab_container};
use gpui::*;
use gpui_component::{
    ActiveTheme,
    input::{Input, InputEvent, InputState},
    label::Label,
};

pub enum GeneralTabEvent {
    /// The theme folder was renamed; every view holding the old name is stale.
    Renamed(String),
}

impl EventEmitter<GeneralTabEvent> for GeneralTab {}

/// How long the Author field waits after a keystroke before it is written.
const AUTHOR_SAVE_DELAY: std::time::Duration = std::time::Duration::from_millis(300);

pub struct GeneralTab {
    theme_data: EditingTheme,
    /// Folder name the tab saves to; only a rename changes it.
    original_theme_name: String,
    author_input: Entity<InputState>,
    is_saving: bool,
    /// Bumped by every keystroke in the Author field; the field is written
    /// once typing pauses (`AUTHOR_SAVE_DELAY`), off the UI thread, instead
    /// of a read and two writes of the theme's files per keystroke.
    author_generation: u64,
    saved_author_generation: u64,
    /// The entries with a file or bundle of their own, read when the tab is
    /// shown (not on every render: it stats every override file).
    scroll: ScrollHandle,
}

impl GeneralTab {
    pub fn new(
        theme_name: String,
        theme_data: EditingTheme,
        scroll: &ScrollHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // Store the folder name for saving (not the display name from JSON)
        let original_theme_name = theme_name;

        let author_value = theme_data.author.clone().unwrap_or_default();

        let author_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Enter author name...")
                .default_value(&author_value)
        });

        let tab = Self {
            theme_data,
            original_theme_name,
            author_input,
            is_saving: false,
            author_generation: 0,
            saved_author_generation: 0,
            scroll: scroll.clone(),
        };

        cx.subscribe_in(
            &tab.author_input,
            window,
            |this, _input_state, event: &InputEvent, window, cx| {
                if let InputEvent::Change = event {
                    let author = this.author_input.read(cx).value().to_string();
                    this.theme_data.author = if author.is_empty() {
                        None
                    } else {
                        Some(author)
                    };
                    let _ = window;
                    this.schedule_author_save(cx);
                }
            },
        )
        .detach();

        tab
    }

    pub fn theme_data(&self) -> &EditingTheme {
        &self.theme_data
    }

    /// Writes the Author field once typing pauses.
    fn schedule_author_save(&mut self, cx: &mut Context<Self>) {
        self.author_generation += 1;
        let generation = self.author_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(AUTHOR_SAVE_DELAY).await;
            let Ok(Some((folder, author))) = this.update(cx, |this, _| {
                (this.author_generation == generation).then(|| {
                    this.saved_author_generation = generation;
                    (
                        this.original_theme_name.clone(),
                        this.theme_data.author.clone(),
                    )
                })
            }) else {
                return;
            };
            let result = cx
                .background_spawn(
                    async move { update_theme(&folder, |theme| theme.author = author) },
                )
                .await;
            if let Err(e) = result {
                this.update(cx, |_, cx| emit(cx, AppEvent::Error(e.to_string())))
                    .ok();
            }
        })
        .detach();
    }

    /// Writes an Author edit that has not reached disk yet, now: Apply and
    /// Back call it so nothing typed is lost.
    pub fn flush(&mut self, cx: &mut Context<Self>) {
        if self.author_generation == self.saved_author_generation {
            return;
        }
        self.saved_author_generation = self.author_generation;
        let author = self.theme_data.author.clone();
        if let Err(e) = update_theme(&self.original_theme_name, |theme| theme.author = author) {
            emit(cx, AppEvent::Error(e.to_string()));
        }
    }

    fn save(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.is_saving {
            return;
        }

        if self.original_theme_name.is_empty() {
            emit(cx, AppEvent::Error("Theme name cannot be empty".into()));
            return;
        }

        self.is_saving = true;
        cx.notify();

        // Save using the ORIGINAL theme name (folder name); the display name
        // lives in theme_data.name. Only this tab's fields are written so a
        // stale snapshot never overwrites another tab's edits.
        let (name, author, is_light) = (
            self.theme_data.name.clone(),
            self.theme_data.author.clone(),
            self.theme_data.is_light_theme,
        );
        match update_theme(&self.original_theme_name, |theme| {
            theme.name = name;
            theme.author = author;
            theme.is_light_theme = is_light;
        }) {
            Ok(()) => {
                self.is_saving = false;
            }
            Err(e) => {
                self.is_saving = false;
                emit(cx, AppEvent::Error(e.to_string()));
            }
        }

        cx.notify();
    }

    fn on_light_mode_toggle(&mut self, checked: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.theme_data.is_light_theme = checked;
        self.save(window, cx);
    }

    /// Renames the theme's folder to `new_name` (as a slug, which becomes
    /// the name too) and tells the page, which reopens it.
    pub fn rename(&mut self, new_name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let new_name = new_name.trim().to_string();
        let old_name = self.original_theme_name.clone();

        if new_name == old_name || new_name.is_empty() {
            return;
        }
        // An Author edit still waiting goes to the folder it was typed for.
        self.flush(cx);

        self.is_saving = true;
        cx.notify();

        let was_applied = crate::system::ui_theme_watcher::get_active_omarchy_theme_name()
            .as_deref()
            == Some(old_name.as_str());
        match rename_theme(&old_name, &new_name) {
            Ok(folder) => {
                self.is_saving = false;
                self.original_theme_name = folder.clone();
                self.theme_data.name = folder.clone();
                if folder != old_name {
                    // Omarchy still points at the old folder name; move it
                    // along so Refresh Theme and the switcher keep working.
                    if was_applied {
                        crate::ui::theme_apply::apply_theme(folder.clone(), window, cx);
                    }
                    cx.emit(GeneralTabEvent::Renamed(folder));
                }
            }
            Err(e) => {
                self.is_saving = false;
                emit(
                    cx,
                    AppEvent::Error(format!("Could not rename the theme: {e}")),
                );
            }
        }

        cx.notify();
    }
}

impl Render for GeneralTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_light = self.theme_data.is_light_theme;
        let _viewport_width = window.viewport_size().width;

        tab_container()
            .child(focus_section(
                "general-author",
                &self.scroll,
                form_section()
                    .child(
                        Label::new("Author")
                            .text_sm()
                            .text_color(cx.theme().muted_foreground),
                    )
                    .child(
                        div()
                            .w_80()
                            .child(Input::new(&self.author_input).cleanable(true)),
                    ),
            ))
            .child(focus_section(
                "general-light",
                &self.scroll,
                // Labelled like the Name and Author rows above it.
                form_section()
                    .child(
                        Label::new("Light mode")
                            .text_sm()
                            .text_color(cx.theme().muted_foreground),
                    )
                    .child(
                        FocusableSwitch::new("light-theme-toggle")
                            .checked(is_light)
                            .on_change(cx.listener(|this, checked, window, cx| {
                                this.on_light_mode_toggle(*checked, window, cx);
                            })),
                    ),
            ))
    }
}
