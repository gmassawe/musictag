//! Modal overlay dialogs: Pattern & Batch Tools, Before/After Diff Preview, and 6-tab Settings.

#![allow(clippy::too_many_lines)]

use iced::widget::{
    Column, Space, button, checkbox, column, container, image, row, scrollable, text, text_input,
};
use iced::{Alignment, Color, Element, Length};
use musictag_app::filesystem::ExtensionCase;
use musictag_app::{TextTargetField, ThemeMode};
use musictag_core::{CaseMode, CompilationTitleSplit, Id3v2Version, WhitespaceMode};

use crate::icons;
use crate::message::{ActiveModal, Message, SettingsTab, ToolsTab};
use crate::state::MusicTagGui;
use crate::theme::{self, MusicTagColors};

/// Renders the active modal centered over a dimmed backdrop.
pub fn view<'a>(gui: &'a MusicTagGui, colors: &'static MusicTagColors) -> Element<'a, Message> {
    let (width, dialog_body): (f32, Element<'_, Message>) = match gui.active_modal {
        ActiveModal::Tools => (700.0, tools_modal(gui, colors)),
        ActiveModal::DiffPreview => (720.0, diff_modal(gui, colors)),
        ActiveModal::Settings => (860.0, settings_modal(gui, colors)),
        ActiveModal::About => (460.0, about_modal(gui, colors)),
        ActiveModal::ShazamKeyRequired => (460.0, shazam_key_alert_modal(gui, colors)),
        ActiveModal::ConfirmDeleteFiles => (460.0, confirm_delete_modal(gui, colors)),
        ActiveModal::None => (0.0, Space::new().into()),
    };

    let card = container(dialog_body)
        .width(Length::Fixed(width))
        .padding(18)
        .style(move |_| theme::card_style(colors.editor_bg, colors.border));

    container(card)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(|_| theme::panel_style(Color::from_rgba(0.0, 0.0, 0.0, 0.62), None))
        .into()
}

fn modal_header<'a>(
    icon: char,
    title: &'static str,
    colors: &'static MusicTagColors,
) -> Element<'a, Message> {
    row![
        icons::glyph(icon, 20.0, colors.accent_text),
        text(title)
            .size(15)
            .font(icons::UI_FONT_BOLD)
            .color(colors.text_primary),
        Space::new().width(Length::Fill),
        icons::flat_icon_action(
            icons::CLOSE,
            "Close (Esc)",
            colors.text_muted,
            colors,
            Some(Message::CloseModal),
        ),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .into()
}

