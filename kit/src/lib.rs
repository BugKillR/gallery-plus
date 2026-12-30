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

/// The kinds of photos that Windows may open with the app, if the user wants that. It never becomes their app by itself.
pub const PHOTO_TYPES: [&str; 25] = ["jpg", "jpeg", "jpe", "jfif", "hif", "heif", "heic", "png", "webp", "bmp", "gif", "tif", "tiff", "avif", "jxl", "raf", "dng", "arw", "cr2", "cr3", "nef", "orf", "rw2", "pef", "srw"];

pub use canvas::{Canvas, Font, Picture, Pixels, Rect};
pub use icons::Icon;
pub use windows;
