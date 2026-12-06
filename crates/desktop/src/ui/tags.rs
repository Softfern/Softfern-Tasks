//! Tag management.

use iced::widget::{Space, column, container, row, scrollable};
use iced::{Alignment, Element, Length};
use softfern_core::icons::Icon;
use softfern_core::ui::theme::{ControlSize, Space as Gap};
use softfern_core::ui::{
    ButtonVariant, button, empty_state, horizontal_divider, icon_button, text,
};

use crate::app::{App, Message, View};
use crate::ui::widgets::{card, color_dot, row_button};

/// Renders the tag list.
pub fn view(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    let palette = theme.ui_palette();
    let header = row![
        text::heading(theme, "Tags"),
        text::body(theme, app.data.tags.len().to_string()).color(palette.text_muted),
        Space::new().width(Length::Fill),
        button(theme, "New tag")
            .icon(Icon::Add)
            .variant(ButtonVariant::Primary)
            .on_press(Message::NewTag),
    ]
    .spacing(theme.space(Gap::Md))
    .align_y(Alignment::Center);

    let body: Element<'_, Message> = if app.data.tags.is_empty() {
        container(empty_state(
            theme,
            Icon::Tag,
            "No tags yet",
            "Tags label tasks across projects, such as #errand or #waiting.",
            Some(
                button(theme, "Create a tag")
                    .icon(Icon::Add)
                    .variant(ButtonVariant::Secondary)
                    .on_press(Message::NewTag)
                    .into(),
            ),
        ))
        .center_x(Length::Fill)
        .padding(theme.space(Gap::Xl))
        .into()
    } else {
        let rows = app.data.tags.iter().fold(column![], |rows, tag| {
            let usage = app.data.tag_usage.get(&tag.id).copied().unwrap_or(0);
            let line = row![
                color_dot(theme, crate::config::parse_color(&tag.color), 10.0),
                text::body(theme, format!("#{}", tag.name)),
                Space::new().width(Length::Fill),
                text::caption(
                    theme,
                    match usage {
                        1 => "1 task".to_owned(),
                        count => format!("{count} tasks"),
                    }
                )
                .color(palette.text_muted),
                icon_button(theme, Icon::Edit)
                    .size(ControlSize::Small)
                    .tooltip("Edit tag")
                    .on_press(Message::EditTag(tag.id)),
                icon_button(theme, Icon::Trash)
                    .size(ControlSize::Small)
                    .tooltip("Delete tag")
                    .on_press(Message::DeleteTag(tag.id)),
            ]
            .spacing(theme.space(Gap::Sm))
            .align_y(Alignment::Center);
            rows.push(row_button(
                theme,
                line,
                false,
                Message::Navigate(View::Tag(tag.id)),
            ))
            .push(horizontal_divider(theme))
        });
        scrollable(container(card(theme, rows).padding(theme.space(Gap::Sm))).max_width(720))
            .height(Length::Fill)
            .into()
    };

    container(column![header, body].spacing(theme.space(Gap::Lg)))
        .padding(theme.space(Gap::Xl))
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}