fn shazam_key_alert_modal<'a>(
    gui: &'a MusicTagGui,
    colors: &'static MusicTagColors,
) -> Element<'a, Message> {
    column![
        modal_header(icons::WARNING, "Shazam API Key Required", colors),
        text("An API key is needed for Shazam to work.")
            .size(13)
            .font(icons::UI_FONT_BOLD)
            .color(colors.text_primary),
        text(
            "Get an API key from https://shazam-api.com and enter it in Settings -> Artwork & Online."
        )
        .size(12.5)
        .color(colors.text_muted),
        row![
            button(
                row![
                    icons::glyph(icons::OPEN_IN_NEW, 14.0, colors.text_primary),
                    text("Get API Key").size(12)
                ]
                .spacing(5)
                .align_y(Alignment::Center)
            )
            .padding([6, 12])
            .style(move |_, s| theme::secondary_button(colors, s))
            .on_press(Message::OpenExternalUrl(
                "https://shazam-api.com/".to_owned()
            )),
            Space::new().width(Length::Fill),
            button(text("Cancel").size(12))
                .padding([6, 12])
                .style(move |_, s| theme::secondary_button(colors, s))
                .on_press(Message::CloseModal),
            button(
                row![
                    icons::glyph(icons::SETTINGS, 14.0, Color::WHITE),
                    text("Open Settings").size(12.5)
                ]
                .spacing(5)
                .align_y(Alignment::Center)
            )
            .padding([6, 14])
            .style(move |_, s| theme::primary_button(colors, gui.dark_mode, s))
            .on_press(Message::OpenSettingsTab(SettingsTab::ArtworkAndProviders)),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(12)
    .into()
}

fn about_modal<'a>(gui: &'a MusicTagGui, colors: &'static MusicTagColors) -> Element<'a, Message> {
    const WEBSITE_URL: &str = "https://musictag.dev";
    const REPO_URL: &str = "https://github.com/gmassawe/musictag";

    let info_card = container(
        column![
            row![
                text("Author")
                    .size(12)
                    .color(colors.text_muted)
                    .width(Length::Fixed(72.0)),
                text("George Massawe")
                    .size(12.5)
                    .font(icons::UI_FONT_BOLD)
                    .color(colors.text_primary),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            row![
                text("Website")
                    .size(12)
                    .color(colors.text_muted)
                    .width(Length::Fixed(72.0)),
                button(
                    row![
                        text(WEBSITE_URL).size(12).color(colors.accent_text),
                        icons::glyph(icons::OPEN_IN_NEW, 13.0, colors.accent_text),
                    ]
                    .spacing(5)
                    .align_y(Alignment::Center),
                )
                .padding([2, 0])
                .style(move |_, s| {
                    theme::row_button(
                        Color::TRANSPARENT,
                        colors.button_hover,
                        colors.accent_text,
                        4.0,
                        s,
                    )
                })
                .on_press(Message::OpenExternalUrl(WEBSITE_URL.to_owned())),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            row![
                text("Source")
                    .size(12)
                    .color(colors.text_muted)
                    .width(Length::Fixed(72.0)),
                button(
                    row![
                        text("github.com/gmassawe/musictag")
                            .size(12)
                            .color(colors.accent_text),
                        icons::glyph(icons::OPEN_IN_NEW, 13.0, colors.accent_text),
                    ]
                    .spacing(5)
                    .align_y(Alignment::Center),
                )
                .padding([2, 0])
                .style(move |_, s| {
                    theme::row_button(
                        Color::TRANSPARENT,
                        colors.button_hover,
                        colors.accent_text,
                        4.0,
                        s,
                    )
                })
                .on_press(Message::OpenExternalUrl(REPO_URL.to_owned())),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            row![
                text("License")
                    .size(12)
                    .color(colors.text_muted)
                    .width(Length::Fixed(72.0)),
                text("MIT License").size(12).color(colors.text_primary),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(8),
    )
    .width(Length::Fill)
    .padding(12)
    .style(move |_| theme::card_style(colors.input_bg, colors.border));

    column![
        modal_header(icons::INFO, "About MusicTag", colors),
        column![
            image(gui.app_icon_handle.clone())
                .width(Length::Fixed(76.0))
                .height(Length::Fixed(76.0)),
            text("MusicTag")
                .size(18)
                .font(icons::UI_FONT_BOLD)
                .color(colors.text_primary),
            text(format!("Version {}", env!("CARGO_PKG_VERSION")))
                .size(12)
                .color(colors.text_muted),
            text("Audio metadata editor")
                .size(12.5)
                .color(colors.text_muted),
        ]
        .spacing(6)
        .width(Length::Fill)
        .align_x(Alignment::Center),
        info_card,
        row![
            Space::new().width(Length::Fill),
            button(text("Close").size(12.5))
                .padding([6, 16])
                .style(move |_, s| theme::primary_button(colors, gui.dark_mode, s))
                .on_press(Message::CloseModal),
        ],
    ]
    .spacing(14)
    .into()
}

fn tools_modal<'a>(gui: &'a MusicTagGui, colors: &'static MusicTagColors) -> Element<'a, Message> {
    let tabs = row![
        tools_tab_btn(
            icons::AUTO_FIX,
            "Fill Tags",
            ToolsTab::FillFromFilename,
            gui.tools_tab,
            colors
        ),
        tools_tab_btn(
            icons::RENAME,
            "Rename Files",
            ToolsTab::RenameFromTags,
            gui.tools_tab,
            colors
        ),
        tools_tab_btn(
            icons::TEXT_FIELDS,
            "Process Fields",
            ToolsTab::ProcessText,
            gui.tools_tab,
            colors
        ),
        tools_tab_btn(
            icons::CLEANING,
            "Clean Up Tags",
            ToolsTab::CleanUpTags,
            gui.tools_tab,
            colors
        ),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let target_count = gui.target_file_ids().len();
    let body: Element<'_, Message> = match gui.tools_tab {
        ToolsTab::FillFromFilename => column![
            text(format!(
                "Extract tags from filename/path for {target_count} target file(s)."
            ))
            .size(12.5)
            .color(colors.text_muted),
            text("Tokens: %a/{artist}, %b/{album}, %n/{track}, %t/{title}, %y/{year}, %d/{disc}")
                .size(11.5)
                .color(colors.text_muted),
            text_input("%a/%b/%n - %t", &gui.tag_pattern)
                .size(12.5)
                .padding([6, 10])
                .style(move |_, s| theme::input_style(colors, s))
                .on_input(Message::TagPatternChanged),
            setting_checkbox(
                gui.fill_overwrite,
                "Overwrite existing non-empty tag fields",
                Message::ToggleFillOverwrite
            ),
            row![
                button(
                    row![
                        icons::glyph(icons::AUTO_FIX, 15.0, Color::WHITE),
                        text("Apply Fill Tags").size(12.5)
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center)
                )
                .padding([7, 14])
                .style(move |_, s| theme::primary_button(colors, gui.dark_mode, s))
                .on_press(Message::ExecuteFillFromFilename),
                Space::new().width(Length::Fill),
                button(text("Fill Tag Options...").size(12))
                    .padding([6, 10])
                    .style(move |_, s| theme::secondary_button(colors, s))
                    .on_press(Message::OpenSettingsTab(SettingsTab::FillTagOptions)),
            ]
            .align_y(Alignment::Center),
        ]
        .spacing(10)
        .into(),

        ToolsTab::RenameFromTags => column![
            text(format!(
                "Stage conflict-checked filenames from tags for {target_count} target file(s)."
            ))
            .size(12.5)
            .color(colors.text_muted),
            text("Examples: {track} - {title}   or   {artist}/{year} - {album}/{track} - {title}")
                .size(11.5)
                .color(colors.text_muted),
            text_input("{track} - {title}", &gui.rename_pattern)
                .size(12.5)
                .padding([6, 10])
                .style(move |_, s| theme::input_style(colors, s))
                .on_input(Message::RenamePatternChanged),
            row![
                button(
                    row![
                        icons::glyph(icons::RENAME, 15.0, Color::WHITE),
                        text("Stage Renames").size(12.5)
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center)
                )
                .padding([7, 14])
                .style(move |_, s| theme::primary_button(colors, gui.dark_mode, s))
                .on_press(Message::ExecuteStageRenames),
                Space::new().width(Length::Fill),
                button(text("Rename File Options...").size(12))
                    .padding([6, 10])
                    .style(move |_, s| theme::secondary_button(colors, s))
                    .on_press(Message::OpenSettingsTab(SettingsTab::RenameFileOptions)),
            ]
            .align_y(Alignment::Center),
        ]
        .spacing(10)
        .into(),

        ToolsTab::ProcessText => process_text_tab(gui, target_count, colors),
        ToolsTab::CleanUpTags => clean_up_tags_tab(gui, colors),
    };

    column![
        modal_header(icons::AUTO_FIX, "Scanner & Batch Tools", colors),
        tabs,
        body,
    ]
    .spacing(12)
    .into()
}

fn clean_up_tags_tab<'a>(
    gui: &'a MusicTagGui,
    colors: &'static MusicTagColors,
) -> Element<'a, Message> {
    let opts = &gui.cleanup_options;
    let total_library = gui.app.library().len();
    let selected_count = gui.target_file_ids().len();
    let effective_count = if gui.cleanup_entire_library {
        total_library
    } else {
        selected_count
    };

    let scope_row = row![
        chip_btn(
            "Entire Loaded Library",
            gui.cleanup_entire_library,
            colors,
            Message::CleanupScopeEntireLibrary(true)
        ),
        chip_btn(
            "Selected Files Only",
            !gui.cleanup_entire_library,
            colors,
            Message::CleanupScopeEntireLibrary(false)
        ),
        Space::new().width(Length::Fill),
        text(format!("Target: {effective_count} file(s)"))
            .size(12)
            .color(colors.text_muted),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let comp_row = row![
        chip_btn(
            "Off",
            opts.compilation_split == CompilationTitleSplit::Off,
            colors,
            Message::CleanupCompilationSplit(CompilationTitleSplit::Off)
        ),
        chip_btn(
            "Title - Artist",
            opts.compilation_split == CompilationTitleSplit::TitleDashArtist,
            colors,
            Message::CleanupCompilationSplit(CompilationTitleSplit::TitleDashArtist)
        ),
        chip_btn(
            "Artist - Title",
            opts.compilation_split == CompilationTitleSplit::ArtistDashTitle,
            colors,
            Message::CleanupCompilationSplit(CompilationTitleSplit::ArtistDashTitle)
        ),
    ]
    .spacing(6);

    column![
        scope_row,
        section_title("Spam, Websites & Junk Fields", colors),
        setting_checkbox(
            opts.strip_urls_and_handles,
            "Strip URLs, spam domains (e.g. example.com), & @handles",
            Message::CleanupStripUrlsHandles
        ),
        setting_checkbox(
            opts.clear_junk_copyright,
            "Clear scene release-group junk in Copyright (e.g. ©EX-RG)",
            Message::CleanupClearJunkCopyright
        ),
        row![
            setting_checkbox(
                opts.clear_comment,
                "Clear all Comments",
                Message::CleanupClearComment
            ),
            setting_checkbox(
                opts.clear_copyright,
                "Clear all Copyrights",
                Message::CleanupClearCopyright
            ),
            setting_checkbox(
                opts.clear_lyrics,
                "Clear all Lyrics",
                Message::CleanupClearLyrics
            ),
        ]
        .spacing(16),
        section_title("Artist & Compilation Name Cleanup", colors),
        setting_checkbox(
            opts.strip_artist_track_numbers,
            "Strip leading track numbers from Artist (01. Inna -> Inna; keeps 50 Cent, 2Pac)",
            Message::CleanupStripArtistNumbers
        ),
        setting_checkbox(
            opts.strip_artist_prefix_tags,
            "Strip leading audio tags from Artist ((Acapella) Mya -> Mya)",
            Message::CleanupStripArtistTags
        ),
        setting_checkbox(
            opts.split_artist_song_jam,
            "Split jammed Artist-Song entries (Xzibit-Los Angeles Times -> Xzibit)",
            Message::CleanupSplitArtistJam
        ),
        column![
            field_label(
                "When Artist is \"Various\" or blank, split Title on \" - \" as:",
                colors
            ),
            comp_row,
        ]
        .spacing(5),
        row![
            button(
                row![
                    icons::glyph(icons::CLEANING, 15.0, Color::WHITE),
                    text(format!("Clean Up {effective_count} File(s)")).size(12.5)
                ]
                .spacing(6)
                .align_y(Alignment::Center)
            )
            .padding([7, 14])
            .style(move |_, s| theme::primary_button(colors, gui.dark_mode, s))
            .on_press(Message::ExecuteTagCleanup),
            Space::new().width(Length::Fill),
            text("Undoable (Ctrl+Z) · Review in Diff Preview before saving (Ctrl+S)")
                .size(11)
                .color(colors.text_muted),
        ]
        .align_y(Alignment::Center),
    ]
    .spacing(9)
    .into()
}

fn process_text_tab<'a>(
    gui: &'a MusicTagGui,
    target_count: usize,
    colors: &'static MusicTagColors,
) -> Element<'a, Message> {
    let enabled_fields = gui.app.config().process_fields.target_fields().len();

    let case_row = row![
        chip_btn(
            "Unchanged",
            gui.process_case == CaseMode::Unchanged,
            colors,
            Message::ProcessCaseChanged(CaseMode::Unchanged)
        ),
        chip_btn(
            "Title Case",
            matches!(gui.process_case, CaseMode::TitleCase { .. }),
            colors,
            Message::ProcessCaseChanged(CaseMode::TitleCase {
                uppercase_prepositions: false,
                preserve_roman_numerals: true,
            })
        ),
        chip_btn(
            "Sentence",
            gui.process_case == CaseMode::SentenceCase,
            colors,
            Message::ProcessCaseChanged(CaseMode::SentenceCase)
        ),
        chip_btn(
            "UPPER",
            gui.process_case == CaseMode::Uppercase,
            colors,
            Message::ProcessCaseChanged(CaseMode::Uppercase)
        ),
        chip_btn(
            "lower",
            gui.process_case == CaseMode::Lowercase,
            colors,
            Message::ProcessCaseChanged(CaseMode::Lowercase)
        ),
    ]
    .spacing(6);

    let ws_row = row![
        chip_btn(
            "Keep spaces",
            gui.process_whitespace == WhitespaceMode::Unchanged,
            colors,
            Message::ProcessWhitespaceChanged(WhitespaceMode::Unchanged)
        ),
        chip_btn(
            "_ to Space",
            gui.process_whitespace == WhitespaceMode::UnderscoresToSpaces,
            colors,
            Message::ProcessWhitespaceChanged(WhitespaceMode::UnderscoresToSpaces)
        ),
        chip_btn(
            "Space to _",
            gui.process_whitespace == WhitespaceMode::SpacesToUnderscores,
            colors,
            Message::ProcessWhitespaceChanged(WhitespaceMode::SpacesToUnderscores)
        ),
        chip_btn(
            "Collapse",
            gui.process_whitespace == WhitespaceMode::CollapseSpaces,
            colors,
            Message::ProcessWhitespaceChanged(WhitespaceMode::CollapseSpaces)
        ),
    ]
    .spacing(6);

    column![
        text(format!(
            "Transform {enabled_fields} configured field(s) across {target_count} file(s)."
        ))
        .size(12.5)
        .color(colors.text_muted),
        field_label("Capitalization", colors),
        case_row,
        field_label("Whitespace", colors),
        ws_row,
        row![
            text_input("Find text (optional)", &gui.find_pattern)
                .size(12.5)
                .padding([6, 8])
                .style(move |_, s| theme::input_style(colors, s))
                .on_input(Message::FindPatternChanged),
            text_input("Replace with", &gui.replace_pattern)
                .size(12.5)
                .padding([6, 8])
                .style(move |_, s| theme::input_style(colors, s))
                .on_input(Message::ReplacePatternChanged),
        ]
        .spacing(8),
        setting_checkbox(
            gui.find_use_regex,
            "Interpret Find pattern as regular expression",
            Message::ToggleFindRegex
        ),
        row![
            button(text("Apply Process Fields").size(12.5))
                .padding([7, 14])
                .style(move |_, s| theme::primary_button(colors, gui.dark_mode, s))
                .on_press(Message::ExecuteTextProcessing),
            Space::new().width(Length::Fill),
            button(text("Process Fields Options...").size(12))
                .padding([6, 10])
                .style(move |_, s| theme::secondary_button(colors, s))
                .on_press(Message::OpenSettingsTab(SettingsTab::ProcessFields)),
        ]
        .align_y(Alignment::Center),
    ]
    .spacing(9)
    .into()
}

fn diff_modal<'a>(gui: &'a MusicTagGui, colors: &'static MusicTagColors) -> Element<'a, Message> {
    let (total_dirty, diffs) = gui.app.pending_diffs_limited(60);

    let list: Element<'_, Message> = if diffs.is_empty() {
        text("No pending metadata or filename changes.")
            .size(12.5)
            .color(colors.text_muted)
            .into()
    } else {
        let mut items = Vec::with_capacity(diffs.len());
        for diff in diffs {
            let file_id = diff.file_id;
            let is_focused = gui.focused_id == Some(file_id);
            let name = diff
                .current_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("file")
                .to_owned();

            let header = row![
                text(name)
                    .size(12.5)
                    .font(icons::UI_FONT_BOLD)
                    .color(if is_focused {
                        colors.accent_text
                    } else {
                        colors.text_primary
                    })
                    .width(Length::Fill),
                button(text("Edit").size(11).color(colors.text_primary))
                    .padding([2, 8])
                    .style(move |_, s| theme::secondary_button(colors, s))
                    .on_press(Message::SelectDiffFile(file_id, true)),
            ]
            .spacing(8)
            .align_y(Alignment::Center);

            let mut card_col = column![header].spacing(4);

            for field in &diff.changed_fields {
                let (label, before_val, after_val) =
                    format_diff_field(field, &diff.before, &diff.after);
                card_col = card_col.push(
                    row![
                        text(format!("{label}:"))
                            .size(11)
                            .font(icons::UI_FONT_BOLD)
                            .color(colors.text_muted)
                            .width(Length::Fixed(78.0)),
                        text(before_val)
                            .size(11)
                            .color(colors.danger)
                            .wrapping(text::Wrapping::WordOrGlyph),
                        text(" -> ").size(11).color(colors.text_muted),
                        text(after_val)
                            .size(11)
                            .color(colors.ready)
                            .wrapping(text::Wrapping::WordOrGlyph),
                    ]
                    .spacing(2)
                    .align_y(Alignment::Start),
                );
            }

            if let Some(dest) = &diff.proposed_path {
                let from_name = diff
                    .current_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("file")
                    .to_owned();
                let to_name = dest
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("file")
                    .to_owned();
                card_col = card_col.push(
                    row![
                        text("Rename:")
                            .size(11)
                            .font(icons::UI_FONT_BOLD)
                            .color(colors.text_muted)
                            .width(Length::Fixed(78.0)),
                        text(truncate_diff_value(&from_name, 48))
                            .size(11)
                            .color(colors.danger),
                        text(" -> ").size(11).color(colors.text_muted),
                        text(truncate_diff_value(&to_name, 48))
                            .size(11)
                            .color(colors.ready),
                    ]
                    .spacing(2)
                    .align_y(Alignment::Start),
                );
            }

            let card_bg = if is_focused {
                colors.selection_bg
            } else {
                colors.input_bg
            };
            let card_border = if is_focused {
                colors.accent_bg
            } else {
                colors.border
            };

            items.push(
                button(
                    container(card_col)
                        .width(Length::Fill)
                        .padding([8, 10])
                        .style(move |_| theme::card_style(card_bg, card_border)),
                )
                .width(Length::Fill)
                .padding(0)
                .style(move |_, s| {
                    theme::row_button(
                        Color::TRANSPARENT,
                        Color::TRANSPARENT,
                        colors.text_primary,
                        8.0,
                        s,
                    )
                })
                .on_press(Message::SelectDiffFile(file_id, false))
                .into(),
            );
        }
        scrollable(Column::with_children(items).spacing(6))
            .height(Length::Fixed(380.0))
            .into()
    };

    let subtitle = if total_dirty > 60 {
        format!(
            "Showing first 60 of {total_dirty} pending file changes - click any row to inspect in Tag Editor"
        )
    } else {
        format!("{total_dirty} pending file change(s) - click any row to inspect in Tag Editor")
    };

    let mut save_now_btn = button(
        text(if gui.is_saving {
            "Saving..."
        } else {
            "Save All Now"
        })
        .size(12.5),
    )
    .padding([7, 14])
    .style(move |_, s| theme::primary_button(colors, gui.dark_mode, s));
    if !gui.is_saving && total_dirty > 0 {
        save_now_btn = save_now_btn.on_press(Message::SaveRequested);
    }

    column![
        modal_header(icons::DIFF, "Pending Changes (Before / After Diff)", colors),
        text(subtitle).size(11.5).color(colors.text_muted),
        list,
        row![Space::new().width(Length::Fill), save_now_btn],
    ]
    .spacing(12)
    .into()
}

fn format_diff_field(
    field: &str,
    before: &musictag_core::TrackMetadata,
    after: &musictag_core::TrackMetadata,
) -> (&'static str, String, String) {
    let opt = |v: &Option<String>| {
        v.as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map_or_else(|| "(empty)".to_owned(), |s| truncate_diff_value(s, 48))
    };
    let list = |v: &[String]| {
        let joined = v
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("; ");
        if joined.is_empty() {
            "(empty)".to_owned()
        } else {
            truncate_diff_value(&joined, 48)
        }
    };
    let num_pair = |n: Option<u32>, t: Option<u32>| match (n, t) {
        (Some(n), Some(t)) => format!("{n}/{t}"),
        (Some(n), None) => n.to_string(),
        (None, Some(t)) => format!("-/{t}"),
        (None, None) => "(empty)".to_owned(),
    };

    match field {
        "title" => ("Title", opt(&before.title), opt(&after.title)),
        "artists" => ("Artist", list(&before.artists), list(&after.artists)),
        "album" => ("Album", opt(&before.album), opt(&after.album)),
        "album_artists" => (
            "Album artist",
            list(&before.album_artists),
            list(&after.album_artists),
        ),
        "genres" => ("Genre", list(&before.genres), list(&after.genres)),
        "track" => (
            "Track",
            num_pair(before.track.number, before.track.total),
            num_pair(after.track.number, after.track.total),
        ),
        "disc" => (
            "Disc",
            num_pair(before.disc.number, before.disc.total),
            num_pair(after.disc.number, after.disc.total),
        ),
        "release_date" => (
            "Year",
            before
                .release_date
                .map_or_else(|| "(empty)".to_owned(), |d| d.to_string()),
            after
                .release_date
                .map_or_else(|| "(empty)".to_owned(), |d| d.to_string()),
        ),
        "composers" => ("Composer", list(&before.composers), list(&after.composers)),
        "original_artist" => (
            "Orig. artist",
            opt(&before.original_artist),
            opt(&after.original_artist),
        ),
        "copyright" => ("Copyright", opt(&before.copyright), opt(&after.copyright)),
        "publisher" => ("Publisher", opt(&before.publisher), opt(&after.publisher)),
        "url" => ("URL", opt(&before.url), opt(&after.url)),
        "encoded_by" => (
            "Encoded by",
            opt(&before.encoded_by),
            opt(&after.encoded_by),
        ),
        "comment" => ("Comment", opt(&before.comment), opt(&after.comment)),
        "lyrics" => ("Lyrics", opt(&before.lyrics), opt(&after.lyrics)),
        "bpm" => (
            "BPM",
            before
                .bpm
                .map_or_else(|| "(empty)".to_owned(), |b| b.to_string()),
            after
                .bpm
                .map_or_else(|| "(empty)".to_owned(), |b| b.to_string()),
        ),
        "isrc" => ("ISRC", opt(&before.isrc), opt(&after.isrc)),
        "artworks" => (
            "Artwork",
            format!("{} image(s)", before.artworks.len()),
            format!("{} image(s)", after.artworks.len()),
        ),
        "musicbrainz" => {
            let summarize_mb = |mb: &musictag_core::MusicBrainzIds| -> String {
                let mut parts = Vec::new();
                if let Some(id) = mb.recording_id.as_deref().filter(|s| !s.is_empty()) {
                    parts.push(format!("rec:{id}"));
                }
                if let Some(id) = mb.album_id.as_deref().filter(|s| !s.is_empty()) {
                    parts.push(format!("rel:{id}"));
                }
                if let Some(id) = mb.artist_id.as_deref().filter(|s| !s.is_empty()) {
                    parts.push(format!("art:{id}"));
                }
                if let Some(id) = mb.track_id.as_deref().filter(|s| !s.is_empty()) {
                    parts.push(format!("trk:{id}"));
                }
                if let Some(id) = mb.release_group_id.as_deref().filter(|s| !s.is_empty()) {
                    parts.push(format!("rg:{id}"));
                }
                if let Some(id) = mb.album_artist_id.as_deref().filter(|s| !s.is_empty()) {
                    parts.push(format!("aa:{id}"));
                }
                if parts.is_empty() {
                    "(empty)".to_owned()
                } else {
                    parts.join(", ")
                }
            };
            (
                "MusicBrainz",
                summarize_mb(&before.musicbrainz),
                summarize_mb(&after.musicbrainz),
            )
        }
        "custom_fields" => (
            "Custom tags",
            if before.custom_fields.is_empty() {
                "(empty)".to_owned()
            } else {
                format!("{} field(s)", before.custom_fields.len())
            },
            if after.custom_fields.is_empty() {
                "(empty)".to_owned()
            } else {
                format!("{} field(s)", after.custom_fields.len())
            },
        ),
        _ => ("Metadata", "changed".to_owned(), "updated".to_owned()),
    }
}

fn truncate_diff_value(raw: &str, max_chars: usize) -> String {
    let single_line: String = raw
        .chars()
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .collect();
    if single_line.chars().count() <= max_chars {
        single_line
    } else {
        let mut out: String = single_line
            .chars()
            .take(max_chars.saturating_sub(3))
            .collect();
        out.push_str("...");
        out
    }
}

fn confirm_delete_modal<'a>(
    gui: &'a MusicTagGui,
    colors: &'static MusicTagColors,
) -> Element<'a, Message> {
    let ids = gui.selected_or_focused_ids();
    let total = ids.len();
    let mut preview = column![].spacing(3);
    for id in ids.iter().take(6) {
        if let Some(f) = gui.app.library().get(*id) {
            let name = f
                .effective_path()
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("file")
                .to_owned();
            preview = preview.push(
                text(format!("• {name}"))
                    .size(11.5)
                    .color(colors.text_primary),
            );
        }
    }
    if total > 6 {
        preview = preview.push(
            text(format!("... and {} more file(s)", total - 6))
                .size(11.5)
                .color(colors.text_muted),
        );
    }

    let delete_btn = button(
        row![
            icons::glyph(icons::DELETE, 15.0, Color::WHITE),
            text(if total == 1 {
                "Delete File".to_owned()
            } else {
                format!("Delete {total} Files")
            })
            .size(12.5)
            .font(icons::UI_FONT_BOLD),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([7, 14])
    .style(move |_, status| {
        let bg = match status {
            iced::widget::button::Status::Hovered | iced::widget::button::Status::Pressed => {
                Color::from_rgb(0.75, 0.14, 0.20)
            }
            _ => colors.danger,
        };
        iced::widget::button::Style {
            background: Some(iced::Background::Color(bg)),
            text_color: Color::WHITE,
            border: iced::Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 6.0.into(),
            },
            ..iced::widget::button::Style::default()
        }
    })
    .on_press(Message::ConfirmDeleteSelectedFiles);

    column![
        modal_header(icons::DELETE, "Delete Audio File(s) from Disk?", colors),
        text(format!(
            "Permanently delete {total} selected audio file(s) from disk? This action cannot be undone with Ctrl+Z."
        ))
        .size(12.5)
        .color(colors.text_muted),
        container(preview)
            .width(Length::Fill)
            .padding(10)
            .style(move |_| theme::card_style(colors.input_bg, colors.border)),
        row![
            Space::new().width(Length::Fill),
            button(text("Cancel").size(12.5))
                .padding([7, 14])
                .style(move |_, s| theme::secondary_button(colors, s))
                .on_press(Message::CloseModal),
            delete_btn,
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(12)
    .into()
}

fn settings_modal<'a>(
    gui: &'a MusicTagGui,
    colors: &'static MusicTagColors,
) -> Element<'a, Message> {
    let nav = container(
        column![
            settings_nav_btn(
                icons::TUNE,
                "Preferences",
                SettingsTab::Preferences,
                gui.settings_tab,
                colors
            ),
            settings_nav_btn(
                icons::TAG,
                "Tag Settings",
                SettingsTab::TagSettings,
                gui.settings_tab,
                colors
            ),
            settings_nav_btn(
                icons::AUTO_FIX,
                "Fill Tag Options",
                SettingsTab::FillTagOptions,
                gui.settings_tab,
                colors
            ),
            settings_nav_btn(
                icons::RENAME,
                "Rename File Options",
                SettingsTab::RenameFileOptions,
                gui.settings_tab,
                colors
            ),
            settings_nav_btn(
                icons::TEXT_FIELDS,
                "Process Fields",
                SettingsTab::ProcessFields,
                gui.settings_tab,
                colors
            ),
            settings_nav_btn(
                icons::IMAGE,
                "Artwork & Online",
                SettingsTab::ArtworkAndProviders,
                gui.settings_tab,
                colors
            ),
        ]
        .spacing(4),
    )
    .width(Length::Fixed(200.0))
    .padding(8)
    .style(move |_| theme::card_style(colors.sidebar_bg, colors.border));

    let pane_body: Element<'_, Message> = match gui.settings_tab {
        SettingsTab::Preferences => settings_preferences_pane(gui, colors),
        SettingsTab::TagSettings => settings_tag_pane(gui, colors),
        SettingsTab::FillTagOptions => settings_fill_tag_pane(gui, colors),
        SettingsTab::RenameFileOptions => settings_rename_pane(gui, colors),
        SettingsTab::ProcessFields => settings_process_fields_pane(gui, colors),
        SettingsTab::ArtworkAndProviders => settings_artwork_providers_pane(gui, colors),
    };

    let content_pane = container(
        scrollable(
            container(pane_body)
                .padding(iced::Padding {
                    right: 12.0,
                    ..iced::Padding::ZERO
                })
                .width(Length::Fill),
        )
        .height(Length::Fixed(460.0)),
    )
    .width(Length::Fill)
    .padding(14)
    .style(move |_| theme::card_style(colors.table_bg, colors.border));

    let footer = row![
        button(
            row![
                icons::glyph(icons::RESTORE, 15.0, colors.text_primary),
                text("Reset Defaults").size(12)
            ]
            .spacing(6)
            .align_y(Alignment::Center)
        )
        .padding([6, 12])
        .style(move |_, s| theme::secondary_button(colors, s))
        .on_press(Message::ResetSettingsDefaults),
        Space::new().width(Length::Fill),
        button(text("Cancel").size(12))
            .padding([6, 12])
            .style(move |_, s| theme::secondary_button(colors, s))
            .on_press(Message::CloseModal),
        button(
            row![
                icons::glyph(icons::CHECK, 15.0, Color::WHITE),
                text("Save Settings").size(12.5)
            ]
            .spacing(6)
            .align_y(Alignment::Center)
        )
        .padding([7, 14])
        .style(move |_, s| theme::primary_button(colors, gui.dark_mode, s))
        .on_press(Message::SaveSettings),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    column![
        modal_header(icons::SETTINGS, "Preferences & Settings", colors),
        row![nav, content_pane].spacing(12),
        footer,
    ]
    .spacing(12)
    .into()
}

fn settings_preferences_pane<'a>(
    gui: &'a MusicTagGui,
    colors: &'static MusicTagColors,
) -> Element<'a, Message> {
    let cfg = gui.app.config();
    column![
        section_title("Appearance", colors),
        row![
            chip_btn(
                "Follow System",
                cfg.theme == ThemeMode::System,
                colors,
                Message::SettingThemeMode(ThemeMode::System)
            ),
            chip_btn(
                "Yaru Dark",
                cfg.theme == ThemeMode::Dark,
                colors,
                Message::SettingThemeMode(ThemeMode::Dark)
            ),
            chip_btn(
                "Yaru Light",
                cfg.theme == ThemeMode::Light,
                colors,
                Message::SettingThemeMode(ThemeMode::Light)
            ),
        ]
        .spacing(8),
        section_title("Default Startup Directory", colors),
        row![
            text_input(
                "Leave empty to start without auto-loading a folder",
                &gui.default_dir_input
            )
            .size(12.5)
            .padding([6, 8])
            .width(Length::Fill)
            .style(move |_, s| theme::input_style(colors, s))
            .on_input(Message::SettingDefaultDirChanged),
            button(
                row![
                    icons::glyph(icons::FOLDER_OPEN, 15.0, colors.text_primary),
                    text("Browse").size(12)
                ]
                .spacing(5)
                .align_y(Alignment::Center)
            )
            .padding([6, 10])
            .style(move |_, s| theme::secondary_button(colors, s))
            .on_press(Message::BrowseDefaultDirRequested),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
        section_title("Browser & Scanning Behavior", colors),
        setting_checkbox(
            cfg.scan_recursive,
            "Scan subdirectories recursively when opening a folder",
            Message::SettingRecursive
        ),
        setting_checkbox(
            cfg.show_hidden,
            "Include hidden files and directories (dot-prefixed)",
            Message::SettingShowHidden
        ),
        setting_checkbox(
            cfg.follow_symlinks,
            "Follow symbolic links during directory traversal",
            Message::SettingFollowSymlinks
        ),
        section_title("Safety & Confirmations", colors),
        setting_checkbox(
            cfg.confirm_unsaved_on_exit,
            "Warn before closing or switching folders when unsaved edits exist",
            Message::SettingConfirmUnsaved
        ),
        section_title("Network Shares & Local Scan Cache", colors),
        setting_checkbox(
            cfg.scan_perf.enable_local_cache,
            "Enable local SQLite scan cache (near-instant re-scans on SMB/NFS/large libraries)",
            Message::SettingEnableLocalCache
        ),
        setting_checkbox(
            cfg.scan_perf.auto_tune_network_shares,
            "Auto-tune SMB/NFS/GVFS network shares (128 KiB buffered reads, bounded concurrency, lazy art)",
            Message::SettingAutoTuneNetwork
        ),
        setting_checkbox(
            cfg.scan_perf.lazy_cover_art,
            "Always defer embedded artwork loading until a track is selected",
            Message::SettingLazyCoverArt
        ),
        row![
            text(format!(
                "Local metadata cache: {} cached file(s)",
                gui.cache_entry_count
            ))
            .size(12)
            .color(colors.text_muted),
            Space::new().width(Length::Fill),
            button(
                row![
                    icons::glyph(icons::DELETE, 14.0, colors.text_primary),
                    text("Clear Cache").size(12)
                ]
                .spacing(5)
                .align_y(Alignment::Center)
            )
            .padding([5, 10])
            .style(move |_, s| theme::secondary_button(colors, s))
            .on_press(Message::ClearMetadataCache),
        ]
        .align_y(Alignment::Center),
    ]
    .spacing(10)
    .into()
}

