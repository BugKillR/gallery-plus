//! What Gallery+ and its setup have in common: a window drawn by the graphics card, its look, and small helpers for Windows.

pub mod access;
pub mod canvas;
pub mod edit;
mod encode;
pub mod icons;
pub mod json;
pub mod system;
pub mod theme;
pub mod ui;

pub use canvas::{Canvas, Font, Picture, Pixels, Rect};
pub use icons::Icon;
pub use windows;
