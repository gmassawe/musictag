//! Composed Iced views for the 3-panel MusicTag desktop workspace, dropdown menus, and modals.

mod file_list;
mod modals;
mod sidebar;
mod status_bar;
mod tag_editor;
mod toolbar;

use iced::widget::{column, container, row, stack};
use iced::{Element, Length};

use crate::message::{ActiveModal, Message, TopMenu};
use crate::state::MusicTagGui;
use crate::theme::{self, MusicTagColors};

/// Renders the root MusicTag desktop window.
pub fn render(gui: &MusicTagGui) -> Element<'_, Message> {
    let colors = MusicTagColors::for_mode(gui.dark_mode);

    let main_workspace = row![
        sidebar::view(gui, colors),
        file_list::view(gui, colors),
        tag_editor::view(gui, colors),
    ]
    .height(Length::Fill)
    .width(Length::Fill);

    let base_layout: Element<'_, Message> = container(
        column![
            toolbar::view(gui, colors),
            main_workspace,
            status_bar::view(gui, colors),
        ]
        .width(Length::Fill)
        .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_| theme::panel_style(colors.app_bg, None))
    .into();

    let with_menu: Element<'_, Message> = if gui.open_menu == TopMenu::None {
        base_layout
    } else {
        stack![base_layout, toolbar::dropdown_overlay(gui, colors)]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    };

    let with_ctx: Element<'_, Message> = if gui.context_menu.is_none() {
        with_menu
    } else {
        stack![with_menu, file_list::context_menu_overlay(gui, colors)]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    };

    if gui.active_modal == ActiveModal::None {
        with_ctx
    } else {
        stack![with_ctx, modals::view(gui, colors)]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }
}
