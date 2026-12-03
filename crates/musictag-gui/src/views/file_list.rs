//! Center audio file table with sortable headers, virtualized paging, and dirty badges.

use iced::widget::{
    Column, Space, button, column, container, mouse_area, row, scrollable, text, tooltip,
};
use iced::{Alignment, Color, Element, Length};
use musictag_app::{SortDirection, SortField};
use musictag_core::{AudioFile, AudioFormat};

use crate::icons;
use crate::message::Message;
use crate::state::{MusicTagGui, friendly_display_path};
use crate::theme::{self, MusicTagColors};
use crate::views::{status_bar, tag_editor};

/// Renders the center file browser table.
pub fn view<'a>(gui: &'a MusicTagGui, colors: &'static MusicTagColors) -> Element<'a, Message> {
    let top_meta = build_top_bar(gui, colors);
    let col_headers = build_column_headers(gui, colors);

    let page_ids = gui.current_page_ids();
    let body: Element<'_, Message> = if page_ids.is_empty() {
        build_empty_state(gui, colors)
    } else {
        let mut rows = Vec::with_capacity(page_ids.len());
        for (idx, &file_id) in page_ids.iter().enumerate() {
            if let Some(file) = gui.app.library().get(file_id) {
                rows.push(file_row(gui, file, idx, colors));
            }
        }
        scrollable(Column::with_children(rows).width(Length::Fill))
            .height(Length::Fill)
            .width(Length::Fill)
            .into()
    };

    let mut content = column![top_meta, col_headers, body].height(Length::Fill);

    if gui.total_pages() > 1 {
        let pager = row![
            button(text("Prev").size(12))
                .padding([4, 10])
                .style(move |_, s| theme::secondary_button(colors, s))
                .on_press(Message::PageDelta(-1)),
            text(format!(
                "Page {} / {}",
                gui.current_page + 1,
                gui.total_pages()
            ))
            .size(12)
            .color(colors.text_muted),
            button(text("Next").size(12))
                .padding([4, 10])
                .style(move |_, s| theme::secondary_button(colors, s))
                .on_press(Message::PageDelta(1)),
        ]
        .spacing(10)
        .padding([6, 12])
        .align_y(Alignment::Center);
        content = content.push(pager);
    }

    container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| theme::panel_style(colors.table_bg, None))
        .into()
}

