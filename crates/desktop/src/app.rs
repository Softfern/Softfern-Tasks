//! Application state, messages, and update logic.
//!
//! All task data is read from and written to the local SQLite database. The
//! interface keeps only view state (filters, open forms, notifications) and
//! a snapshot of the rows it displays, which is refreshed after every change.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use iced::keyboard::{Key, Modifiers};
use iced::widget::text_editor;
use iced::{Event, Subscription, Task, event, window};
use softfern_core::ui::NotificationKind;
use softfern_core::ui::theme::Theme;
use softfern_tasks_database::{
    Database, DbError, ExportBundle, ImportMode, ProjectDraft, TagDraft, TaskDraft,
};
use softfern_tasks_shared::validation::{COLOR_CHOICES, DEFAULT_PROJECT_COLOR, DEFAULT_TAG_COLOR};
use softfern_tasks_shared::{
    DueFilter, Priority, Project, ProjectFilter, ProjectProgress, SortOrder, StatusFilter, Tag,
    Task as TaskItem, TaskQuery, TaskSort, TaskStats, TaskStatus,
};
use uuid::Uuid;

use crate::config::{Settings, SettingsStore, StartView, ThemeChoice};
use crate::format;
use crate::paths::AppPaths;
use crate::session::Session;
use crate::shortcuts::{self, Shortcut};
use crate::sync::{self, ApiClient, SyncError, SyncReport};

/// Widget id of the search field.
pub const SEARCH_ID: &str = "search";
/// Widget id of the quick add field.
pub const QUICK_ADD_ID: &str = "quick-add";
/// Widget id of the title field in the task editor.
pub const EDITOR_TITLE_ID: &str = "editor-title";
/// Width below which the sidebar collapses to icons.
pub const COMPACT_WIDTH: f32 = 900.0;
/// Width from which the task editor opens beside the list instead of as a dialog.
pub const SPLIT_WIDTH: f32 = 1180.0;

/// A screen of the application.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// Overview with statistics and upcoming work.
    Dashboard,
    /// Tasks without a project.
    Inbox,
    /// Tasks due today or overdue.
    Today,
    /// Tasks due within the next week.
    Upcoming,
    /// Every task.
    AllTasks,
    /// Project overview.
    Projects,
    /// Tasks of one project.
    Project(Uuid),
    /// Completed tasks.
    Completed,
    /// Tag overview.
    Tags,
    /// Tasks carrying one tag.
    Tag(Uuid),
    /// Preferences, account, and data.
    Settings,
    /// Version and license information.
    About,
}

impl View {
    /// Primary navigation in sidebar order; Ctrl+1 to Ctrl+8 select these.
    pub const NAVIGATION: [Self; 8] = [
        Self::Dashboard,
        Self::Inbox,
        Self::Today,
        Self::Upcoming,
        Self::AllTasks,
        Self::Projects,
        Self::Completed,
        Self::Tags,
    ];

    /// Whether the view shows a filterable task list.
    #[must_use]
    pub const fn is_task_list(self) -> bool {
        matches!(
            self,
            Self::Inbox
                | Self::Today
                | Self::Upcoming
                | Self::AllTasks
                | Self::Project(_)
                | Self::Completed
                | Self::Tag(_)
        )
    }

    /// Whether the view restricts tasks by due date itself.
    #[must_use]
    pub const fn fixes_due_date(self) -> bool {
        matches!(self, Self::Today | Self::Upcoming)
    }

    fn default_sort(self) -> (TaskSort, SortOrder) {
        match self {
            Self::Today | Self::Upcoming => (TaskSort::DueDate, SortOrder::Asc),
            Self::Completed => (TaskSort::UpdatedAt, SortOrder::Desc),
            _ => (TaskSort::CreatedAt, SortOrder::Desc),
        }
    }
}

impl From<StartView> for View {
    fn from(view: StartView) -> Self {
        match view {
            StartView::Dashboard => Self::Dashboard,
            StartView::Inbox => Self::Inbox,
            StartView::Today => Self::Today,
            StartView::Upcoming => Self::Upcoming,
            StartView::AllTasks => Self::AllTasks,
        }
    }
}

/// Status filter choices offered in the filter bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusChoice {
    /// To do and in progress.
    Open,
    /// Every status.
    All,
    /// Exactly one status.
    Only(TaskStatus),
}

impl StatusChoice {
    /// Every choice in display order.
    #[must_use]
    pub fn all() -> Vec<Self> {
        let mut choices = vec![Self::Open, Self::All];
        choices.extend(TaskStatus::ALL.into_iter().map(Self::Only));
        choices
    }

    fn filter(self) -> StatusFilter {
        match self {
            Self::Open => StatusFilter::Open,
            Self::All => StatusFilter::Any,
            Self::Only(status) => StatusFilter::Only(status),
        }
    }
}

impl std::fmt::Display for StatusChoice {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Open => formatter.write_str("Open"),
            Self::All => formatter.write_str("Any status"),
            Self::Only(status) => formatter.write_str(status.label()),
        }
    }
}

/// Priority filter choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PriorityChoice {
    /// Any priority.
    Any,
    /// Exactly one priority.
    Only(Priority),
}

impl PriorityChoice {
    /// Every choice in display order.
    #[must_use]
    pub fn all() -> Vec<Self> {
        let mut choices = vec![Self::Any];
        choices.extend(Priority::ALL.into_iter().rev().map(Self::Only));
        choices
    }
}

impl std::fmt::Display for PriorityChoice {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Any => formatter.write_str("Any priority"),
            Self::Only(priority) => formatter.write_str(priority.label()),
        }
    }
}

/// Due date filter choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DueChoice {
    /// Any or no due date.
    Any,
    /// Open tasks past their due date.
    Overdue,
    /// Due today.
    Today,
    /// Due in the next seven days.
    Upcoming,
    /// Without a due date.
    NoDate,
}

impl DueChoice {
    /// Every choice in display order.
    pub const ALL: [Self; 5] = [
        Self::Any,
        Self::Overdue,
        Self::Today,
        Self::Upcoming,
        Self::NoDate,
    ];

    fn filter(self) -> DueFilter {
        match self {
            Self::Any => DueFilter::Any,
            Self::Overdue => DueFilter::Overdue,
            Self::Today => DueFilter::Today,
            Self::Upcoming => DueFilter::Upcoming {
                days: DueFilter::UPCOMING_DAYS,
            },
            Self::NoDate => DueFilter::NoDate,
        }
    }
}

impl std::fmt::Display for DueChoice {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Any => "Any due date",
            Self::Overdue => "Overdue",
            Self::Today => "Due today",
            Self::Upcoming => "Next 7 days",
            Self::NoDate => "No due date",
        })
    }
}

/// A project choice in dropdowns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectChoice {
    /// No restriction (filters) or no project (editor).
    Any,
    /// Tasks without a project.
    NoProject,
    /// One project.
    Project(Uuid, String),
}

impl ProjectChoice {
    /// The project id, if one is selected.
    #[must_use]
    pub fn id(&self) -> Option<Uuid> {
        match self {
            Self::Project(id, _) => Some(*id),
            _ => None,
        }
    }
}

impl std::fmt::Display for ProjectChoice {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Any => formatter.write_str("Any project"),
            Self::NoProject => formatter.write_str("No project"),
            Self::Project(_, name) => formatter.write_str(name),
        }
    }
}

/// Filter and sort state of task lists.
#[derive(Debug, Clone, PartialEq)]
pub struct Filters {
    /// Text matched against title and description.
    pub search: String,
    /// Status restriction.
    pub status: StatusChoice,
    /// Priority restriction.
    pub priority: PriorityChoice,
    /// Project restriction (only outside project views).
    pub project: ProjectChoice,
    /// Tasks must carry all of these tags.
    pub tags: Vec<Uuid>,
    /// Due date restriction (only outside Today and Upcoming).
    pub due: DueChoice,
    /// Sort key.
    pub sort: TaskSort,
    /// Sort direction.
    pub order: SortOrder,
}

impl Filters {
    fn for_view(view: View, show_completed: bool) -> Self {
        let (sort, order) = view.default_sort();
        Self {
            search: String::new(),
            status: match view {
                View::Completed => StatusChoice::Only(TaskStatus::Completed),
                _ if show_completed => StatusChoice::All,
                _ => StatusChoice::Open,
            },
            priority: PriorityChoice::Any,
            project: ProjectChoice::Any,
            tags: Vec::new(),
            due: DueChoice::Any,
            sort,
            order,
        }
    }

    /// Number of active filters beyond the view's defaults, for the badge.
    #[must_use]
    pub fn active_count(&self, view: View, show_completed: bool) -> usize {
        let defaults = Self::for_view(view, show_completed);
        usize::from(self.status != defaults.status)
            + usize::from(self.priority != PriorityChoice::Any)
            + usize::from(self.project != ProjectChoice::Any)
            + self.tags.len()
            + usize::from(self.due != DueChoice::Any)
    }

    /// Builds the database query for `view`.
    #[must_use]
    pub fn query(&self, view: View, today: chrono::NaiveDate) -> TaskQuery {
        let mut query = TaskQuery {
            search: Some(self.search.clone()).filter(|text| !text.trim().is_empty()),
            status: self.status.filter(),
            priority: match self.priority {
                PriorityChoice::Any => None,
                PriorityChoice::Only(priority) => Some(priority),
            },
            project: match &self.project {
                ProjectChoice::Any => ProjectFilter::Any,
                ProjectChoice::NoProject => ProjectFilter::NoProject,
                ProjectChoice::Project(id, _) => ProjectFilter::Project(*id),
            },
            tag_ids: self.tags.clone(),
            due: self.due.filter(),
            sort: self.sort,
            order: self.order,
        };
        match view {
            View::Inbox => query.project = ProjectFilter::NoProject,
            View::Today => {
                query.due = DueFilter::Range {
                    from: None,
                    to: Some(today),
                };
            }
            View::Upcoming => {
                query.due = DueFilter::Upcoming {
                    days: DueFilter::UPCOMING_DAYS,
                };
            }
            View::Project(id) => query.project = ProjectFilter::Project(id),
            View::Tag(id) if !query.tag_ids.contains(&id) => query.tag_ids.push(id),
            _ => {}
        }
        query
    }
}

