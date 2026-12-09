//! Color palettes for TypeCoach's Ratatui interface.
//!
//! Having semantic palette fields (`accent`, `err_fg`, `strong_cyan`, etc.) decoupled
//! from raw RGB values lets every screen adapt cleanly when the user switches themes
//! with `Ctrl+T` or on the Tracks & Settings screen.

use crate::model::ThemeName;
use ratatui::style::Color;

/// Semantic UI color tokens used across all TypeCoach screens.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub accent: Color,
    pub text_main: Color,
    pub text_dim: Color,
    pub err_fg: Color,
    pub err_bg: Color,
    pub ok_green: Color,
    pub strong_cyan: Color,
    pub warn_amber: Color,
    pub locked_gray: Color,
    pub border_active: Color,
    pub border_dim: Color,
    pub keycap_bg: Color,
    pub cursor_fg: Color,
    pub shift_bg: Color,
}

/// Returns the color `Palette` corresponding to `theme`.
pub fn palette(theme: ThemeName) -> Palette {
    match theme {
        // Monkeytype's signature warm gold on deep charcoal slate.
        ThemeName::SerikaDark => Palette {
            accent: Color::Rgb(226, 183, 20),
            text_main: Color::Rgb(235, 232, 224),
            text_dim: Color::Rgb(110, 114, 128),
            err_fg: Color::Rgb(248, 113, 113),
            err_bg: Color::Rgb(80, 22, 28),
            ok_green: Color::Rgb(74, 222, 128),
            strong_cyan: Color::Rgb(56, 189, 248),
            warn_amber: Color::Rgb(251, 191, 36),
            locked_gray: Color::Rgb(68, 71, 84),
            border_active: Color::Rgb(226, 183, 20),
            border_dim: Color::Rgb(68, 71, 84),
            keycap_bg: Color::Rgb(34, 37, 46),
            cursor_fg: Color::Black,
            shift_bg: Color::Rgb(30, 58, 82),
        },
        // Cool Arctic blues and crisp frost white.
        ThemeName::NordFrost => Palette {
            accent: Color::Rgb(136, 192, 208),
            text_main: Color::Rgb(236, 239, 244),
            text_dim: Color::Rgb(129, 140, 160),
            err_fg: Color::Rgb(191, 97, 106),
            err_bg: Color::Rgb(74, 34, 40),
            ok_green: Color::Rgb(163, 190, 140),
            strong_cyan: Color::Rgb(129, 161, 193),
            warn_amber: Color::Rgb(235, 203, 139),
            locked_gray: Color::Rgb(76, 86, 106),
            border_active: Color::Rgb(136, 192, 208),
            border_dim: Color::Rgb(76, 86, 106),
            keycap_bg: Color::Rgb(46, 52, 64),
            cursor_fg: Color::Rgb(30, 34, 42),
            shift_bg: Color::Rgb(59, 66, 82),
        },
        // Warm retro amber, terracotta, and sage green.
        ThemeName::GruvboxWarm => Palette {
            accent: Color::Rgb(250, 189, 47),
            text_main: Color::Rgb(235, 219, 178),
            text_dim: Color::Rgb(146, 131, 116),
            err_fg: Color::Rgb(251, 73, 52),
            err_bg: Color::Rgb(85, 28, 24),
            ok_green: Color::Rgb(184, 187, 38),
            strong_cyan: Color::Rgb(131, 165, 152),
            warn_amber: Color::Rgb(254, 128, 25),
            locked_gray: Color::Rgb(102, 92, 84),
            border_active: Color::Rgb(250, 189, 47),
            border_dim: Color::Rgb(102, 92, 84),
            keycap_bg: Color::Rgb(50, 48, 47),
            cursor_fg: Color::Rgb(29, 32, 33),
            shift_bg: Color::Rgb(60, 56, 54),
        },
        // Soft pastel lavender, sky, and peach.
        ThemeName::CatppuccinMocha => Palette {
            accent: Color::Rgb(203, 166, 247),
            text_main: Color::Rgb(205, 214, 244),
            text_dim: Color::Rgb(127, 132, 156),
            err_fg: Color::Rgb(243, 139, 168),
            err_bg: Color::Rgb(78, 36, 52),
            ok_green: Color::Rgb(166, 227, 161),
            strong_cyan: Color::Rgb(137, 220, 235),
            warn_amber: Color::Rgb(249, 226, 175),
            locked_gray: Color::Rgb(88, 91, 112),
            border_active: Color::Rgb(203, 166, 247),
            border_dim: Color::Rgb(88, 91, 112),
            keycap_bg: Color::Rgb(49, 50, 68),
            cursor_fg: Color::Rgb(30, 30, 46),
            shift_bg: Color::Rgb(49, 60, 82),
        },
        // Maximum contrast for bright environments or accessibility.
        ThemeName::HighContrast => Palette {
            accent: Color::Rgb(255, 230, 0),
            text_main: Color::White,
            text_dim: Color::Rgb(156, 163, 175),
            err_fg: Color::Rgb(255, 85, 85),
            err_bg: Color::Rgb(110, 0, 0),
            ok_green: Color::Rgb(0, 255, 135),
            strong_cyan: Color::Rgb(0, 225, 255),
            warn_amber: Color::Rgb(255, 190, 0),
            locked_gray: Color::Rgb(105, 110, 125),
            border_active: Color::Rgb(255, 230, 0),
            border_dim: Color::Rgb(120, 125, 140),
            keycap_bg: Color::Rgb(28, 28, 28),
            cursor_fg: Color::Black,
            shift_bg: Color::Rgb(0, 75, 115),
        },
    }
}
