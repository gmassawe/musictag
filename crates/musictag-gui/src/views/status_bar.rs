//! Bottom application status bar with live visual scan progress indicator and file counters.

use iced::widget::{Space, button, container, progress_bar, row, text};
use iced::{Alignment, Border, Color, Element, Length};

use crate::message::{ActiveModal, Message};
use crate::state::MusicTagGui;
use crate::theme::{self, MusicTagColors};

/// Renders the bottom status bar.
pub fn view<'a>(gui: &'a MusicTagGui, colors: &'static MusicTagColors) -> Element<'a, Message> {
    let total = gui.app.library().len();
    let selected = gui.selected_ids.len();
    let dirty = gui.cached_dirty_count;

    let dot_color = if gui.last_error.is_some() {
        colors.danger
    } else if gui.is_scanning
        || gui.is_shazaming
        || gui.is_saving
        || gui.is_cleaning
        || gui.disconnected_root.is_some()
    {
        colors.warning
    } else {
        colors.ready
    };

    let bar = row![
        text("●").size(10).color(dot_color),
        build_status_center(gui, colors),
        text(format!(
            "{total} files · {selected} selected · {dirty} unsaved changes"
        ))
        .size(11)
        .color(colors.text_muted)
        .wrapping(text::Wrapping::None),
        Space::new().width(Length::Fixed(12.0)),
        button(
            text(format!("MusicTag v{}", env!("CARGO_PKG_VERSION")))
                .size(11)
                .color(colors.text_muted),
        )
        .padding([2, 6])
        .style(move |_, s| {
            theme::row_button(
                Color::TRANSPARENT,
                colors.button_hover,
                colors.text_muted,
                4.0,
                s,
            )
        })
        .on_press(Message::OpenModal(ActiveModal::About)),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    container(bar.padding([6, 12]))
        .width(Length::Fill)
        .style(move |_| theme::panel_style(colors.status_bg, Some(colors.border)))
        .into()
}

fn build_status_center<'a>(
    gui: &'a MusicTagGui,
    colors: &'static MusicTagColors,
) -> Element<'a, Message> {
    if gui.is_scanning {
        return row![
            scan_progress_widget(gui, colors, 168.0, 6.0),
            text(gui.format_live_scan_summary())
                .size(11.5)
                .color(colors.text_primary),
            button(text("Cancel").size(11))
                .padding([2, 8])
                .style(move |_, s| theme::secondary_button(colors, s))
                .on_press(Message::CancelScan),
            Space::new().width(Length::Fill),
        ]
        .spacing(8)
        .width(Length::Fill)
        .align_y(Alignment::Center)
        .into();
    }

    if gui.is_saving {
        let ratio = progress_ratio(gui.save_processed, gui.save_total);
        return row![
            progress_bar(0.0..=1.0, ratio)
                .length(Length::Fixed(168.0))
                .girth(Length::Fixed(6.0))
                .style(move |_| theme::progress_bar_style(colors)),
            text(gui.format_live_save_summary())
                .size(11.5)
                .color(colors.text_primary),
            button(text("Cancel").size(11))
                .padding([2, 8])
                .style(move |_, s| theme::secondary_button(colors, s))
                .on_press(Message::CancelSave),
            Space::new().width(Length::Fill),
        ]
        .spacing(8)
        .width(Length::Fill)
        .align_y(Alignment::Center)
        .into();
    }

    if gui.is_cleaning {
        return row![
            sliding_activity_bar(gui.scan_pulse_phase, colors, 148.0, 6.0),
            text(format!(
                "Cleaning tags across {} files...",
                gui.cleanup_total
            ))
            .size(11.5)
            .color(colors.text_primary),
            Space::new().width(Length::Fill),
        ]
        .spacing(8)
        .width(Length::Fill)
        .align_y(Alignment::Center)
        .into();
    }

    if gui.is_shazaming {
        return row![
            shazam_progress_widget(gui, colors, 148.0, 6.0),
            text(gui.format_live_shazam_summary())
                .size(11.5)
                .color(colors.text_primary),
            button(text("Cancel").size(11))
                .padding([2, 8])
                .style(move |_, s| theme::secondary_button(colors, s))
                .on_press(Message::CancelShazam),
            Space::new().width(Length::Fill),
        ]
        .spacing(8)
        .width(Length::Fill)
        .align_y(Alignment::Center)
        .into();
    }

    let status_text = gui.last_error.as_deref().unwrap_or(&gui.status_message);
    if gui.disconnected_root.is_some() {
        return row![
            text(status_text)
                .size(11.5)
                .color(colors.text_primary)
                .wrapping(text::Wrapping::None),
            button(text("Retry").size(11))
                .padding([2, 8])
                .style(move |_, s| theme::secondary_button(colors, s))
                .on_press(Message::RefreshLibrary),
            Space::new().width(Length::Fill),
        ]
        .spacing(8)
        .width(Length::Fill)
        .align_y(Alignment::Center)
        .into();
    }

    container(
        text(status_text)
            .size(11.5)
            .color(colors.text_primary)
            .wrapping(text::Wrapping::None),
    )
    .width(Length::Fill)
    .clip(true)
    .into()
}