/// A subtask as edited in the task editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtaskDraft {
    /// Stored id; `None` for subtasks added in this editing session.
    pub id: Option<Uuid>,
    /// Title.
    pub title: String,
    /// Whether it is done.
    pub completed: bool,
}

/// The task editor. Changes are kept here until saved.
#[derive(Debug)]
pub struct Editor {
    /// The task being edited, `None` for a new task.
    pub task_id: Option<Uuid>,
    /// Title.
    pub title: String,
    /// Multi-line description.
    pub description: text_editor::Content,
    /// Typed due date.
    pub due_date: String,
    /// Typed due time.
    pub due_time: String,
    /// Priority.
    pub priority: Priority,
    /// Status.
    pub status: TaskStatus,
    /// Project.
    pub project_id: Option<Uuid>,
    /// Selected tags.
    pub tag_ids: Vec<Uuid>,
    /// Subtasks in display order.
    pub subtasks: Vec<SubtaskDraft>,
    /// Text of the "add subtask" field.
    pub new_subtask: String,
    /// Text of the "new tag" field.
    pub new_tag: String,
    /// Creation time of a stored task.
    pub created_at: Option<DateTime<Utc>>,
    /// Last change of a stored task.
    pub updated_at: Option<DateTime<Utc>>,
    /// Validation problem shown above the buttons.
    pub error: Option<String>,
    /// Whether anything changed since opening.
    pub modified: bool,
}

impl Editor {
    fn new(
        priority: Priority,
        project_id: Option<Uuid>,
        tag_ids: Vec<Uuid>,
        due: Option<chrono::NaiveDate>,
    ) -> Self {
        Self {
            task_id: None,
            title: String::new(),
            description: text_editor::Content::new(),
            due_date: due.map(|date| date.to_string()).unwrap_or_default(),
            due_time: String::new(),
            priority,
            status: TaskStatus::Todo,
            project_id,
            tag_ids,
            subtasks: Vec::new(),
            new_subtask: String::new(),
            new_tag: String::new(),
            created_at: None,
            updated_at: None,
            error: None,
            modified: false,
        }
    }

    fn for_task(task: &TaskItem) -> Self {
        Self {
            task_id: Some(task.id),
            title: task.title.clone(),
            description: text_editor::Content::with_text(&task.description),
            due_date: task
                .due_date
                .map(|date| date.to_string())
                .unwrap_or_default(),
            due_time: task
                .due_time
                .map(|time| time.format("%H:%M").to_string())
                .unwrap_or_default(),
            priority: task.priority,
            status: task.status,
            project_id: task.project_id,
            tag_ids: task.tags.iter().map(|tag| tag.id).collect(),
            subtasks: task
                .subtasks
                .iter()
                .map(|subtask| SubtaskDraft {
                    id: Some(subtask.id),
                    title: subtask.title.clone(),
                    completed: subtask.completed,
                })
                .collect(),
            new_subtask: String::new(),
            new_tag: String::new(),
            created_at: Some(task.created_at),
            updated_at: Some(task.updated_at),
            error: None,
            modified: false,
        }
    }

    /// Validates the typed values and builds a draft.
    ///
    /// # Errors
    ///
    /// Returns a message for the first invalid field.
    pub fn draft(&self, today: chrono::NaiveDate) -> Result<TaskDraft, String> {
        let title = self.title.trim();
        if title.is_empty() {
            return Err("Enter a title".into());
        }
        let due_date = format::parse_date(&self.due_date, today)
            .map_err(|error| format!("Due date: {error}"))?;
        let due_time =
            format::parse_time(&self.due_time).map_err(|error| format!("Due time: {error}"))?;
        if due_time.is_some() && due_date.is_none() {
            return Err("Set a due date before a due time".into());
        }
        let description = self.description.text();
        Ok(TaskDraft {
            title: title.to_owned(),
            description: description.trim_end().to_owned(),
            due_date,
            due_time,
            priority: self.priority,
            status: self.status,
            project_id: self.project_id,
            tag_ids: self.tag_ids.clone(),
        })
    }
}

/// Messages of the task editor.
#[derive(Debug, Clone)]
pub enum EditorMessage {
    /// Title typed.
    Title(String),
    /// Description edited.
    Description(text_editor::Action),
    /// Due date typed.
    DueDate(String),
    /// Due time typed.
    DueTime(String),
    /// Due date set to today plus the given days, or cleared.
    QuickDue(Option<u64>),
    /// Priority chosen.
    Priority(Priority),
    /// Status chosen.
    Status(TaskStatus),
    /// Project chosen.
    Project(ProjectChoice),
    /// Tag toggled.
    ToggleTag(Uuid),
    /// New tag name typed.
    NewTag(String),
    /// Create the typed tag and select it.
    CreateTag,
    /// New subtask title typed.
    NewSubtask(String),
    /// Add the typed subtask.
    AddSubtask,
    /// Subtask renamed.
    SubtaskTitle(usize, String),
    /// Subtask toggled.
    ToggleSubtask(usize),
    /// Subtask removed.
    RemoveSubtask(usize),
    /// Save and close.
    Save,
    /// Close without saving.
    Cancel,
    /// Delete the task.
    Delete,
}

/// The project create/edit form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectForm {
    /// Project being edited, `None` when creating.
    pub id: Option<Uuid>,
    /// Name.
    pub name: String,
    /// Description.
    pub description: String,
    /// Colour as `#RRGGBB`.
    pub color: String,
    /// Validation problem.
    pub error: Option<String>,
}

/// The tag create/edit form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagForm {
    /// Tag being edited, `None` when creating.
    pub id: Option<Uuid>,
    /// Name.
    pub name: String,
    /// Colour as `#RRGGBB`.
    pub color: String,
    /// Validation problem.
    pub error: Option<String>,
}

/// Messages of the project and tag forms.
#[derive(Debug, Clone)]
pub enum FormMessage {
    /// Name typed.
    Name(String),
    /// Description typed (projects only).
    Description(String),
    /// Colour chosen.
    Color(String),
    /// Save.
    Save,
    /// Close without saving.
    Cancel,
}

/// An action waiting for confirmation.
#[derive(Debug, Clone, PartialEq)]
pub enum Confirm {
    /// Delete a task.
    DeleteTask(Uuid, String),
    /// Delete a project; its tasks move to the inbox.
    DeleteProject(Uuid, String, u32),
    /// Delete a tag.
    DeleteTag(Uuid, String),
    /// Close the editor and lose changes.
    DiscardEditor,
    /// Replace all local data with an imported file.
    ImportReplace(Box<ExportBundle>),
    /// Sign out of the sync account.
    SignOut,
}

/// A transient notification.
#[derive(Debug, Clone, PartialEq)]
pub struct Toast {
    /// Identifier used for dismissal.
    pub id: u64,
    /// Severity.
    pub kind: NotificationKind,
    /// Short title.
    pub title: String,
    /// Details.
    pub message: String,
    /// When it appeared.
    pub shown_at: Instant,
}

/// Whether the account form signs in or registers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AccountMode {
    /// Sign in to an existing account.
    #[default]
    SignIn,
    /// Create an account.
    Register,
}

/// The sign-in form.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccountForm {
    /// Sign in or register.
    pub mode: AccountMode,
    /// Email address.
    pub email: String,
    /// Password; cleared after every attempt.
    pub password: String,
    /// Display name for registration.
    pub display_name: String,
    /// A request is running.
    pub busy: bool,
    /// Last failure.
    pub error: Option<String>,
}

/// Synchronization state.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SyncState {
    /// Not running.
    #[default]
    Idle,
    /// A run is in progress.
    Running,
    /// The last run failed.
    Failed(String),
}

/// Snapshot of the rows the current screen shows.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    /// All projects by name.
    pub projects: Vec<Project>,
    /// All tags by name.
    pub tags: Vec<Tag>,
    /// Task counts per project.
    pub progress: HashMap<Uuid, ProjectProgress>,
    /// Task counts per tag.
    pub tag_usage: HashMap<Uuid, u32>,
    /// Open tasks per project, plus inbox under `None`, for sidebar badges.
    pub stats: TaskStats,
    /// Tasks of the current list view.
    pub tasks: Vec<TaskItem>,
    /// Dashboard: overdue tasks.
    pub overdue: Vec<TaskItem>,
    /// Dashboard: due today.
    pub due_today: Vec<TaskItem>,
    /// Dashboard: due in the next week.
    pub upcoming: Vec<TaskItem>,
    /// Dashboard: recently changed tasks.
    pub recent: Vec<TaskItem>,
    /// Dashboard: recently completed tasks.
    pub completed: Vec<TaskItem>,
    /// Open tasks without a project.
    pub inbox_count: usize,
    /// Changes not yet synchronized.
    pub pending_changes: usize,
    /// Time of the last successful synchronization.
    pub last_sync: Option<DateTime<Utc>>,
}

