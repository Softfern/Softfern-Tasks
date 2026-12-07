//! Filterable task lists: Inbox, Today, Upcoming, All, Completed, project and tag views.

use iced::widget::{Space, column, container, row, scrollable};
use iced::{Alignment, Element, Length};
use softfern_core::icons::Icon;
use softfern_core::ui::theme::{ControlSize, Space as Gap};
use softfern_core::ui::{
    ButtonVariant, button, checkbox, dropdown, empty_state, horizontal_divider, icon_button, text,
    text_input,
};
use softfern_tasks_shared::{Priority, SortOrder, Task, TaskSort, TaskStatus};

use crate::app::{
    App, DueChoice, Message, PriorityChoice, QUICK_ADD_ID, SEARCH_ID, StatusChoice, View,
};
use crate::format;
use crate::theme::priority_color;
use crate::ui::widgets::{self, color_dot, meta, row_button, tag_chip};

/// Renders a task list screen.
pub fn view(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    let palette = theme.ui_palette();

    let mut heading = row![text::heading(theme, app.view_title())]
        .spacing(theme.space(Gap::Md))
        .align_y(Alignment::Center);
    heading = heading
        .push(text::body(theme, count_label(app.data.tasks.len())).color(palette.text_muted));
    heading = heading.push(Space::new().width(Length::Fill));
    if let View::Project(id) = app.view {
        heading = heading.push(
            icon_button(theme, Icon::Edit)
                .tooltip("Edit project")
                .on_press(Message::EditProject(id)),
        );
    }
    if let View::Tag(id) = app.view {
        heading = heading.push(
            icon_button(theme, Icon::Edit)
                .tooltip("Edit tag")
                .on_press(Message::EditTag(id)),
        );
    }
    heading = heading.push(
        button(theme, "New task")
            .icon(Icon::Add)
            .variant(ButtonVariant::Primary)
            .on_press(Message::NewTask),
    );

    let mut body = column![heading].spacing(theme.space(Gap::Md));
    if let View::Project(id) = app.view
        && let Some(project) = app.project(id)
    {
        let progress = app.data.progress.get(&id).copied().unwrap_or_default();
        let mut summary = column![].spacing(theme.space(Gap::Xs));
        if !project.description.is_empty() {
            summary = summary
                .push(text::body(theme, project.description.clone()).color(palette.text_secondary));
        }
        summary = summary.push(
            row![
                container(widgets::progress(
                    theme,
                    progress.ratio(),
                    Some(crate::config::parse_color(&project.color))
                ))
                .width(Length::Fixed(220.0)),
                text::caption(
                    theme,
                    format!("{} of {} done", progress.completed, progress.total)
                )
                .color(palette.text_muted),
            ]
            .spacing(theme.space(Gap::Sm))
            .align_y(Alignment::Center),
        );
        body = body.push(summary);
    }
    body = body.push(toolbar(app));
    if app.show_filters {
        body = body.push(filter_bar(app));
    }
    if app.view != View::Completed {
        body = body.push(
            text_input(theme, &quick_add_placeholder(app), &app.quick_add)
                .id(QUICK_ADD_ID)
                .on_input(Message::QuickAddChanged)
                .on_submit(Message::QuickAddSubmit),
        );
    }

    let list: Element<'_, Message> = if app.data.tasks.is_empty() {
        empty(app)
    } else {
        let today = format::today();
        let selected = app.editor.as_ref().and_then(|editor| editor.task_id);
        let rows = app
            .data
            .tasks
            .iter()
            .fold(column![].spacing(2), |rows, task| {
                rows.push(task_row(app, task, today, selected == Some(task.id), true))
            });
        scrollable(container(rows).padding([0.0, theme.space(Gap::Sm)]))
            .height(Length::Fill)
            .into()
    };
    body = body.push(container(list).height(Length::Fill));

    container(body)
        .padding([theme.space(Gap::Xl), theme.space(Gap::Xl)])
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn count_label(count: usize) -> String {
    match count {
        1 => "1 task".into(),
        count => format!("{count} tasks"),
    }
}

fn quick_add_placeholder(app: &App) -> String {
    match app.view {
        View::Today => "Add a task due today (Ctrl+L)".into(),
        View::Project(id) => app.project(id).map_or_else(
            || "Add a task".into(),
            |project| format!("Add a task to {} (Ctrl+L)", project.name),
        ),
        View::Tag(id) => app.tag(id).map_or_else(
            || "Add a task".into(),
            |tag| format!("Add a task tagged #{} (Ctrl+L)", tag.name),
        ),
        _ => "Add a task and press Enter (Ctrl+L)".into(),
    }
}

