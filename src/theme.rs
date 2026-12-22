//! The three colour themes and the accents.

use crate::settings::{Accent, Theme};

/// Colours as 0xRRGGBB.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub notch: u32,
    pub text: u32,
    pub muted: u32,
    pub track: u32,
    /// Behind a button under the pointer, and the lines between settings.
    pub hover: u32,
    /// The mic when muted, and nothing else.
    pub red: u32,
    /// The settings window.
    pub window: u32,
    /// Behind buttons in the settings window.
    pub field: u32,
    /// A chosen button in the settings window.
    pub chosen: u32,
    /// The 1 px outline: black or white, and how strong.
    pub edge: (f32, f32),
}

const BLACK: Palette = Palette {
    notch: 0x000000,
    text: 0xe6e5e2,
    muted: 0x96948f,
    track: 0x2b2a28,
    hover: 0x262523,
    red: 0xf0705a,
    window: 0x131312,
    field: 0x1f1e1d,
    chosen: 0xe6e5e2,
    edge: (1.0, 0.09),
};

const DARK: Palette = Palette {
    notch: 0x222221,
    text: 0xf0efec,
    muted: 0xaaa8a2,
    track: 0x42413e,
    hover: 0x3a3937,
    red: 0xf0705a,
    window: 0x2a2a28,
    field: 0x363533,
    chosen: 0xf0efec,
    edge: (1.0, 0.06),
};

const LIGHT: Palette = Palette {
    notch: 0xffffff,
    text: 0x1b1b1a,
    muted: 0x65635e,
    track: 0xdddcd8,
    hover: 0xe0dfdc,
    red: 0xb3321a,
    window: 0xf5f5f4,
    field: 0xe7e6e3,
    chosen: 0x1b1b1a,
    edge: (0.0, 0.1),
};

impl Theme {
    pub fn palette(self) -> &'static Palette {
        match self {
            Theme::Black => &BLACK,
            Theme::Dark => &DARK,
            Theme::Light => &LIGHT,
        }
    }
}

impl Accent {
    /// The colour for a theme. `None` means it comes from the album art.
    pub fn colour(self, theme: Theme) -> Option<u32> {
        let [on_dark, on_light] = match self {
            Accent::Art => return None,
            Accent::Sand => [0xd9b48a, 0x8a5f2c],
            Accent::Moss => [0x9db37a, 0x526a2d],
            Accent::Sky => [0x8fb4cf, 0x356585],
        };
        Some(if theme == Theme::Light { on_light } else { on_dark })
    }
}