fn build_empty_state<'a>(
    gui: &'a MusicTagGui,
    colors: &'static MusicTagColors,
) -> Element<'a, Message> {
    if gui.is_scanning {
        return container(
            column![
                icons::glyph(icons::FOLDER_OPEN, 30.0, colors.accent_text),
                text("Scanning music library...")
                    .size(15)
                    .color(colors.text_primary),
                status_bar::scan_progress_widget(gui, colors, 240.0, 7.0),
                text(gui.format_live_scan_summary())
                    .size(12)
                    .color(colors.text_muted),
            ]
            .spacing(10)
            .align_x(Alignment::Center),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .into();
    }

    if let Some(missing_dir) = gui.disconnected_root.as_deref() {
        let friendly = friendly_display_path(missing_dir);
        return container(
            column![
                icons::glyph(icons::CLOUD_OFF, 32.0, colors.warning),
                text("Share or folder is not connected")
                    .size(15)
                    .color(colors.text_primary),
                text(friendly).size(12.5).color(colors.accent_text),
                text(
                    "Connect the drive in your file manager - MusicTag will detect it automatically."
                )
                .size(12)
                .color(colors.text_muted),
                button(
                    row![
                        icons::glyph(icons::REFRESH, 15.0, iced::Color::WHITE),
                        text("Retry Connection").size(12.5),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center)
                )
                .padding([6, 14])
                .style(move |_, s| theme::primary_button(colors, gui.dark_mode, s))
                .on_press(Message::RefreshLibrary),
            ]
            .spacing(8)
            .align_x(Alignment::Center),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .into();
    }

    container(
        column![
            text("No audio files to display")
                .size(15)
                .color(colors.text_primary),
            text("Click \"Open folder\" or drag and drop a music directory onto this window.")
                .size(12)
                .color(colors.text_muted),
        ]
        .spacing(6)
        .align_x(Alignment::Center),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .center_x(Length::Fill)
    .center_y(Length::Fill)
    .into()
}

fn build_top_bar<'a>(
    gui: &'a MusicTagGui,
    colors: &'static MusicTagColors,
) -> Element<'a, Message> {
    let active_dir = gui
        .filter
        .folder_prefix
        .as_ref()
        .or_else(|| gui.app.library().root());
    let header_title: Element<'_, Message> = if let Some(dir) = active_dir {
        let friendly = friendly_display_path(dir);
        let raw_path = dir.display().to_string();
        let label = row![
            icons::glyph(icons::FOLDER_OPEN, 16.0, colors.accent_text),
            text(friendly)
                .size(13.5)
                .color(colors.text_primary)
                .wrapping(text::Wrapping::None),
        ]
        .spacing(7)
        .align_y(Alignment::Center);

        tooltip(
            label,
            container(text(raw_path).size(11).color(colors.text_primary))
                .padding([4, 8])
                .style(move |_| theme::card_style(colors.editor_bg, colors.border)),
            tooltip::Position::Bottom,
        )
        .gap(4)
        .into()
    } else {
        text("Music Library")
            .size(14)
            .color(colors.text_primary)
            .into()
    };
    let visible_count = gui.visible_ids.len();
    let missing_count = gui.cached_missing_count;

    let mut top_row = row![header_title, Space::new().width(Length::Fill)]
        .spacing(8)
        .padding([8, 12])
        .align_y(Alignment::Center);

    if missing_count > 0 && !gui.is_scanning && !gui.is_shazaming {
        top_row = top_row.push(
            button(
                row![
                    icons::glyph(icons::GRAPHIC_EQ, 14.0, colors.shazam_blue),
                    text(format!("Auto-Discover ({missing_count})"))
                        .size(11.5)
                        .color(colors.text_primary),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([4, 9])
            .style(move |_, s| theme::secondary_button(colors, s))
            .on_press(Message::AutoDiscoverMissingWithShazam),
        );
    }

    top_row
        .push(icons::flat_icon_action(
            icons::SELECT_ALL,
            "Select all visible files (Ctrl+A)",
            colors.text_primary,
            colors,
            Some(Message::SelectAllVisible),
        ))
        .push(icons::flat_icon_action(
            icons::CLEAR_ALL,
            "Clear selection",
            colors.text_muted,
            colors,
            Some(Message::ClearSelection),
        ))
        .push(
            text(format!("{visible_count} files"))
                .size(12)
                .color(colors.text_muted),
        )
        .into()
}

fn build_column_headers<'a>(
    gui: &'a MusicTagGui,
    colors: &'static MusicTagColors,
) -> Element<'a, Message> {
    container(
        row![
            header_cell("#", SortField::Track, gui, colors, Length::Fixed(48.0)),
            header_cell(
                "Title",
                SortField::Title,
                gui,
                colors,
                Length::FillPortion(3)
            ),
            header_cell(
                "Artist",
                SortField::Artist,
                gui,
                colors,
                Length::FillPortion(2)
            ),
            header_cell(
                "Album",
                SortField::Album,
                gui,
                colors,
                Length::FillPortion(2)
            ),
            header_cell(
                "Format",
                SortField::Format,
                gui,
                colors,
                Length::Fixed(72.0)
            ),
            header_cell(
                "Time",
                SortField::Duration,
                gui,
                colors,
                Length::Fixed(58.0)
            ),
        ]
        .spacing(6)
        .padding([6, 12])
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .style(move |_| theme::panel_style(colors.table_header_bg, Some(colors.border)))
    .into()
}

fn header_cell<'a>(
    label: &'static str,
    field: SortField,
    gui: &MusicTagGui,
    colors: &'static MusicTagColors,
    width: Length,
) -> Element<'a, Message> {
    let suffix = if gui.sort_field == field {
        match gui.sort_direction {
            SortDirection::Ascending => " ▲",
            SortDirection::Descending => " ▼",
        }
    } else {
        ""
    };
    button(
        text(format!("{label}{suffix}"))
            .size(11)
            .color(colors.text_muted),
    )
    .width(width)
    .padding([2, 4])
    .style(move |_, status| {
        theme::row_button(
            colors.table_header_bg,
            colors.button_hover,
            colors.text_muted,
            3.0,
            status,
        )
    })
    .on_press(Message::SortBy(field))
    .into()
}