fn toolbar(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    let active_filters = app
        .filters
        .active_count(app.view, app.settings.tasks.show_completed);
    let filter_label = if active_filters > 0 {
        format!("Filters ({active_filters})")
    } else {
        "Filters".to_owned()
    };
    let search = row![
        Icon::view::<Message>(
            Icon::Search,
            theme.control_icon_size(ControlSize::Small),
            theme.ui_palette().text_muted
        ),
        text_input(theme, "Search tasks (Ctrl+F)", &app.filters.search)
            .id(SEARCH_ID)
            .on_input(Message::SearchChanged)
            .width(Length::Fill),
    ]
    .spacing(theme.space(Gap::Sm))
    .align_y(Alignment::Center)
    .width(Length::Fill);
    let mut bar = row![search]
        .spacing(theme.space(Gap::Sm))
        .align_y(Alignment::Center);
    if !app.filters.search.is_empty() {
        bar = bar.push(
            icon_button(theme, Icon::Close)
                .tooltip("Clear search")
                .on_press(Message::ClearSearch),
        );
    }
    bar = bar.push(
        button(theme, filter_label)
            .icon(Icon::Filter)
            .variant(if app.show_filters || active_filters > 0 {
                ButtonVariant::Secondary
            } else {
                ButtonVariant::Ghost
            })
            .on_press(Message::ToggleFilters),
    );
    bar = bar.push(
        container(dropdown(
            theme,
            TaskSort::ALL.to_vec(),
            Some(app.filters.sort),
            Message::Sort,
        ))
        .width(Length::Fixed(150.0)),
    );
    let (order_icon, order_hint) = match app.filters.order {
        SortOrder::Asc => (Icon::ArrowUp, "Ascending"),
        SortOrder::Desc => (Icon::ArrowDown, "Descending"),
    };
    bar = bar.push(
        icon_button(theme, order_icon)
            .tooltip(order_hint)
            .on_press(Message::ToggleOrder),
    );
    bar.into()
}

fn filter_bar(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    let mut controls = row![]
        .spacing(theme.space(Gap::Sm))
        .align_y(Alignment::Center);
    if app.view != View::Completed {
        controls = controls.push(
            container(dropdown(
                theme,
                StatusChoice::all(),
                Some(app.filters.status),
                Message::StatusFilter,
            ))
            .width(Length::Fixed(150.0)),
        );
    }
    controls = controls.push(
        container(dropdown(
            theme,
            PriorityChoice::all(),
            Some(app.filters.priority),
            Message::PriorityFilter,
        ))
        .width(Length::Fixed(150.0)),
    );
    if !matches!(app.view, View::Project(_) | View::Inbox) {
        controls = controls.push(
            container(dropdown(
                theme,
                app.project_choices(true),
                Some(app.filters.project.clone()),
                Message::ProjectFilter,
            ))
            .width(Length::Fixed(170.0)),
        );
    }
    if !app.view.fixes_due_date() {
        controls = controls.push(
            container(dropdown(
                theme,
                DueChoice::ALL.to_vec(),
                Some(app.filters.due),
                Message::DueFilter,
            ))
            .width(Length::Fixed(150.0)),
        );
    }
    controls = controls.push(Space::new().width(Length::Fill));
    controls = controls.push(
        button(theme, "Reset")
            .variant(ButtonVariant::Ghost)
            .size(ControlSize::Small)
            .on_press(Message::ResetFilters),
    );

    let mut panel = column![controls.wrap()].spacing(theme.space(Gap::Sm));
    let selectable: Vec<_> = app
        .data
        .tags
        .iter()
        .filter(|tag| app.view != View::Tag(tag.id))
        .collect();
    if !selectable.is_empty() {
        let chips = selectable.into_iter().fold(
            row![text::caption(theme, "Tags").color(theme.ui_palette().text_muted)]
                .spacing(theme.space(Gap::Xs))
                .align_y(Alignment::Center),
            |chips, tag| {
                chips.push(widgets::toggle_chip(
                    theme,
                    tag.name.clone(),
                    crate::config::parse_color(&tag.color),
                    app.filters.tags.contains(&tag.id),
                    Message::ToggleTagFilter(tag.id),
                ))
            },
        );
        panel = panel.push(chips.wrap());
    }
    widgets::card(theme, panel)
        .padding(theme.space(Gap::Md))
        .into()
}

