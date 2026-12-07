//! The task editor, shown beside the list on wide windows and as a dialog otherwise.

use iced::widget::{Space, column, container, row, scrollable, text_editor};
use iced::{Alignment, Background, Border, Element, Length};
use softfern_core::icons::Icon;
use softfern_core::ui::theme::{ControlSize, RadiusToken, Space as Gap, TextRole};
use softfern_core::ui::{
    ButtonVariant, button, checkbox, dropdown, horizontal_divider, icon_button, styles, text,
    text_input,
};
use softfern_tasks_shared::{Priority, TaskStatus};

use crate::app::{App, EDITOR_TITLE_ID, Editor, EditorMessage, Message, ProjectChoice};
use crate::format;
use crate::ui::widgets::toggle_chip;

fn edit(message: EditorMessage) -> Message {
    Message::Editor(message)
}

/// The editor docked at the right edge.
pub fn panel(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    let panel_theme = theme.clone();
    container(content(app))
        .width(Length::Fixed(420.0))
        .height(Length::Fill)
        .style(move |_| styles::panel(&panel_theme))
        .into()
}

/// The editor body.
pub fn content(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    let palette = theme.ui_palette();
    let Some(editor) = app.editor.as_ref() else {
        return Space::new().into();
    };

    let heading = row![
        text::title(
            theme,
            if editor.task_id.is_some() {
                "Edit task"
            } else {
                "New task"
            }
        ),
        Space::new().width(Length::Fill),
        icon_button(theme, Icon::Close)
            .tooltip("Close (Esc)")
            .on_press(edit(EditorMessage::Cancel)),
    ]
    .align_y(Alignment::Center);

    let title = text_input(theme, "What needs to be done?", &editor.title)
        .id(EDITOR_TITLE_ID)
        .size(theme.font_size(TextRole::Title))
        .on_input(|value| edit(EditorMessage::Title(value)))
        .on_submit(edit(EditorMessage::Save));

    let radius = theme_radius(app);
    let description = text_editor(&editor.description)
        .placeholder("Description")
        .on_action(|action| edit(EditorMessage::Description(action)))
        .height(Length::Fixed(120.0))
        .padding(theme.space(Gap::Sm))
        .style(move |_, _| text_editor::Style {
            background: Background::Color(palette.surface),
            border: Border {
                color: palette.border,
                width: 1.0,
                radius: radius.into(),
            },
            placeholder: palette.text_muted,
            value: palette.text,
            selection: softfern_core::ui::theme::with_alpha(palette.accent, 0.3),
        });

    let status_priority = row![
        field(
            app,
            "Status",
            dropdown(
                theme,
                TaskStatus::ALL.to_vec(),
                Some(editor.status),
                |status| edit(EditorMessage::Status(status)),
            )
        ),
        field(
            app,
            "Priority",
            dropdown(
                theme,
                Priority::ALL.to_vec(),
                Some(editor.priority),
                |priority| edit(EditorMessage::Priority(priority)),
            )
        ),
    ]
    .spacing(theme.space(Gap::Sm));

    let project_choice = editor
        .project_id
        .and_then(|id| app.project(id))
        .map_or(ProjectChoice::NoProject, |project| {
            ProjectChoice::Project(project.id, project.name.clone())
        });
    let project = field(
        app,
        "Project",
        dropdown(
            theme,
            app.project_choices(false),
            Some(project_choice),
            |choice| edit(EditorMessage::Project(choice)),
        ),
    );

    let due = column![
        row![
            field(
                app,
                "Due date",
                text_input(theme, "YYYY-MM-DD", &editor.due_date)
                    .on_input(|value| edit(EditorMessage::DueDate(value)))
                    .on_submit(edit(EditorMessage::Save))
            ),
            container(field(
                app,
                "Time",
                text_input(theme, "HH:MM", &editor.due_time)
                    .on_input(|value| edit(EditorMessage::DueTime(value)))
                    .on_submit(edit(EditorMessage::Save))
            ))
            .width(Length::Fixed(110.0)),
        ]
        .spacing(theme.space(Gap::Sm)),
        row![
            quick_due(app, "Today", Some(0)),
            quick_due(app, "Tomorrow", Some(1)),
            quick_due(app, "Next week", Some(7)),
            quick_due(app, "Clear", None),
        ]
        .spacing(theme.space(Gap::Xs)),
    ]
    .spacing(theme.space(Gap::Xs));

    let mut form = column![
        title,
        description,
        status_priority,
        project,
        due,
        tags(app, editor),
        subtasks(app, editor),
    ]
    .spacing(theme.space(Gap::Md));

    if let (Some(created), Some(updated)) = (editor.created_at, editor.updated_at) {
        form = form.push(
            column![
                text::caption(theme, format!("Created {}", format::timestamp(created)))
                    .color(palette.text_muted),
                text::caption(theme, format!("Updated {}", format::timestamp(updated)))
                    .color(palette.text_muted),
            ]
            .spacing(2),
        );
    }

    let mut footer = column![].spacing(theme.space(Gap::Sm));
    if let Some(error) = &editor.error {
        footer = footer.push(
            row![
                Icon::view::<Message>(Icon::Alert, 16.0, palette.danger),
                text::caption(theme, error.clone()).color(palette.danger),
            ]
            .spacing(theme.space(Gap::Xs))
            .align_y(Alignment::Center),
        );
    }
    let mut buttons = row![]
        .spacing(theme.space(Gap::Sm))
        .align_y(Alignment::Center);
    if editor.task_id.is_some() {
        buttons = buttons.push(
            button(theme, "Delete")
                .icon(Icon::Trash)
                .variant(ButtonVariant::Danger)
                .on_press(edit(EditorMessage::Delete)),
        );
    }
    buttons = buttons.push(Space::new().width(Length::Fill));
    buttons = buttons.push(
        button(theme, "Cancel")
            .variant(ButtonVariant::Ghost)
            .on_press(edit(EditorMessage::Cancel)),
    );
    buttons = buttons.push(
        button(theme, "Save")
            .variant(ButtonVariant::Primary)
            .on_press(edit(EditorMessage::Save)),
    );
    footer = footer.push(buttons);

    column![
        container(heading).padding([theme.space(Gap::Md), theme.space(Gap::Lg)]),
        horizontal_divider(theme),
        scrollable(container(form).padding(theme.space(Gap::Lg))).height(Length::Fill),
        horizontal_divider(theme),
        container(footer).padding([theme.space(Gap::Md), theme.space(Gap::Lg)]),
    ]
    .height(Length::Fill)
    .into()
}

