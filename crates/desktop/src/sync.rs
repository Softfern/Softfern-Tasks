//! Synchronization with a Softfern Tasks API server.
//!
//! The local database is always the source the interface reads from. A sync
//! run pushes local changes (rows marked dirty and tombstones of deleted
//! rows), then pulls the server state and applies it to rows that have no
//! unpushed local edits. Conflicts resolve as last writer wins: a local edit
//! made before the run is pushed and therefore overrides the server copy.
//!
//! Records created offline keep their client-generated ids, which the API
//! accepts on creation, so no id remapping is ever needed.

use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

use chrono::Utc;
use reqwest::{Method, StatusCode};
use serde::Serialize;
use serde::de::DeserializeOwned;
use softfern_tasks_database::{Database, DbError, EntityKind};
use softfern_tasks_shared::api::{
    AuthResponse, CreateProjectRequest, CreateSubtaskRequest, CreateTagRequest, CreateTaskRequest,
    ErrorResponse, LoginRequest, LogoutRequest, ProjectResponse, RefreshRequest, RegisterRequest,
    TaskResponse, UpdateProjectRequest, UpdateSubtaskRequest, UpdateTagRequest, UpdateTaskRequest,
};
use softfern_tasks_shared::{Project, Tag, Task};
use uuid::Uuid;

use crate::session::Session;

/// Largest page the API serves.
const PAGE_SIZE: u32 = 200;
/// Key in the local sync state holding the time of the last successful run.
pub const LAST_SYNC_KEY: &str = "last_sync";
/// Key holding the account the local data was last synchronized with.
pub const ACCOUNT_KEY: &str = "account";

/// Why a request or sync run failed.
#[derive(Debug, Clone, thiserror::Error)]
pub enum SyncError {
    /// The server address is not an http(s) URL.
    #[error("enter a server address starting with http:// or https://")]
    InvalidUrl,
    /// The server could not be reached.
    #[error("could not reach the server: {0}")]
    Network(String),
    /// The session expired or was revoked.
    #[error("your session has expired; sign in again")]
    SignedOut,
    /// The server rejected the request.
    #[error("{message}")]
    Api {
        /// HTTP status.
        status: u16,
        /// Machine-readable error code.
        code: String,
        /// Human-readable explanation.
        message: String,
    },
    /// The response could not be understood.
    #[error("unexpected response from the server: {0}")]
    Decode(String),
    /// The local database failed.
    #[error("local database error: {0}")]
    Database(String),
}

impl From<DbError> for SyncError {
    fn from(error: DbError) -> Self {
        Self::Database(error.to_string())
    }
}

impl SyncError {
    fn status(&self) -> Option<u16> {
        match self {
            Self::Api { status, .. } => Some(*status),
            _ => None,
        }
    }

    /// Errors that make continuing the run pointless.
    fn is_fatal(&self) -> bool {
        matches!(
            self,
            Self::Network(_) | Self::SignedOut | Self::InvalidUrl | Self::Database(_)
        ) || self.status().is_some_and(|status| status >= 500)
    }
}

/// Normalizes a user-entered server address to a base URL without a
/// trailing slash or `/api/v1` suffix.
///
/// # Errors
///
/// Returns [`SyncError::InvalidUrl`] for anything but an http(s) address.
pub fn normalize_server_url(input: &str) -> Result<String, SyncError> {
    let mut url = input.trim().trim_end_matches('/').to_owned();
    if let Some(stripped) = url.strip_suffix("/api/v1") {
        url = stripped.trim_end_matches('/').to_owned();
    }
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .ok_or(SyncError::InvalidUrl)?;
    if rest.is_empty() || rest.contains(char::is_whitespace) {
        return Err(SyncError::InvalidUrl);
    }
    Ok(url)
}

/// A client for the `/api/v1` endpoints.
#[derive(Debug, Clone)]
pub struct ApiClient {
    http: reqwest::Client,
    base_url: String,
    session: Option<Session>,
}

