//! Desktop Menu Bar, sleek Google Material Icon strip, and floating dropdown menus.

#![allow(clippy::too_many_lines)]

use iced::widget::{Column, Space, button, column, container, row, text, text_input};
use iced::{Alignment, Color, Element, Length};
use musictag_app::{QuickFilter, ThemeMode};

use crate::icons;
use crate::message::{ActiveModal, Message, SettingsTab, ToolsTab, TopMenu};
use crate::state::MusicTagGui;
use crate::theme::{self, MusicTagColors};

/// Renders the slim desktop Menu Bar + flat Google Material Icon bar.
pub fn view<'a>(gui: &'a MusicTagGui, colors: &'static MusicTagColors) -> Element<'a, Message> {
    let menu_bar = row![
        menu_trigger("File", TopMenu::File, gui.open_menu, colors),
        menu_trigger("Edit", TopMenu::Edit, gui.open_menu, colors),
        menu_trigger("Scanner", TopMenu::Scanner, gui.open_menu, colors),
        menu_trigger("View", TopMenu::View, gui.open_menu, colors),
        menu_trigger("Settings", TopMenu::Settings, gui.open_menu, colors),
        menu_trigger("Help", TopMenu::Help, gui.open_menu, colors),
        Space::new().width(Length::Fill),
    ]
    .spacing(2)
    .align_y(Alignment::Center)
    .padding([3, 10]);

    let menu_strip = container(menu_bar)
        .width(Length::Fill)
        .style(move |_| theme::panel_style(colors.app_bg, Some(colors.border)));

    let dirty_count = gui.cached_dirty_count;
    let can_save =
        (dirty_count > 0 || gui.editor.form_modified) && !gui.is_saving && !gui.is_cleaning;

    let save_icon: Element<'_, Message> = if dirty_count > 0 {
        let badge = row![
            icons::glyph(icons::SAVE, 18.0, Color::WHITE),
            text(dirty_count.to_string())
                .size(11)
                .font(icons::UI_FONT_BOLD)
                .color(Color::WHITE),
        ]
        .spacing(4)
        .align_y(Alignment::Center);
        let mut btn = button(badge)
            .padding([5, 9])
            .style(move |_, s| theme::primary_button(colors, gui.dark_mode, s));
        if can_save {
            btn = btn.on_press(Message::SaveRequested);
        }
        iced::widget::tooltip(
            btn,
            container(
                text("Save modified files (Ctrl+S)")
                    .size(11)
                    .color(colors.text_primary),
            )
            .padding([4, 8])
            .style(move |_| theme::card_style(colors.editor_bg, colors.border)),
            iced::widget::tooltip::Position::Bottom,
        )
        .gap(4)
        .into()
    } else {
        icons::flat_icon_action(
            icons::SAVE,
            "Save modified files (Ctrl+S)",
            colors.accent_text,
            colors,
            can_save.then_some(Message::SaveRequested),
        )
    };

    let theme_icon = if gui.dark_mode {
        icons::LIGHT_MODE
    } else {
        icons::DARK_MODE
    };
    let theme_tip = if gui.dark_mode {
        "Switch to Light theme"
    } else {
        "Switch to Dark theme"
    };

    let search_wrap = container(
        row![
            icons::glyph(icons::SEARCH, 16.0, colors.text_muted),
            text_input("Search library...", &gui.filter.search_query)
                .size(13)
                .padding([4, 6])
                .width(Length::Fixed(220.0))
                .style(move |_, status| theme::input_style(colors, status))
                .on_input(Message::SearchChanged),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    );

    let icon_bar = row![
        icons::flat_icon_action(
            icons::FOLDER_OPEN,
            "Open music folder (Ctrl+O)",
            colors.accent_text,
            colors,
            Some(Message::OpenFolderRequested),
        ),
        icons::flat_icon_action(
            icons::REFRESH,
            "Refresh library / retry share connection (F5)",
            colors.text_primary,
            colors,
            (!gui.is_scanning
                && (gui.app.library().root().is_some()
                    || gui.disconnected_root.is_some()
                    || gui.app.config().default_directory.is_some()))
            .then_some(Message::RefreshLibrary),
        ),
        save_icon,
        divider(colors),
        icons::flat_icon_action(
            icons::UNDO,
            "Undo (Ctrl+Z)",
            colors.text_primary,
            colors,
            gui.app.history().can_undo().then_some(Message::Undo),
        ),
        icons::flat_icon_action(
            icons::REDO,
            "Redo (Ctrl+Y)",
            colors.text_primary,
            colors,
            gui.app.history().can_redo().then_some(Message::Redo),
        ),
        divider(colors),
        icons::flat_icon_action(
            icons::AUTO_FIX,
            "Fill Tags from Filename",
            colors.text_primary,
            colors,
            Some(Message::OpenToolsTab(ToolsTab::FillFromFilename)),
        ),
        icons::flat_icon_action(
            icons::RENAME,
            "Rename Files & Directories",
            colors.text_primary,
            colors,
            Some(Message::OpenToolsTab(ToolsTab::RenameFromTags)),
        ),
        icons::flat_icon_action(
            icons::TEXT_FIELDS,
            "Process Fields",
            colors.text_primary,
            colors,
            Some(Message::OpenToolsTab(ToolsTab::ProcessText)),
        ),
        icons::flat_icon_action(
            icons::CLEANING,
            "Clean Up Junk Tags & Artist Names",
            colors.text_primary,
            colors,
            Some(Message::OpenToolsTab(ToolsTab::CleanUpTags)),
        ),
        icons::flat_icon_action(
            icons::AUTO_NUMBER,
            "Auto-Number Tracks",
            colors.text_primary,
            colors,
            Some(Message::AutoNumberSelected),
        ),
        icons::flat_icon_action(
            icons::PUBLIC,
            "Find Info (Free: MusicBrainz, Deezer, iTunes)",
            colors.ready,
            colors,
            (!gui.is_shazaming && !gui.selected_ids.is_empty())
                .then_some(Message::FindTrackInfoFree),
        ),
        icons::flat_icon_action(
            icons::GRAPHIC_EQ,
            "Shazam selected track(s) (API key required)",
            colors.shazam_blue,
            colors,
            (!gui.is_shazaming && !gui.selected_ids.is_empty())
                .then_some(Message::IdentifyWithShazam),
        ),
        icons::flat_icon_action(
            icons::DIFF,
            "Preview Before / After Diff",
            colors.text_primary,
            colors,
            Some(Message::OpenModal(ActiveModal::DiffPreview)),
        ),
        divider(colors),
        icons::flat_icon_action(
            theme_icon,
            theme_tip,
            colors.warning,
            colors,
            Some(Message::ToggleTheme),
        ),
        icons::flat_icon_action(
            icons::SETTINGS,
            "Preferences & Settings",
            colors.text_primary,
            colors,
            Some(Message::OpenSettingsTab(SettingsTab::Preferences)),
        ),
        Space::new().width(Length::Fill),
        search_wrap,
    ]
    .spacing(3)
    .align_y(Alignment::Center)
    .padding([4, 10]);

    let icon_strip = container(icon_bar)
        .width(Length::Fill)
        .style(move |_| theme::panel_style(colors.toolbar_bg, Some(colors.border)));

    column![menu_strip, icon_strip].into()
}