fn empty(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    let searching = !app.filters.search.trim().is_empty()
        || app
            .filters
            .active_count(app.view, app.settings.tasks.show_completed)
            > 0;
    let (icon, title, description) = if searching {
        (
            Icon::Search,
            "No matching tasks",
            "Try a different search or reset the filters.",
        )
    } else {
        match app.view {
            View::Inbox => (
                Icon::Note,
                "Your inbox is clear",
                "Tasks without a project collect here.",
            ),
            View::Today => (
                Icon::Sun,
                "Nothing due today",
                "Enjoy the free time, or plan something new.",
            ),
            View::Upcoming => (
                Icon::Calendar,
                "Nothing coming up",
                "Tasks due in the next seven days appear here.",
            ),
            View::Completed => (
                Icon::CheckCircle,
                "No completed tasks yet",
                "Finished tasks are kept here.",
            ),
            View::Project(_) => (
                Icon::Folder,
                "This project has no tasks",
                "Add the first task above.",
            ),
            View::Tag(_) => (
                Icon::Tag,
                "No tasks with this tag",
                "Tag tasks in the task editor.",
            ),
            _ => (
                Icon::CheckSquare,
                "No tasks yet",
                "Add your first task above.",
            ),
        }
    };
    let action = if searching {
        Some(
            button(theme, "Reset filters")
                .variant(ButtonVariant::Secondary)
                .on_press(Message::ResetFilters)
                .into(),
        )
    } else {
        None
    };
    container(empty_state(theme, icon, title, description, action))
        .center_x(Length::Fill)
        .padding(theme.space(Gap::Xl))
        .into()
}

/// One task with completion checkbox and metadata. `actions` adds the delete button.
pub fn task_row<'a>(
    app: &'a App,
    task: &'a Task,
    today: chrono::NaiveDate,
    selected: bool,
    actions: bool,
) -> Element<'a, Message> {
    let theme = &app.theme;
    let palette = theme.ui_palette();
    let done = matches!(task.status, TaskStatus::Completed | TaskStatus::Cancelled);

    let toggle = checkbox(theme, task.status == TaskStatus::Completed, "")
        .on_toggle(move |_| Message::ToggleComplete(task.id));

    let title_color = if done {
        palette.text_muted
    } else {
        palette.text
    };
    let mut title = row![text::body(theme, task.title.clone()).color(title_color)]
        .spacing(theme.space(Gap::Sm))
        .align_y(Alignment::Center);
    if task.status == TaskStatus::InProgress {
        title = title.push(text::caption(theme, "In progress").color(palette.info));
    }
    if task.status == TaskStatus::Cancelled {
        title = title.push(text::caption(theme, "Cancelled").color(palette.text_muted));
    }

    let mut details = row![]
        .spacing(theme.space(Gap::Md))
        .align_y(Alignment::Center);
    if let Some(due) = task.due_date {
        let overdue = task.is_overdue(today);
        let color = if overdue {
            palette.danger
        } else if due == today && !done {
            palette.accent
        } else {
            palette.text_muted
        };
        details = details.push(meta(
            theme,
            Icon::Calendar,
            format::due_label(due, task.due_time, today),
            color,
        ));
    }
    if task.priority.rank() >= Priority::High.rank() {
        details = details.push(meta(
            theme,
            Icon::Flag,
            task.priority.label().to_owned(),
            priority_color(theme, task.priority),
        ));
    }
    let (completed, total) = task.subtask_progress();
    if total > 0 {
        details = details.push(meta(
            theme,
            Icon::CheckSquare,
            format!("{completed}/{total}"),
            palette.text_muted,
        ));
    }
    if let Some(project) = task.project_id.and_then(|id| app.project(id))
        && app.view != View::Project(project.id)
    {
        details = details.push(
            row![
                color_dot(theme, crate::config::parse_color(&project.color), 7.0),
                text::caption(theme, project.name.clone()).color(palette.text_muted),
            ]
            .spacing(theme.space(Gap::Xs))
            .align_y(Alignment::Center),
        );
    }
    for tag in &task.tags {
        details = details.push(tag_chip(theme, tag));
    }

    let mut text_column = column![title].spacing(2);
    if !task.description.is_empty() && !done {
        let first_line = task.description.lines().next().unwrap_or_default();
        let preview: String = first_line.chars().take(120).collect();
        text_column = text_column.push(text::caption(theme, preview).color(palette.text_secondary));
    }
    text_column = text_column.push(details.wrap());

    let mut content = row![toggle, container(text_column).width(Length::Fill)]
        .spacing(theme.space(Gap::Sm))
        .align_y(Alignment::Center);
    if actions {
        content = content.push(
            icon_button(theme, Icon::Trash)
                .size(ControlSize::Small)
                .variant(ButtonVariant::Ghost)
                .tooltip("Delete task")
                .on_press(Message::DeleteTask(task.id)),
        );
    }
    column![
        row_button(theme, content, selected, Message::OpenTask(task.id)),
        horizontal_divider(theme),
    ]
    .into()
}