fn settings_tag_pane<'a>(
    gui: &'a MusicTagGui,
    colors: &'static MusicTagColors,
) -> Element<'a, Message> {
    let cfg = gui.app.config();
    let v24 = cfg.write_options.id3v2_version == Id3v2Version::V24;

    column![
        section_title("ID3v2 / MP3 Tag Standard", colors),
        row![
            chip_btn(
                "ID3v2.4 (UTF-8 Recommended)",
                v24,
                colors,
                Message::SettingId3v2Version(Id3v2Version::V24)
            ),
            chip_btn(
                "ID3v2.3 (Legacy Players)",
                !v24,
                colors,
                Message::SettingId3v2Version(Id3v2Version::V23)
            ),
        ]
        .spacing(8),
        setting_checkbox(
            cfg.write_options.write_id3v1,
            "Also write legacy ID3v1 compatibility tags on MP3 files",
            Message::SettingWriteId3v1
        ),
        section_title("Integrity & Preservation", colors),
        setting_checkbox(
            cfg.write_options.preserve_unknown_fields,
            "Preserve unknown and format-specific metadata frames (e.g. ReplayGain)",
            Message::SettingPreserveUnknown
        ),
        setting_checkbox(
            cfg.write_options.preserve_mtime,
            "Preserve original file modification timestamps (mtime) on save",
            Message::SettingPreserveMtime
        ),
        section_title("Auto-Number Tracks Defaults", colors),
        row![
            text("Start track numbering at:")
                .size(12.5)
                .color(colors.text_muted),
            text_input("1", &gui.auto_number_start_input)
                .size(12.5)
                .padding([5, 8])
                .width(Length::Fixed(64.0))
                .style(move |_, s| theme::input_style(colors, s))
                .on_input(Message::SettingAutoNumberStart),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        setting_checkbox(
            cfg.auto_number_set_total,
            "Automatically populate total track count (Track N / Total)",
            Message::SettingAutoNumberSetTotal
        ),
        setting_checkbox(
            cfg.auto_number_reset_per_folder,
            "Reset numbering sequence for each directory / album folder",
            Message::SettingAutoNumberResetPerFolder
        ),
    ]
    .spacing(10)
    .into()
}

