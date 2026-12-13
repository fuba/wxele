pub mod app;
pub mod cells;
pub(crate) mod chart_names;
mod chart_scale;
pub mod conditional;
pub mod date_format;
pub mod defined_names;
pub mod dialogs;
mod fit_scale;
pub mod font_assets;
pub mod formats;
pub mod layout;
#[cfg(target_os = "macos")]
pub mod macos_open;
pub mod model;
pub mod monthly_sales;
pub mod number_format;
mod output_number;
pub use output_number::parse as parse_output_index;
pub mod paper;
pub mod pdf;
pub mod pictures;
pub mod printing;
pub mod shapes;
pub mod sheet_clipboard;
pub mod sheet_edit;
pub mod slides;
mod text_search;
mod ui_abi;

pub type Result<T> = std::result::Result<T, String>;
pub mod sheet_delete;
pub mod sheet_order;
pub mod sheet_rename;
pub mod sheet_visibility;

pub mod header_footer;

pub mod print_color;