impl ApiClient {
    /// Creates a client without credentials.
    ///
    /// # Errors
    ///
    /// Fails for invalid addresses.
    pub fn new(server_url: &str) -> Result<Self, SyncError> {
        let base_url = normalize_server_url(server_url)?;
        let http = reqwest::Client::builder()
            .user_agent(concat!("softfern-tasks/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|error| SyncError::Network(error.to_string()))?;
        Ok(Self {
            http,
            base_url,
            session: None,
        })
    }

    /// Creates a client for a stored session.
    ///
    /// # Errors
    ///
    /// Fails for invalid addresses.
    pub fn with_session(session: Session) -> Result<Self, SyncError> {
        let mut client = Self::new(&session.server_url)?;
        client.session = Some(session);
        Ok(client)
    }

    /// The normalized server address.
    #[must_use]
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// The current session, including tokens renewed during requests.
    #[must_use]
    pub fn session(&self) -> Option<&Session> {
        self.session.as_ref()
    }

    /// Consumes the client, returning its session.
    #[must_use]
    pub fn into_session(self) -> Option<Session> {
        self.session
    }

    fn url(&self, path: &str) -> String {
        format!("{}/api/v1{path}", self.base_url)
    }

    /// Creates an account and signs in.
    ///
    /// # Errors
    ///
    /// Returns the server's validation or conflict errors.
    pub async fn register(
        &mut self,
        email: &str,
        password: &str,
        display_name: &str,
    ) -> Result<Session, SyncError> {
        let email = email.trim();
        let display_name = match display_name.trim() {
            "" => email.split('@').next().unwrap_or(email),
            name => name,
        };
        let body = RegisterRequest {
            email: email.to_owned(),
            password: password.to_owned(),
            display_name: display_name.to_owned(),
        };
        let response: AuthResponse = self.public(Method::POST, "/auth/register", &body).await?;
        Ok(self.adopt(response))
    }

    /// Signs in with email and password.
    ///
    /// # Errors
    ///
    /// Returns an error for wrong credentials or unreachable servers.
    pub async fn login(&mut self, email: &str, password: &str) -> Result<Session, SyncError> {
        let body = LoginRequest {
            email: email.trim().to_owned(),
            password: password.to_owned(),
        };
        let response: AuthResponse = self.public(Method::POST, "/auth/login", &body).await?;
        Ok(self.adopt(response))
    }

    /// Revokes the session on the server and forgets it locally.
    ///
    /// # Errors
    ///
    /// Network failures are reported, but the local session is cleared anyway.
    pub async fn logout(&mut self) -> Result<(), SyncError> {
        let Some(session) = self.session.clone() else {
            return Ok(());
        };
        let body = LogoutRequest {
            refresh_token: session.refresh_token.clone(),
            all_sessions: false,
        };
        let result = self
            .authorized::<serde_json::Value>(Method::POST, "/auth/logout", Some(&body))
            .await
            .map(|_| ());
        self.session = None;
        match result {
            Err(SyncError::SignedOut) => Ok(()),
            other => other,
        }
    }

    fn adopt(&mut self, response: AuthResponse) -> Session {
        let session = Session::from_auth(&self.base_url, response);
        self.session = Some(session.clone());
        session
    }

    async fn public<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: &impl Serialize,
    ) -> Result<T, SyncError> {
        let response = self
            .http
            .request(method, self.url(path))
            .json(body)
            .send()
            .await
            .map_err(network_error)?;
        decode(response)
            .await?
            .ok_or_else(|| SyncError::Decode("empty response".into()))
    }

    async fn refresh(&mut self) -> Result<(), SyncError> {
        let Some(session) = self.session.as_ref() else {
            return Err(SyncError::SignedOut);
        };
        if session.refresh_expired(Utc::now()) {
            self.session = None;
            return Err(SyncError::SignedOut);
        }
        let body = RefreshRequest {
            refresh_token: session.refresh_token.clone(),
        };
        match self
            .public::<AuthResponse>(Method::POST, "/auth/refresh", &body)
            .await
        {
            Ok(response) => {
                self.adopt(response);
                Ok(())
            }
            Err(SyncError::Api { status: 401, .. }) => {
                self.session = None;
                Err(SyncError::SignedOut)
            }
            Err(error) => Err(error),
        }
    }

    /// Sends an authenticated request, renewing the access token when it is
    /// expired or rejected. Returns `None` for empty (204) responses.
    async fn authorized<T: DeserializeOwned>(
        &mut self,
        method: Method,
        path: &str,
        body: Option<&(impl Serialize + Sync)>,
    ) -> Result<Option<T>, SyncError> {
        if self
            .session
            .as_ref()
            .is_some_and(|session| session.access_expired(Utc::now()))
        {
            self.refresh().await?;
        }
        let mut retried = false;
        loop {
            let token = self
                .session
                .as_ref()
                .map(|session| session.access_token.clone())
                .ok_or(SyncError::SignedOut)?;
            let mut request = self
                .http
                .request(method.clone(), self.url(path))
                .bearer_auth(token);
            if let Some(body) = body {
                request = request.json(body);
            }
            let response = request.send().await.map_err(network_error)?;
            if response.status() == StatusCode::UNAUTHORIZED && !retried {
                retried = true;
                self.refresh().await?;
                continue;
            }
            if response.status() == StatusCode::UNAUTHORIZED {
                self.session = None;
                return Err(SyncError::SignedOut);
            }
            return decode(response).await;
        }
    }

    async fn get<T: DeserializeOwned>(&mut self, path: &str) -> Result<T, SyncError> {
        self.authorized::<T>(Method::GET, path, None::<&()>)
            .await?
            .ok_or_else(|| SyncError::Decode("empty response".into()))
    }

    async fn send<T: DeserializeOwned>(
        &mut self,
        method: Method,
        path: &str,
        body: &(impl Serialize + Sync),
    ) -> Result<Option<T>, SyncError> {
        self.authorized(method, path, Some(body)).await
    }

    async fn delete(&mut self, path: &str) -> Result<(), SyncError> {
        match self
            .authorized::<serde_json::Value>(Method::DELETE, path, None::<&()>)
            .await
        {
            Ok(_) | Err(SyncError::Api { status: 404, .. }) => Ok(()),
            Err(error) => Err(error),
        }
    }
}

fn network_error(error: reqwest::Error) -> SyncError {
    // reqwest errors contain only the URL, never headers or bodies.
    SyncError::Network(error.without_url().to_string())
}

async fn decode<T: DeserializeOwned>(response: reqwest::Response) -> Result<Option<T>, SyncError> {
    let status = response.status();
    if status == StatusCode::NO_CONTENT {
        return Ok(None);
    }
    let bytes = response.bytes().await.map_err(network_error)?;
    if status.is_success() {
        if bytes.is_empty() {
            return Ok(None);
        }
        return serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|error| SyncError::Decode(error.to_string()));
    }
    let (code, message) = match serde_json::from_slice::<ErrorResponse>(&bytes) {
        Ok(body) => {
            let mut message = body.error.message;
            if let Some(detail) = body.error.details.first() {
                message = format!(
                    "{}: {} {}",
                    message.trim_end_matches('.'),
                    detail.field,
                    detail.message
                );
            }
            (body.error.code, message)
        }
        Err(_) => (
            "http_error".to_owned(),
            format!(
                "the server answered {}",
                status.canonical_reason().unwrap_or("with an error")
            ),
        ),
    };
    Err(SyncError::Api {
        status: status.as_u16(),
        code,
        message,
    })
}