fn theme_radius(app: &App) -> f32 {
    app.theme.radius(RadiusToken::Md)
}

fn field<'a>(
    app: &'a App,
    label: &'a str,
    control: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    let theme = &app.theme;
    column![
        text::caption(theme, label).color(theme.ui_palette().text_secondary),
        control.into(),
    ]
    .spacing(theme.space(Gap::Xs))
    .width(Length::Fill)
    .into()
}

fn quick_due<'a>(app: &'a App, label: &'a str, days: Option<u64>) -> Element<'a, Message> {
    button(&app.theme, label)
        .variant(ButtonVariant::Ghost)
        .size(ControlSize::Small)
        .on_press(edit(EditorMessage::QuickDue(days)))
        .into()
}

fn tags<'a>(app: &'a App, editor: &'a Editor) -> Element<'a, Message> {
    let theme = &app.theme;
    let chips = app
        .data
        .tags
        .iter()
        .fold(row![].spacing(theme.space(Gap::Xs)), |chips, tag| {
            chips.push(toggle_chip(
                theme,
                tag.name.clone(),
                crate::config::parse_color(&tag.color),
                editor.tag_ids.contains(&tag.id),
                edit(EditorMessage::ToggleTag(tag.id)),
            ))
        });
    let new_tag = row![
        text_input(theme, "New tag", &editor.new_tag)
            .on_input(|value| edit(EditorMessage::NewTag(value)))
            .on_submit(edit(EditorMessage::CreateTag)),
        icon_button(theme, Icon::Add)
            .tooltip("Create and add tag")
            .on_press_maybe(
                (!editor.new_tag.trim().is_empty()).then(|| edit(EditorMessage::CreateTag))
            ),
    ]
    .spacing(theme.space(Gap::Xs))
    .align_y(Alignment::Center);
    let mut section =
        column![text::caption(theme, "Tags").color(theme.ui_palette().text_secondary)]
            .spacing(theme.space(Gap::Xs));
    if !app.data.tags.is_empty() {
        section = section.push(chips.wrap());
    }
    section.push(new_tag).into()
}

fn subtasks<'a>(app: &'a App, editor: &'a Editor) -> Element<'a, Message> {
    let theme = &app.theme;
    let palette = theme.ui_palette();
    let done = editor
        .subtasks
        .iter()
        .filter(|subtask| subtask.completed)
        .count();
    let label = if editor.subtasks.is_empty() {
        "Subtasks".to_owned()
    } else {
        format!("Subtasks  {done}/{}", editor.subtasks.len())
    };
    let mut list = column![text::caption(theme, label).color(palette.text_secondary)]
        .spacing(theme.space(Gap::Xs));
    for (index, subtask) in editor.subtasks.iter().enumerate() {
        list = list.push(
            row![
                checkbox(theme, subtask.completed, "")
                    .on_toggle(move |_| edit(EditorMessage::ToggleSubtask(index))),
                text_input(theme, "Subtask", &subtask.title)
                    .on_input(move |value| edit(EditorMessage::SubtaskTitle(index, value))),
                icon_button(theme, Icon::Close)
                    .size(ControlSize::Small)
                    .tooltip("Remove subtask")
                    .on_press(edit(EditorMessage::RemoveSubtask(index))),
            ]
            .spacing(theme.space(Gap::Xs))
            .align_y(Alignment::Center),
        );
    }
    list = list.push(
        row![
            text_input(theme, "Add a subtask", &editor.new_subtask)
                .on_input(|value| edit(EditorMessage::NewSubtask(value)))
                .on_submit(edit(EditorMessage::AddSubtask)),
            icon_button(theme, Icon::Add)
                .tooltip("Add subtask")
                .on_press_maybe(
                    (!editor.new_subtask.trim().is_empty())
                        .then(|| edit(EditorMessage::AddSubtask))
                ),
        ]
        .spacing(theme.space(Gap::Xs))
        .align_y(Alignment::Center),
    );
    list.into()
}