/// All application messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Show a screen.
    Navigate(View),
    /// Window size changed.
    Resized(iced::Size),
    /// Operating system switched light/dark mode.
    SystemTheme(bool),
    /// Key pressed; the flag tells whether a widget consumed it.
    Key(Key, Modifiers, bool),
    /// Periodic tick while notifications are visible.
    Tick,
    /// Search text typed.
    SearchChanged(String),
    /// Search cleared.
    ClearSearch,
    /// Filter bar shown or hidden.
    ToggleFilters,
    /// Status filter chosen.
    StatusFilter(StatusChoice),
    /// Priority filter chosen.
    PriorityFilter(PriorityChoice),
    /// Project filter chosen.
    ProjectFilter(ProjectChoice),
    /// Due date filter chosen.
    DueFilter(DueChoice),
    /// Tag filter toggled.
    ToggleTagFilter(Uuid),
    /// Sort key chosen.
    Sort(TaskSort),
    /// Sort direction flipped.
    ToggleOrder,
    /// Filters reset to the view defaults.
    ResetFilters,
    /// Quick add text typed.
    QuickAddChanged(String),
    /// Quick add submitted.
    QuickAddSubmit,
    /// Complete or reopen a task.
    ToggleComplete(Uuid),
    /// Open a task in the editor.
    OpenTask(Uuid),
    /// Open the editor for a new task.
    NewTask,
    /// Delete a task (asks first when configured).
    DeleteTask(Uuid),
    /// Editor interaction.
    Editor(EditorMessage),
    /// Open the form for a new project.
    NewProject,
    /// Edit a project.
    EditProject(Uuid),
    /// Delete a project (asks first when configured).
    DeleteProject(Uuid),
    /// Project form interaction.
    ProjectForm(FormMessage),
    /// Open the form for a new tag.
    NewTag,
    /// Edit a tag.
    EditTag(Uuid),
    /// Delete a tag (asks first when configured).
    DeleteTag(Uuid),
    /// Tag form interaction.
    TagForm(FormMessage),
    /// Confirm the pending action.
    ConfirmAccept,
    /// Cancel the pending action.
    ConfirmCancel,
    /// Dismiss a notification.
    DismissToast(u64),
    /// Show or hide the shortcut reference.
    ToggleShortcuts,
    /// Theme chosen.
    ThemeChanged(ThemeChoice),
    /// Compact density toggled.
    CompactToggled(bool),
    /// High contrast toggled.
    HighContrastToggled(bool),
    /// Default priority chosen.
    DefaultPriority(Priority),
    /// Start view chosen.
    DefaultView(StartView),
    /// Delete confirmation toggled.
    ConfirmDeleteToggled(bool),
    /// Completed tasks in lists toggled.
    ShowCompletedToggled(bool),
    /// Automatic synchronization toggled.
    AutoSyncToggled(bool),
    /// Server address typed.
    ServerUrlChanged(String),
    /// Account form mode chosen.
    AccountMode(AccountMode),
    /// Account email typed.
    AccountEmail(String),
    /// Account password typed.
    AccountPassword(String),
    /// Account display name typed.
    AccountName(String),
    /// Submit the account form.
    SubmitAccount,
    /// Sign-in or registration finished.
    AuthFinished(Result<Session, SyncError>),
    /// Sign out (asks first).
    SignOut,
    /// Server-side sign-out finished.
    SignedOut(Result<(), SyncError>),
    /// Synchronize now, reporting the result.
    SyncNow,
    /// Periodic background synchronization.
    AutoSync,
    /// Synchronization finished; carries renewed credentials.
    SyncFinished(Result<SyncReport, SyncError>, Option<Session>, bool),
    /// Choose a file to export to.
    Export,
    /// Export destination chosen.
    ExportTo(Option<PathBuf>),
    /// Choose a file to import.
    Import(ImportMode),
    /// Import file chosen.
    ImportFrom(ImportMode, Option<PathBuf>),
    /// Try to open the database again after a failure.
    RetryOpen,
    /// Open the project website or repository.
    OpenLink(&'static str),
}

/// The application.
pub struct App {
    pub(crate) paths: AppPaths,
    settings_store: SettingsStore,
    pub(crate) settings: Settings,
    pub(crate) theme: Theme,
    system_dark: bool,
    pub(crate) database: Option<Database>,
    pub(crate) database_error: Option<String>,
    pub(crate) view: View,
    pub(crate) filters: Filters,
    pub(crate) show_filters: bool,
    pub(crate) quick_add: String,
    pub(crate) editor: Option<Editor>,
    pub(crate) project_form: Option<ProjectForm>,
    pub(crate) tag_form: Option<TagForm>,
    pub(crate) confirm: Option<Confirm>,
    pub(crate) show_shortcuts: bool,
    pub(crate) toasts: Vec<Toast>,
    next_toast: u64,
    pub(crate) session: Option<Session>,
    pub(crate) account: AccountForm,
    pub(crate) sync_state: SyncState,
    pub(crate) width: f32,
    pub(crate) data: Snapshot,
}

/// Creates the application and its startup tasks.
pub fn boot() -> (App, Task<Message>) {
    let app = App::new(AppPaths::resolve());
    let mut tasks = vec![
        softfern_core::ui::theme::system_theme().map(|mode| Message::SystemTheme(mode.is_dark())),
    ];
    if app.session.is_some() && app.settings.sync.auto_sync {
        tasks.push(Task::done(Message::AutoSync));
    }
    (app, Task::batch(tasks))
}

impl App {
    /// Opens the settings, database, and session stored under `paths`.
    #[must_use]
    pub fn new(paths: AppPaths) -> Self {
        let settings_store = SettingsStore::new(&paths.config_file);
        let settings = settings_store.load();
        let (database, database_error) = match Database::open(&paths.database_file) {
            Ok(database) => (Some(database), None),
            Err(error) => {
                tracing::error!(%error, "could not open the task database");
                (None, Some(error.to_string()))
            }
        };
        let session = Session::load(&paths.session_file);
        let view = View::from(settings.tasks.default_view);
        let mut app = Self {
            theme: crate::theme::build(&settings.appearance, false),
            filters: Filters::for_view(view, settings.tasks.show_completed),
            account: AccountForm::default(),
            paths,
            settings_store,
            settings,
            system_dark: false,
            database,
            database_error,
            view,
            show_filters: false,
            quick_add: String::new(),
            editor: None,
            project_form: None,
            tag_form: None,
            confirm: None,
            show_shortcuts: false,
            toasts: Vec::new(),
            next_toast: 0,
            session,
            sync_state: SyncState::Idle,
            width: 1160.0,
            data: Snapshot::default(),
        };
        app.reload();
        app
    }

    /// The window title.
    #[must_use]
    pub fn title(&self) -> String {
        format!("{} - {}", self.view_title(), crate::APP_NAME)
    }

    /// The heading of the current view.
    #[must_use]
    pub fn view_title(&self) -> String {
        match self.view {
            View::Dashboard => "Dashboard".into(),
            View::Inbox => "Inbox".into(),
            View::Today => "Today".into(),
            View::Upcoming => "Upcoming".into(),
            View::AllTasks => "All tasks".into(),
            View::Projects => "Projects".into(),
            View::Project(id) => self
                .project(id)
                .map_or_else(|| "Project".into(), |project| project.name.clone()),
            View::Completed => "Completed".into(),
            View::Tags => "Tags".into(),
            View::Tag(id) => self
                .tag(id)
                .map_or_else(|| "Tag".into(), |tag| format!("#{}", tag.name)),
            View::Settings => "Settings".into(),
            View::About => "About".into(),
        }
    }

    /// The Iced theme for built-in widgets.
    #[must_use]
    pub fn iced_theme(&self) -> iced::Theme {
        self.theme.iced_theme()
    }

    /// Looks up a project in the snapshot.
    #[must_use]
    pub fn project(&self, id: Uuid) -> Option<&Project> {
        self.data.projects.iter().find(|project| project.id == id)
    }

    /// Looks up a tag in the snapshot.
    #[must_use]
    pub fn tag(&self, id: Uuid) -> Option<&Tag> {
        self.data.tags.iter().find(|tag| tag.id == id)
    }

    /// Whether the window is narrow enough to collapse the sidebar.
    #[must_use]
    pub fn is_compact(&self) -> bool {
        self.width < COMPACT_WIDTH
    }

    /// Whether the editor is shown beside the list.
    #[must_use]
    pub fn editor_docked(&self) -> bool {
        self.width >= SPLIT_WIDTH && self.view.is_task_list()
    }

    /// Visible notifications, newest last.
    #[must_use]
    pub fn toasts(&self) -> &[Toast] {
        &self.toasts
    }

    /// Project choices for filters (`with_any`) or the editor.
    #[must_use]
    pub fn project_choices(&self, with_any: bool) -> Vec<ProjectChoice> {
        let mut choices = Vec::with_capacity(self.data.projects.len() + 2);
        if with_any {
            choices.push(ProjectChoice::Any);
        }
        choices.push(ProjectChoice::NoProject);
        choices.extend(
            self.data
                .projects
                .iter()
                .map(|project| ProjectChoice::Project(project.id, project.name.clone())),
        );
        choices
    }

    fn rebuild_theme(&mut self) {
        self.theme = crate::theme::build(&self.settings.appearance, self.system_dark);
    }

    fn save_settings(&mut self) {
        if let Err(error) = self.settings_store.save(&self.settings) {
            tracing::warn!(%error, "settings could not be saved");
            self.toast(
                NotificationKind::Danger,
                "Settings not saved",
                error.to_string(),
            );
        }
    }

    fn toast(
        &mut self,
        kind: NotificationKind,
        title: impl Into<String>,
        message: impl Into<String>,
    ) {
        self.next_toast += 1;
        self.toasts.push(Toast {
            id: self.next_toast,
            kind,
            title: title.into(),
            message: message.into(),
            shown_at: Instant::now(),
        });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }

    fn report(&mut self, title: &str, error: &DbError) {
        tracing::warn!(%error, "{title}");
        self.toast(NotificationKind::Danger, title, error.to_string());
    }

    /// Re-reads everything the current screen shows.
    pub fn reload(&mut self) {
        let Some(database) = self.database.as_ref() else {
            return;
        };
        let today = format::today();
        match load_snapshot(database, self.view, &self.filters, today) {
            Ok(snapshot) => self.data = snapshot,
            Err(error) => self.report("Could not load tasks", &error),
        }
        if let View::Project(id) = self.view
            && self.project(id).is_none()
        {
            self.view = View::Projects;
        }
        if let View::Tag(id) = self.view
            && self.tag(id).is_none()
        {
            self.view = View::Tags;
        }
    }