#[derive(serde::Deserialize)]
struct TaskPage {
    items: Vec<TaskResponse>,
    total_pages: i64,
}

/// What a sync run did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncReport {
    /// Local changes accepted by the server.
    pub pushed: usize,
    /// Server rows written locally.
    pub pulled: usize,
    /// Local rows removed because the server deleted them.
    pub removed: usize,
    /// Changes the server refused; they stay pending.
    pub failed: Vec<String>,
}

impl SyncReport {
    /// A one-line summary for notifications.
    #[must_use]
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if self.pushed > 0 {
            parts.push(format!("{} sent", self.pushed));
        }
        if self.pulled > 0 {
            parts.push(format!("{} received", self.pulled));
        }
        if self.removed > 0 {
            parts.push(format!("{} removed", self.removed));
        }
        if !self.failed.is_empty() {
            parts.push(format!("{} could not be sent", self.failed.len()));
        }
        if parts.is_empty() {
            "Everything is up to date".to_owned()
        } else {
            parts.join(", ")
        }
    }
}

/// Opens its own connection to the database file and synchronizes it.
///
/// # Errors
///
/// See [`synchronize`].
pub async fn synchronize_file(
    database: &Path,
    client: &mut ApiClient,
) -> Result<SyncReport, SyncError> {
    let mut database = Database::open(database)?;
    synchronize(&mut database, client).await
}