/// Renders a determinate Ubuntu Orange progress bar once total file count is known,
/// or a smooth sliding indeterminate activity bar while discovering directories/files.
pub fn scan_progress_widget<'a>(
    gui: &'a MusicTagGui,
    colors: &'static MusicTagColors,
    width: f32,
    height: f32,
) -> Element<'a, Message> {
    if gui.scan_discovery_done && gui.scan_discovered > 0 {
        let ratio = progress_ratio(gui.scan_processed, gui.scan_discovered);
        return progress_bar(0.0..=1.0, ratio)
            .length(Length::Fixed(width))
            .girth(Length::Fixed(height))
            .style(move |_| theme::progress_bar_style(colors))
            .into();
    }

    sliding_activity_bar(gui.scan_pulse_phase, colors, width, height)
}

/// Renders Shazam lookup progress (determinate for multi-track batches, animated pill for single track).
fn shazam_progress_widget<'a>(
    gui: &'a MusicTagGui,
    colors: &'static MusicTagColors,
    width: f32,
    height: f32,
) -> Element<'a, Message> {
    if gui.shazam_total > 1 && gui.shazam_completed > 0 {
        let ratio = progress_ratio(gui.shazam_completed, gui.shazam_total);
        return progress_bar(0.0..=1.0, ratio)
            .length(Length::Fixed(width))
            .girth(Length::Fixed(height))
            .style(move |_| theme::progress_bar_style(colors))
            .into();
    }
    sliding_activity_bar(gui.scan_pulse_phase, colors, width, height)
}

fn sliding_activity_bar<'a>(
    phase_raw: f32,
    colors: &'static MusicTagColors,
    width: f32,
    height: f32,
) -> Element<'a, Message> {
    let phase = phase_raw.clamp(0.0, 1.0);
    let triangle = if phase <= 0.5 {
        phase * 2.0
    } else {
        (1.0 - phase) * 2.0
    };
    let eased = triangle * triangle * (3.0 - 2.0 * triangle);
    let pill_width = (width * 0.30).max(24.0).min(width);
    let travel = (width - pill_width).max(0.0);
    let left_offset = travel * eased;
    let right_offset = (travel - left_offset).max(0.0);
    let radius = height * 0.5;

    let pill = container(Space::new())
        .width(Length::Fixed(pill_width))
        .height(Length::Fixed(height))
        .style(move |_| container::Style {
            background: Some(colors.accent_bg.into()),
            border: Border {
                radius: radius.into(),
                ..Border::default()
            },
            ..container::Style::default()
        });

    container(row![
        Space::new().width(Length::Fixed(left_offset)),
        pill,
        Space::new().width(Length::Fixed(right_offset)),
    ])
    .width(Length::Fixed(width))
    .height(Length::Fixed(height))
    .style(move |_| container::Style {
        background: Some(colors.button_bg.into()),
        border: Border {
            radius: radius.into(),
            ..Border::default()
        },
        ..container::Style::default()
    })
    .into()
}

#[allow(clippy::cast_precision_loss)]
fn progress_ratio(processed: usize, total: usize) -> f32 {
    if total == 0 {
        return 0.0;
    }
    (processed as f32 / total as f32).clamp(0.0, 1.0)
}
