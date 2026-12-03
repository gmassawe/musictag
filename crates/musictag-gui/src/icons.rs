//! Bundled upright UI typography and Google Material Icons Round glyphs.
//!
//! Bundling upright `Liberation Sans` prevents Linux `fontdb` / `cosmic-text` from
//! accidentally resolving generic `SansSerif` to italic Noto variants, while
//! `Material Icons Round` (Apache-2.0) provides crisp vector icons from
//! `fonts.google.com/icons`.

#![allow(dead_code)]

use iced::font::{Family, Stretch, Style, Weight};
use iced::widget::{button, container, text, tooltip};
use iced::{Color, Element, Font};

use crate::message::Message;
use crate::theme::{self, MusicTagColors};

/// Embedded upright Liberation Sans Regular TTF bytes.
pub const UI_FONT_REGULAR_BYTES: &[u8] =
    include_bytes!("../../../assets/fonts/LiberationSans-Regular.ttf");

/// Embedded upright Liberation Sans Bold TTF bytes.
pub const UI_FONT_BOLD_BYTES: &[u8] =
    include_bytes!("../../../assets/fonts/LiberationSans-Bold.ttf");

/// Embedded Google Material Icons Outlined OTF bytes (Apache-2.0 - crisp minimalist thin-line icons matching Ubuntu Vanilla / Yaru).
pub const MATERIAL_ICONS_BYTES: &[u8] =
    include_bytes!("../../../assets/fonts/MaterialIconsOutlined-Regular.otf");

/// Embedded MusicTag Yaru application icon (256x256 PNG) for the window & About dialog.
pub const APP_ICON_PNG_BYTES: &[u8] = include_bytes!("../../../assets/icons/musictag-256.png");

/// Default upright UI font (explicitly `Style::Normal` - never italic).
pub const UI_FONT: Font = Font {
    family: Family::Name("Liberation Sans"),
    weight: Weight::Normal,
    stretch: Stretch::Normal,
    style: Style::Normal,
};

/// Bold upright UI font for headings and active emphasis.
pub const UI_FONT_BOLD: Font = Font {
    family: Family::Name("Liberation Sans"),
    weight: Weight::Bold,
    stretch: Stretch::Normal,
    style: Style::Normal,
};

/// Google Material Icons Outlined icon font.
pub const ICON_FONT: Font = Font {
    family: Family::Name("Material Icons Outlined"),
    weight: Weight::Normal,
    stretch: Stretch::Normal,
    style: Style::Normal,
};