    fn navigate(&mut self, view: View) {
        if self.view != view {
            self.view = view;
            self.filters = Filters::for_view(view, self.settings.tasks.show_completed);
            if !view.is_task_list() {
                self.show_filters = false;
            }
            if self.editor.as_ref().is_some_and(|editor| !editor.modified) {
                self.editor = None;
            }
        }
        self.reload();
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Navigate(view) => self.navigate(view),
            Message::Resized(size) => self.width = size.width,
            Message::SystemTheme(dark) => {
                self.system_dark = dark;
                self.rebuild_theme();
            }
            Message::Key(key, modifiers, captured) => {
                if let Some(shortcut) = shortcuts::resolve(&key, modifiers, captured) {
                    return self.shortcut(shortcut);
                }
            }
            Message::Tick => {
                let now = Instant::now();
                self.toasts.retain(|toast| {
                    let lifetime = if toast.kind == NotificationKind::Danger {
                        Duration::from_secs(8)
                    } else {
                        Duration::from_secs(4)
                    };
                    now.duration_since(toast.shown_at) < lifetime
                });
            }
            Message::SearchChanged(text) => {
                self.filters.search = text;
                if !self.view.is_task_list() {
                    self.view = View::AllTasks;
                }
                self.reload();
            }
            Message::ClearSearch => {
                self.filters.search.clear();
                self.reload();
            }
            Message::ToggleFilters => self.show_filters = !self.show_filters,
            Message::StatusFilter(choice) => {
                self.filters.status = choice;
                self.reload();
            }
            Message::PriorityFilter(choice) => {
                self.filters.priority = choice;
                self.reload();
            }
            Message::ProjectFilter(choice) => {
                self.filters.project = choice;
                self.reload();
            }
            Message::DueFilter(choice) => {
                self.filters.due = choice;
                self.reload();
            }
            Message::ToggleTagFilter(id) => {
                if let Some(position) = self.filters.tags.iter().position(|tag| *tag == id) {
                    self.filters.tags.remove(position);
                } else {
                    self.filters.tags.push(id);
                }
                self.reload();
            }
            Message::Sort(sort) => {
                self.filters.sort = sort;
                self.filters.order = sort.natural_order();
                self.reload();
            }
            Message::ToggleOrder => {
                self.filters.order = match self.filters.order {
                    SortOrder::Asc => SortOrder::Desc,
                    SortOrder::Desc => SortOrder::Asc,
                };
                self.reload();
            }
            Message::ResetFilters => {
                let search = std::mem::take(&mut self.filters.search);
                self.filters = Filters::for_view(self.view, self.settings.tasks.show_completed);
                self.filters.search = search;
                self.reload();
            }
            Message::QuickAddChanged(text) => self.quick_add = text,
            Message::QuickAddSubmit => self.quick_add(),
            Message::ToggleComplete(id) => self.toggle_complete(id),
            Message::OpenTask(id) => return self.open_task(id),
            Message::NewTask => return self.new_task(),
            Message::DeleteTask(id) => return self.request_delete_task(id),
            Message::Editor(message) => return self.update_editor(message),
            Message::NewProject => {
                self.project_form = Some(ProjectForm {
                    id: None,
                    name: String::new(),
                    description: String::new(),
                    color: next_color(self.data.projects.len(), DEFAULT_PROJECT_COLOR),
                    error: None,
                });
            }
            Message::EditProject(id) => {
                if let Some(project) = self.project(id) {
                    self.project_form = Some(ProjectForm {
                        id: Some(id),
                        name: project.name.clone(),
                        description: project.description.clone(),
                        color: project.color.clone(),
                        error: None,
                    });
                }
            }
            Message::DeleteProject(id) => {
                if let Some(project) = self.project(id) {
                    let count = self
                        .data
                        .progress
                        .get(&id)
                        .map_or(0, |progress| progress.total);
                    let confirm = Confirm::DeleteProject(id, project.name.clone(), count);
                    if self.settings.tasks.confirm_delete {
                        self.confirm = Some(confirm);
                    } else {
                        return self.perform(confirm);
                    }
                }
            }
            Message::ProjectForm(message) => self.update_project_form(message),
            Message::NewTag => {
                self.tag_form = Some(TagForm {
                    id: None,
                    name: String::new(),
                    color: DEFAULT_TAG_COLOR.to_owned(),
                    error: None,
                });
            }
            Message::EditTag(id) => {
                if let Some(tag) = self.tag(id) {
                    self.tag_form = Some(TagForm {
                        id: Some(id),
                        name: tag.name.clone(),
                        color: tag.color.clone(),
                        error: None,
                    });
                }
            }
            Message::DeleteTag(id) => {
                if let Some(tag) = self.tag(id) {
                    let confirm = Confirm::DeleteTag(id, tag.name.clone());
                    if self.settings.tasks.confirm_delete {
                        self.confirm = Some(confirm);
                    } else {
                        return self.perform(confirm);
                    }
                }
            }
            Message::TagForm(message) => self.update_tag_form(message),
            Message::ConfirmAccept => {
                if let Some(confirm) = self.confirm.take() {
                    return self.perform(confirm);
                }
            }
            Message::ConfirmCancel => self.confirm = None,
            Message::DismissToast(id) => self.toasts.retain(|toast| toast.id != id),
            Message::ToggleShortcuts => self.show_shortcuts = !self.show_shortcuts,
            Message::ThemeChanged(choice) => {
                self.settings.appearance.theme = choice;
                self.rebuild_theme();
                self.save_settings();
            }
            Message::CompactToggled(value) => {
                self.settings.appearance.compact = value;
                self.rebuild_theme();
                self.save_settings();
            }
            Message::HighContrastToggled(value) => {
                self.settings.appearance.high_contrast = value;
                self.rebuild_theme();
                self.save_settings();
            }
            Message::DefaultPriority(priority) => {
                self.settings.tasks.default_priority = priority;
                self.save_settings();
            }
            Message::DefaultView(view) => {
                self.settings.tasks.default_view = view;
                self.save_settings();
            }
            Message::ConfirmDeleteToggled(value) => {
                self.settings.tasks.confirm_delete = value;
                self.save_settings();
            }
            Message::ShowCompletedToggled(value) => {
                self.settings.tasks.show_completed = value;
                self.save_settings();
            }
            Message::AutoSyncToggled(value) => {
                self.settings.sync.auto_sync = value;
                self.save_settings();
            }
            Message::ServerUrlChanged(url) => {
                self.settings.sync.server_url = url;
                self.save_settings();
            }
            Message::AccountMode(mode) => {
                self.account.mode = mode;
                self.account.error = None;
            }
            Message::AccountEmail(email) => self.account.email = email,
            Message::AccountPassword(password) => self.account.password = password,
            Message::AccountName(name) => self.account.display_name = name,
            Message::SubmitAccount => return self.submit_account(),
            Message::AuthFinished(result) => return self.auth_finished(result),
            Message::SignOut => self.confirm = Some(Confirm::SignOut),
            Message::SignedOut(result) => {
                if let Err(error) = result {
                    tracing::warn!(%error, "server sign-out failed");
                }
            }
            Message::SyncNow => return self.start_sync(false),
            Message::AutoSync => return self.start_sync(true),
            Message::SyncFinished(result, session, silent) => {
                self.sync_finished(result, session, silent);
            }
            Message::Export => {
                let name = format!("softfern-tasks-{}.json", format::today());
                return Task::perform(
                    async move {
                        rfd::AsyncFileDialog::new()
                            .set_title("Export tasks")
                            .add_filter("JSON", &["json"])
                            .set_file_name(name)
                            .save_file()
                            .await
                            .map(|handle| handle.path().to_path_buf())
                    },
                    Message::ExportTo,
                );
            }
            Message::ExportTo(Some(path)) => self.export_to(&path),
            Message::Import(mode) => {
                return Task::perform(
                    async move {
                        rfd::AsyncFileDialog::new()
                            .set_title("Import tasks")
                            .add_filter("JSON", &["json"])
                            .pick_file()
                            .await
                            .map(|handle| handle.path().to_path_buf())
                    },
                    move |path| Message::ImportFrom(mode, path),
                );
            }
            Message::ImportFrom(mode, Some(path)) => self.import_from(mode, &path),
            Message::ExportTo(None) | Message::ImportFrom(_, None) => {}
            Message::RetryOpen => match Database::open(&self.paths.database_file) {
                Ok(database) => {
                    self.database = Some(database);
                    self.database_error = None;
                    self.reload();
                }
                Err(error) => self.database_error = Some(error.to_string()),
            },
            Message::OpenLink(url) => {
                if let Err(error) = open_link(url) {
                    self.toast(
                        NotificationKind::Warning,
                        "Could not open the link",
                        format!("{url} ({error})"),
                    );
                }
            }
        }
        Task::none()
    }

    fn shortcut(&mut self, shortcut: Shortcut) -> Task<Message> {
        let dialog_open = self.confirm.is_some()
            || self.project_form.is_some()
            || self.tag_form.is_some()
            || self.show_shortcuts;
        match shortcut {
            Shortcut::Close => {
                if self.confirm.is_some() {
                    self.confirm = None;
                } else if self.project_form.is_some() {
                    self.project_form = None;
                } else if self.tag_form.is_some() {
                    self.tag_form = None;
                } else if self.show_shortcuts {
                    self.show_shortcuts = false;
                } else if self.editor.is_some() {
                    return self.update_editor(EditorMessage::Cancel);
                } else if !self.toasts.is_empty() {
                    self.toasts.clear();
                } else if !self.filters.search.is_empty() {
                    self.filters.search.clear();
                    self.reload();
                }
            }
            Shortcut::Save => {
                if self.confirm.is_some() {
                    return self.update(Message::ConfirmAccept);
                } else if self.project_form.is_some() {
                    self.update_project_form(FormMessage::Save);
                } else if self.tag_form.is_some() {
                    self.update_tag_form(FormMessage::Save);
                } else if self.editor.is_some() {
                    return self.update_editor(EditorMessage::Save);
                }
            }
            _ if dialog_open => {}
            Shortcut::NewTask => return self.new_task(),
            Shortcut::NewProject => return self.update(Message::NewProject),
            Shortcut::FocusSearch => {
                return Task::batch([
                    iced::widget::operation::focus(SEARCH_ID),
                    iced::widget::operation::select_all(SEARCH_ID),
                ]);
            }
            Shortcut::FocusQuickAdd => {
                if !(self.view.is_task_list() || self.view == View::Dashboard) {
                    self.navigate(View::Inbox);
                }
                return iced::widget::operation::focus(QUICK_ADD_ID);
            }
            Shortcut::Sync => return self.start_sync(false),
            Shortcut::ToggleFilters => {
                if self.view.is_task_list() {
                    self.show_filters = !self.show_filters;
                }
            }
            Shortcut::Navigate(index) => {
                if let Some(view) = View::NAVIGATION.get(index) {
                    self.navigate(*view);
                }
            }
            Shortcut::Settings => self.navigate(View::Settings),
            Shortcut::Help => self.show_shortcuts = true,
        }
        Task::none()
    }

    fn quick_add(&mut self) {
        let title = self.quick_add.trim().to_owned();
        if title.is_empty() {
            return;
        }
        let today = format::today();
        let mut draft = TaskDraft::titled(title);
        draft.priority = self.settings.tasks.default_priority;
        match self.view {
            View::Project(id) => draft.project_id = Some(id),
            View::Tag(id) => draft.tag_ids = vec![id],
            View::Today => draft.due_date = Some(today),
            _ => {}
        }
        let Some(database) = self.database.as_mut() else {
            return;
        };
        match database.create_task(&draft) {
            Ok(task) => {
                self.quick_add.clear();
                self.reload();
                let hidden = self.view.is_task_list()
                    && !self.data.tasks.iter().any(|item| item.id == task.id);
                if hidden {
                    self.toast(
                        NotificationKind::Success,
                        "Task added",
                        format!("\"{}\" is hidden by the current filters", task.title),
                    );
                }
            }
            Err(error) => self.report("Could not add the task", &error),
        }
    }

    fn toggle_complete(&mut self, id: Uuid) {
        let Some(database) = self.database.as_mut() else {
            return;
        };
        let result = database.get_task(id).and_then(|task| {
            if task.status == TaskStatus::Completed {
                database.uncomplete_task(id)
            } else {
                database.complete_task(id)
            }
        });
        match result {
            Ok(task) => {
                if let Some(editor) = self.editor.as_mut()
                    && editor.task_id == Some(id)
                {
                    editor.status = task.status;
                    editor.updated_at = Some(task.updated_at);
                }
                self.reload();
            }
            Err(error) => self.report("Could not update the task", &error),
        }
    }

    fn open_task(&mut self, id: Uuid) -> Task<Message> {
        if self
            .editor
            .as_ref()
            .is_some_and(|editor| editor.modified && editor.task_id != Some(id))
        {
            self.toast(
                NotificationKind::Info,
                "Unsaved changes",
                "Save or cancel the open task first",
            );
            return Task::none();
        }
        let Some(database) = self.database.as_ref() else {
            return Task::none();
        };
        match database.get_task(id) {
            Ok(task) => {
                self.editor = Some(Editor::for_task(&task));
                Task::none()
            }
            Err(error) => {
                self.report("Could not open the task", &error);
                Task::none()
            }
        }
    }

    fn new_task(&mut self) -> Task<Message> {
        if self.editor.as_ref().is_some_and(|editor| editor.modified) {
            return iced::widget::operation::focus(EDITOR_TITLE_ID);
        }
        let today = format::today();
        let (project, tags, due) = match self.view {
            View::Project(id) => (Some(id), Vec::new(), None),
            View::Tag(id) => (None, vec![id], None),
            View::Today => (None, Vec::new(), Some(today)),
            _ => (None, Vec::new(), None),
        };
        self.editor = Some(Editor::new(
            self.settings.tasks.default_priority,
            project,
            tags,
            due,
        ));
        iced::widget::operation::focus(EDITOR_TITLE_ID)
    }

    fn request_delete_task(&mut self, id: Uuid) -> Task<Message> {
        let title = self
            .data
            .tasks
            .iter()
            .chain(&self.data.recent)
            .find(|task| task.id == id)
            .map(|task| task.title.clone())
            .or_else(|| {
                self.database
                    .as_ref()
                    .and_then(|database| database.get_task(id).ok())
                    .map(|task| task.title)
            })
            .unwrap_or_default();
        let confirm = Confirm::DeleteTask(id, title);
        if self.settings.tasks.confirm_delete {
            self.confirm = Some(confirm);
            Task::none()
        } else {
            self.perform(confirm)
        }
    }

    fn perform(&mut self, confirm: Confirm) -> Task<Message> {
        match confirm {
            Confirm::DeleteTask(id, title) => {
                let Some(database) = self.database.as_mut() else {
                    return Task::none();
                };
                match database.delete_task(id) {
                    Ok(()) => {
                        if self
                            .editor
                            .as_ref()
                            .is_some_and(|editor| editor.task_id == Some(id))
                        {
                            self.editor = None;
                        }
                        self.reload();
                        self.toast(NotificationKind::Success, "Task deleted", title);
                    }
                    Err(error) => self.report("Could not delete the task", &error),
                }
            }
            Confirm::DeleteProject(id, name, _) => {
                let Some(database) = self.database.as_mut() else {
                    return Task::none();
                };
                match database.delete_project(id) {
                    Ok(()) => {
                        if self.view == View::Project(id) {
                            self.view = View::Projects;
                        }
                        self.reload();
                        self.toast(NotificationKind::Success, "Project deleted", name);
                    }
                    Err(error) => self.report("Could not delete the project", &error),
                }
            }
            Confirm::DeleteTag(id, name) => {
                let Some(database) = self.database.as_mut() else {
                    return Task::none();
                };
                match database.delete_tag(id) {
                    Ok(()) => {
                        if self.view == View::Tag(id) {
                            self.view = View::Tags;
                        }
                        self.filters.tags.retain(|tag| *tag != id);
                        if let Some(editor) = self.editor.as_mut() {
                            editor.tag_ids.retain(|tag| *tag != id);
                        }
                        self.reload();
                        self.toast(NotificationKind::Success, "Tag deleted", format!("#{name}"));
                    }
                    Err(error) => self.report("Could not delete the tag", &error),
                }
            }
            Confirm::DiscardEditor => self.editor = None,
            Confirm::ImportReplace(bundle) => self.import_bundle(&bundle, ImportMode::Replace),
            Confirm::SignOut => {
                self.account.error = None;
                if let Err(error) = Session::clear(&self.paths.session_file) {
                    tracing::warn!(%error, "could not remove the stored session");
                }
                self.sync_state = SyncState::Idle;
                if let Some(session) = self.session.take() {
                    self.toast(
                        NotificationKind::Info,
                        "Signed out",
                        "Your tasks stay on this computer",
                    );
                    return Task::perform(
                        async move {
                            let mut client = ApiClient::with_session(session)?;
                            client.logout().await
                        },
                        Message::SignedOut,
                    );
                }
            }
        }
        Task::none()
    }

    fn update_editor(&mut self, message: EditorMessage) -> Task<Message> {
        let today = format::today();
        let Some(editor) = self.editor.as_mut() else {
            return Task::none();
        };
        let changes = !matches!(
            message,
            EditorMessage::Save | EditorMessage::Cancel | EditorMessage::Delete
        );
        if changes {
            editor.error = None;
        }
        match message {
            EditorMessage::Title(title) => editor.title = title,
            EditorMessage::Description(action) => {
                let edits = action.is_edit();
                editor.description.perform(action);
                if !edits {
                    return Task::none();
                }
            }
            EditorMessage::DueDate(value) => editor.due_date = value,
            EditorMessage::DueTime(value) => editor.due_time = value,
            EditorMessage::QuickDue(days) => {
                editor.due_date = days
                    .and_then(|days| today.checked_add_days(chrono::Days::new(days)))
                    .map(|date| date.to_string())
                    .unwrap_or_default();
                if days.is_none() {
                    editor.due_time.clear();
                }
            }
            EditorMessage::Priority(priority) => editor.priority = priority,
            EditorMessage::Status(status) => editor.status = status,
            EditorMessage::Project(choice) => editor.project_id = choice.id(),
            EditorMessage::ToggleTag(id) => {
                if let Some(position) = editor.tag_ids.iter().position(|tag| *tag == id) {
                    editor.tag_ids.remove(position);
                } else if editor.tag_ids.len()
                    < softfern_tasks_shared::validation::MAX_TAGS_PER_TASK
                {
                    editor.tag_ids.push(id);
                } else {
                    editor.error = Some("A task can carry at most 20 tags".into());
                }
            }
            EditorMessage::NewTag(name) => {
                editor.new_tag = name;
                return Task::none();
            }
            EditorMessage::CreateTag => {
                let name = editor.new_tag.trim().to_owned();
                if name.is_empty() {
                    return Task::none();
                }
                let existing = self
                    .data
                    .tags
                    .iter()
                    .find(|tag| tag.name.eq_ignore_ascii_case(&name))
                    .map(|tag| tag.id);
                let id = match existing {
                    Some(id) => Some(id),
                    None => {
                        let Some(database) = self.database.as_ref() else {
                            return Task::none();
                        };
                        let draft = TagDraft {
                            name,
                            color: next_color(self.data.tags.len() + 3, DEFAULT_TAG_COLOR),
                        };
                        match database.create_tag(&draft) {
                            Ok(tag) => Some(tag.id),
                            Err(error) => {
                                if let Some(editor) = self.editor.as_mut() {
                                    editor.error = Some(error.to_string());
                                }
                                None
                            }
                        }
                    }
                };
                self.reload();
                if let (Some(id), Some(editor)) = (id, self.editor.as_mut()) {
                    editor.new_tag.clear();
                    if !editor.tag_ids.contains(&id) {
                        editor.tag_ids.push(id);
                    }
                    editor.modified = true;
                }
                return Task::none();
            }
            EditorMessage::NewSubtask(title) => {
                editor.new_subtask = title;
                return Task::none();
            }
            EditorMessage::AddSubtask => {
                let title = editor.new_subtask.trim().to_owned();
                if title.is_empty() {
                    return Task::none();
                }
                let mut errors = softfern_tasks_shared::ValidationErrors::default();
                softfern_tasks_shared::validation::check_title(
                    &mut errors,
                    "subtask",
                    &title,
                    softfern_tasks_shared::validation::MAX_TITLE_LEN,
                );
                if let Err(errors) = errors.finish() {
                    editor.error = Some(errors.to_string());
                    return Task::none();
                }
                editor.subtasks.push(SubtaskDraft {
                    id: None,
                    title,
                    completed: false,
                });
                editor.new_subtask.clear();
            }
            EditorMessage::SubtaskTitle(index, title) => {
                if let Some(subtask) = editor.subtasks.get_mut(index) {
                    subtask.title = title;
                }
            }
            EditorMessage::ToggleSubtask(index) => {
                if let Some(subtask) = editor.subtasks.get_mut(index) {
                    subtask.completed = !subtask.completed;
                }
            }
            EditorMessage::RemoveSubtask(index) => {
                if index < editor.subtasks.len() {
                    editor.subtasks.remove(index);
                }
            }
            EditorMessage::Save => return self.save_editor(),
            EditorMessage::Cancel => {
                if editor.modified {
                    self.confirm = Some(Confirm::DiscardEditor);
                } else {
                    self.editor = None;
                }
                return Task::none();
            }
            EditorMessage::Delete => {
                if let Some(id) = editor.task_id {
                    return self.request_delete_task(id);
                }
                self.editor = None;
                return Task::none();
            }
        }
        if changes && let Some(editor) = self.editor.as_mut() {
            editor.modified = true;
        }
        Task::none()
    }

    fn save_editor(&mut self) -> Task<Message> {
        let today = format::today();
        let Some(editor) = self.editor.as_mut() else {
            return Task::none();
        };
        let draft = match editor.draft(today) {
            Ok(draft) => draft,
            Err(error) => {
                editor.error = Some(error);
                return iced::widget::operation::focus(EDITOR_TITLE_ID);
            }
        };
        if editor
            .subtasks
            .iter()
            .any(|subtask| subtask.title.trim().is_empty())
        {
            editor.error = Some("Subtasks need a title".into());
            return Task::none();
        }
        let Some(database) = self.database.as_mut() else {
            return Task::none();
        };
        let task_id = editor.task_id;
        let subtasks = editor.subtasks.clone();
        let result = save_task(database, task_id, &draft, &subtasks);
        match result {
            Ok(task) => {
                let created = task_id.is_none();
                self.editor = None;
                self.reload();
                self.toast(
                    NotificationKind::Success,
                    if created {
                        "Task created"
                    } else {
                        "Task saved"
                    },
                    task.title,
                );
            }
            Err(error) => {
                if let Some(editor) = self.editor.as_mut() {
                    editor.error = Some(error.to_string());
                }
            }
        }
        Task::none()
    }

    fn update_project_form(&mut self, message: FormMessage) {
        let Some(form) = self.project_form.as_mut() else {
            return;
        };
        match message {
            FormMessage::Name(name) => form.name = name,
            FormMessage::Description(description) => form.description = description,
            FormMessage::Color(color) => form.color = color,
            FormMessage::Cancel => self.project_form = None,
            FormMessage::Save => {
                let draft = ProjectDraft {
                    name: form.name.trim().to_owned(),
                    description: form.description.trim().to_owned(),
                    color: form.color.clone(),
                };
                let id = form.id;
                let Some(database) = self.database.as_ref() else {
                    return;
                };
                let result = match id {
                    Some(id) => database.update_project(id, &draft),
                    None => database.create_project(&draft),
                };
                match result {
                    Ok(project) => {
                        self.project_form = None;
                        if id.is_none() {
                            self.navigate(View::Project(project.id));
                        } else {
                            self.reload();
                        }
                        self.toast(
                            NotificationKind::Success,
                            if id.is_none() {
                                "Project created"
                            } else {
                                "Project saved"
                            },
                            project.name,
                        );
                    }
                    Err(error) => {
                        if let Some(form) = self.project_form.as_mut() {
                            form.error = Some(error.to_string());
                        }
                    }
                }
            }
        }
    }

    fn update_tag_form(&mut self, message: FormMessage) {
        let Some(form) = self.tag_form.as_mut() else {
            return;
        };
        match message {
            FormMessage::Name(name) => form.name = name,
            FormMessage::Description(_) => {}
            FormMessage::Color(color) => form.color = color,
            FormMessage::Cancel => self.tag_form = None,
            FormMessage::Save => {
                let draft = TagDraft {
                    name: form.name.trim().to_owned(),
                    color: form.color.clone(),
                };
                let id = form.id;
                let Some(database) = self.database.as_mut() else {
                    return;
                };
                let result = match id {
                    Some(id) => database.update_tag(id, &draft),
                    None => database.create_tag(&draft),
                };
                match result {
                    Ok(tag) => {
                        self.tag_form = None;
                        self.reload();
                        self.toast(
                            NotificationKind::Success,
                            if id.is_none() {
                                "Tag created"
                            } else {
                                "Tag saved"
                            },
                            format!("#{}", tag.name),
                        );
                    }
                    Err(error) => {
                        if let Some(form) = self.tag_form.as_mut() {
                            form.error = Some(error.to_string());
                        }
                    }
                }
            }
        }
    }

    fn submit_account(&mut self) -> Task<Message> {
        if self.account.busy {
            return Task::none();
        }
        let email = self.account.email.trim().to_owned();
        let password = self.account.password.clone();
        let name = self.account.display_name.trim().to_owned();
        let mode = self.account.mode;
        if email.is_empty() || password.is_empty() {
            self.account.error = Some("Enter your email address and password".into());
            return Task::none();
        }
        let mut errors = softfern_tasks_shared::ValidationErrors::default();
        if mode == AccountMode::Register {
            softfern_tasks_shared::validation::check_password(&mut errors, "password", &password);
        }
        if let Err(errors) = errors.finish() {
            self.account.error = Some(errors.to_string());
            return Task::none();
        }
        let mut client = match ApiClient::new(&self.settings.sync.server_url) {
            Ok(client) => client,
            Err(error) => {
                self.account.error = Some(error.to_string());
                return Task::none();
            }
        };
        self.account.busy = true;
        self.account.error = None;
        Task::perform(
            async move {
                match mode {
                    AccountMode::SignIn => client.login(&email, &password).await,
                    AccountMode::Register => client.register(&email, &password, &name).await,
                }
            },
            Message::AuthFinished,
        )
    }

    fn auth_finished(&mut self, result: Result<Session, SyncError>) -> Task<Message> {
        self.account.busy = false;
        self.account.password.clear();
        match result {
            Ok(session) => {
                if let Err(error) = session.save(&self.paths.session_file) {
                    tracing::warn!(%error, "could not store the session");
                    self.toast(
                        NotificationKind::Warning,
                        "Signed in for this session only",
                        "The sign-in could not be saved on this computer",
                    );
                }
                self.settings.sync.server_url = session.server_url.clone();
                self.save_settings();
                self.toast(
                    NotificationKind::Success,
                    "Signed in",
                    format!("Synchronizing with {}", session.user.email),
                );
                self.session = Some(session);
                self.account.error = None;
                self.start_sync(false)
            }
            Err(error) => {
                self.account.error = Some(error.to_string());
                Task::none()
            }
        }
    }

    fn start_sync(&mut self, silent: bool) -> Task<Message> {
        if self.sync_state == SyncState::Running || self.database.is_none() {
            return Task::none();
        }
        let Some(session) = self.session.clone() else {
            if !silent {
                self.toast(
                    NotificationKind::Info,
                    "Sync is off",
                    "Sign in under Settings to synchronize your tasks",
                );
            }
            return Task::none();
        };
        self.sync_state = SyncState::Running;
        let path = self.paths.database_file.clone();
        Task::perform(
            async move {
                let mut client = match ApiClient::with_session(session) {
                    Ok(client) => client,
                    Err(error) => return (Err(error), None),
                };
                let result = sync::synchronize_file(&path, &mut client).await;
                (result, client.into_session())
            },
            move |(result, session)| Message::SyncFinished(result, session, silent),
        )
    }

    fn sync_finished(
        &mut self,
        result: Result<SyncReport, SyncError>,
        session: Option<Session>,
        silent: bool,
    ) {
        // Persist renewed tokens, or forget a session the server revoked.
        match &session {
            Some(session) if Some(session) != self.session.as_ref() => {
                if let Err(error) = session.save(&self.paths.session_file) {
                    tracing::warn!(%error, "could not store renewed tokens");
                }
            }
            _ => {}
        }
        if self.session.is_some() {
            self.session = session;
        }
        match result {
            Ok(report) => {
                tracing::info!(
                    pushed = report.pushed,
                    pulled = report.pulled,
                    removed = report.removed,
                    failed = report.failed.len(),
                    "sync finished"
                );
                self.sync_state = SyncState::Idle;
                self.reload();
                if !report.failed.is_empty() {
                    self.toast(
                        NotificationKind::Warning,
                        "Some changes were not synchronized",
                        report.failed.join("\n"),
                    );
                } else if !silent {
                    self.toast(NotificationKind::Success, "Synchronized", report.summary());
                }
            }
            Err(SyncError::SignedOut) => {
                self.session = None;
                let _ = Session::clear(&self.paths.session_file);
                self.sync_state = SyncState::Failed(SyncError::SignedOut.to_string());
                self.toast(
                    NotificationKind::Warning,
                    "Signed out",
                    SyncError::SignedOut.to_string(),
                );
            }
            Err(error) => {
                tracing::warn!(%error, "sync failed");
                let first_failure = !matches!(self.sync_state, SyncState::Failed(_));
                self.sync_state = SyncState::Failed(error.to_string());
                if !silent || first_failure {
                    self.toast(NotificationKind::Danger, "Sync failed", error.to_string());
                }
                self.reload();
            }
        }
    }

    fn export_to(&mut self, path: &std::path::Path) {
        let Some(database) = self.database.as_ref() else {
            return;
        };
        let result = database
            .export()
            .and_then(|bundle| {
                let json = bundle.to_json()?;
                Ok((bundle, json))
            })
            .and_then(|(bundle, json)| {
                std::fs::write(path, json)
                    .map(|()| bundle)
                    .map_err(|error| DbError::InvalidData(error.to_string()))
            });
        match result {
            Ok(bundle) => self.toast(
                NotificationKind::Success,
                "Export complete",
                format!("{} tasks written to {}", bundle.tasks.len(), path.display()),
            ),
            Err(error) => self.report("Export failed", &error),
        }
    }

    fn import_from(&mut self, mode: ImportMode, path: &std::path::Path) {
        let bundle = std::fs::read_to_string(path)
            .map_err(|error| DbError::InvalidData(error.to_string()))
            .and_then(|json| ExportBundle::from_json(&json));
        match bundle {
            Ok(bundle) if mode == ImportMode::Replace => {
                self.confirm = Some(Confirm::ImportReplace(Box::new(bundle)));
            }
            Ok(bundle) => self.import_bundle(&bundle, mode),
            Err(error) => self.report("Import failed", &error),
        }
    }

    fn import_bundle(&mut self, bundle: &ExportBundle, mode: ImportMode) {
        let Some(database) = self.database.as_mut() else {
            return;
        };
        match database.import(bundle, mode) {
            Ok(summary) => {
                self.editor = None;
                self.reload();
                self.toast(
                    NotificationKind::Success,
                    "Import complete",
                    format!(
                        "{} projects, {} tags, and {} tasks imported",
                        summary.projects, summary.tags, summary.tasks
                    ),
                );
            }
            Err(error) => self.report("Import failed", &error),
        }
    }

    /// Background work: keyboard, window size, theme changes, timers.
    pub fn subscription(&self) -> Subscription<Message> {
        let mut subscriptions = vec![
            event::listen_with(on_event),
            softfern_core::ui::theme::system_theme_changes()
                .map(|mode| Message::SystemTheme(mode.is_dark())),
        ];
        if !self.toasts.is_empty() {
            subscriptions
                .push(iced::time::every(Duration::from_millis(500)).map(|_| Message::Tick));
        }
        if self.session.is_some() && self.settings.sync.auto_sync {
            let minutes = u64::from(self.settings.sync.interval_minutes.max(1));
            subscriptions.push(
                iced::time::every(Duration::from_secs(minutes * 60)).map(|_| Message::AutoSync),
            );
        }
        Subscription::batch(subscriptions)
    }
}

