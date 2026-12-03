//! Ubuntu Yaru dark and light visual themes and reusable Iced style helpers.
//!
//! Follows Canonical's Ubuntu Yaru UI/UX color tokens: warm neutral charcoal/porcelain
//! surfaces, Ubuntu Orange (`#E95420`) primary accent, Yaru Amber warnings, Yaru Red
//! destructive cues, 6 px control corners, and 12 px dialog corners.

use iced::widget::{button, container, progress_bar, slider, text_input};
use iced::{Background, Border, Color, Theme, theme::Palette};

/// Visual palette tokens shared across MusicTag panels and controls.
#[derive(Debug, Clone, Copy)]
pub struct MusicTagColors {
    /// Root window background.
    pub app_bg: Color,
    /// Top toolbar background.
    pub toolbar_bg: Color,
    /// Left library sidebar background.
    pub sidebar_bg: Color,
    /// Center file table background.
    pub table_bg: Color,
    /// Alternating file table row background.
    pub table_alt_row: Color,
    /// File table column header background.
    pub table_header_bg: Color,
    /// Right tag editor panel background.
    pub editor_bg: Color,
    /// Bottom status bar background.
    pub status_bg: Color,
    /// Text input background.
    pub input_bg: Color,
    /// Standard subtle border color.
    pub border: Color,
    /// Selected row / active filter fill (subtle Ubuntu Orange tint).
    pub selection_bg: Color,
    /// Primary Ubuntu Orange action fill (`#E95420`).
    pub accent_bg: Color,
    /// Highlighted Ubuntu Orange foreground / active icon tint.
    pub accent_text: Color,
    /// Secondary button fill.
    pub button_bg: Color,
    /// Secondary button hover fill.
    pub button_hover: Color,
    /// Primary readable foreground text.
    pub text_primary: Color,
    /// Muted secondary label text.
    pub text_muted: Color,
    /// Positive / Ready Yaru Green indicator (`#38B44A` dark / `#0E8420` light).
    pub ready: Color,
    /// Unsaved / dirty Yaru Amber indicator.
    pub warning: Color,
    /// Error / destructive Yaru Red indicator.
    pub danger: Color,
    /// Shazam signature light blue accent (`#38B6FF` dark / `#0088FF` light).
    pub shazam_blue: Color,
}

static DARK_COLORS: MusicTagColors = MusicTagColors::dark();
static LIGHT_COLORS: MusicTagColors = MusicTagColors::light();

impl MusicTagColors {
    /// Returns a static reference to the Ubuntu Yaru dark or light color palette.
    pub fn for_mode(dark_mode: bool) -> &'static Self {
        if dark_mode {
            &DARK_COLORS
        } else {
            &LIGHT_COLORS
        }
    }

    /// Ubuntu Yaru Dark palette (warm charcoal surfaces + Ubuntu Orange `#E95420`).
    pub const fn dark() -> Self {
        Self {
            app_bg: rgb(0x1D, 0x1D, 0x1D),
            toolbar_bg: rgb(0x2C, 0x2C, 0x2C),
            sidebar_bg: rgb(0x25, 0x25, 0x25),
            table_bg: rgb(0x1E, 0x1E, 0x1E),
            table_alt_row: rgb(0x23, 0x23, 0x23),
            table_header_bg: rgb(0x2B, 0x2B, 0x2B),
            editor_bg: rgb(0x2A, 0x2A, 0x2A),
            status_bg: rgb(0x24, 0x24, 0x24),
            input_bg: rgb(0x1A, 0x1A, 0x1A),
            border: rgb(0x3D, 0x3D, 0x3D),
            selection_bg: rgb(0x4A, 0x25, 0x18),
            accent_bg: rgb(0xE9, 0x54, 0x20),
            accent_text: rgb(0xFF, 0x85, 0x59),
            button_bg: rgb(0x38, 0x38, 0x38),
            button_hover: rgb(0x45, 0x45, 0x45),
            text_primary: rgb(0xF7, 0xF7, 0xF7),
            text_muted: rgb(0xAE, 0xAE, 0xAE),
            ready: rgb(0x38, 0xB4, 0x4A),
            warning: rgb(0xF9, 0x9B, 0x11),
            danger: rgb(0xE5, 0x48, 0x58),
            shazam_blue: rgb(0x38, 0xB6, 0xFF),
        }
    }

    /// Ubuntu Yaru Light palette (crisp porcelain surfaces + Ubuntu Orange `#E95420`).
    pub const fn light() -> Self {
        Self {
            app_bg: rgb(0xF7, 0xF7, 0xF7),
            toolbar_bg: rgb(0xEF, 0xEF, 0xEF),
            sidebar_bg: rgb(0xF2, 0xF2, 0xF2),
            table_bg: rgb(0xFF, 0xFF, 0xFF),
            table_alt_row: rgb(0xFA, 0xFA, 0xFA),
            table_header_bg: rgb(0xEB, 0xEB, 0xEB),
            editor_bg: rgb(0xF7, 0xF7, 0xF7),
            status_bg: rgb(0xEB, 0xEB, 0xEB),
            input_bg: rgb(0xFF, 0xFF, 0xFF),
            border: rgb(0xD5, 0xD5, 0xD5),
            selection_bg: rgb(0xFD, 0xEA, 0xE3),
            accent_bg: rgb(0xE9, 0x54, 0x20),
            accent_text: rgb(0xC8, 0x43, 0x16),
            button_bg: rgb(0xE5, 0xE5, 0xE5),
            button_hover: rgb(0xD9, 0xD9, 0xD9),
            text_primary: rgb(0x1E, 0x1E, 0x1E),
            text_muted: rgb(0x66, 0x66, 0x66),
            ready: rgb(0x0E, 0x84, 0x20),
            warning: rgb(0xB8, 0x6B, 0x00),
            danger: rgb(0xC7, 0x16, 0x2B),
            shazam_blue: rgb(0x00, 0x88, 0xFF),
        }
    }
}

