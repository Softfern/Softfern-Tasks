//! Navigation sidebar with projects and tags.

use iced::widget::{Space, column, container, row, scrollable};
use iced::{Alignment, Element, Length};
use softfern_core::icons::Icon;
use softfern_core::ui::theme::{ControlSize, Space as Gap};
use softfern_core::ui::{
    ButtonVariant, button, horizontal_divider, icon_button, sidebar_with_width, text, tooltip,
};

use crate::app::{App, Message, SyncState, View};
use crate::ui::widgets::color_dot;

/// Icon and label for a navigation entry.
#[must_use]
pub fn entry(view: View) -> (Icon, &'static str) {
    match view {
        View::Dashboard => (Icon::Home, "Dashboard"),
        View::Inbox => (Icon::Note, "Inbox"),
        View::Today => (Icon::Sun, "Today"),
        View::Upcoming => (Icon::Calendar, "Upcoming"),
        View::AllTasks => (Icon::CheckSquare, "All tasks"),
        View::Projects | View::Project(_) => (Icon::Folder, "Projects"),
        View::Completed => (Icon::CheckCircle, "Completed"),
        View::Tags | View::Tag(_) => (Icon::Tag, "Tags"),
        View::Settings => (Icon::Settings, "Settings"),
        View::About => (Icon::Info, "About"),
    }
}

fn count_for(app: &App, view: View) -> Option<usize> {
    let count = match view {
        View::Inbox => app.data.inbox_count,
        View::Today => (app.data.stats.due_today + app.data.stats.overdue) as usize,
        _ => return None,
    };
    (count > 0).then_some(count)
}

/// Renders the sidebar; collapses to icons in narrow windows.
pub fn view(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    let palette = theme.ui_palette();
    let compact = app.is_compact();

    let brand: Element<'_, Message> = if compact {
        container(Icon::view::<Message>(Icon::Leaf, 22.0, palette.accent))
            .center_x(Length::Fill)
            .into()
    } else {
        row![
            Icon::view::<Message>(Icon::Leaf, 20.0, palette.accent),
            text::title(theme, crate::APP_NAME),
        ]
        .spacing(theme.space(Gap::Sm))
        .align_y(Alignment::Center)
        .into()
    };

    let nav_button = |view: View, active: bool| -> Element<'_, Message> {
        let (icon, label) = entry(view);
        let variant = if active {
            ButtonVariant::Secondary
        } else {
            ButtonVariant::Ghost
        };
        if compact {
            return tooltip(
                theme,
                icon_button(theme, icon)
                    .variant(variant)
                    .on_press(Message::Navigate(view)),
                label,
                Some(iced::widget::tooltip::Position::Right),
            );
        }
        let label = match count_for(app, view) {
            Some(count) => format!("{label}  ·  {count}"),
            None => label.to_owned(),
        };
        button(theme, label)
            .icon(icon)
            .variant(variant)
            .size(ControlSize::Small)
            .width(Length::Fill)
            .on_press(Message::Navigate(view))
            .into()
    };

    let mut navigation = column![].spacing(theme.space(Gap::Xs));
    for view in View::NAVIGATION {
        let active = app.view == view
            || matches!(
                (view, app.view),
                (View::Projects, View::Project(_)) | (View::Tags, View::Tag(_))
            );
        navigation = navigation.push(nav_button(view, active));
    }

    let mut body = column![brand, Space::new().height(theme.space(Gap::Md)), navigation]
        .spacing(theme.space(Gap::Xs))
        .width(Length::Fill);

    if !compact {
        body = body.push(Space::new().height(theme.space(Gap::Md)));
        body = body.push(section(
            app,
            "Projects",
            Message::NewProject,
            "New project (Ctrl+Shift+N)",
        ));
        for project in &app.data.projects {
            let progress = app.data.progress.get(&project.id);
            let open = progress.map_or(0, |progress| progress.total - progress.completed);
            let active = app.view == View::Project(project.id);
            body = body.push(item(
                app,
                color_dot(theme, crate::config::parse_color(&project.color), 8.0),
                project.name.clone(),
                (open > 0).then(|| open.to_string()),
                active,
                Message::Navigate(View::Project(project.id)),
            ));
        }
        if app.data.projects.is_empty() {
            body = body.push(
                container(text::caption(theme, "No projects yet").color(palette.text_muted))
                    .padding([0.0, theme.space(Gap::Md)]),
            );
        }
        if !app.data.tags.is_empty() {
            body = body.push(Space::new().height(theme.space(Gap::Sm)));
            body = body.push(section(app, "Tags", Message::NewTag, "New tag"));
            for tag in &app.data.tags {
                let active = app.view == View::Tag(tag.id);
                body = body.push(item(
                    app,
                    color_dot(theme, crate::config::parse_color(&tag.color), 8.0),
                    format!("#{}", tag.name),
                    None,
                    active,
                    Message::Navigate(View::Tag(tag.id)),
                ));
            }
        }
    }

    let footer = footer(app, compact);
    let width = if compact { 64.0 } else { 248.0 };
    sidebar_with_width(
        theme,
        width,
        column![
            scrollable(body).height(Length::Fill),
            horizontal_divider(theme),
            footer,
        ]
        .spacing(theme.space(Gap::Sm)),
    )
    .padding(if compact {
        theme.space(Gap::Sm)
    } else {
        theme.space(Gap::Md)
    })
    .into()
}