fn on_event(event: Event, status: event::Status, _window: window::Id) -> Option<Message> {
    match event {
        Event::Keyboard(iced::keyboard::Event::KeyPressed { key, modifiers, .. }) => Some(
            Message::Key(key, modifiers, status == event::Status::Captured),
        ),
        Event::Window(window::Event::Resized(size)) => Some(Message::Resized(size)),
        Event::Window(window::Event::Opened { size, .. }) => Some(Message::Resized(size)),
        _ => None,
    }
}

/// Picks a palette colour for the n-th new item so neighbours differ.
fn next_color(index: usize, fallback: &str) -> String {
    COLOR_CHOICES
        .get(index % COLOR_CHOICES.len().max(1))
        .map_or_else(|| fallback.to_owned(), |color| (*color).to_owned())
}

fn open_link(url: &str) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = std::process::Command::new("explorer");
        command.arg(url);
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = std::process::Command::new("open");
        command.arg(url);
        command
    };
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let mut command = {
        let mut command = std::process::Command::new("xdg-open");
        command.arg(url);
        command
    };
    command.spawn().map(|_| ())
}

/// Saves the editor: creates or updates the task, then reconciles subtasks.
fn save_task(
    database: &mut Database,
    task_id: Option<Uuid>,
    draft: &TaskDraft,
    subtasks: &[SubtaskDraft],
) -> Result<TaskItem, DbError> {
    let task = match task_id {
        Some(id) => database.update_task(id, draft)?,
        None => database.create_task(draft)?,
    };
    let kept: Vec<Uuid> = subtasks.iter().filter_map(|subtask| subtask.id).collect();
    for stored in &task.subtasks {
        if !kept.contains(&stored.id) {
            database.delete_subtask(stored.id)?;
        }
    }
    for subtask in subtasks {
        let title = subtask.title.trim();
        match subtask.id {
            Some(id) => {
                if let Some(stored) = task.subtasks.iter().find(|stored| stored.id == id) {
                    if stored.title != title {
                        database.rename_subtask(id, title)?;
                    }
                    if stored.completed != subtask.completed {
                        database.set_subtask_completed(id, subtask.completed)?;
                    }
                }
            }
            None => {
                let created = database.add_subtask(task.id, title)?;
                if subtask.completed {
                    database.set_subtask_completed(created.id, true)?;
                }
            }
        }
    }
    database.get_task(task.id)
}