/// Builds the custom Iced [`Theme`] matching Ubuntu Yaru dark or light mode.
pub fn build_theme(dark_mode: bool) -> Theme {
    let c = MusicTagColors::for_mode(dark_mode);
    let name = if dark_mode {
        "MusicTag Yaru Dark"
    } else {
        "MusicTag Yaru Light"
    };
    Theme::custom(
        name.to_owned(),
        Palette {
            background: c.app_bg,
            text: c.text_primary,
            primary: c.accent_bg,
            success: c.ready,
            warning: c.warning,
            danger: c.danger,
        },
    )
}

/// Styled container helper for surface panels.
pub fn panel_style(bg: Color, border_color: Option<Color>) -> container::Style {
    container::Style {
        background: Some(Background::Color(bg)),
        border: Border {
            color: border_color.unwrap_or(Color::TRANSPARENT),
            width: if border_color.is_some() { 1.0 } else { 0.0 },
            radius: 0.0.into(),
        },
        ..container::Style::default()
    }
}

/// Styled card/modal container with Ubuntu Yaru 10 px rounded corners.
pub fn card_style(bg: Color, border_color: Color) -> container::Style {
    container::Style {
        background: Some(Background::Color(bg)),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 10.0.into(),
        },
        ..container::Style::default()
    }
}

/// Highlighted inline status card (e.g. Shazam match card) with crisp 1.5 px accent border.
pub fn accent_card_style(bg: Color, border_color: Color) -> container::Style {
    container::Style {
        background: Some(Background::Color(bg)),
        border: Border {
            color: border_color,
            width: 1.5,
            radius: 8.0.into(),
        },
        ..container::Style::default()
    }
}

/// Compact rounded pill badge for audio format indicators in the center track table.
pub fn format_badge_style(c: &MusicTagColors) -> container::Style {
    container::Style {
        background: Some(Background::Color(c.button_bg)),
        border: Border {
            color: c.border,
            width: 1.0,
            radius: 5.0.into(),
        },
        ..container::Style::default()
    }
}

/// Free online lookup ("Find Info") header button with crisp Yaru Green border accent,
/// matching the visual weight and border geometry of [`shazam_button`].
pub fn find_info_button(c: &MusicTagColors, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered | button::Status::Pressed => c.button_hover,
        _ => c.button_bg,
    };
    let text_color = match status {
        button::Status::Disabled => c.text_muted,
        _ => c.text_primary,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color,
        border: Border {
            color: c.ready,
            width: 1.2,
            radius: 6.0.into(),
        },
        ..button::Style::default()
    }
}

