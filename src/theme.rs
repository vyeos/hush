//! Colors, fonts and sizes. The colors come from the theme in use (see
//! [`crate::family::palette`]): by default the house's cool charcoal with
//! Hush's violet (docs/DESIGN.md).

use gpui::{BoxShadow, Hsla, hsla as hsla_f, point, px};

use crate::family::palette::look;

// Bundled faces (see assets::FONTS): a semi-condensed grotesk for words, a mono for numbers.
// DirectWrite files the semi-condensed cut under the family "Barlow" with a narrower
// stretch, and GPUI looks fonts up at normal stretch, so Windows asks for "Barlow".
#[cfg(windows)]
pub const UI_FONT: &str = "Barlow";
#[cfg(not(windows))]
pub const UI_FONT: &str = "Barlow Semi Condensed";
pub const MONO_FONT: &str = "Azeret Mono";

/// Base text size. Barlow is narrow, so it runs a size up from a typical UI face.
pub const UI_SIZE: f32 = 14.;

/// Hush's own accent, its hover step and the text on it: violet.
pub const ACCENT: [u32; 3] = [0xa48cf0, 0xb8a4f4, 0x15101f];

/// Off-black stage behind the waveform.
pub fn stage() -> Hsla {
    look().stage
}
/// Title bar, control bar and the recordings list.
pub fn chrome() -> Hsla {
    look().chrome
}
/// Menus, panels, tooltips.
pub fn elevated() -> Hsla {
    look().elevated
}
pub fn border() -> Hsla {
    look().border
}
pub fn border_strong() -> Hsla {
    look().border_strong
}
pub fn hover() -> Hsla {
    look().hover
}
pub fn active() -> Hsla {
    look().active
}
pub fn text() -> Hsla {
    look().text
}
pub fn text_muted() -> Hsla {
    look().text_muted
}
pub fn text_faint() -> Hsla {
    look().text_faint
}
/// Slider and meter tracks.
pub fn track() -> Hsla {
    look().track
}
pub fn accent() -> Hsla {
    look().accent
}
pub fn accent_hover() -> Hsla {
    look().accent_hover
}
pub fn accent_subtle() -> Hsla {
    look().accent_subtle
}
/// Text on top of the accent: a near-black tinted toward it.
pub fn on_accent() -> Hsla {
    look().on_accent
}
/// Close button hover, and the clip light: the one red in the house.
pub fn danger() -> Hsla {
    look().danger
}
pub fn scrim() -> Hsla {
    look().scrim
}

/// Stretches that silence removal would cut, over the waveform: a wash of
/// the accent (the stage is too dark to darken further).
pub fn removal_shade() -> Hsla {
    look().accent.opacity(0.14)
}

/// The one shadow, for things that float (menus, dialogs): 24 px blur, 8 px down.
pub fn float_shadow() -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: hsla_f(0., 0., 0., 0.45),
        offset: point(px(0.), px(8.)),
        blur_radius: px(24.),
        spread_radius: px(0.),
    }]
}
