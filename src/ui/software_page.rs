//! The Software page: what Omarchy's Install and Remove menus offer, read
//! from the menu itself (`system::software_catalog`), with one button per
//! entry that runs the menu's own action.
pub mod software_view;

pub use software_view::SoftwareView;
