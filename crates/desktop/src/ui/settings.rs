//! Preferences, account, synchronization, and data management.

use iced::widget::{Space, column, container, row, scrollable};
use iced::{Alignment, Element, Length};
use softfern_core::icons::Icon;
use softfern_core::ui::theme::{ControlSize, Space as Gap};
use softfern_core::ui::{
    ButtonVariant, button, dropdown, error_message, loading_indicator, setting_row, settings_page,
    settings_section, switch, text, text_input,
};
use softfern_tasks_database::ImportMode;
use softfern_tasks_shared::Priority;

use crate::app::{AccountMode, App, Message, SyncState, View};
use crate::config::{StartView, ThemeChoice};
use crate::format;

/// Renders the settings screen.
pub fn view(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    let settings = &app.settings;

    let appearance = column![
        setting_row(
            theme,
            "Theme",
            "Light, dark, or follow the system",
            container(dropdown(
                theme,
                ThemeChoice::ALL.to_vec(),
                Some(settings.appearance.theme),
                Message::ThemeChanged
            ))
            .width(Length::Fixed(160.0)),
        ),
        setting_row(
            theme,
            "Compact layout",
            "Tighter spacing to fit more tasks",
            switch(theme, settings.appearance.compact, "").on_toggle(Message::CompactToggled),
        ),
        setting_row(
            theme,
            "High contrast",
            "Stronger borders and text",
            switch(theme, settings.appearance.high_contrast, "")
                .on_toggle(Message::HighContrastToggled),
        ),
    ]
    .spacing(theme.space(Gap::Md));

    let tasks = column![
        setting_row(
            theme,
            "Default priority",
            "Priority of newly created tasks",
            container(dropdown(
                theme,
                Priority::ALL.to_vec(),
                Some(settings.tasks.default_priority),
                Message::DefaultPriority
            ))
            .width(Length::Fixed(160.0)),
        ),
        setting_row(
            theme,
            "Start screen",
            "Shown when the app opens",
            container(dropdown(
                theme,
                StartView::ALL.to_vec(),
                Some(settings.tasks.default_view),
                Message::DefaultView
            ))
            .width(Length::Fixed(160.0)),
        ),
        setting_row(
            theme,
            "Show finished tasks in lists",
            "Include completed and cancelled tasks in Inbox, Today, and project lists",
            switch(theme, settings.tasks.show_completed, "")
                .on_toggle(Message::ShowCompletedToggled),
        ),
        setting_row(
            theme,
            "Confirm before deleting",
            "Ask before deleting tasks, projects, and tags",
            switch(theme, settings.tasks.confirm_delete, "")
                .on_toggle(Message::ConfirmDeleteToggled),
        ),
    ]
    .spacing(theme.space(Gap::Md));

    let data = column![
        setting_row(
            theme,
            "Export",
            "Save all projects, tags, and tasks as a JSON file",
            button(theme, "Export")
                .icon(Icon::Download)
                .variant(ButtonVariant::Secondary)
                .on_press(Message::Export),
        ),
        setting_row(
            theme,
            "Import",
            "Add tasks from a Softfern Tasks export; existing items with the same id are updated",
            button(theme, "Import")
                .icon(Icon::Upload)
                .variant(ButtonVariant::Secondary)
                .on_press(Message::Import(ImportMode::Merge)),
        ),
        setting_row(
            theme,
            "Replace from file",
            "Discard all local data and load an export instead",
            button(theme, "Replace")
                .variant(ButtonVariant::Danger)
                .on_press(Message::Import(ImportMode::Replace)),
        ),
        text::caption(
            theme,
            format!("Tasks are stored in {}", app.paths.database_file.display())
        )
        .color(theme.ui_palette().text_muted),
    ]
    .spacing(theme.space(Gap::Md));

    let shortcuts = setting_row(
        theme,
        "Keyboard shortcuts",
        "Ctrl+N new task, Ctrl+F search, Ctrl+1 to Ctrl+8 switch views",
        button(theme, "Show all")
            .icon(Icon::Keyboard)
            .variant(ButtonVariant::Secondary)
            .on_press(Message::ToggleShortcuts),
    );

    let about = column![
        setting_row(
            theme,
            format!("{} {}", crate::APP_NAME, crate::VERSION),
            crate::SLOGAN,
            button(theme, "About")
                .icon(Icon::Info)
                .variant(ButtonVariant::Secondary)
                .on_press(Message::Navigate(View::About)),
        ),
        row![
            button(theme, "Website")
                .icon(Icon::Globe)
                .variant(ButtonVariant::Ghost)
                .size(ControlSize::Small)
                .on_press(Message::OpenLink(crate::WEBSITE)),
            button(theme, "Source code")
                .icon(Icon::Code)
                .variant(ButtonVariant::Ghost)
                .size(ControlSize::Small)
                .on_press(Message::OpenLink(crate::REPOSITORY)),
        ]
        .spacing(theme.space(Gap::Sm)),
    ]
    .spacing(theme.space(Gap::Md));

    let content = column![
        settings_section(theme, "Appearance", "How Softfern Tasks looks", appearance),
        settings_section(theme, "Tasks", "Defaults for new tasks and lists", tasks),
        settings_section(
            theme,
            "Account and sync",
            "Optional: keep tasks in sync across devices through a Softfern Tasks server",
            account(app)
        ),
        settings_section(theme, "Data", "Back up, move, or restore your tasks", data),
        settings_section(theme, "Keyboard", "Work without the mouse", shortcuts),
        settings_section(theme, "About", "Version and links", about),
    ]
    .spacing(theme.space(Gap::Lg));

    scrollable(
        container(settings_page(
            theme,
            "Settings",
            "Preferences are saved automatically.",
            content,
        ))
        .max_width(860)
        .padding(theme.space(Gap::Lg)),
    )
    .height(Length::Fill)
    .into()
}

