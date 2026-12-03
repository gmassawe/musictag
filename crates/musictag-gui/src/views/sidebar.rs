//! Left-hand Library navigation, browsable subfolders, OS places, Quick Filters, and Artist facets.

#![allow(clippy::too_many_lines)]

use std::collections::HashSet;
use std::path::PathBuf;

use iced::widget::{Column, Space, button, container, row, scrollable, text};
use iced::{Alignment, Color, Element, Length};
use musictag_app::QuickFilter;

use crate::icons;
use crate::message::Message;
use crate::state::{MusicTagGui, friendly_folder_name};
use crate::theme::{self, MusicTagColors};

/// Renders the left navigation sidebar.
pub fn view<'a>(gui: &'a MusicTagGui, colors: &'static MusicTagColors) -> Element<'a, Message> {
    let mut sections: Vec<Element<'_, Message>> = Vec::new();
    let mut shown_dirs: HashSet<PathBuf> = HashSet::new();

    sections.push(section_heading("LIBRARY", colors));

    // 1. Active open library root + browsable immediate subfolders inside it.
    if let Some(root) = gui.app.library().root() {
        shown_dirs.insert(root.clone());
        let root_active = gui.filter.folder_prefix.is_none();
        let label = truncate_label(&friendly_folder_name(root), 22);
        sections.push(nav_item(
            icons::FOLDER_OPEN,
            label,
            root_active,
            0.0,
            colors,
            Message::FolderFilterSelected(None),
        ));

        for (sub_name, sub_path, _count) in gui.sidebar_subfolders.iter().take(40) {
            let sub_active = gui.filter.folder_prefix.as_ref() == Some(sub_path);
            sections.push(nav_item(
                icons::FOLDER,
                truncate_label(sub_name, 20),
                sub_active,
                14.0,
                colors,
                Message::FolderFilterSelected(Some(sub_path.clone())),
            ));
        }
    }

    // 2. Configured default directory (if set and not already open) + OS Music / Downloads folders.
    if let Some(default_dir) = &gui.app.config().default_directory
        && default_dir.is_dir()
        && shown_dirs.insert(default_dir.clone())
    {
        sections.push(nav_item(
            icons::FOLDER,
            truncate_label(&friendly_folder_name(default_dir), 22),
            false,
            0.0,
            colors,
            Message::OpenRecentFolder(default_dir.clone()),
        ));
    }

    for (place_label, place_path) in &gui.os_places {
        if shown_dirs.insert(place_path.clone()) {
            sections.push(nav_item(
                icons::FOLDER,
                truncate_label(place_label, 22),
                false,
                0.0,
                colors,
                Message::OpenRecentFolder(place_path.clone()),
            ));
        }
    }

    // 3. Previously opened folders (excluding any already displayed above).
    let extra_recent: Vec<&PathBuf> = gui
        .app
        .config()
        .recent_directories
        .iter()
        .filter(|dir| !shown_dirs.contains(*dir))
        .take(5)
        .collect();
    if !extra_recent.is_empty() {
        sections.push(section_heading("RECENTLY OPENED", colors));
        for dir in extra_recent {
            let name = truncate_label(&friendly_folder_name(dir), 22);
            sections.push(nav_item(
                icons::FOLDER,
                name,
                false,
                0.0,
                colors,
                Message::OpenRecentFolder(dir.clone()),
            ));
        }
    }

    // 4. Quick Filters.
    sections.push(section_heading("QUICK FILTERS", colors));

    let total_files = gui.app.library().len();
    let dirty_files = gui.cached_dirty_count;
    let quick_items = [
        (
            icons::LIBRARY_MUSIC,
            QuickFilter::All,
            format!("All audio files ({total_files})"),
        ),
        (
            icons::TAG,
            QuickFilter::MissingTags,
            "Missing tags".to_owned(),
        ),
        (
            icons::IMAGE,
            QuickFilter::MissingArtwork,
            "Missing artwork".to_owned(),
        ),
        (
            icons::EDIT,
            QuickFilter::ModifiedOnly,
            format!("Modified files ({dirty_files})"),
        ),
        (
            icons::WARNING,
            QuickFilter::ValidationIssues,
            "Validation warnings".to_owned(),
        ),
    ];

    for (icon, qf, label) in quick_items {
        let active = gui.filter.quick_filter == qf;
        sections.push(nav_item(
            icon,
            label,
            active,
            0.0,
            colors,
            Message::QuickFilterSelected(qf),
        ));
    }

    // 5. Artists facet (rendered from cached O(1) list).
    if !gui.sidebar_artists.is_empty() {
        sections.push(section_heading("ARTISTS", colors));
        sections.push(nav_item(
            icons::PERSON,
            "All artists".to_owned(),
            gui.filter.artist.is_none(),
            0.0,
            colors,
            Message::ArtistFilterSelected(None),
        ));
        for artist in gui.sidebar_artists.iter().take(50) {
            let active = gui.filter.artist.as_deref() == Some(artist.as_str());
            sections.push(nav_item(
                icons::PERSON,
                truncate_label(artist, 22),
                active,
                0.0,
                colors,
                Message::ArtistFilterSelected(Some(artist.clone())),
            ));
        }
    }

    let content = Column::with_children(sections).spacing(5).padding(12);

    container(scrollable(content).height(Length::Fill))
        .width(Length::Fixed(218.0))
        .height(Length::Fill)
        .style(move |_| theme::panel_style(colors.sidebar_bg, Some(colors.border)))
        .into()
}

fn section_heading<'a>(
    label: &'static str,
    colors: &'static MusicTagColors,
) -> Element<'a, Message> {
    text(label)
        .size(11)
        .font(icons::UI_FONT_BOLD)
        .color(colors.text_muted)
        .into()
}

fn truncate_label(raw: &str, max_chars: usize) -> String {
    let mut chars = raw.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}

fn nav_item<'a>(
    icon: char,
    label: String,
    active: bool,
    indent_px: f32,
    colors: &'static MusicTagColors,
    msg: Message,
) -> Element<'a, Message> {
    let bg = if active {
        colors.selection_bg
    } else {
        Color::TRANSPARENT
    };
    let fg = if active {
        colors.accent_text
    } else {
        colors.text_primary
    };
    let icon_color = if active {
        colors.accent_text
    } else {
        colors.text_muted
    };

    let mut content = row![].spacing(8).align_y(Alignment::Center);
    if indent_px > 0.0 {
        content = content.push(Space::new().width(Length::Fixed(indent_px)));
    }
    content = content
        .push(icons::glyph(icon, 15.0, icon_color))
        .push(text(label).size(12.5).wrapping(text::Wrapping::None));

    button(content)
        .width(Length::Fill)
        .clip(true)
        .padding([6, 8])
        .style(move |_, status| theme::row_button(bg, colors.button_hover, fg, 5.0, status))
        .on_press(msg)
        .into()
}
