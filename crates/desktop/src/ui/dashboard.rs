//! Overview: statistics, quick create, and what needs attention.

use iced::widget::{Space, column, container, row, scrollable};
use iced::{Alignment, Element, Length};
use softfern_core::icons::Icon;
use softfern_core::ui::theme::Space as Gap;
use softfern_core::ui::{ButtonVariant, button, empty_state, text, text_input};
use softfern_tasks_shared::Task;

use crate::app::{App, Message, QUICK_ADD_ID, View};
use crate::format;
use crate::ui::task_list::task_row;
use crate::ui::widgets::{card, color_dot, progress, section_header};

/// Renders the dashboard.
pub fn view(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    let palette = theme.ui_palette();
    let stats = app.data.stats;
    let today = format::today();

    let greeting = column![
        text::heading(theme, "Dashboard"),
        text::body(theme, today.format("%A, %B %-d").to_string()).color(palette.text_secondary),
    ]
    .spacing(theme.space(Gap::Xs));

    let header = row![
        greeting,
        Space::new().width(Length::Fill),
        button(theme, "New task")
            .icon(Icon::Add)
            .variant(ButtonVariant::Primary)
            .on_press(Message::NewTask),
    ]
    .align_y(Alignment::Center);

    let stat_cards = row![
        stat(app, "Open", stats.open.to_string(), None, View::AllTasks),
        stat(
            app,
            "Due today",
            stats.due_today.to_string(),
            None,
            View::Today
        ),
        stat(
            app,
            "Overdue",
            stats.overdue.to_string(),
            (stats.overdue > 0).then_some(palette.danger),
            View::Today
        ),
        stat(
            app,
            "Completed today",
            stats.completed_today.to_string(),
            None,
            View::Completed
        ),
        stat(
            app,
            "Completion",
            format!("{:.0}%", stats.completion_rate() * 100.0),
            None,
            View::Completed
        ),
    ]
    .spacing(theme.space(Gap::Md));

    let quick_add = text_input(
        theme,
        "Add a task to your inbox and press Enter (Ctrl+L)",
        &app.quick_add,
    )
    .id(QUICK_ADD_ID)
    .on_input(Message::QuickAddChanged)
    .on_submit(Message::QuickAddSubmit);

    let mut body = column![header, stat_cards, quick_add].spacing(theme.space(Gap::Lg));

    if stats.total == 0 {
        body = body.push(
            container(empty_state(
                theme,
                Icon::Leaf,
                "Welcome to Softfern Tasks",
                "Add a task above, or create a project to group related work. Everything is saved on this computer; sign in under Settings to sync.",
                Some(
                    button(theme, "Create a project")
                        .icon(Icon::FolderAdd)
                        .variant(ButtonVariant::Secondary)
                        .on_press(Message::NewProject)
                        .into(),
                ),
            ))
            .center_x(Length::Fill),
        );
    } else {
        let attention = column![
            task_section(app, "Overdue", &app.data.overdue, today, Some(View::Today)),
            task_section(app, "Today", &app.data.due_today, today, Some(View::Today)),
            task_section(
                app,
                "Next 7 days",
                &app.data.upcoming,
                today,
                Some(View::Upcoming)
            ),
        ]
        .spacing(theme.space(Gap::Lg))
        .width(Length::FillPortion(3));

        let side = column![
            projects_card(app),
            task_section(app, "Recently updated", &app.data.recent, today, None),
            task_section(
                app,
                "Recently completed",
                &app.data.completed,
                today,
                Some(View::Completed)
            ),
        ]
        .spacing(theme.space(Gap::Lg))
        .width(Length::FillPortion(2));

        let columns: Element<'_, Message> = if app.width < 1100.0 {
            column![attention, side]
                .spacing(theme.space(Gap::Lg))
                .into()
        } else {
            row![attention, side].spacing(theme.space(Gap::Lg)).into()
        };
        body = body.push(columns);
    }

    scrollable(
        container(body)
            .padding(theme.space(Gap::Xl))
            .width(Length::Fill),
    )
    .height(Length::Fill)
    .into()
}

fn stat<'a>(
    app: &'a App,
    label: &'a str,
    value: String,
    color: Option<iced::Color>,
    target: View,
) -> Element<'a, Message> {
    let theme = &app.theme;
    let palette = theme.ui_palette();
    let content = column![
        text::caption(theme, label).color(palette.text_secondary),
        text::heading(theme, value).color(color.unwrap_or(palette.text)),
    ]
    .spacing(theme.space(Gap::Xs));
    container(crate::ui::widgets::row_button(
        theme,
        card(theme, content).padding(theme.space(Gap::Md)),
        false,
        Message::Navigate(target),
    ))
    .width(Length::FillPortion(1))
    .into()
}

fn task_section<'a>(
    app: &'a App,
    title: &'a str,
    tasks: &'a [Task],
    today: chrono::NaiveDate,
    more: Option<View>,
) -> Element<'a, Message> {
    let theme = &app.theme;
    const LIMIT: usize = 6;
    let mut header =
        row![section_header(theme, title, Some(tasks.len()))].align_y(Alignment::Center);
    if let Some(view) = more
        && tasks.len() > LIMIT
    {
        header = header.push(Space::new().width(Length::Fill));
        header = header.push(
            button(theme, "Show all")
                .variant(ButtonVariant::Ghost)
                .size(softfern_core::ui::theme::ControlSize::Small)
                .on_press(Message::Navigate(view)),
        );
    }
    let mut list = column![].spacing(2);
    if tasks.is_empty() {
        list = list.push(
            container(text::caption(theme, "Nothing here").color(theme.ui_palette().text_muted))
                .padding([theme.space(Gap::Xs), theme.space(Gap::Md)]),
        );
    }
    let selected = app.editor.as_ref().and_then(|editor| editor.task_id);
    for task in tasks.iter().take(LIMIT) {
        list = list.push(task_row(app, task, today, selected == Some(task.id), false));
    }
    column![header, list].spacing(theme.space(Gap::Sm)).into()
}

fn projects_card(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    let palette = theme.ui_palette();
    let mut list = column![section_header(
        theme,
        "Projects",
        Some(app.data.projects.len())
    )]
    .spacing(theme.space(Gap::Sm));
    if app.data.projects.is_empty() {
        list = list.push(text::caption(theme, "No projects yet").color(palette.text_muted));
    }
    for project in app.data.projects.iter().take(6) {
        let stats = app
            .data
            .progress
            .get(&project.id)
            .copied()
            .unwrap_or_default();
        let color = crate::config::parse_color(&project.color);
        let line = column![
            row![
                color_dot(theme, color, 8.0),
                text::body(theme, project.name.clone()),
                Space::new().width(Length::Fill),
                text::caption(theme, format!("{}/{}", stats.completed, stats.total))
                    .color(palette.text_muted),
            ]
            .spacing(theme.space(Gap::Sm))
            .align_y(Alignment::Center),
            progress(theme, stats.ratio(), Some(color)),
        ]
        .spacing(theme.space(Gap::Xs));
        list = list.push(crate::ui::widgets::row_button(
            theme,
            line,
            false,
            Message::Navigate(View::Project(project.id)),
        ));
    }
    list.into()
}