fn file_row<'a>(
    gui: &MusicTagGui,
    file: &AudioFile,
    row_idx: usize,
    colors: &'static MusicTagColors,
) -> Element<'a, Message> {
    let selected = gui.selected_ids.contains(&file.id);
    let dirty = file.has_unsaved_changes();

    let bg = if selected {
        colors.selection_bg
    } else if row_idx % 2 == 0 {
        colors.table_alt_row
    } else {
        colors.table_bg
    };

    let title_color = if selected {
        colors.accent_text
    } else {
        colors.text_primary
    };

    let track_num = file
        .metadata
        .track
        .number
        .map_or_else(|| "-".to_owned(), |n| n.to_string());
    let track_display = if dirty {
        format!("● {track_num}")
    } else {
        track_num
    };

    let fallback_name = file
        .effective_path()
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Untitled")
        .to_owned();
    let mut title_text = file.metadata.title.clone().unwrap_or(fallback_name);
    if file.pending_path.is_some() {
        title_text.push_str("  [rename]");
    }

    let artist_text = file.metadata.artist_display();
    let album_text = file.metadata.album.clone().unwrap_or_default();
    let duration_text = file.properties.formatted_duration();

    let track_color = if dirty {
        colors.warning
    } else {
        colors.text_muted
    };

    let format_pill = format_badge(file.format, colors);

    let content = row![
        text(track_display)
            .size(12)
            .color(track_color)
            .width(Length::Fixed(48.0)),
        text(title_text)
            .size(12)
            .color(title_color)
            .width(Length::FillPortion(3)),
        text(artist_text)
            .size(12)
            .color(colors.text_muted)
            .width(Length::FillPortion(2)),
        text(album_text)
            .size(12)
            .color(colors.text_muted)
            .width(Length::FillPortion(2)),
        container(format_pill)
            .width(Length::Fixed(72.0))
            .align_x(Alignment::Start),
        text(duration_text)
            .size(11)
            .color(colors.text_muted)
            .width(Length::Fixed(58.0)),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let row_btn = button(content)
        .width(Length::Fill)
        .padding([7, 12])
        .style(move |_, status| {
            theme::row_button(bg, colors.button_hover, title_color, 0.0, status)
        })
        .on_press(Message::RowClicked(file.id, false));

    mouse_area(row_btn)
        .on_right_press(Message::OpenRowContextMenu(file.id))
        .into()
}