/// Renders the floating dropdown menu overlay when a top-level menu is open.
pub fn dropdown_overlay<'a>(
    gui: &'a MusicTagGui,
    colors: &'static MusicTagColors,
) -> Element<'a, Message> {
    let (left_offset, items): (f32, Vec<Element<'_, Message>>) = match gui.open_menu {
        TopMenu::None => return Space::new().into(),
        TopMenu::File => (
            10.0,
            vec![
                menu_item(
                    icons::FOLDER_OPEN,
                    "Open Folder...",
                    "Ctrl+O",
                    colors,
                    Some(Message::OpenFolderRequested),
                ),
                menu_item(
                    icons::REFRESH,
                    "Refresh / Reconnect",
                    "F5",
                    colors,
                    (!gui.is_scanning).then_some(Message::RefreshLibrary),
                ),
                menu_item(
                    icons::SAVE,
                    "Save Modified Files",
                    "Ctrl+S",
                    colors,
                    ((gui.cached_dirty_count > 0 || gui.editor.form_modified)
                        && !gui.is_saving
                        && !gui.is_cleaning)
                        .then_some(Message::SaveRequested),
                ),
                menu_item(
                    icons::RESTORE,
                    "Revert Selected Files",
                    "",
                    colors,
                    Some(Message::RevertSelected),
                ),
                menu_item(
                    icons::DELETE,
                    "Clear Tags on Selection",
                    "",
                    colors,
                    Some(Message::ClearTagsSelected),
                ),
            ],
        ),
        TopMenu::Edit => (
            58.0,
            vec![
                menu_item(
                    icons::UNDO,
                    "Undo",
                    "Ctrl+Z",
                    colors,
                    gui.app.history().can_undo().then_some(Message::Undo),
                ),
                menu_item(
                    icons::REDO,
                    "Redo",
                    "Ctrl+Y",
                    colors,
                    gui.app.history().can_redo().then_some(Message::Redo),
                ),
                menu_item(
                    icons::SELECT_ALL,
                    "Select All Visible",
                    "Ctrl+A",
                    colors,
                    Some(Message::SelectAllVisible),
                ),
                menu_item(
                    icons::CLEAR_ALL,
                    "Clear Selection",
                    "",
                    colors,
                    Some(Message::ClearSelection),
                ),
                menu_item(
                    icons::AUTO_NUMBER,
                    "Auto-Number Tracks",
                    "",
                    colors,
                    Some(Message::AutoNumberSelected),
                ),
            ],
        ),
        TopMenu::Scanner => (
            108.0,
            vec![
                menu_item(
                    icons::AUTO_FIX,
                    "Fill Tags from Filename...",
                    "",
                    colors,
                    Some(Message::OpenToolsTab(ToolsTab::FillFromFilename)),
                ),
                menu_item(
                    icons::RENAME,
                    "Rename Files & Directories...",
                    "",
                    colors,
                    Some(Message::OpenToolsTab(ToolsTab::RenameFromTags)),
                ),
                menu_item(
                    icons::TEXT_FIELDS,
                    "Process Fields...",
                    "",
                    colors,
                    Some(Message::OpenToolsTab(ToolsTab::ProcessText)),
                ),
                menu_item(
                    icons::CLEANING,
                    "Clean Up Junk Tags & Artists...",
                    "",
                    colors,
                    Some(Message::OpenToolsTab(ToolsTab::CleanUpTags)),
                ),
                menu_item(
                    icons::PUBLIC,
                    "Find Info (Free: MusicBrainz / Deezer / iTunes)",
                    "",
                    colors,
                    (!gui.is_shazaming && !gui.selected_ids.is_empty())
                        .then_some(Message::FindTrackInfoFree),
                ),
                menu_item(
                    icons::GRAPHIC_EQ,
                    "Shazam Selected Track(s) (API Key)",
                    "",
                    colors,
                    (!gui.is_shazaming && !gui.selected_ids.is_empty())
                        .then_some(Message::IdentifyWithShazam),
                ),
                menu_item(
                    icons::AUTO_FIX,
                    "Auto-Discover Missing Tags (Free First)",
                    "",
                    colors,
                    (!gui.is_shazaming && !gui.app.library().is_empty())
                        .then_some(Message::AutoDiscoverMissingWithShazam),
                ),
                menu_item(
                    icons::DIFF,
                    "Preview Before / After Diff",
                    "",
                    colors,
                    Some(Message::OpenModal(ActiveModal::DiffPreview)),
                ),
            ],
        ),
        TopMenu::View => (
            178.0,
            vec![
                menu_item(
                    icons::TUNE,
                    "Theme: Follow System",
                    if gui.app.config().theme == ThemeMode::System {
                        "Active"
                    } else {
                        ""
                    },
                    colors,
                    Some(Message::SettingThemeMode(ThemeMode::System)),
                ),
                menu_item(
                    icons::DARK_MODE,
                    "Theme: Yaru Dark",
                    if gui.app.config().theme == ThemeMode::Dark {
                        "Active"
                    } else {
                        ""
                    },
                    colors,
                    Some(Message::SettingThemeMode(ThemeMode::Dark)),
                ),
                menu_item(
                    icons::LIGHT_MODE,
                    "Theme: Yaru Light",
                    if gui.app.config().theme == ThemeMode::Light {
                        "Active"
                    } else {
                        ""
                    },
                    colors,
                    Some(Message::SettingThemeMode(ThemeMode::Light)),
                ),
                menu_item(
                    icons::LIBRARY_MUSIC,
                    "Show All Audio Files",
                    "",
                    colors,
                    Some(Message::QuickFilterSelected(QuickFilter::All)),
                ),
                menu_item(
                    icons::TAG,
                    "Filter: Missing Tags",
                    "",
                    colors,
                    Some(Message::QuickFilterSelected(QuickFilter::MissingTags)),
                ),
                menu_item(
                    icons::IMAGE,
                    "Filter: Missing Artwork",
                    "",
                    colors,
                    Some(Message::QuickFilterSelected(QuickFilter::MissingArtwork)),
                ),
                menu_item(
                    icons::EDIT,
                    "Filter: Modified Files",
                    "",
                    colors,
                    Some(Message::QuickFilterSelected(QuickFilter::ModifiedOnly)),
                ),
                menu_item(
                    icons::WARNING,
                    "Filter: Validation Warnings",
                    "",
                    colors,
                    Some(Message::QuickFilterSelected(QuickFilter::ValidationIssues)),
                ),
            ],
        ),
        TopMenu::Settings => (
            230.0,
            vec![
                menu_item(
                    icons::TUNE,
                    "Preferences...",
                    "",
                    colors,
                    Some(Message::OpenSettingsTab(SettingsTab::Preferences)),
                ),
                menu_item(
                    icons::TAG,
                    "Tag Settings (ID3 & Metadata)...",
                    "",
                    colors,
                    Some(Message::OpenSettingsTab(SettingsTab::TagSettings)),
                ),
                menu_item(
                    icons::AUTO_FIX,
                    "Fill Tag Options...",
                    "",
                    colors,
                    Some(Message::OpenSettingsTab(SettingsTab::FillTagOptions)),
                ),
                menu_item(
                    icons::RENAME,
                    "Rename File Options...",
                    "",
                    colors,
                    Some(Message::OpenSettingsTab(SettingsTab::RenameFileOptions)),
                ),
                menu_item(
                    icons::TEXT_FIELDS,
                    "Process Fields Options...",
                    "",
                    colors,
                    Some(Message::OpenSettingsTab(SettingsTab::ProcessFields)),
                ),
                menu_item(
                    icons::IMAGE,
                    "Artwork & Online Providers...",
                    "",
                    colors,
                    Some(Message::OpenSettingsTab(SettingsTab::ArtworkAndProviders)),
                ),
            ],
        ),
        TopMenu::Help => (
            296.0,
            vec![
                menu_item(
                    icons::INFO,
                    "About MusicTag...",
                    "",
                    colors,
                    Some(Message::OpenModal(ActiveModal::About)),
                ),
                menu_item(
                    icons::OPEN_IN_NEW,
                    "Website (musictag.dev)",
                    "",
                    colors,
                    Some(Message::OpenExternalUrl("https://musictag.dev".to_owned())),
                ),
                menu_item(
                    icons::OPEN_IN_NEW,
                    "GitHub Repository",
                    "",
                    colors,
                    Some(Message::OpenExternalUrl(
                        "https://github.com/gmassawe/musictag".to_owned(),
                    )),
                ),
            ],
        ),
    };

    let popup = container(Column::with_children(items).spacing(2))
        .width(Length::Fixed(265.0))
        .padding(6)
        .style(move |_| theme::card_style(colors.editor_bg, colors.border));

    // Clicking anywhere outside the menu closes it cleanly.
    let dismiss_bg = button(Space::new().width(Length::Fill).height(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(0)
        .style(|_, _| {
            theme::row_button(
                Color::TRANSPARENT,
                Color::TRANSPARENT,
                Color::TRANSPARENT,
                0.0,
                button::Status::Active,
            )
        })
        .on_press(Message::CloseTopMenu);

    let positioned = column![
        Space::new().height(Length::Fixed(30.0)),
        row![Space::new().width(Length::Fixed(left_offset)), popup],
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    iced::widget::stack![dismiss_bg, positioned]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn menu_trigger<'a>(
    label: &'static str,
    menu: TopMenu,
    active: TopMenu,
    colors: &'static MusicTagColors,
) -> Element<'a, Message> {
    let is_open = menu == active;
    let bg = if is_open {
        colors.selection_bg
    } else {
        Color::TRANSPARENT
    };
    let fg = if is_open {
        colors.accent_text
    } else {
        colors.text_primary
    };
    button(text(label).size(12.5))
        .padding([4, 10])
        .style(move |_, status| theme::row_button(bg, colors.button_hover, fg, 4.0, status))
        .on_press(Message::ToggleTopMenu(menu))
        .into()
}

fn menu_item<'a>(
    icon: char,
    label: &'static str,
    shortcut: &'static str,
    colors: &'static MusicTagColors,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    let fg = if on_press.is_some() {
        colors.text_primary
    } else {
        Color {
            a: 0.4,
            ..colors.text_muted
        }
    };
    let mut content = row![icons::glyph(icon, 16.0, fg), text(label).size(12).color(fg)]
        .spacing(8)
        .align_y(Alignment::Center);
    if !shortcut.is_empty() {
        content = content
            .push(Space::new().width(Length::Fill))
            .push(text(shortcut).size(11).color(colors.text_muted));
    }

    let mut btn = button(content)
        .width(Length::Fill)
        .padding([6, 8])
        .style(move |_, status| {
            theme::row_button(Color::TRANSPARENT, colors.button_hover, fg, 4.0, status)
        });
    if let Some(msg) = on_press {
        btn = btn.on_press(msg);
    }
    btn.into()
}

fn divider<'a>(colors: &'static MusicTagColors) -> Element<'a, Message> {
    container(
        Space::new()
            .width(Length::Fixed(1.0))
            .height(Length::Fixed(18.0)),
    )
    .style(move |_| theme::panel_style(colors.border, None))
    .into()
}