/// Pushes local changes, then pulls the server state.
///
/// # Errors
///
/// Fails when the server cannot be reached, the session is no longer valid,
/// or the local database fails. Individual rejected changes are reported in
/// [`SyncReport::failed`] instead.
pub async fn synchronize(
    database: &mut Database,
    client: &mut ApiClient,
) -> Result<SyncReport, SyncError> {
    let mut report = SyncReport::default();
    let account = client
        .session()
        .map(|session| format!("{}|{}", session.server_url, session.user.id))
        .ok_or(SyncError::SignedOut)?;
    let previous = database.sync_value(ACCOUNT_KEY)?;
    if previous.as_deref() != Some(account.as_str()) {
        // A different account or server: everything local is new to it.
        if previous.is_some() {
            database.reset_sync_state()?;
        }
        database.set_sync_value(ACCOUNT_KEY, &account)?;
    }

    push(database, client, &mut report).await?;
    pull(database, client, &mut report).await?;
    database.set_sync_value(LAST_SYNC_KEY, &Utc::now().to_rfc3339())?;
    Ok(report)
}

fn record(report: &mut SyncReport, what: String, error: SyncError) -> Result<(), SyncError> {
    if error.is_fatal() {
        return Err(error);
    }
    tracing::warn!(%what, %error, "change rejected by the server");
    report.failed.push(format!("{what}: {error}"));
    Ok(())
}

async fn push(
    database: &mut Database,
    client: &mut ApiClient,
    report: &mut SyncReport,
) -> Result<(), SyncError> {
    let pending = database.pending_changes()?;
    if pending.is_empty() {
        return Ok(());
    }
    tracing::info!(changes = pending.len(), "pushing local changes");

    for project in &pending.projects {
        match push_project(client, project).await {
            Ok(()) => {
                database.mark_pushed(EntityKind::Project, project.id, project.updated_at)?;
                report.pushed += 1;
            }
            Err(error) => record(report, format!("Project \"{}\"", project.name), error)?,
        }
    }
    for tag in &pending.tags {
        match push_tag(client, tag).await {
            Ok(()) => {
                database.mark_pushed(EntityKind::Tag, tag.id, tag.updated_at)?;
                report.pushed += 1;
            }
            // The server already has a tag with this name; the pull merges them.
            Err(SyncError::Api { status: 409, .. }) => {}
            Err(error) => record(report, format!("Tag \"{}\"", tag.name), error)?,
        }
    }
    for task in &pending.tasks {
        match push_task(client, task, &pending.synced_subtasks).await {
            Ok(()) => {
                for subtask in &task.subtasks {
                    database.mark_subtask_synced(subtask.id)?;
                }
                database.mark_pushed(EntityKind::Task, task.id, task.updated_at)?;
                report.pushed += 1;
            }
            Err(error) => record(report, format!("Task \"{}\"", task.title), error)?,
        }
    }

    let mut tombstones = pending.tombstones.clone();
    tombstones.sort_by_key(|tombstone| match tombstone.kind {
        EntityKind::Subtask => 0,
        EntityKind::Task => 1,
        EntityKind::Tag => 2,
        EntityKind::Project => 3,
    });
    for tombstone in tombstones {
        let path = match tombstone.kind {
            EntityKind::Subtask => format!("/subtasks/{}", tombstone.id),
            EntityKind::Task => format!("/tasks/{}", tombstone.id),
            EntityKind::Tag => format!("/tags/{}", tombstone.id),
            EntityKind::Project => format!("/projects/{}", tombstone.id),
        };
        match client.delete(&path).await {
            Ok(()) => {
                database.clear_tombstone(tombstone.kind, tombstone.id)?;
                report.pushed += 1;
            }
            Err(error) => record(report, format!("Deletion of {path}"), error)?,
        }
    }
    Ok(())
}