/// Shazam header button with signature light-blue border accent.
pub fn shazam_button(c: &MusicTagColors, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered | button::Status::Pressed => c.button_hover,
        _ => c.button_bg,
    };
    let text_color = match status {
        button::Status::Disabled => c.text_muted,
        _ => c.text_primary,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color,
        border: Border {
            color: c.shazam_blue,
            width: 1.2,
            radius: 6.0.into(),
        },
        ..button::Style::default()
    }
}

/// Circular Ubuntu Orange (`#E95420`) play/pause button inside the Tag Editor player card.
pub fn circle_play_button(
    c: &MusicTagColors,
    dark_mode: bool,
    status: button::Status,
) -> button::Style {
    let mut style = primary_button(c, dark_mode, status);
    style.border.radius = 18.0.into();
    style
}

/// Styled secondary Yaru button.
pub fn secondary_button(c: &MusicTagColors, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered | button::Status::Pressed => c.button_hover,
        _ => c.button_bg,
    };
    let text_color = match status {
        button::Status::Disabled => c.text_muted,
        _ => c.text_primary,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color,
        border: Border {
            color: c.border,
            width: 1.0,
            radius: 6.0.into(),
        },
        ..button::Style::default()
    }
}

/// Styled primary Ubuntu Orange (`#E95420`) CTA button (Save, Apply).
pub fn primary_button(
    c: &MusicTagColors,
    dark_mode: bool,
    status: button::Status,
) -> button::Style {
    let bg = match status {
        button::Status::Disabled => c.button_bg,
        button::Status::Hovered => {
            if dark_mode {
                rgb(0xF0, 0x68, 0x38)
            } else {
                rgb(0xD6, 0x49, 0x18)
            }
        }
        button::Status::Pressed => rgb(0xC8, 0x40, 0x14),
        button::Status::Active => c.accent_bg,
    };
    let text_color = if matches!(status, button::Status::Disabled) {
        c.text_muted
    } else {
        Color::WHITE
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 6.0.into(),
        },
        ..button::Style::default()
    }
}

/// Styled sidebar / table / flat-icon row button.
pub fn row_button(
    bg: Color,
    hover_bg: Color,
    text_color: Color,
    radius: f32,
    status: button::Status,
) -> button::Style {
    let final_bg = match status {
        button::Status::Hovered | button::Status::Pressed => hover_bg,
        _ => bg,
    };
    button::Style {
        background: Some(Background::Color(final_bg)),
        text_color,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: radius.into(),
        },
        ..button::Style::default()
    }
}

/// Styled text input matching Ubuntu Yaru input tokens and orange focus ring.
pub fn input_style(c: &MusicTagColors, status: text_input::Status) -> text_input::Style {
    let border_color = match status {
        text_input::Status::Focused { .. } => c.accent_bg,
        _ => c.border,
    };
    text_input::Style {
        background: Background::Color(c.input_bg),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 6.0.into(),
        },
        icon: c.text_muted,
        placeholder: c.text_muted,
        value: c.text_primary,
        selection: c.selection_bg,
    }
}

/// Styled Ubuntu Orange progress bar for live scan activity.
pub fn progress_bar_style(c: &MusicTagColors) -> progress_bar::Style {
    progress_bar::Style {
        background: Background::Color(c.button_bg),
        bar: Background::Color(c.accent_bg),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 4.0.into(),
        },
    }
}

/// Ubuntu Yaru slider style for audio preview seeking and volume control.
pub fn slider_style(c: &MusicTagColors, status: slider::Status) -> slider::Style {
    let handle_radius = match status {
        slider::Status::Hovered | slider::Status::Dragged => 6.0,
        slider::Status::Active => 5.0,
    };
    slider::Style {
        rail: slider::Rail {
            backgrounds: (
                Background::Color(c.accent_bg),
                Background::Color(c.button_bg),
            ),
            width: 4.0,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 2.0.into(),
            },
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle {
                radius: handle_radius,
            },
            background: Background::Color(Color::WHITE),
            border_width: 1.5,
            border_color: c.accent_bg,
        },
    }
}

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::from_rgb(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0)
}
