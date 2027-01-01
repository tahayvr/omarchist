//! The Software page: what Omarchy's Install and Remove menus offer, read
//! from the menu itself (`system::software_catalog`), with one button per
//! entry that runs the menu's own action, plus first-class Web app and TUI
//! launcher management.
pub mod launcher_dialogs;
pub mod software_view;

pub use software_view::SoftwareView;