fn settings_fill_tag_pane<'a>(
    gui: &'a MusicTagGui,
    colors: &'static MusicTagColors,
) -> Element<'a, Message> {
    let fill = &gui.app.config().fill_tag;
    let patterns = &gui.app.config().tag_patterns;

    let mut pattern_rows = Vec::with_capacity(patterns.len());
    for (idx, pat) in patterns.iter().enumerate() {
        let is_current = &gui.tag_pattern == pat;
        pattern_rows.push(
            row![
                button(text(pat.clone()).size(12.5))
                    .width(Length::Fill)
                    .padding([5, 8])
                    .style(move |_, s| theme::row_button(
                        if is_current {
                            colors.selection_bg
                        } else {
                            colors.input_bg
                        },
                        colors.button_hover,
                        if is_current {
                            colors.accent_text
                        } else {
                            colors.text_primary
                        },
                        6.0,
                        s,
                    ))
                    .on_press(Message::SelectTagPatternPreset(pat.clone())),
                icons::flat_icon_action(
                    icons::DELETE,
                    "Remove pattern",
                    colors.text_muted,
                    colors,
                    Some(Message::RemoveTagPatternPreset(idx)),
                ),
            ]
            .spacing(4)
            .align_y(Alignment::Center)
            .into(),
        );
    }

    column![
        section_title("Fill Tag from Filename Options", colors),
        setting_checkbox(
            fill.overwrite_existing,
            "Overwrite existing non-empty tag fields by default",
            Message::SettingFillOverwrite
        ),
        setting_checkbox(
            fill.trim_whitespace,
            "Trim leading and trailing spaces from extracted values",
            Message::SettingFillTrim
        ),
        column![
            field_label("Whitespace conversion on extracted tokens", colors),
            row![
                chip_btn(
                    "Unchanged",
                    fill.whitespace_mode == WhitespaceMode::Unchanged,
                    colors,
                    Message::SettingFillWhitespace(WhitespaceMode::Unchanged)
                ),
                chip_btn(
                    "_ to Space",
                    fill.whitespace_mode == WhitespaceMode::UnderscoresToSpaces,
                    colors,
                    Message::SettingFillWhitespace(WhitespaceMode::UnderscoresToSpaces)
                ),
                chip_btn(
                    "Space to _",
                    fill.whitespace_mode == WhitespaceMode::SpacesToUnderscores,
                    colors,
                    Message::SettingFillWhitespace(WhitespaceMode::SpacesToUnderscores)
                ),
                chip_btn(
                    "Collapse",
                    fill.whitespace_mode == WhitespaceMode::CollapseSpaces,
                    colors,
                    Message::SettingFillWhitespace(WhitespaceMode::CollapseSpaces)
                ),
            ]
            .spacing(6),
        ]
        .spacing(5),
        section_title("Saved Tag Patterns (Click to Set Active)", colors),
        row![
            text_input(
                "Add pattern, e.g. %a/%y - %b/%n - %t",
                &gui.new_tag_pattern_draft
            )
            .size(12.5)
            .padding([5, 8])
            .width(Length::Fill)
            .style(move |_, s| theme::input_style(colors, s))
            .on_input(Message::NewTagPatternDraftChanged)
            .on_submit(Message::AddTagPatternPreset),
            button(
                row![
                    icons::glyph(icons::ADD, 15.0, colors.text_primary),
                    text("Add").size(12)
                ]
                .spacing(4)
                .align_y(Alignment::Center)
            )
            .padding([5, 10])
            .style(move |_, s| theme::secondary_button(colors, s))
            .on_press(Message::AddTagPatternPreset),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
        Column::with_children(pattern_rows).spacing(4),
    ]
    .spacing(10)
    .into()
}

