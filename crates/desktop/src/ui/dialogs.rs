//! Modal dialogs: confirmations, forms, the shortcut reference, and the
//! task editor on narrow windows.

use iced::widget::{Space, column, container, row};
use iced::{Alignment, Element, Length};
use softfern_core::icons::Icon;
use softfern_core::ui::theme::Space as Gap;
use softfern_core::ui::{ButtonVariant, button, dialog, text, text_input};
use softfern_tasks_shared::validation::COLOR_CHOICES;

use crate::app::{App, Confirm, FormMessage, Message};
use crate::shortcuts::REFERENCE;
use crate::ui::widgets::swatch;

/// The dialog to show above the window, if any.
pub fn view(app: &App) -> Option<Element<'_, Message>> {
    if let Some(confirm) = &app.confirm {
        return Some(confirmation(app, confirm));
    }
    if app.project_form.is_some() {
        return Some(project_form(app));
    }
    if app.tag_form.is_some() {
        return Some(tag_form(app));
    }
    if app.show_shortcuts {
        return Some(shortcut_reference(app));
    }
    if app.editor.is_some() && !app.editor_docked() {
        let panel_theme = app.theme.clone();
        return Some(
            container(crate::ui::editor::content(app))
                .width(Length::Fixed(520.0))
                .height(Length::Fixed(640.0))
                .style(move |_| softfern_core::ui::styles::elevated(&panel_theme))
                .into(),
        );
    }
    None
}

fn confirmation<'a>(app: &'a App, confirm: &'a Confirm) -> Element<'a, Message> {
    let theme = &app.theme;
    let (title, message, action, danger) = match confirm {
        Confirm::DeleteTask(_, name) => (
            "Delete task?",
            format!("\"{name}\" and its subtasks will be deleted. This cannot be undone."),
            "Delete",
            true,
        ),
        Confirm::DeleteProject(_, name, count) => (
            "Delete project?",
            match count {
                0 => format!("\"{name}\" will be deleted."),
                1 => format!("\"{name}\" will be deleted. Its task moves to the inbox."),
                count => {
                    format!("\"{name}\" will be deleted. Its {count} tasks move to the inbox.")
                }
            },
            "Delete",
            true,
        ),
        Confirm::DeleteTag(_, name) => (
            "Delete tag?",
            format!("#{name} will be removed from every task."),
            "Delete",
            true,
        ),
        Confirm::DiscardEditor => (
            "Discard changes?",
            "The task has unsaved changes.".to_owned(),
            "Discard",
            true,
        ),
        Confirm::ImportReplace(bundle) => (
            "Replace all tasks?",
            format!(
                "All local projects, tags, and tasks are replaced by the {} tasks in the file. Export first if you want a backup.",
                bundle.tasks.len()
            ),
            "Replace",
            true,
        ),
        Confirm::SignOut => (
            "Sign out?",
            "Synchronization stops. Your tasks stay on this computer.".to_owned(),
            "Sign out",
            false,
        ),
    };
    let buttons = row![
        Space::new().width(Length::Fill),
        button(theme, "Cancel")
            .variant(ButtonVariant::Ghost)
            .on_press(Message::ConfirmCancel),
        button(theme, action)
            .variant(if danger {
                ButtonVariant::Danger
            } else {
                ButtonVariant::Primary
            })
            .on_press(Message::ConfirmAccept),
    ]
    .spacing(theme.space(Gap::Sm));
    container(dialog(
        theme,
        title,
        column![
            text::body(theme, message).color(theme.ui_palette().text_secondary),
            buttons,
        ]
        .spacing(theme.space(Gap::Lg)),
        Some(Message::ConfirmCancel),
    ))
    .max_width(460)
    .into()
}

fn colors<'a>(
    app: &'a App,
    selected: &str,
    on_pick: fn(FormMessage) -> Message,
) -> Element<'a, Message> {
    let theme = &app.theme;
    COLOR_CHOICES
        .iter()
        .fold(row![].spacing(theme.space(Gap::Xs)), |swatches, color| {
            swatches.push(swatch(
                theme,
                color,
                color.eq_ignore_ascii_case(selected),
                on_pick(FormMessage::Color((*color).to_owned())),
            ))
        })
        .wrap()
        .into()
}

