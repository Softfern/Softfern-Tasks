//! Project overview with progress.

use iced::widget::{Space, column, container, row, scrollable};
use iced::{Alignment, Element, Length};
use softfern_core::icons::Icon;
use softfern_core::ui::theme::{ControlSize, Space as Gap};
use softfern_core::ui::{ButtonVariant, button, empty_state, icon_button, text};

use crate::app::{App, Message, View};
use crate::ui::widgets::{card, color_dot, progress};

/// Renders the project overview.
pub fn view(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    let palette = theme.ui_palette();
    let header = row![
        text::heading(theme, "Projects"),
        text::body(theme, app.data.projects.len().to_string()).color(palette.text_muted),
        Space::new().width(Length::Fill),
        button(theme, "New project")
            .icon(Icon::FolderAdd)
            .variant(ButtonVariant::Primary)
            .on_press(Message::NewProject),
    ]
    .spacing(theme.space(Gap::Md))
    .align_y(Alignment::Center);

    let body: Element<'_, Message> = if app.data.projects.is_empty() {
        container(empty_state(
            theme,
            Icon::Folder,
            "No projects yet",
            "Projects group related tasks and show how far along they are.",
            Some(
                button(theme, "Create a project")
                    .icon(Icon::FolderAdd)
                    .variant(ButtonVariant::Secondary)
                    .on_press(Message::NewProject)
                    .into(),
            ),
        ))
        .center_x(Length::Fill)
        .padding(theme.space(Gap::Xl))
        .into()
    } else {
        let cards = app.data.projects.iter().fold(
            row![].spacing(theme.space(Gap::Md)),
            |cards, project| {
                let stats = app
                    .data
                    .progress
                    .get(&project.id)
                    .copied()
                    .unwrap_or_default();
                let color = crate::config::parse_color(&project.color);
                let open = stats.total - stats.completed;
                let mut content = column![
                    row![
                        color_dot(theme, color, 10.0),
                        text::title(theme, project.name.clone()),
                        Space::new().width(Length::Fill),
                        icon_button(theme, Icon::Edit)
                            .size(ControlSize::Small)
                            .tooltip("Edit project")
                            .on_press(Message::EditProject(project.id)),
                        icon_button(theme, Icon::Trash)
                            .size(ControlSize::Small)
                            .tooltip("Delete project")
                            .on_press(Message::DeleteProject(project.id)),
                    ]
                    .spacing(theme.space(Gap::Sm))
                    .align_y(Alignment::Center),
                ]
                .spacing(theme.space(Gap::Sm));
                let description = if project.description.is_empty() {
                    "No description".to_owned()
                } else {
                    project.description.chars().take(140).collect()
                };
                content = content.push(text::caption(theme, description).color(
                    if project.description.is_empty() {
                        palette.text_muted
                    } else {
                        palette.text_secondary
                    },
                ));
                content = content.push(progress(theme, stats.ratio(), Some(color)));
                content = content.push(
                    row![
                        text::caption(theme, format!("{open} open, {} done", stats.completed))
                            .color(palette.text_muted),
                        Space::new().width(Length::Fill),
                        button(theme, "Open")
                            .variant(ButtonVariant::Ghost)
                            .size(ControlSize::Small)
                            .on_press(Message::Navigate(View::Project(project.id))),
                    ]
                    .align_y(Alignment::Center),
                );
                cards.push(container(card(theme, content)).width(Length::Fixed(300.0)))
            },
        );
        scrollable(cards.wrap().vertical_spacing(theme.space(Gap::Md)))
            .height(Length::Fill)
            .into()
    };

    container(column![header, body].spacing(theme.space(Gap::Lg)))
        .padding(theme.space(Gap::Xl))
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}