fn settings_rename_pane<'a>(
    gui: &'a MusicTagGui,
    colors: &'static MusicTagColors,
) -> Element<'a, Message> {
    let ro = &gui.app.config().render_options;
    let templates = &gui.app.config().rename_patterns;

    let mut template_rows = Vec::with_capacity(templates.len());
    for (idx, pat) in templates.iter().enumerate() {
        let is_current = &gui.rename_pattern == pat;
        template_rows.push(
            row![
                button(text(pat.clone()).size(12.5))
                    .width(Length::Fill)
                    .padding([5, 8])
                    .style(move |_, s| theme::row_button(
                        if is_current {
                            colors.selection_bg
                        } else {
                            colors.input_bg
                        },
                        colors.button_hover,
                        if is_current {
                            colors.accent_text
                        } else {
                            colors.text_primary
                        },
                        6.0,
                        s,
                    ))
                    .on_press(Message::SelectRenamePatternPreset(pat.clone())),
                icons::flat_icon_action(
                    icons::DELETE,
                    "Remove template",
                    colors.text_muted,
                    colors,
                    Some(Message::RemoveRenamePatternPreset(idx)),
                ),
            ]
            .spacing(4)
            .align_y(Alignment::Center)
            .into(),
        );
    }

    column![
        section_title("Number Padding", colors),
        row![
            column![
                field_label("Track zero-pad digits", colors),
                row![
                    chip_btn(
                        "1",
                        ro.track_pad_width == 1,
                        colors,
                        Message::SettingTrackPadWidth(1)
                    ),
                    chip_btn(
                        "2 (01)",
                        ro.track_pad_width == 2,
                        colors,
                        Message::SettingTrackPadWidth(2)
                    ),
                    chip_btn(
                        "3 (001)",
                        ro.track_pad_width == 3,
                        colors,
                        Message::SettingTrackPadWidth(3)
                    ),
                    chip_btn(
                        "4",
                        ro.track_pad_width == 4,
                        colors,
                        Message::SettingTrackPadWidth(4)
                    ),
                ]
                .spacing(6),
            ]
            .spacing(5),
            Space::new().width(Length::Fixed(18.0)),
            column![
                field_label("Disc zero-pad digits", colors),
                row![
                    chip_btn(
                        "1",
                        ro.disc_pad_width == 1,
                        colors,
                        Message::SettingDiscPadWidth(1)
                    ),
                    chip_btn(
                        "2 (01)",
                        ro.disc_pad_width == 2,
                        colors,
                        Message::SettingDiscPadWidth(2)
                    ),
                    chip_btn(
                        "3",
                        ro.disc_pad_width == 3,
                        colors,
                        Message::SettingDiscPadWidth(3)
                    ),
                ]
                .spacing(6),
            ]
            .spacing(5),
        ],
        section_title("Extension Casing & Character Sanitization", colors),
        column![
            field_label("Extension casing", colors),
            row![
                chip_btn(
                    "Preserve",
                    ro.extension_case == ExtensionCase::Preserve,
                    colors,
                    Message::SettingExtensionCase(ExtensionCase::Preserve)
                ),
                chip_btn(
                    "lowercase",
                    ro.extension_case == ExtensionCase::Lowercase,
                    colors,
                    Message::SettingExtensionCase(ExtensionCase::Lowercase)
                ),
                chip_btn(
                    "UPPERCASE",
                    ro.extension_case == ExtensionCase::Uppercase,
                    colors,
                    Message::SettingExtensionCase(ExtensionCase::Uppercase)
                ),
            ]
            .spacing(6),
        ]
        .spacing(5),
        column![
            field_label("Replace illegal filesystem characters with", colors),
            row![
                chip_btn(
                    "_ (underscore)",
                    ro.illegal_char_replacement == '_',
                    colors,
                    Message::SettingIllegalCharReplacement('_')
                ),
                chip_btn(
                    "- (hyphen)",
                    ro.illegal_char_replacement == '-',
                    colors,
                    Message::SettingIllegalCharReplacement('-')
                ),
                chip_btn(
                    "Space",
                    ro.illegal_char_replacement == ' ',
                    colors,
                    Message::SettingIllegalCharReplacement(' ')
                ),
            ]
            .spacing(6),
        ]
        .spacing(5),
        column![
            field_label("Filename whitespace normalization", colors),
            row![
                chip_btn(
                    "Unchanged",
                    ro.whitespace_mode == WhitespaceMode::Unchanged,
                    colors,
                    Message::SettingRenameWhitespace(WhitespaceMode::Unchanged)
                ),
                chip_btn(
                    "Space to _",
                    ro.whitespace_mode == WhitespaceMode::SpacesToUnderscores,
                    colors,
                    Message::SettingRenameWhitespace(WhitespaceMode::SpacesToUnderscores)
                ),
                chip_btn(
                    "Collapse",
                    ro.whitespace_mode == WhitespaceMode::CollapseSpaces,
                    colors,
                    Message::SettingRenameWhitespace(WhitespaceMode::CollapseSpaces)
                ),
            ]
            .spacing(6),
        ]
        .spacing(5),
        section_title("Saved Rename Templates (Click to Set Active)", colors),
        row![
            text_input(
                "Add template, e.g. {artist}/{year} - {album}/{track} - {title}",
                &gui.new_rename_pattern_draft
            )
            .size(12.5)
            .padding([5, 8])
            .width(Length::Fill)
            .style(move |_, s| theme::input_style(colors, s))
            .on_input(Message::NewRenamePatternDraftChanged)
            .on_submit(Message::AddRenamePatternPreset),
            button(
                row![
                    icons::glyph(icons::ADD, 15.0, colors.text_primary),
                    text("Add").size(12)
                ]
                .spacing(4)
                .align_y(Alignment::Center)
            )
            .padding([5, 10])
            .style(move |_, s| theme::secondary_button(colors, s))
            .on_press(Message::AddRenamePatternPreset),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
        Column::with_children(template_rows).spacing(4),
    ]
    .spacing(10)
    .into()
}

