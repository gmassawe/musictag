//! Native cross-platform desktop GUI for **MusicTag** built with Iced `0.14`.

mod icons;
mod message;
mod player;
mod state;
mod theme;
mod views;

use anyhow::Context;
use iced::{Size, window};
use tracing_subscriber::EnvFilter;

use crate::state::MusicTagGui;

fn main() -> anyhow::Result<()> {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();

    let icon = window::icon::from_file_data(icons::APP_ICON_PNG_BYTES, None).ok();
    #[cfg(target_os = "linux")]
    let platform_specific = window::settings::PlatformSpecific {
        application_id: "dev.musictag.MusicTag".to_owned(),
        ..window::settings::PlatformSpecific::default()
    };
    #[cfg(not(target_os = "linux"))]
    let platform_specific = window::settings::PlatformSpecific::default();

    let window_settings = window::Settings {
        size: Size::new(1280.0, 800.0),
        icon,
        platform_specific,
        ..window::Settings::default()
    };

    iced::application(MusicTagGui::boot, MusicTagGui::update, views::render)
        .title(MusicTagGui::title)
        .theme(MusicTagGui::theme)
        .subscription(MusicTagGui::subscription)
        .font(icons::UI_FONT_REGULAR_BYTES)
        .font(icons::UI_FONT_BOLD_BYTES)
        .font(icons::MATERIAL_ICONS_BYTES)
        .default_font(icons::UI_FONT)
        .window(window_settings)
        .run()
        .context("MusicTag desktop window exited with an error")
}