fn section<'a>(app: &'a App, title: &str, add: Message, hint: &str) -> Element<'a, Message> {
    let theme = &app.theme;
    row![
        text::caption(theme, title.to_uppercase()).color(theme.ui_palette().text_muted),
        Space::new().width(Length::Fill),
        icon_button(theme, Icon::Add)
            .size(ControlSize::Small)
            .tooltip(hint)
            .on_press(add),
    ]
    .align_y(Alignment::Center)
    .padding([0.0, theme.space(Gap::Xs)])
    .into()
}

fn item<'a>(
    app: &'a App,
    marker: Element<'a, Message>,
    label: String,
    badge: Option<String>,
    active: bool,
    on_press: Message,
) -> Element<'a, Message> {
    let theme = &app.theme;
    let palette = theme.ui_palette();
    let mut content = row![
        marker,
        text::label(theme, label)
            .color(if active {
                palette.text
            } else {
                palette.text_secondary
            })
            .wrapping(iced::widget::text::Wrapping::None),
        Space::new().width(Length::Fill),
    ]
    .spacing(theme.space(Gap::Sm))
    .align_y(Alignment::Center);
    if let Some(badge) = badge {
        content = content.push(text::caption(theme, badge).color(palette.text_muted));
    }
    crate::ui::widgets::row_button(theme, content, active, on_press)
}

fn footer(app: &App, compact: bool) -> Element<'_, Message> {
    let theme = &app.theme;
    let palette = theme.ui_palette();
    let (icon, status, color) = match (&app.session, &app.sync_state) {
        (None, _) => (Icon::Computer, "Local only".to_owned(), palette.text_muted),
        (Some(_), SyncState::Running) => (
            Icon::Refresh,
            "Synchronizing".to_owned(),
            palette.text_secondary,
        ),
        (Some(_), SyncState::Failed(_)) => (Icon::Alert, "Sync failed".to_owned(), palette.danger),
        (Some(_), SyncState::Idle) => {
            let pending = app.data.pending_changes;
            if pending > 0 {
                (
                    Icon::Cloud,
                    format!("{pending} to sync"),
                    palette.text_secondary,
                )
            } else {
                (Icon::Cloud, "Synced".to_owned(), palette.success)
            }
        }
    };
    let sync_button = icon_button(theme, Icon::Refresh)
        .size(ControlSize::Small)
        .tooltip("Synchronize (Ctrl+R)")
        .on_press_maybe(
            (app.session.is_some() && app.sync_state != SyncState::Running)
                .then_some(Message::SyncNow),
        );
    let settings_active = matches!(app.view, View::Settings | View::About);
    let settings = icon_button(theme, Icon::Settings)
        .size(ControlSize::Small)
        .variant(if settings_active {
            ButtonVariant::Secondary
        } else {
            ButtonVariant::Ghost
        })
        .tooltip("Settings (Ctrl+,)")
        .on_press(Message::Navigate(View::Settings));

    if compact {
        return column![
            tooltip(
                theme,
                Icon::view::<Message>(icon, 16.0, color),
                status,
                None
            ),
            settings,
        ]
        .spacing(theme.space(Gap::Xs))
        .align_x(Alignment::Center)
        .width(Length::Fill)
        .into();
    }
    row![
        Icon::view::<Message>(icon, 16.0, color),
        text::caption(theme, status).color(color),
        Space::new().width(Length::Fill),
        sync_button,
        settings,
    ]
    .spacing(theme.space(Gap::Xs))
    .align_y(Alignment::Center)
    .into()
}