fn labelled<'a>(
    app: &'a App,
    label: &'a str,
    control: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    let theme = &app.theme;
    column![
        text::caption(theme, label).color(theme.ui_palette().text_secondary),
        control.into()
    ]
    .spacing(theme.space(Gap::Xs))
    .into()
}

fn form_buttons<'a>(
    app: &'a App,
    error: Option<&'a str>,
    on: fn(FormMessage) -> Message,
) -> Element<'a, Message> {
    let theme = &app.theme;
    let palette = theme.ui_palette();
    let mut footer = column![].spacing(theme.space(Gap::Sm));
    if let Some(error) = error {
        footer = footer.push(
            row![
                Icon::view::<Message>(Icon::Alert, 16.0, palette.danger),
                text::caption(theme, error.to_owned()).color(palette.danger),
            ]
            .spacing(theme.space(Gap::Xs))
            .align_y(Alignment::Center),
        );
    }
    footer
        .push(
            row![
                Space::new().width(Length::Fill),
                button(theme, "Cancel")
                    .variant(ButtonVariant::Ghost)
                    .on_press(on(FormMessage::Cancel)),
                button(theme, "Save")
                    .variant(ButtonVariant::Primary)
                    .on_press(on(FormMessage::Save)),
            ]
            .spacing(theme.space(Gap::Sm)),
        )
        .into()
}

fn project_form(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    let Some(form) = app.project_form.as_ref() else {
        return Space::new().into();
    };
    let on = Message::ProjectForm;
    let content = column![
        labelled(
            app,
            "Name",
            text_input(theme, "Project name", &form.name)
                .on_input(|value| Message::ProjectForm(FormMessage::Name(value)))
                .on_submit(Message::ProjectForm(FormMessage::Save))
        ),
        labelled(
            app,
            "Description",
            text_input(theme, "Optional", &form.description)
                .on_input(|value| Message::ProjectForm(FormMessage::Description(value)))
                .on_submit(Message::ProjectForm(FormMessage::Save))
        ),
        labelled(app, "Colour", colors(app, &form.color, on)),
        form_buttons(app, form.error.as_deref(), on),
    ]
    .spacing(theme.space(Gap::Md));
    container(dialog(
        theme,
        if form.id.is_some() {
            "Edit project"
        } else {
            "New project"
        },
        content,
        Some(Message::ProjectForm(FormMessage::Cancel)),
    ))
    .max_width(480)
    .into()
}

fn tag_form(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    let Some(form) = app.tag_form.as_ref() else {
        return Space::new().into();
    };
    let on = Message::TagForm;
    let content = column![
        labelled(
            app,
            "Name",
            text_input(theme, "Tag name", &form.name)
                .on_input(|value| Message::TagForm(FormMessage::Name(value)))
                .on_submit(Message::TagForm(FormMessage::Save))
        ),
        labelled(app, "Colour", colors(app, &form.color, on)),
        form_buttons(app, form.error.as_deref(), on),
    ]
    .spacing(theme.space(Gap::Md));
    container(dialog(
        theme,
        if form.id.is_some() {
            "Edit tag"
        } else {
            "New tag"
        },
        content,
        Some(Message::TagForm(FormMessage::Cancel)),
    ))
    .max_width(440)
    .into()
}

fn shortcut_reference(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    let palette = theme.ui_palette();
    let rows = REFERENCE.iter().fold(
        column![].spacing(theme.space(Gap::Sm)),
        |rows, (keys, action)| {
            rows.push(
                row![
                    container(text::mono(theme, *keys).color(palette.text))
                        .width(Length::Fixed(170.0)),
                    text::body(theme, *action).color(palette.text_secondary),
                ]
                .spacing(theme.space(Gap::Md)),
            )
        },
    );
    container(dialog(
        theme,
        "Keyboard shortcuts",
        rows,
        Some(Message::ToggleShortcuts),
    ))
    .max_width(560)
    .into()
}
