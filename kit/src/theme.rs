//! Near-black, flat and sharp: one-pixel lines instead of shadows, small corners, Geist. No accent colour.
//! White marks what matters, and the photos are the only colour in the window. Red belongs to the plus and to favorites.

/// Alpha, red, green, blue.
pub type Color = u32;

pub const PAGE: Color = 0xFF0A0A0A;
pub const PANEL: Color = 0xFF0F0F0F;
pub const RAISED: Color = 0xFF141414;
pub const CONTROL: Color = 0xFF1A1A1A;
pub const HOVER: Color = 0xFF212121;
pub const LINE: Color = 0xFF1F1F1F;
pub const STRONG_LINE: Color = 0xFF2E2E2E;
pub const INK: Color = 0xFFEDEDED;
pub const QUIET: Color = 0xFF8F8F8F;
pub const FAINT: Color = 0xFF7A7A7A;
pub const WHITE: Color = 0xFFFFFFFF;
pub const BLACK: Color = 0xFF000000;
pub const HEART: Color = 0xFFE0383A;
/// Large icons where nothing is.
pub const EMPTY: Color = 0xFF4A4A4A;

/// The colour with part of its strength taken away.
pub const fn faded(color: Color, opacity: f32) -> Color {
    let alpha = ((color >> 24) as f32 * opacity) as u32;
    (color & 0x00FF_FFFF) | (alpha << 24)
}