async fn push_project(client: &mut ApiClient, project: &Project) -> Result<(), SyncError> {
    let update = UpdateProjectRequest {
        name: Some(project.name.clone()),
        description: Some(project.description.clone()),
        color: Some(project.color.clone()),
    };
    let path = format!("/projects/{}", project.id);
    match client
        .send::<ProjectResponse>(Method::PATCH, &path, &update)
        .await
    {
        Err(SyncError::Api { status: 404, .. }) => {
            let create = CreateProjectRequest {
                id: Some(project.id),
                name: project.name.clone(),
                description: project.description.clone(),
                color: Some(project.color.clone()),
            };
            client
                .send::<ProjectResponse>(Method::POST, "/projects", &create)
                .await
                .map(|_| ())
        }
        other => other.map(|_| ()),
    }
}

async fn push_tag(client: &mut ApiClient, tag: &Tag) -> Result<(), SyncError> {
    let update = UpdateTagRequest {
        name: Some(tag.name.clone()),
        color: Some(tag.color.clone()),
    };
    let path = format!("/tags/{}", tag.id);
    match client.send::<Tag>(Method::PATCH, &path, &update).await {
        Err(SyncError::Api { status: 404, .. }) => {
            let create = CreateTagRequest {
                id: Some(tag.id),
                name: tag.name.clone(),
                color: Some(tag.color.clone()),
            };
            client
                .send::<Tag>(Method::POST, "/tags", &create)
                .await
                .map(|_| ())
        }
        other => other.map(|_| ()),
    }
}

