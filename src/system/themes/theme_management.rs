mod paths;

pub mod colors;
pub mod lifecycle;

pub use colors::update_colors_toml;
pub use lifecycle::{
    create_theme_from_defaults, duplicate_theme, generate_unique_theme_name, is_theme_name_taken,
    load_theme_for_editing, rename_theme, save_theme_data, slugify_theme_name, unique_theme_name,
    update_theme,
};