fn load_snapshot(
    database: &Database,
    view: View,
    filters: &Filters,
    today: chrono::NaiveDate,
) -> Result<Snapshot, DbError> {
    let open = |due: DueFilter, sort: TaskSort| TaskQuery {
        status: StatusFilter::Open,
        due,
        sort,
        order: sort.natural_order(),
        ..TaskQuery::default()
    };
    let mut snapshot = Snapshot {
        projects: database.list_projects()?,
        tags: database.list_tags()?,
        progress: database.project_progress()?,
        tag_usage: database.tag_usage()?,
        stats: database.task_stats(today, format::start_of_today())?,
        pending_changes: database.pending_changes()?.len(),
        last_sync: database
            .sync_value(sync::LAST_SYNC_KEY)?
            .and_then(|value| DateTime::parse_from_rfc3339(&value).ok())
            .map(|value| value.with_timezone(&Utc)),
        ..Snapshot::default()
    };
    snapshot.inbox_count = database
        .list_tasks(
            &TaskQuery {
                status: StatusFilter::Open,
                project: ProjectFilter::NoProject,
                ..TaskQuery::default()
            },
            today,
        )?
        .len();
    if view == View::Dashboard {
        snapshot.overdue =
            database.list_tasks(&open(DueFilter::Overdue, TaskSort::DueDate), today)?;
        snapshot.due_today =
            database.list_tasks(&open(DueFilter::Today, TaskSort::Priority), today)?;
        snapshot.upcoming = database.list_tasks(
            &open(
                DueFilter::Upcoming {
                    days: DueFilter::UPCOMING_DAYS,
                },
                TaskSort::DueDate,
            ),
            today,
        )?;
        snapshot.recent = database.recently_updated(6)?;
        let mut completed = database.list_tasks(
            &TaskQuery {
                status: StatusFilter::Only(TaskStatus::Completed),
                sort: TaskSort::UpdatedAt,
                order: SortOrder::Desc,
                ..TaskQuery::default()
            },
            today,
        )?;
        completed.truncate(5);
        snapshot.completed = completed;
    } else if view.is_task_list() {
        snapshot.tasks = database.list_tasks(&filters.query(view, today), today)?;
    }
    Ok(snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> (tempfile::TempDir, App) {
        let directory = tempfile::tempdir().unwrap();
        let app = App::new(AppPaths::in_directory(directory.path()));
        (directory, app)
    }

    fn add(app: &mut App, title: &str) {
        let _ = app.update(Message::QuickAddChanged(title.into()));
        let _ = app.update(Message::QuickAddSubmit);
    }

    #[test]
    fn starts_on_the_dashboard_with_empty_data() {
        let (_directory, app) = app();
        assert_eq!(app.view, View::Dashboard);
        assert!(app.database.is_some());
        assert_eq!(app.data.stats.total, 0);
        assert_eq!(app.title(), "Dashboard - Softfern Tasks");
    }

    #[test]
    fn quick_add_uses_the_view_context() {
        let (_directory, mut app) = app();
        let _ = app.update(Message::Navigate(View::Today));
        add(&mut app, "Water the plants");
        assert_eq!(app.data.tasks.len(), 1);
        assert_eq!(app.data.tasks[0].due_date, Some(format::today()));
        assert!(app.quick_add.is_empty());

        let _ = app.update(Message::Navigate(View::Inbox));
        assert_eq!(app.data.tasks.len(), 1);
        add(&mut app, "   ");
        assert_eq!(app.data.tasks.len(), 1);
    }

    #[test]
    fn completing_moves_tasks_to_completed() {
        let (_directory, mut app) = app();
        let _ = app.update(Message::Navigate(View::Inbox));
        add(&mut app, "Write report");
        let id = app.data.tasks[0].id;
        let _ = app.update(Message::ToggleComplete(id));
        assert!(
            app.data.tasks.is_empty(),
            "open filter hides completed tasks"
        );
        let _ = app.update(Message::Navigate(View::Completed));
        assert_eq!(app.data.tasks.len(), 1);
        let _ = app.update(Message::ToggleComplete(id));
        assert!(app.data.tasks.is_empty());
        assert_eq!(app.data.stats.open, 1);
    }

    #[test]
    fn deleting_asks_for_confirmation() {
        let (_directory, mut app) = app();
        let _ = app.update(Message::Navigate(View::AllTasks));
        add(&mut app, "Old task");
        let id = app.data.tasks[0].id;
        let _ = app.update(Message::DeleteTask(id));
        assert!(matches!(app.confirm, Some(Confirm::DeleteTask(_, _))));
        let _ = app.update(Message::ConfirmCancel);
        assert_eq!(app.data.tasks.len(), 1);
        let _ = app.update(Message::DeleteTask(id));
        let _ = app.update(Message::ConfirmAccept);
        assert!(app.data.tasks.is_empty());

        let _ = app.update(Message::ConfirmDeleteToggled(false));
        add(&mut app, "Another");
        let id = app.data.tasks[0].id;
        let _ = app.update(Message::DeleteTask(id));
        assert!(app.confirm.is_none());
        assert!(app.data.tasks.is_empty());
    }

    #[test]
    fn editor_creates_tasks_with_tags_and_subtasks() {
        let (_directory, mut app) = app();
        let _ = app.update(Message::Navigate(View::AllTasks));
        let _ = app.update(Message::NewTask);
        let edit = |app: &mut App, message| {
            let _ = app.update(Message::Editor(message));
        };
        edit(&mut app, EditorMessage::Save);
        assert_eq!(
            app.editor.as_ref().unwrap().error.as_deref(),
            Some("Enter a title")
        );
        edit(&mut app, EditorMessage::Title("Plan trip".into()));
        edit(&mut app, EditorMessage::DueDate("tomorrow".into()));
        edit(&mut app, EditorMessage::DueTime("09:30".into()));
        edit(&mut app, EditorMessage::Priority(Priority::High));
        edit(&mut app, EditorMessage::NewTag("travel".into()));
        edit(&mut app, EditorMessage::CreateTag);
        edit(&mut app, EditorMessage::NewSubtask("Book flights".into()));
        edit(&mut app, EditorMessage::AddSubtask);
        edit(&mut app, EditorMessage::NewSubtask("Pack".into()));
        edit(&mut app, EditorMessage::AddSubtask);
        edit(&mut app, EditorMessage::ToggleSubtask(0));
        edit(&mut app, EditorMessage::Save);
        assert!(app.editor.is_none());

        let task = &app.data.tasks[0];
        assert_eq!(task.title, "Plan trip");
        assert_eq!(task.priority, Priority::High);
        assert_eq!(task.due_date, format::today().succ_opt());
        assert_eq!(task.tags.len(), 1);
        assert_eq!(task.tags[0].name, "travel");
        assert_eq!(task.subtask_progress(), (1, 2));

        // Edit again: remove a subtask and rename the other.
        let id = task.id;
        let _ = app.update(Message::OpenTask(id));
        edit(&mut app, EditorMessage::RemoveSubtask(1));
        edit(
            &mut app,
            EditorMessage::SubtaskTitle(0, "Book flights and hotel".into()),
        );
        edit(&mut app, EditorMessage::Save);
        let task = &app.data.tasks[0];
        assert_eq!(task.subtasks.len(), 1);
        assert_eq!(task.subtasks[0].title, "Book flights and hotel");
        assert!(task.subtasks[0].completed);
    }

    #[test]
    fn editor_rejects_invalid_dates_and_warns_before_discarding() {
        let (_directory, mut app) = app();
        let _ = app.update(Message::NewTask);
        let _ = app.update(Message::Editor(EditorMessage::Title("Call".into())));
        let _ = app.update(Message::Editor(EditorMessage::DueTime("10:00".into())));
        let _ = app.update(Message::Editor(EditorMessage::Save));
        assert!(
            app.editor
                .as_ref()
                .unwrap()
                .error
                .as_deref()
                .unwrap()
                .contains("due date")
        );
        let _ = app.update(Message::Editor(EditorMessage::DueDate("31/12".into())));
        let _ = app.update(Message::Editor(EditorMessage::Save));
        assert!(
            app.editor
                .as_ref()
                .unwrap()
                .error
                .as_deref()
                .unwrap()
                .starts_with("Due date")
        );

        let _ = app.update(Message::Editor(EditorMessage::Cancel));
        assert_eq!(app.confirm, Some(Confirm::DiscardEditor));
        let _ = app.update(Message::ConfirmAccept);
        assert!(app.editor.is_none());
    }

    #[test]
    fn projects_and_tags_filter_task_lists() {
        let (_directory, mut app) = app();
        let _ = app.update(Message::NewProject);
        let _ = app.update(Message::ProjectForm(FormMessage::Name("Garden".into())));
        let _ = app.update(Message::ProjectForm(FormMessage::Save));
        assert!(app.project_form.is_none());
        let project = app.data.projects[0].id;
        assert_eq!(app.view, View::Project(project));
        add(&mut app, "Plant tomatoes");
        assert_eq!(app.data.tasks[0].project_id, Some(project));

        let _ = app.update(Message::NewTag);
        let _ = app.update(Message::TagForm(FormMessage::Name("outside".into())));
        let _ = app.update(Message::TagForm(FormMessage::Save));
        let tag = app.data.tags[0].id;

        let _ = app.update(Message::Navigate(View::Inbox));
        assert!(
            app.data.tasks.is_empty(),
            "project tasks are not in the inbox"
        );
        let _ = app.update(Message::Navigate(View::AllTasks));
        assert_eq!(app.data.tasks.len(), 1);
        let _ = app.update(Message::ToggleTagFilter(tag));
        assert!(app.data.tasks.is_empty());
        assert_eq!(app.filters.active_count(View::AllTasks, false), 1);
        let _ = app.update(Message::ResetFilters);
        assert_eq!(app.data.tasks.len(), 1);

        let _ = app.update(Message::SearchChanged("tomato".into()));
        assert_eq!(app.data.tasks.len(), 1);
        let _ = app.update(Message::SearchChanged("cucumber".into()));
        assert!(app.data.tasks.is_empty());

        // Deleting the project keeps its tasks in the inbox.
        let _ = app.update(Message::ConfirmDeleteToggled(false));
        let _ = app.update(Message::DeleteProject(project));
        let _ = app.update(Message::Navigate(View::Inbox));
        assert_eq!(app.data.tasks.len(), 1);
    }

    #[test]
    fn duplicate_tag_names_are_reported_in_the_form() {
        let (_directory, mut app) = app();
        for _ in 0..2 {
            let _ = app.update(Message::NewTag);
            let _ = app.update(Message::TagForm(FormMessage::Name("Work".into())));
            let _ = app.update(Message::TagForm(FormMessage::Save));
        }
        assert!(app.tag_form.as_ref().unwrap().error.is_some());
        assert_eq!(app.data.tags.len(), 1);
    }

    #[test]
    fn keyboard_shortcuts_navigate_and_close() {
        let (_directory, mut app) = app();
        let key = |value: &str| Key::Character(value.into());
        let _ = app.update(Message::Key(key("3"), Modifiers::COMMAND, false));
        assert_eq!(app.view, View::Today);
        let _ = app.update(Message::Key(key("n"), Modifiers::COMMAND, false));
        assert!(app.editor.is_some());
        let _ = app.update(Message::Key(
            Key::Named(iced::keyboard::key::Named::Escape),
            Modifiers::empty(),
            false,
        ));
        assert!(app.editor.is_none());
        let _ = app.update(Message::Key(key(","), Modifiers::COMMAND, false));
        assert_eq!(app.view, View::Settings);
    }

    #[test]
    fn settings_are_persisted() {
        let directory = tempfile::tempdir().unwrap();
        let paths = AppPaths::in_directory(directory.path());
        {
            let mut app = App::new(paths.clone());
            let _ = app.update(Message::ThemeChanged(ThemeChoice::Dark));
            let _ = app.update(Message::DefaultView(StartView::Upcoming));
            let _ = app.update(Message::DefaultPriority(Priority::Urgent));
        }
        let mut app = App::new(paths);
        assert_eq!(app.settings.appearance.theme, ThemeChoice::Dark);
        assert_eq!(app.view, View::Upcoming);
        assert!(app.theme.mode.is_dark());
        add(&mut app, "Urgent by default");
        let _ = app.update(Message::Navigate(View::AllTasks));
        assert_eq!(app.data.tasks[0].priority, Priority::Urgent);
    }

    #[test]
    fn export_and_import_round_trip() {
        let (directory, mut app) = app();
        add(&mut app, "Keep me");
        let file = directory.path().join("export.json");
        let _ = app.update(Message::ExportTo(Some(file.clone())));
        assert!(file.exists());

        let (_other_directory, mut other) = self::app();
        add(&mut other, "Local only");
        let _ = other.update(Message::ImportFrom(ImportMode::Replace, Some(file)));
        assert!(matches!(other.confirm, Some(Confirm::ImportReplace(_))));
        let _ = other.update(Message::ConfirmAccept);
        let _ = other.update(Message::Navigate(View::AllTasks));
        let titles: Vec<_> = other
            .data
            .tasks
            .iter()
            .map(|task| task.title.as_str())
            .collect();
        assert_eq!(titles, ["Keep me"]);
    }

    #[test]
    fn sync_without_account_explains_how_to_enable_it() {
        let (_directory, mut app) = app();
        let _ = app.update(Message::SyncNow);
        assert_eq!(app.sync_state, SyncState::Idle);
        assert_eq!(app.toasts().last().unwrap().title, "Sync is off");
    }

    #[test]
    fn toasts_expire() {
        let (_directory, mut app) = app();
        let _ = app.update(Message::SyncNow);
        assert_eq!(app.toasts().len(), 1);
        app.toasts[0].shown_at = Instant::now().checked_sub(Duration::from_secs(10)).unwrap();
        let _ = app.update(Message::Tick);
        assert!(app.toasts().is_empty());
    }
}