/// Renders the floating right-click context menu overlay for the track table.
#[allow(clippy::too_many_lines)]
pub fn context_menu_overlay<'a>(
    gui: &'a MusicTagGui,
    colors: &'static MusicTagColors,
) -> Element<'a, Message> {
    let Some(menu) = gui.context_menu else {
        return Space::new().into();
    };

    let sel_count = gui.selected_ids.len().max(1);
    let suffix = if sel_count > 1 {
        format!(" ({sel_count})")
    } else {
        String::new()
    };

    let is_playing_this = gui.playback.is_loaded()
        && gui.playback.file_id == Some(menu.file_id)
        && gui.playback.is_playing;
    let play_icon = if is_playing_this {
        icons::PAUSE
    } else {
        icons::PLAY
    };
    let play_label = if is_playing_this {
        "Pause Preview".to_owned()
    } else {
        "Play Preview".to_owned()
    };

    let any_selected_dirty = gui.selected_or_focused_ids().iter().any(|id| {
        gui.app
            .library()
            .get(*id)
            .is_some_and(AudioFile::has_unsaved_changes)
    }) || gui.editor.form_modified;
    let can_lookup = !gui.is_shazaming && !gui.is_saving;
    let can_save_sel = any_selected_dirty && !gui.is_saving && !gui.is_cleaning;
    let can_paste = gui.copied_tags.is_some() && !gui.is_saving;

    let menu_items: Vec<Element<'_, Message>> = vec![
        ctx_item(
            play_icon,
            play_label,
            colors.accent_text,
            colors,
            Some(Message::ContextPlayTrack(menu.file_id)),
        ),
        ctx_item(
            icons::PUBLIC,
            format!("Find Info (Free){suffix}"),
            colors.ready,
            colors,
            can_lookup.then_some(Message::FindTrackInfoFree),
        ),
        ctx_item(
            icons::GRAPHIC_EQ,
            format!("Identify with Shazam{suffix}"),
            colors.shazam_blue,
            colors,
            can_lookup.then_some(Message::IdentifyWithShazam),
        ),
        ctx_divider(colors),
        ctx_item(
            icons::CONTENT_COPY,
            format!("Copy{suffix}"),
            colors.text_primary,
            colors,
            Some(Message::CopySelectedTracks),
        ),
        ctx_item(
            icons::CONTENT_PASTE,
            format!("Paste Tags{suffix}"),
            colors.text_primary,
            colors,
            can_paste.then_some(Message::PasteTagsToSelection),
        ),
        ctx_item(
            icons::FOLDER_OPEN,
            format!("Copy File Path{suffix}"),
            colors.text_muted,
            colors,
            Some(Message::CopySelectedPaths),
        ),
        ctx_divider(colors),
        ctx_item(
            icons::SAVE,
            format!("Save{suffix}"),
            colors.accent_text,
            colors,
            can_save_sel.then_some(Message::SaveSelected),
        ),
        ctx_item(
            icons::RESTORE,
            format!("Revert{suffix}"),
            colors.text_primary,
            colors,
            any_selected_dirty.then_some(Message::RevertSelected),
        ),
        ctx_item(
            icons::CLEANING,
            format!("Clear Tags{suffix}"),
            colors.warning,
            colors,
            Some(Message::ClearTagsSelected),
        ),
        ctx_item(
            icons::DELETE,
            format!("Delete File{suffix}..."),
            colors.danger,
            colors,
            (!gui.is_saving).then_some(Message::RequestDeleteSelectedFiles),
        ),
    ];

    let card = container(Column::with_children(menu_items).spacing(1))
        .width(Length::Fixed(224.0))
        .padding([6, 4])
        .style(move |_| theme::card_style(colors.editor_bg, colors.border));

    let backdrop = mouse_area(
        container(Space::new())
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .on_press(Message::CloseContextMenu)
    .on_right_press(Message::CloseContextMenu);

    let positioned = column![
        Space::new().height(Length::Fixed(menu.y)),
        row![Space::new().width(Length::Fixed(menu.x)), card],
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    iced::widget::stack![backdrop, positioned]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn ctx_item<'a>(
    icon: char,
    label: String,
    icon_color: Color,
    colors: &'static MusicTagColors,
    action: Option<Message>,
) -> Element<'a, Message> {
    let fg = if action.is_some() {
        colors.text_primary
    } else {
        Color {
            a: 0.4,
            ..colors.text_muted
        }
    };
    let ic = if action.is_some() {
        icon_color
    } else {
        Color {
            a: 0.35,
            ..icon_color
        }
    };
    let mut btn = button(
        row![icons::glyph(icon, 15.0, ic), text(label).size(12).color(fg)]
            .spacing(8)
            .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([6, 10])
    .style(move |_, status| {
        theme::row_button(Color::TRANSPARENT, colors.button_hover, fg, 5.0, status)
    });
    if let Some(msg) = action {
        btn = btn.on_press(msg);
    }
    btn.into()
}

fn ctx_divider<'a>(colors: &'static MusicTagColors) -> Element<'a, Message> {
    container(Space::new().height(Length::Fixed(1.0)))
        .width(Length::Fill)
        .padding([3, 8])
        .style(move |_| theme::panel_style(colors.border, None))
        .into()
}

fn format_badge<'a>(format: AudioFormat, colors: &'static MusicTagColors) -> Element<'a, Message> {
    let label = tag_editor::short_format_label(format);
    let text_color = match format {
        AudioFormat::Flac
        | AudioFormat::Wav
        | AudioFormat::Aiff
        | AudioFormat::WavPack
        | AudioFormat::MonkeysAudio
        | AudioFormat::Dsf => colors.accent_text,
        AudioFormat::Opus | AudioFormat::OggVorbis | AudioFormat::Speex => colors.shazam_blue,
        _ => colors.text_muted,
    };

    container(
        text(label)
            .size(10.5)
            .font(icons::UI_FONT_BOLD)
            .color(text_color),
    )
    .width(Length::Fixed(54.0))
    .padding([2, 6])
    .center_x(Length::Fixed(54.0))
    .style(move |_| theme::format_badge_style(colors))
    .into()
}