fn settings_process_fields_pane<'a>(
    gui: &'a MusicTagGui,
    colors: &'static MusicTagColors,
) -> Element<'a, Message> {
    let pf = &gui.app.config().process_fields;
    let (is_title_case, upper_preps, keep_roman) = match pf.case_mode {
        CaseMode::TitleCase {
            uppercase_prepositions,
            preserve_roman_numerals,
        } => (true, uppercase_prepositions, preserve_roman_numerals),
        _ => (false, false, true),
    };

    column![
        section_title("Capitalization & Case Rules", colors),
        row![
            chip_btn(
                "Unchanged",
                pf.case_mode == CaseMode::Unchanged,
                colors,
                Message::SettingProcessCase(CaseMode::Unchanged)
            ),
            chip_btn(
                "Title Case",
                is_title_case,
                colors,
                Message::SettingProcessCase(CaseMode::TitleCase {
                    uppercase_prepositions: upper_preps,
                    preserve_roman_numerals: keep_roman,
                })
            ),
            chip_btn(
                "Sentence",
                pf.case_mode == CaseMode::SentenceCase,
                colors,
                Message::SettingProcessCase(CaseMode::SentenceCase)
            ),
            chip_btn(
                "UPPER",
                pf.case_mode == CaseMode::Uppercase,
                colors,
                Message::SettingProcessCase(CaseMode::Uppercase)
            ),
            chip_btn(
                "lower",
                pf.case_mode == CaseMode::Lowercase,
                colors,
                Message::SettingProcessCase(CaseMode::Lowercase)
            ),
        ]
        .spacing(6),
        setting_checkbox(
            keep_roman,
            "Preserve Roman numerals (II, IV, IX) in Title Case",
            Message::SettingProcessPreserveRoman
        ),
        setting_checkbox(
            upper_preps,
            "Capitalize short prepositions (of, in, the, and) in Title Case",
            Message::SettingProcessUppercasePreps
        ),
        section_title("Whitespace & Character Cleanup", colors),
        row![
            chip_btn(
                "Unchanged",
                pf.whitespace_mode == WhitespaceMode::Unchanged,
                colors,
                Message::SettingProcessWhitespace(WhitespaceMode::Unchanged)
            ),
            chip_btn(
                "_ to Space",
                pf.whitespace_mode == WhitespaceMode::UnderscoresToSpaces,
                colors,
                Message::SettingProcessWhitespace(WhitespaceMode::UnderscoresToSpaces)
            ),
            chip_btn(
                "Space to _",
                pf.whitespace_mode == WhitespaceMode::SpacesToUnderscores,
                colors,
                Message::SettingProcessWhitespace(WhitespaceMode::SpacesToUnderscores)
            ),
            chip_btn(
                "Collapse",
                pf.whitespace_mode == WhitespaceMode::CollapseSpaces,
                colors,
                Message::SettingProcessWhitespace(WhitespaceMode::CollapseSpaces)
            ),
        ]
        .spacing(6),
        setting_checkbox(
            pf.trim,
            "Trim leading and trailing spaces",
            Message::SettingProcessTrim
        ),
        setting_checkbox(
            pf.insert_space_before_capitals,
            "Insert spaces before uppercase letters (CamelCase -> Camel Case)",
            Message::SettingProcessInsertSpaceBeforeCaps
        ),
        section_title("Target Fields to Process", colors),
        row![
            setting_checkbox(pf.process_title, "Title", |v| {
                Message::SettingProcessFieldToggle(TextTargetField::Title, v)
            }),
            setting_checkbox(pf.process_artists, "Artist", |v| {
                Message::SettingProcessFieldToggle(TextTargetField::Artists, v)
            }),
            setting_checkbox(pf.process_album, "Album", |v| {
                Message::SettingProcessFieldToggle(TextTargetField::Album, v)
            }),
            setting_checkbox(pf.process_album_artists, "Album Artist", |v| {
                Message::SettingProcessFieldToggle(TextTargetField::AlbumArtists, v)
            }),
        ]
        .spacing(16),
        row![
            setting_checkbox(pf.process_genres, "Genre", |v| {
                Message::SettingProcessFieldToggle(TextTargetField::Genres, v)
            }),
            setting_checkbox(pf.process_composers, "Composer", |v| {
                Message::SettingProcessFieldToggle(TextTargetField::Composers, v)
            }),
            setting_checkbox(pf.process_comment, "Comment", |v| {
                Message::SettingProcessFieldToggle(TextTargetField::Comment, v)
            }),
        ]
        .spacing(16),
        section_title("Default Find & Replace Rule", colors),
        row![
            text_input("Default find pattern", &pf.default_find)
                .size(12.5)
                .padding([5, 8])
                .style(move |_, s| theme::input_style(colors, s))
                .on_input(Message::SettingProcessFind),
            text_input("Default replacement", &pf.default_replace)
                .size(12.5)
                .padding([5, 8])
                .style(move |_, s| theme::input_style(colors, s))
                .on_input(Message::SettingProcessReplace),
        ]
        .spacing(8),
        row![
            setting_checkbox(
                pf.use_regex,
                "Use regular expressions",
                Message::SettingProcessRegex
            ),
            setting_checkbox(
                pf.case_sensitive,
                "Case-sensitive match",
                Message::SettingProcessCaseSensitive
            ),
        ]
        .spacing(16),
    ]
    .spacing(9)
    .into()
}

