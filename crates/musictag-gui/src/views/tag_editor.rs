//! Right-hand Tag Editor & Album Artwork inspector panel.

#![allow(clippy::too_many_lines)]

use iced::widget::{
    Space, button, column, container, image, row, scrollable, slider, text, text_input,
};
use iced::{Alignment, Color, Element, Length};
use musictag_core::{AudioFile, AudioFormat, validate_metadata};

use crate::icons;
use crate::message::{EditorField, Message};
use crate::player::format_time_ms;
use crate::state::{MusicTagGui, ShazamCardStatus};
use crate::theme::{self, MusicTagColors};

/// Renders the right-hand Tag Editor panel.
pub fn view<'a>(gui: &'a MusicTagGui, colors: &'static MusicTagColors) -> Element<'a, Message> {
    let Some(file) = gui.focused_file() else {
        return container(
            column![
                text("Tag Editor")
                    .size(14)
                    .font(icons::UI_FONT_BOLD)
                    .color(colors.text_primary),
                text("Select an audio file to inspect and edit its metadata.")
                    .size(12)
                    .color(colors.text_muted),
            ]
            .spacing(10)
            .padding(14),
        )
        .width(Length::Fixed(360.0))
        .height(Length::Fill)
        .style(move |_| theme::panel_style(colors.editor_bg, Some(colors.border)))
        .into();
    };

    let selected_count = gui.selected_ids.len();
    let multi_mode = selected_count > 1;

    let find_label = if gui.is_shazaming && gui.lookup_is_free {
        "Searching...".to_owned()
    } else if multi_mode {
        format!("Find Info ({selected_count})")
    } else {
        "Find Info".to_owned()
    };

    let mut find_btn = button(
        row![
            icons::glyph(icons::PUBLIC, 14.5, colors.ready),
            text(find_label)
                .size(11.5)
                .font(icons::UI_FONT_BOLD)
                .color(colors.text_primary),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([5, 9])
    .style(move |_, s| theme::find_info_button(colors, s));
    if !gui.is_shazaming {
        find_btn = find_btn.on_press(Message::FindTrackInfoFree);
    }

    let shazam_label = if gui.is_shazaming && !gui.lookup_is_free {
        "Shazam...".to_owned()
    } else if multi_mode {
        format!("Shazam ({selected_count})")
    } else {
        "Shazam".to_owned()
    };

    let mut shazam_btn = button(
        row![
            icons::glyph(icons::GRAPHIC_EQ, 14.5, colors.shazam_blue),
            text(shazam_label)
                .size(11.5)
                .font(icons::UI_FONT_BOLD)
                .color(colors.text_primary),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([5, 9])
    .style(move |_, s| theme::shazam_button(colors, s));
    if !gui.is_shazaming {
        shazam_btn = shazam_btn.on_press(Message::IdentifyWithShazam);
    }

    let header_row = row![
        text("Tag Editor")
            .size(14)
            .font(icons::UI_FONT_BOLD)
            .color(colors.text_primary),
        Space::new().width(Length::Fill),
        find_btn,
        shazam_btn,
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let mut form = column![header_row, build_player_card(gui, file, colors)].spacing(10);

    if let Some(shazam_card) = build_shazam_status_card(gui, file, colors) {
        form = form.push(shazam_card);
    }

    if multi_mode {
        form = form.push(
            container(
                text(format!(
                    "{selected_count} files selected - click 'All' beside a field to apply to selection"
                ))
                .size(11)
                .color(colors.accent_text),
            )
            .padding([6, 8])
            .width(Length::Fill)
            .style(move |_| theme::card_style(colors.selection_bg, colors.accent_bg)),
        );
    }

    form = form.push(build_metadata_fields(gui, multi_mode, colors));

    if let Some(validation_box) = build_validation_box(file, colors) {
        form = form.push(validation_box);
    }

    let footer_divider = container(Space::new().height(Length::Fixed(1.0)))
        .width(Length::Fill)
        .style(move |_| theme::panel_style(colors.border, None));

    let revert_btn = button(
        row![
            icons::glyph(icons::RESTORE, 14.5, colors.text_primary),
            text("Revert").size(12).color(colors.text_primary),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([6, 11])
    .style(move |_, s| theme::secondary_button(colors, s))
    .on_press(Message::RevertSelected);

    let save_label = if gui.is_saving {
        "Saving...".to_owned()
    } else if multi_mode {
        format!("Save ({selected_count})")
    } else {
        "Save".to_owned()
    };

    let mut save_btn = button(
        row![
            icons::glyph(icons::SAVE, 14.5, Color::WHITE),
            text(save_label).size(12).font(icons::UI_FONT_BOLD),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([7, 18])
    .style(move |_, s| theme::primary_button(colors, gui.dark_mode, s));
    if !gui.is_saving && !gui.is_cleaning {
        save_btn = save_btn.on_press(Message::SaveSelected);
    }

    let action_buttons = column![
        Space::new().height(Length::Fixed(2.0)),
        footer_divider,
        row![
            icons::flat_icon_action(
                icons::DELETE,
                "Clear all tags on selection",
                colors.danger,
                colors,
                Some(Message::ClearTagsSelected),
            ),
            revert_btn,
            Space::new().width(Length::Fill),
            save_btn,
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    ]
    .spacing(10);

    form = form.push(action_buttons);

    let scroll = scrollable(form.padding(14)).height(Length::Fill);

    container(scroll)
        .width(Length::Fixed(360.0))
        .height(Length::Fill)
        .style(move |_| theme::panel_style(colors.editor_bg, Some(colors.border)))
        .into()
}

#[allow(clippy::cast_precision_loss)]
fn build_player_card<'a>(
    gui: &'a MusicTagGui,
    file: &'a AudioFile,
    colors: &'static MusicTagColors,
) -> Element<'a, Message> {
    let preview: Element<'_, Message> = if let Some(handle) = &gui.artwork_handle {
        container(
            image(handle.clone())
                .width(Length::Fixed(86.0))
                .height(Length::Fixed(86.0)),
        )
        .style(move |_| theme::card_style(colors.editor_bg, colors.border))
        .into()
    } else {
        container(
            column![
                icons::glyph(icons::LIBRARY_MUSIC, 24.0, colors.text_muted),
                text("No Art").size(10.5).color(colors.text_muted),
            ]
            .spacing(3)
            .align_x(Alignment::Center),
        )
        .width(Length::Fixed(86.0))
        .height(Length::Fixed(86.0))
        .center_x(Length::Fixed(86.0))
        .center_y(Length::Fixed(86.0))
        .style(move |_| theme::card_style(colors.editor_bg, colors.border))
        .into()
    };

    let has_art = !file.metadata.artworks.is_empty();
    let mut art_btns = row![icons::flat_icon_action(
        icons::UPLOAD,
        "Replace embedded artwork (or drop JPG/PNG)",
        colors.text_muted,
        colors,
        Some(Message::ReplaceArtworkRequested),
    )]
    .spacing(2)
    .align_y(Alignment::Center);

    if has_art {
        art_btns = art_btns
            .push(icons::flat_icon_action(
                icons::DOWNLOAD,
                "Extract artwork to file",
                colors.text_muted,
                colors,
                Some(Message::ExtractArtworkRequested),
            ))
            .push(icons::flat_icon_action(
                icons::DELETE,
                "Remove embedded artwork",
                colors.danger,
                colors,
                Some(Message::RemoveArtwork),
            ));
    }

    let left_art = column![preview, art_btns]
        .spacing(4)
        .width(Length::Fixed(88.0))
        .align_x(Alignment::Center);

    let fallback_name = file
        .effective_path()
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Untitled")
        .to_owned();
    let display_title = if gui.editor.title.trim().is_empty() {
        file.metadata
            .title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map_or(fallback_name, ToOwned::to_owned)
    } else {
        gui.editor.title.trim().to_owned()
    };

    let subtitle = format_audio_subtitle(file, &gui.editor.artists);

    let pb = &gui.playback;
    let is_this_loaded = pb.is_loaded() && pb.file_id == Some(file.id);
    let play_icon = if is_this_loaded && pb.is_playing {
        icons::PAUSE
    } else {
        icons::PLAY
    };

    let total_ms = if is_this_loaded && pb.duration_ms > 0 {
        pb.duration_ms
    } else {
        file.properties.duration_ms
    };
    let pos_ms = if is_this_loaded { pb.position_ms } else { 0 };
    let dur_secs = ((total_ms as f32) / 1000.0).max(1.0);
    let pos_secs = ((pos_ms as f32) / 1000.0).clamp(0.0, dur_secs);

    let play_circle = button(
        container(icons::glyph(play_icon, 18.0, Color::WHITE))
            .center_x(Length::Fill)
            .center_y(Length::Fill),
    )
    .width(Length::Fixed(34.0))
    .height(Length::Fixed(34.0))
    .padding(0)
    .style(move |_, s| theme::circle_play_button(colors, gui.dark_mode, s))
    .on_press(Message::PlaybackTogglePlay);

    let seek_slider = slider(0.0..=dur_secs, pos_secs, Message::PlaybackSeek)
        .step(0.5_f32)
        .width(Length::Fill)
        .style(move |_, s| theme::slider_style(colors, s));

    let time_row = row![
        text(format_time_ms(pos_ms))
            .size(10.5)
            .color(colors.text_muted),
        Space::new().width(Length::Fill),
        text(format_time_ms(total_ms))
            .size(10.5)
            .color(colors.text_muted),
    ]
    .width(Length::Fill);

    let transport_row = row![
        play_circle,
        column![seek_slider, time_row]
            .spacing(2)
            .width(Length::Fill),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    let (status_dot_color, status_label) = if is_this_loaded && pb.is_loading {
        (colors.warning, "Loading...")
    } else if is_this_loaded && pb.is_playing {
        (colors.ready, "Playing")
    } else if is_this_loaded && pb.is_paused {
        (colors.warning, "Paused")
    } else {
        (colors.text_muted, "Ready")
    };

    let mut footer_row = row![
        text("●").size(8.5).color(status_dot_color),
        text(status_label).size(11).color(status_dot_color),
        Space::new().width(Length::Fill),
    ]
    .spacing(5)
    .align_y(Alignment::Center);

    if is_this_loaded {
        let vol_icon = if pb.muted || pb.volume <= 0.01 {
            icons::VOLUME_OFF
        } else {
            icons::VOLUME_UP
        };
        let effective_vol = if pb.muted { 0.0 } else { pb.volume };
        footer_row = footer_row
            .push(icons::flat_icon_action(
                icons::STOP,
                "Stop playback",
                colors.text_muted,
                colors,
                Some(Message::PlaybackStop),
            ))
            .push(icons::flat_icon_action(
                vol_icon,
                if pb.muted { "Unmute" } else { "Mute" },
                colors.text_muted,
                colors,
                Some(Message::PlaybackToggleMute),
            ))
            .push(
                slider(0.0..=1.0, effective_vol, Message::PlaybackVolumeChanged)
                    .step(0.05_f32)
                    .width(Length::Fixed(62.0))
                    .style(move |_, s| theme::slider_style(colors, s)),
            );
    }

    let right_player = column![
        text(display_title)
            .size(13)
            .font(icons::UI_FONT_BOLD)
            .color(colors.text_primary)
            .wrapping(text::Wrapping::WordOrGlyph),
        text(subtitle)
            .size(11)
            .color(colors.text_muted)
            .wrapping(text::Wrapping::WordOrGlyph),
        Space::new().height(Length::Fixed(2.0)),
        transport_row,
        footer_row,
    ]
    .spacing(4)
    .width(Length::Fill);

    container(
        row![left_art, right_player]
            .spacing(12)
            .align_y(Alignment::Center),
    )
    .padding(10)
    .width(Length::Fill)
    .style(move |_| theme::card_style(colors.input_bg, colors.border))
    .into()
}

fn build_shazam_status_card<'a>(
    gui: &'a MusicTagGui,
    file: &'a AudioFile,
    colors: &'static MusicTagColors,
) -> Option<Element<'a, Message>> {
    let status = gui.shazam_card.as_ref()?;
    let mut offer_try_shazam = false;

    let (border_color, icon_char, icon_color, headline, details, footnote, footnote_color) =
        match status {
            ShazamCardStatus::Identifying {
                is_free,
                total,
                completed,
            } => {
                if *is_free {
                    let sub = if *total <= 1 {
                        "Checking MusicBrainz, Deezer & iTunes (free, no API key)...".to_owned()
                    } else {
                        format!(
                            "Checking track {} of {} in free databases...",
                            completed + 1,
                            total
                        )
                    };
                    (
                        colors.ready,
                        icons::PUBLIC,
                        colors.ready,
                        "Searching Free Databases...".to_owned(),
                        sub,
                        "Free lookup - no API key required".to_owned(),
                        colors.ready,
                    )
                } else {
                    let sub = if *total <= 1 {
                        "Analyzing audio fingerprint...".to_owned()
                    } else {
                        format!("Checking track {} of {}...", completed + 1, total)
                    };
                    (
                        colors.shazam_blue,
                        icons::GRAPHIC_EQ,
                        colors.shazam_blue,
                        "Identifying with Shazam...".to_owned(),
                        sub,
                        "Audio bytes read silently - click Cancel in status bar to stop".to_owned(),
                        colors.shazam_blue,
                    )
                }
            }
            ShazamCardStatus::Matched {
                file_id,
                is_free,
                headline,
                details,
                footnote,
            } => {
                if *file_id != file.id {
                    return None;
                }
                let (accent, glyph) = if *is_free {
                    (colors.ready, icons::PUBLIC)
                } else {
                    (colors.shazam_blue, icons::GRAPHIC_EQ)
                };
                (
                    accent,
                    glyph,
                    accent,
                    headline.clone(),
                    details.clone(),
                    footnote.clone(),
                    accent,
                )
            }
            ShazamCardStatus::NoMatch {
                file_id,
                is_free,
                from_cache,
            } => {
                if *file_id != file.id {
                    return None;
                }
                if *is_free {
                    offer_try_shazam = true;
                    (
                        colors.warning,
                        icons::PUBLIC,
                        colors.warning,
                        "No Free Database Match".to_owned(),
                        "MusicBrainz, Deezer & iTunes could not match this file's tags or filename."
                            .to_owned(),
                        "Try Shazam audio recognition (API key required) for untagged tracks"
                            .to_owned(),
                        colors.warning,
                    )
                } else {
                    let foot = if *from_cache {
                        "Served from local cache (0 API credits used)".to_owned()
                    } else {
                        "Cached locally so repeated clicks won't use extra quota".to_owned()
                    };
                    (
                        colors.warning,
                        icons::GRAPHIC_EQ,
                        colors.warning,
                        "No Shazam Match Found".to_owned(),
                        "Shazam could not recognize this audio track.".to_owned(),
                        foot,
                        colors.warning,
                    )
                }
            }
            ShazamCardStatus::Error { message } => (
                colors.danger,
                icons::GRAPHIC_EQ,
                colors.danger,
                "Online Lookup Failed".to_owned(),
                message.clone(),
                "Check Settings -> Artwork & Online or try again shortly".to_owned(),
                colors.text_muted,
            ),
        };

    let dismiss_btn = icons::flat_icon_action(
        icons::CLOSE,
        "Dismiss status",
        colors.text_muted,
        colors,
        Some(Message::DismissShazamCard),
    );

    let mut body_col = column![
        text(headline)
            .size(12)
            .font(icons::UI_FONT_BOLD)
            .color(colors.text_primary),
        text(details)
            .size(11)
            .color(colors.text_muted)
            .wrapping(text::Wrapping::WordOrGlyph),
        text(footnote)
            .size(10.5)
            .color(footnote_color)
            .wrapping(text::Wrapping::WordOrGlyph),
    ]
    .spacing(3)
    .width(Length::Fill);

    if offer_try_shazam && !gui.is_shazaming {
        body_col = body_col.push(
            button(
                row![
                    icons::glyph(icons::GRAPHIC_EQ, 13.0, colors.shazam_blue),
                    text("Try Shazam (API key)")
                        .size(11)
                        .color(colors.text_primary),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([3, 8])
            .style(move |_, s| theme::shazam_button(colors, s))
            .on_press(Message::IdentifyWithShazam),
        );
    }

    let card = container(
        row![
            icons::glyph(icon_char, 22.0, icon_color),
            body_col,
            dismiss_btn,
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .padding([9, 10])
    .width(Length::Fill)
    .style(move |_| theme::accent_card_style(colors.input_bg, border_color));

    Some(card.into())
}

fn format_audio_subtitle(file: &AudioFile, editor_artists: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    let artist = if editor_artists.trim().is_empty() {
        file.metadata.artist_display().trim().to_owned()
    } else {
        editor_artists.trim().to_owned()
    };
    if !artist.is_empty() {
        parts.push(artist);
    }
    if let Some(kbps) = file.properties.bitrate_kbps
        && kbps > 0
    {
        parts.push(format!("{kbps} kbps"));
    } else if let Some(bits) = file.properties.bit_depth
        && bits > 0
    {
        parts.push(format!("{bits}-bit"));
    }
    let fmt_tag = short_format_label(file.format);
    if let Some(hz) = file.properties.sample_rate_hz
        && hz > 0
    {
        let khz_tenths = (hz + 50) / 100;
        let whole = khz_tenths / 10;
        let frac = khz_tenths % 10;
        if frac == 0 {
            parts.push(format!("{whole} kHz {fmt_tag}"));
        } else {
            parts.push(format!("{whole}.{frac} kHz {fmt_tag}"));
        }
    } else {
        parts.push(fmt_tag.to_owned());
    }
    parts.join(" · ")
}

pub(crate) const fn short_format_label(format: AudioFormat) -> &'static str {
    match format {
        AudioFormat::Mp3 => "MP3",
        AudioFormat::Mp2 => "MP2",
        AudioFormat::Flac => "FLAC",
        AudioFormat::OggVorbis => "OGG",
        AudioFormat::Opus => "OPUS",
        AudioFormat::Speex => "SPX",
        AudioFormat::Mp4 => "M4A",
        AudioFormat::Aac => "AAC",
        AudioFormat::Wav => "WAV",
        AudioFormat::Aiff => "AIFF",
        AudioFormat::WavPack => "WV",
        AudioFormat::Musepack => "MPC",
        AudioFormat::MonkeysAudio => "APE",
        AudioFormat::Wma => "WMA",
        AudioFormat::Dsf => "DSF",
        AudioFormat::Unknown => "AUDIO",
    }
}

fn build_metadata_fields<'a>(
    gui: &'a MusicTagGui,
    multi_mode: bool,
    colors: &'static MusicTagColors,
) -> Element<'a, Message> {
    column![
        field_row(
            "Title",
            EditorField::Title,
            &gui.editor.title,
            multi_mode,
            colors
        ),
        field_row(
            "Artist",
            EditorField::Artists,
            &gui.editor.artists,
            multi_mode,
            colors
        ),
        field_row(
            "Album",
            EditorField::Album,
            &gui.editor.album,
            multi_mode,
            colors
        ),
        field_row(
            "Album artist",
            EditorField::AlbumArtists,
            &gui.editor.album_artists,
            multi_mode,
            colors
        ),
        field_row(
            "Genre",
            EditorField::Genres,
            &gui.editor.genres,
            multi_mode,
            colors
        ),
        compact_pair_row(
            "Track",
            EditorField::TrackNumber,
            &gui.editor.track_number,
            EditorField::TrackTotal,
            &gui.editor.track_total,
            "Year",
            EditorField::ReleaseDate,
            &gui.editor.release_date,
            colors,
        ),
        compact_pair_row(
            "Disc",
            EditorField::DiscNumber,
            &gui.editor.disc_number,
            EditorField::DiscTotal,
            &gui.editor.disc_total,
            "BPM",
            EditorField::Bpm,
            &gui.editor.bpm,
            colors,
        ),
        field_row(
            "Composer",
            EditorField::Composers,
            &gui.editor.composers,
            multi_mode,
            colors
        ),
        field_row(
            "Publisher",
            EditorField::Publisher,
            &gui.editor.publisher,
            multi_mode,
            colors
        ),
        field_row(
            "Copyright",
            EditorField::Copyright,
            &gui.editor.copyright,
            multi_mode,
            colors
        ),
        field_row(
            "Comment",
            EditorField::Comment,
            &gui.editor.comment,
            multi_mode,
            colors
        ),
        field_row(
            "Lyrics",
            EditorField::Lyrics,
            &gui.editor.lyrics,
            false,
            colors
        ),
    ]
    .spacing(8)
    .into()
}

fn build_validation_box<'a>(
    file: &musictag_core::AudioFile,
    colors: &'static MusicTagColors,
) -> Option<Element<'a, Message>> {
    let issues = validate_metadata(&file.metadata, None);
    if issues.is_empty() {
        return None;
    }
    let mut issue_col = column![text("Validation hints").size(11).color(colors.warning)].spacing(3);
    for issue in issues.iter().take(4) {
        issue_col = issue_col.push(
            text(format!("• {}: {}", issue.field, issue.message))
                .size(11)
                .color(colors.warning),
        );
    }
    Some(
        container(issue_col)
            .padding(8)
            .width(Length::Fill)
            .style(move |_| theme::card_style(colors.input_bg, colors.warning))
            .into(),
    )
}

fn field_row<'a>(
    label: &'static str,
    field: EditorField,
    value: &'a str,
    show_apply_all: bool,
    colors: &'static MusicTagColors,
) -> Element<'a, Message> {
    let mut r = row![
        text(label)
            .size(12)
            .color(colors.text_muted)
            .width(Length::Fixed(78.0)),
        text_input("", value)
            .size(12)
            .padding([5, 8])
            .width(Length::Fill)
            .align_x(iced::alignment::Horizontal::Left)
            .style(move |_, s| theme::input_style(colors, s))
            .on_input(move |v| Message::EditorFieldChanged(field, v))
            .on_submit(Message::ApplyEditorChanges),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    if show_apply_all {
        r = r.push(
            button(text("All").size(10))
                .padding([4, 6])
                .style(move |_, s| theme::secondary_button(colors, s))
                .on_press(Message::ApplyFieldToSelection(field)),
        );
    }

    r.into()
}

#[allow(clippy::too_many_arguments)]
fn compact_pair_row<'a>(
    left_label: &'static str,
    num_field: EditorField,
    num_val: &'a str,
    total_field: EditorField,
    total_val: &'a str,
    right_label: &'static str,
    right_field: EditorField,
    right_val: &'a str,
    colors: &'static MusicTagColors,
) -> Element<'a, Message> {
    row![
        text(left_label)
            .size(12)
            .color(colors.text_muted)
            .width(Length::Fixed(42.0)),
        text_input("#", num_val)
            .size(12)
            .padding([5, 6])
            .width(Length::Fixed(44.0))
            .align_x(iced::alignment::Horizontal::Left)
            .style(move |_, s| theme::input_style(colors, s))
            .on_input(move |v| Message::EditorFieldChanged(num_field, v))
            .on_submit(Message::ApplyEditorChanges),
        text("/").size(12).color(colors.text_muted),
        text_input("Tot", total_val)
            .size(12)
            .padding([5, 6])
            .width(Length::Fixed(44.0))
            .align_x(iced::alignment::Horizontal::Left)
            .style(move |_, s| theme::input_style(colors, s))
            .on_input(move |v| Message::EditorFieldChanged(total_field, v))
            .on_submit(Message::ApplyEditorChanges),
        text(right_label)
            .size(12)
            .color(colors.text_muted)
            .width(Length::Fixed(36.0)),
        text_input("", right_val)
            .size(12)
            .padding([5, 6])
            .width(Length::Fill)
            .align_x(iced::alignment::Horizontal::Left)
            .style(move |_, s| theme::input_style(colors, s))
            .on_input(move |v| Message::EditorFieldChanged(right_field, v))
            .on_submit(Message::ApplyEditorChanges),
    ]
    .spacing(5)
    .align_y(Alignment::Center)
    .into()
}