async fn push_task(
    client: &mut ApiClient,
    task: &Task,
    synced_subtasks: &HashSet<Uuid>,
) -> Result<(), SyncError> {
    let tag_ids: Vec<Uuid> = task.tags.iter().map(|tag| tag.id).collect();
    let update = UpdateTaskRequest {
        title: Some(task.title.clone()),
        description: Some(task.description.clone()),
        due_date: Some(task.due_date),
        due_time: Some(task.due_time),
        priority: Some(task.priority),
        status: Some(task.status),
        project_id: Some(task.project_id),
        tag_ids: Some(tag_ids.clone()),
    };
    let path = format!("/tasks/{}", task.id);
    let remote = match client
        .send::<TaskResponse>(Method::PATCH, &path, &update)
        .await
    {
        Ok(remote) => remote,
        Err(SyncError::Api { status: 404, .. }) => {
            let create = CreateTaskRequest {
                id: Some(task.id),
                title: task.title.clone(),
                description: task.description.clone(),
                due_date: task.due_date,
                due_time: task.due_time,
                priority: task.priority,
                status: task.status,
                project_id: task.project_id,
                tag_ids,
            };
            client
                .send::<TaskResponse>(Method::POST, "/tasks", &create)
                .await?
        }
        Err(error) => return Err(error),
    };
    let remote_subtasks: HashSet<Uuid> = remote
        .map(|task| task.subtasks.iter().map(|subtask| subtask.id).collect())
        .unwrap_or_default();

    for subtask in &task.subtasks {
        let exists = remote_subtasks.contains(&subtask.id) || synced_subtasks.contains(&subtask.id);
        let update = UpdateSubtaskRequest {
            title: Some(subtask.title.clone()),
            completed: Some(subtask.completed),
            position: Some(subtask.position),
        };
        let path = format!("/subtasks/{}", subtask.id);
        let updated = if exists {
            client
                .send::<serde_json::Value>(Method::PATCH, &path, &update)
                .await
        } else {
            Err(SyncError::Api {
                status: 404,
                code: "not_found".into(),
                message: String::new(),
            })
        };
        match updated {
            Ok(_) => {}
            Err(SyncError::Api { status: 404, .. }) => {
                let create = CreateSubtaskRequest {
                    id: Some(subtask.id),
                    title: subtask.title.clone(),
                    completed: subtask.completed,
                    position: Some(subtask.position),
                };
                client
                    .send::<serde_json::Value>(
                        Method::POST,
                        &format!("/tasks/{}/subtasks", task.id),
                        &create,
                    )
                    .await?;
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

async fn pull(
    database: &mut Database,
    client: &mut ApiClient,
    report: &mut SyncReport,
) -> Result<(), SyncError> {
    let projects: Vec<ProjectResponse> = client.get("/projects").await?;
    let mut ids = HashSet::new();
    for remote in projects {
        ids.insert(remote.id);
        let project = Project {
            id: remote.id,
            name: remote.name,
            description: remote.description,
            color: remote.color,
            created_at: remote.created_at,
            updated_at: remote.updated_at,
        };
        if database.apply_remote_project(&project)? {
            report.pulled += 1;
        }
    }
    report.removed += database.remove_missing_remote(EntityKind::Project, &ids)?;

    let tags: Vec<Tag> = client.get("/tags").await?;
    let ids: HashSet<Uuid> = tags.iter().map(|tag| tag.id).collect();
    for tag in &tags {
        if database.apply_remote_tag(tag)? {
            report.pulled += 1;
        }
    }
    report.removed += database.remove_missing_remote(EntityKind::Tag, &ids)?;

    let mut ids = HashSet::new();
    let mut page = 1_i64;
    loop {
        let path =
            format!("/tasks?status=any&sort=created_at&order=asc&per_page={PAGE_SIZE}&page={page}");
        let response: TaskPage = client.get(&path).await?;
        for remote in response.items {
            ids.insert(remote.id);
            let task = Task {
                id: remote.id,
                title: remote.title,
                description: remote.description,
                due_date: remote.due_date,
                due_time: remote.due_time,
                priority: remote.priority,
                status: remote.status,
                project_id: remote.project_id,
                tags: remote.tags,
                subtasks: remote.subtasks,
                completed_at: remote.completed_at,
                created_at: remote.created_at,
                updated_at: remote.updated_at,
            };
            if database.apply_remote_task(&task)? {
                report.pulled += 1;
            }
        }
        if page >= response.total_pages {
            break;
        }
        page += 1;
    }
    report.removed += database.remove_missing_remote(EntityKind::Task, &ids)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_server_addresses() {
        assert_eq!(
            normalize_server_url(" https://tasks.example.com/ ").unwrap(),
            "https://tasks.example.com"
        );
        assert_eq!(
            normalize_server_url("http://localhost:8080/api/v1/").unwrap(),
            "http://localhost:8080"
        );
        assert!(normalize_server_url("tasks.example.com").is_err());
        assert!(normalize_server_url("ftp://example.com").is_err());
        assert!(normalize_server_url("https://").is_err());
    }

    #[test]
    fn report_summaries() {
        assert_eq!(SyncReport::default().summary(), "Everything is up to date");
        let report = SyncReport {
            pushed: 2,
            pulled: 1,
            removed: 0,
            failed: vec!["x".into()],
        };
        assert_eq!(report.summary(), "2 sent, 1 received, 1 could not be sent");
    }

    #[test]
    fn fatal_errors_stop_the_run() {
        assert!(SyncError::Network("down".into()).is_fatal());
        assert!(SyncError::SignedOut.is_fatal());
        let rejected = SyncError::Api {
            status: 422,
            code: "validation_failed".into(),
            message: "bad".into(),
        };
        assert!(!rejected.is_fatal());
        let mut report = SyncReport::default();
        record(&mut report, "Task".into(), rejected).unwrap();
        assert_eq!(report.failed.len(), 1);
    }

    #[tokio::test]
    async fn sync_requires_a_session() {
        let mut database = Database::open_in_memory().unwrap();
        let mut client = ApiClient::new("http://127.0.0.1:9").unwrap();
        let error = synchronize(&mut database, &mut client).await.unwrap_err();
        assert!(matches!(error, SyncError::SignedOut));
    }

    #[tokio::test]
    async fn unreachable_servers_report_network_errors() {
        let mut client = ApiClient::new("http://127.0.0.1:9").unwrap();
        let error = client
            .login("ada@example.com", "password1")
            .await
            .unwrap_err();
        assert!(matches!(error, SyncError::Network(_)), "{error:?}");
    }
}