fn settings_artwork_providers_pane<'a>(
    gui: &'a MusicTagGui,
    colors: &'static MusicTagColors,
) -> Element<'a, Message> {
    let art = &gui.app.config().artwork;
    let prov = &gui.app.config().providers;

    column![
        section_title("Embedded Album Artwork", colors),
        setting_checkbox(
            art.auto_detect_type_from_filename,
            "Auto-detect cover art type from filename (cover.jpg -> Front, back.jpg -> Back)",
            Message::SettingArtworkAutoType
        ),
        column![
            field_label("Maximum artwork dimension when resizing", colors),
            row![
                chip_btn(
                    "Keep Original",
                    art.max_dimension_px.is_none(),
                    colors,
                    Message::SettingArtworkMaxDim(None)
                ),
                chip_btn(
                    "500 px",
                    art.max_dimension_px == Some(500),
                    colors,
                    Message::SettingArtworkMaxDim(Some(500))
                ),
                chip_btn(
                    "1000 px",
                    art.max_dimension_px == Some(1000),
                    colors,
                    Message::SettingArtworkMaxDim(Some(1000))
                ),
                chip_btn(
                    "1500 px",
                    art.max_dimension_px == Some(1500),
                    colors,
                    Message::SettingArtworkMaxDim(Some(1500))
                ),
            ]
            .spacing(6),
        ]
        .spacing(5),
        section_title("Free Online Metadata Databases (No API Key Required)", colors),
        text("Find Info & Auto-Discover search MusicBrainz (+ Cover Art Archive), Deezer, and iTunes first for free with no API key.")
            .size(11.5)
            .color(colors.text_muted),
        setting_checkbox(
            prov.shazam_fetch_artwork,
            "Download and embed album artwork when found online",
            Message::SettingShazamFetchArtwork
        ),
        setting_checkbox(
            prov.shazam_overwrite_existing,
            "Overwrite existing non-empty tag fields during batch / auto-discover lookups",
            Message::SettingShazamOverwrite
        ),
        setting_checkbox(
            prov.shazam_auto_discover,
            "Auto-discover missing tags after opening a folder (Free databases first, then Shazam)",
            Message::SettingShazamAutoDiscover
        ),
        field_label(
            "MusicBrainz User-Agent contact (email or URL, optional)",
            colors
        ),
        text_input(
            "https://musictag.dev",
            &prov.musicbrainz_contact
        )
        .size(12.5)
        .padding([6, 8])
        .style(move |_, s| theme::input_style(colors, s))
        .on_input(Message::SettingMusicBrainzContact),
        section_title("Shazam Audio Recognition (Optional - API Key Required)", colors),
        text("Used when you click Shazam directly, or automatically as a fallback when free databases cannot match an untagged track.")
            .size(11.5)
            .color(colors.text_muted),
        field_label(
            "Shazam API Key (Bearer token from https://shazam-api.com)",
            colors
        ),
        row![
            text_input("Enter Shazam API key...", &prov.shazam_api_key)
                .secure(!gui.shazam_key_visible)
                .size(12.5)
                .padding([6, 8])
                .width(Length::Fill)
                .style(move |_, s| theme::input_style(colors, s))
                .on_input(Message::SettingShazamApiKey),
            icons::flat_icon_action(
                if gui.shazam_key_visible {
                    icons::VISIBILITY_OFF
                } else {
                    icons::VISIBILITY
                },
                if gui.shazam_key_visible {
                    "Hide API key"
                } else {
                    "Show API key"
                },
                colors.text_muted,
                colors,
                Some(Message::ToggleShazamKeyVisibility),
            ),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
        field_label("Shazam API Endpoint", colors),
        text_input(
            "https://shazam-api.com/api/v2/recognize",
            &prov.shazam_endpoint
        )
        .size(12.5)
        .padding([6, 8])
        .style(move |_, s| theme::input_style(colors, s))
        .on_input(Message::SettingShazamEndpoint),
        field_label(
            "AcoustID API Key (optional, free key from acoustid.org)",
            colors
        ),
        text_input("Enter AcoustID API key...", &prov.acoustid_api_key)
            .size(12.5)
            .padding([6, 8])
            .style(move |_, s| theme::input_style(colors, s))
            .on_input(Message::SettingAcoustIdKey),
    ]
    .spacing(9)
    .into()
}