// --- Verified Google Material Icons Round Unicode codepoints ---
/// `folder_open`
pub const FOLDER_OPEN: char = '\u{e2c8}';
/// `folder`
pub const FOLDER: char = '\u{e2c7}';
/// `save`
pub const SAVE: char = '\u{e161}';
/// `undo`
pub const UNDO: char = '\u{e166}';
/// `redo`
pub const REDO: char = '\u{e15a}';
/// `auto_fix_high` (Fill Tags / Scanner)
pub const AUTO_FIX: char = '\u{e663}';
/// `drive_file_rename_outline` (Rename Files)
pub const RENAME: char = '\u{e9a2}';
/// `format_list_numbered` (Auto-Number Tracks)
pub const AUTO_NUMBER: char = '\u{e242}';
/// `compare_arrows` (Before/After Diff)
pub const DIFF: char = '\u{e915}';
/// `tune` (Preferences / Tuning)
pub const TUNE: char = '\u{e429}';
/// `settings`
pub const SETTINGS: char = '\u{e8b8}';
/// `dark_mode`
pub const DARK_MODE: char = '\u{e51c}';
/// `light_mode`
pub const LIGHT_MODE: char = '\u{e518}';
/// `search`
pub const SEARCH: char = '\u{e8b6}';
/// `close`
pub const CLOSE: char = '\u{e5cd}';
/// `delete_outline`
pub const DELETE: char = '\u{e92e}';
/// `image`
pub const IMAGE: char = '\u{e3f4}';
/// `text_fields` (Process Fields)
pub const TEXT_FIELDS: char = '\u{e262}';
/// `check`
pub const CHECK: char = '\u{e5ca}';
/// `warning`
pub const WARNING: char = '\u{e002}';
/// `library_music`
pub const LIBRARY_MUSIC: char = '\u{e030}';
/// `person`
pub const PERSON: char = '\u{e7fd}';
/// `sell` (Tags)
pub const TAG: char = '\u{f05b}';
/// `restore` (Revert)
pub const RESTORE: char = '\u{e8b3}';
/// `clear_all`
pub const CLEAR_ALL: char = '\u{e0b8}';
/// `add`
pub const ADD: char = '\u{e145}';
/// `select_all`
pub const SELECT_ALL: char = '\u{e162}';
/// `download` (Extract)
pub const DOWNLOAD: char = '\u{f090}';
/// `upload` (Replace)
pub const UPLOAD: char = '\u{f09b}';
/// `edit`
pub const EDIT: char = '\u{e3c9}';
/// `label`
pub const LABEL: char = '\u{e892}';
/// `public` (Online Providers)
pub const PUBLIC: char = '\u{e80b}';
/// `graphic_eq` (Shazam Audio Recognition)
pub const GRAPHIC_EQ: char = '\u{e1b8}';
/// `visibility` (Show API key)
pub const VISIBILITY: char = '\u{e8f4}';
/// `visibility_off` (Hide API key)
pub const VISIBILITY_OFF: char = '\u{e8f5}';
/// `cleaning_services` (Clean Up Junk Tags)
pub const CLEANING: char = '\u{f0ff}';
/// `info` (About MusicTag)
pub const INFO: char = '\u{e88e}';
/// `open_in_new` (External Website Link)
pub const OPEN_IN_NEW: char = '\u{e89e}';
/// `play_arrow` (Play Audio Preview)
pub const PLAY: char = '\u{e037}';
/// `pause` (Pause Audio Preview)
pub const PAUSE: char = '\u{e034}';
/// `stop` (Stop Audio Preview)
pub const STOP: char = '\u{e047}';
/// `volume_up` (Audio Volume)
pub const VOLUME_UP: char = '\u{e050}';
/// `volume_off` (Audio Muted)
pub const VOLUME_OFF: char = '\u{e04f}';
/// `refresh` (Refresh / Reconnect Library)
pub const REFRESH: char = '\u{e5d5}';
/// `cloud_off` (Disconnected Network Share)
pub const CLOUD_OFF: char = '\u{e2c1}';
/// `content_copy` (Copy Tags / Track Info)
pub const CONTENT_COPY: char = '\u{e14d}';
/// `content_paste` (Paste Tags)
pub const CONTENT_PASTE: char = '\u{e14f}';

/// Renders a single Google Material Icon glyph at `size` px.
pub fn glyph<'a>(code: char, size: f32, color: Color) -> iced::widget::Text<'a> {
    text(code.to_string())
        .font(ICON_FONT)
        .size(size)
        .color(color)
}

/// Renders a flat, borderless hover-only Material Icon action with a tooltip (no heavy button chrome).
pub fn flat_icon_action<'a>(
    code: char,
    tip: &'static str,
    color: Color,
    colors: &'static MusicTagColors,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    let fg = if on_press.is_some() {
        color
    } else {
        Color { a: 0.35, ..color }
    };
    let mut btn = button(glyph(code, 18.0, fg))
        .padding([6, 7])
        .style(move |_, status| {
            theme::row_button(Color::TRANSPARENT, colors.button_hover, fg, 6.0, status)
        });
    if let Some(msg) = on_press {
        btn = btn.on_press(msg);
    }

    tooltip(
        btn,
        container(text(tip).size(11).color(colors.text_primary))
            .padding([4, 8])
            .style(move |_| theme::card_style(colors.editor_bg, colors.border)),
        tooltip::Position::Bottom,
    )
    .gap(4)
    .into()
}
