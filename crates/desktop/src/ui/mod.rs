//! The user interface. Every screen is a pure function of [`App`].

pub mod dashboard;
pub mod dialogs;
pub mod editor;
pub mod projects;
pub mod settings;
pub mod sidebar;
pub mod tags;
pub mod task_list;
pub mod widgets;

use iced::widget::{column, container, row, stack};
use iced::{Alignment, Element, Length};
use softfern_core::icons::Icon;
use softfern_core::ui::theme::Space;
use softfern_core::ui::{
    ButtonVariant, about_page, button, error_message, modal, notification, page,
};

use crate::app::{App, Message, View};

/// Renders the whole window.
pub fn view(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    if let Some(error) = &app.database_error {
        return page(
            theme,
            container(error_message(
                theme,
                "Your tasks could not be opened",
                format!(
                    "{error}. The database is stored at {}.",
                    app.paths.database_file.display()
                ),
                Some(
                    button(theme, "Try again")
                        .icon(Icon::Refresh)
                        .variant(ButtonVariant::Primary)
                        .on_press(Message::RetryOpen)
                        .into(),
                ),
            ))
            .max_width(560)
            .center(Length::Fill),
        )
        .into();
    }

    let content: Element<'_, Message> = match app.view {
        View::Dashboard => dashboard::view(app),
        View::Projects => projects::view(app),
        View::Tags => tags::view(app),
        View::Settings => settings::view(app),
        View::About => container(about_page(
            theme,
            &softfern_core::about_info(&crate::metadata()),
        ))
        .padding(theme.space(Space::Xl))
        .center(Length::Fill)
        .into(),
        _ => task_list::view(app),
    };

    let mut main = row![sidebar::view(app)].height(Length::Fill);
    main = main.push(container(content).width(Length::Fill).height(Length::Fill));
    if app.editor.is_some() && app.editor_docked() {
        main = main.push(editor::panel(app));
    }

    let base: Element<'_, Message> = page(theme, main).into();
    let mut layered = match dialogs::view(app) {
        Some(panel) => modal(theme, base, panel),
        None => base,
    };

    if !app.toasts().is_empty() {
        let toasts = app.toasts().iter().fold(
            column![]
                .spacing(theme.space(Space::Sm))
                .align_x(Alignment::End),
            |toasts, toast| {
                toasts.push(
                    container(notification(
                        theme,
                        toast.kind,
                        toast.title.clone(),
                        toast.message.clone(),
                        Some(Message::DismissToast(toast.id)),
                    ))
                    .max_width(380),
                )
            },
        );
        layered = stack![
            layered,
            container(toasts)
                .width(Length::Fill)
                .height(Length::Fill)
                .padding(theme.space(Space::Lg))
                .align_x(Alignment::End)
                .align_y(Alignment::End),
        ]
        .into();
    }
    layered
}