fn setting_checkbox<'a>(
    checked: bool,
    label: &'static str,
    on_toggle: impl Fn(bool) -> Message + 'a,
) -> Element<'a, Message> {
    checkbox(checked)
        .label(label)
        .size(15)
        .text_size(12.5)
        .spacing(8)
        .on_toggle(on_toggle)
        .into()
}

fn field_label<'a>(label: &'static str, colors: &'static MusicTagColors) -> Element<'a, Message> {
    text(label).size(12).color(colors.text_muted).into()
}

fn section_title<'a>(label: &'static str, colors: &'static MusicTagColors) -> Element<'a, Message> {
    text(label)
        .size(12)
        .font(icons::UI_FONT_BOLD)
        .color(colors.accent_text)
        .into()
}

fn settings_nav_btn<'a>(
    icon: char,
    label: &'static str,
    tab: SettingsTab,
    active: SettingsTab,
    colors: &'static MusicTagColors,
) -> Element<'a, Message> {
    let is_active = tab == active;
    let bg = if is_active {
        colors.selection_bg
    } else {
        Color::TRANSPARENT
    };
    let fg = if is_active {
        colors.accent_text
    } else {
        colors.text_primary
    };
    button(
        row![icons::glyph(icon, 16.0, fg), text(label).size(12.5)]
            .spacing(8)
            .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([7, 10])
    .style(move |_, s| theme::row_button(bg, colors.button_hover, fg, 6.0, s))
    .on_press(Message::SettingsTabSelected(tab))
    .into()
}

fn tools_tab_btn<'a>(
    icon: char,
    label: &'static str,
    tab: ToolsTab,
    active: ToolsTab,
    colors: &'static MusicTagColors,
) -> Element<'a, Message> {
    let is_active = tab == active;
    let bg = if is_active {
        colors.selection_bg
    } else {
        colors.button_bg
    };
    let fg = if is_active {
        colors.accent_text
    } else {
        colors.text_primary
    };
    button(
        row![icons::glyph(icon, 15.0, fg), text(label).size(12.5)]
            .spacing(6)
            .align_y(Alignment::Center),
    )
    .padding([6, 10])
    .style(move |_, s| theme::row_button(bg, colors.button_hover, fg, 6.0, s))
    .on_press(Message::ToolsTabSelected(tab))
    .into()
}

fn chip_btn<'a>(
    label: &'static str,
    active: bool,
    colors: &'static MusicTagColors,
    msg: Message,
) -> Element<'a, Message> {
    let bg = if active {
        colors.selection_bg
    } else {
        colors.button_bg
    };
    let fg = if active {
        colors.accent_text
    } else {
        colors.text_primary
    };
    button(text(label).size(11.5))
        .padding([5, 9])
        .style(move |_, s| theme::row_button(bg, colors.button_hover, fg, 6.0, s))
        .on_press(msg)
        .into()
}