fn account<'a>(app: &'a App) -> Element<'a, Message> {
    let theme = &app.theme;
    let palette = theme.ui_palette();

    if let Some(session) = &app.session {
        let last_sync = app.data.last_sync.map_or_else(
            || "Not synchronized yet".to_owned(),
            |time| format!("Last synchronized {}", format::timestamp(time)),
        );
        let pending = match app.data.pending_changes {
            0 => "All changes are synchronized".to_owned(),
            1 => "1 change waiting to be sent".to_owned(),
            count => format!("{count} changes waiting to be sent"),
        };
        let running = app.sync_state == SyncState::Running;
        let mut column = column![
            setting_row(
                theme,
                if session.user.display_name.is_empty() {
                    session.user.email.clone()
                } else {
                    session.user.display_name.clone()
                },
                format!("{} on {}", session.user.email, session.server_url),
                button(theme, "Sign out")
                    .icon(Icon::Logout)
                    .variant(ButtonVariant::Secondary)
                    .on_press(Message::SignOut),
            ),
            setting_row(
                theme,
                "Synchronize",
                format!("{last_sync}. {pending}."),
                button(theme, if running { "Synchronizing" } else { "Sync now" })
                    .icon(Icon::Refresh)
                    .variant(ButtonVariant::Primary)
                    .on_press_maybe((!running).then_some(Message::SyncNow)),
            ),
            setting_row(
                theme,
                "Automatic sync",
                format!(
                    "Every {} minutes while the app is open",
                    app.settings.sync.interval_minutes
                ),
                switch(theme, app.settings.sync.auto_sync, "").on_toggle(Message::AutoSyncToggled),
            ),
        ]
        .spacing(theme.space(Gap::Md));
        if let SyncState::Failed(error) = &app.sync_state {
            column = column.push(error_message(
                theme,
                "The last sync failed",
                error.clone(),
                None,
            ));
        }
        return column.into();
    }

    let form = &app.account;
    let mode_buttons = row![
        button(theme, "Sign in")
            .size(ControlSize::Small)
            .variant(if form.mode == AccountMode::SignIn {
                ButtonVariant::Secondary
            } else {
                ButtonVariant::Ghost
            })
            .on_press(Message::AccountMode(AccountMode::SignIn)),
        button(theme, "Create account")
            .size(ControlSize::Small)
            .variant(if form.mode == AccountMode::Register {
                ButtonVariant::Secondary
            } else {
                ButtonVariant::Ghost
            })
            .on_press(Message::AccountMode(AccountMode::Register)),
    ]
    .spacing(theme.space(Gap::Xs));

    let field =
        |label: &str, control: iced::widget::TextInput<'a, Message>| -> Element<'a, Message> {
            column![
                text::caption(theme, label.to_owned()).color(palette.text_secondary),
                control
            ]
            .spacing(theme.space(Gap::Xs))
            .into()
        };

    let mut fields = column![
        text::body(theme, "Your tasks always stay on this computer. Signing in also keeps them on your server so other devices can use them.")
            .color(palette.text_secondary),
        mode_buttons,
        field("Server address", text_input(theme, "https://tasks.example.com", &app.settings.sync.server_url).on_input(Message::ServerUrlChanged)),
    ]
    .spacing(theme.space(Gap::Md));
    if form.mode == AccountMode::Register {
        fields = fields.push(field(
            "Name",
            text_input(theme, "Optional", &form.display_name).on_input(Message::AccountName),
        ));
    }
    fields = fields.push(field(
        "Email",
        text_input(theme, "you@example.com", &form.email)
            .on_input(Message::AccountEmail)
            .on_submit(Message::SubmitAccount),
    ));
    fields = fields.push(field(
        "Password",
        text_input(
            theme,
            if form.mode == AccountMode::Register {
                "At least 8 characters"
            } else {
                "Password"
            },
            &form.password,
        )
        .secure(true)
        .on_input(Message::AccountPassword)
        .on_submit(Message::SubmitAccount),
    ));
    if let Some(error) = &form.error {
        fields = fields.push(error_message(
            theme,
            if form.mode == AccountMode::Register {
                "Could not create the account"
            } else {
                "Could not sign in"
            },
            error.clone(),
            None,
        ));
    }
    let submit: Element<'_, Message> = if form.busy {
        loading_indicator(theme, "Contacting the server", None)
    } else {
        row![
            Space::new().width(Length::Fill),
            button(
                theme,
                if form.mode == AccountMode::Register {
                    "Create account"
                } else {
                    "Sign in"
                }
            )
            .icon(Icon::User)
            .variant(ButtonVariant::Primary)
            .on_press(Message::SubmitAccount),
        ]
        .align_y(Alignment::Center)
        .into()
    };
    fields.push(submit).into()
}
