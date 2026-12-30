#![doc = include_str!("../README.md")]

mod calibration;
mod chat;
mod client;
mod controls;
mod credentials;
mod display;
mod error;
mod export;
mod inspection;
mod light;
mod matrix;
mod requirements;
mod run;
mod target;
mod theme;
mod variants;
mod window;

pub use airstrike_model as model;
pub use airstrike_model::generate_product;
pub use client::{Client, DEFAULT_URL, validate_url};
pub use controls::control_preview;
pub use credentials::token_from_env;
pub use display::display_text;
pub use error::Error;
pub use export::save_export;
pub use inspection::{EventQuery, LogQuery, ReportFormat};
pub use light::{Light, light, verdict_light};
pub use matrix::{
    MatrixCell, SpecGrid, column_label, intent_label, intent_symbol, matrix_cells, preview_cells,
};
pub use requirements::{MatrixEdit, set_product_requirements, set_requirements};
pub use theme::{Palette, Theme};
pub use variants::generate_variants;
pub use window::ProductWindow;
