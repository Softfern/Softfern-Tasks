//! Request and response bodies of the REST API (`/api/v1`).
//!
//! The same types are used by the server, which validates and documents them,
//! and by the desktop synchronization client.

use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use uuid::Uuid;

use crate::error::{FieldError, ValidationErrors};
use crate::model::{Priority, Subtask, Tag, TaskStatus};
use crate::validation::{
    MAX_TAG_LEN, MAX_TAGS_PER_TASK, MAX_TITLE_LEN, check_color, check_description,
    check_display_name, check_due, check_email, check_password, check_title,
};

/// Deserializes a field that distinguishes "absent" from "explicitly null".
///
/// Use with `#[serde(default, deserialize_with = "nullable")]` on an
/// `Option<Option<T>>`: absent becomes `None`, `null` becomes `Some(None)`.
pub fn nullable<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// The structured error body returned for every non-2xx response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ErrorResponse {
    /// Error details.
    pub error: ErrorDetail,
}

/// Machine- and human-readable description of an error.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ErrorDetail {
    /// Stable error code, such as `validation_failed` or `not_found`.
    #[cfg_attr(feature = "openapi", schema(example = "validation_failed"))]
    pub code: String,
    /// A sentence suitable for display.
    #[cfg_attr(
        feature = "openapi",
        schema(example = "The request contains invalid fields.")
    )]
    pub message: String,
    /// Per-field problems for validation errors.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub details: Vec<FieldError>,
}

// ---------------------------------------------------------------------------
// Authentication
// ---------------------------------------------------------------------------

/// A registered account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct User {
    /// Unique identifier.
    pub id: Uuid,
    /// Login email address, stored lower-case.
    #[cfg_attr(feature = "openapi", schema(example = "ada@example.org"))]
    pub email: String,
    /// Name shown in the interface.
    #[cfg_attr(feature = "openapi", schema(example = "Ada Lovelace"))]
    pub display_name: String,
    /// When the account was created.
    pub created_at: DateTime<Utc>,
    /// When the profile was last changed.
    pub updated_at: DateTime<Utc>,
}

/// Body of `POST /auth/register`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RegisterRequest {
    /// Login email address.
    #[cfg_attr(feature = "openapi", schema(example = "ada@example.org"))]
    pub email: String,
    /// At least 8 characters with a letter and a digit or symbol.
    #[cfg_attr(feature = "openapi", schema(example = "analytical-engine-1843"))]
    pub password: String,
    /// Name shown in the interface.
    #[cfg_attr(feature = "openapi", schema(example = "Ada Lovelace"))]
    pub display_name: String,
}

impl RegisterRequest {
    /// Validates every field.
    pub fn validate(&self) -> Result<(), ValidationErrors> {
        let mut errors = ValidationErrors::default();
        check_email(&mut errors, &self.email);
        check_password(&mut errors, "password", &self.password);
        check_display_name(&mut errors, &self.display_name);
        errors.finish()
    }
}

/// Body of `POST /auth/login`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LoginRequest {
    /// Login email address.
    #[cfg_attr(feature = "openapi", schema(example = "ada@example.org"))]
    pub email: String,
    /// Account password.
    #[cfg_attr(feature = "openapi", schema(example = "analytical-engine-1843"))]
    pub password: String,
}

/// Body of `POST /auth/refresh`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RefreshRequest {
    /// The refresh token from the last login or refresh. It is single-use.
    pub refresh_token: String,
}

/// Body of `POST /auth/logout`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LogoutRequest {
    /// The refresh token of the session to end.
    pub refresh_token: String,
    /// Also revoke every other session of the user.
    #[serde(default)]
    pub all_sessions: bool,
}

/// Tokens issued by login, registration, and refresh.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AuthResponse {
    /// Short-lived JWT for the `Authorization: Bearer` header.
    pub access_token: String,
    /// Always `Bearer`.
    #[cfg_attr(feature = "openapi", schema(example = "Bearer"))]
    pub token_type: String,
    /// Access token lifetime in seconds.
    #[cfg_attr(feature = "openapi", schema(example = 900))]
    pub expires_in: i64,
    /// Opaque, single-use token for `POST /auth/refresh`.
    pub refresh_token: String,
    /// Refresh token lifetime in seconds.
    #[cfg_attr(feature = "openapi", schema(example = 2_592_000))]
    pub refresh_expires_in: i64,
    /// The authenticated user.
    pub user: User,
}

/// Body of `PATCH /auth/me`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UpdateProfileRequest {
    /// New display name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// New login email address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
}

impl UpdateProfileRequest {
    /// Validates the provided fields.
    pub fn validate(&self) -> Result<(), ValidationErrors> {
        let mut errors = ValidationErrors::default();
        if let Some(name) = &self.display_name {
            check_display_name(&mut errors, name);
        }
        if let Some(email) = &self.email {
            check_email(&mut errors, email);
        }
        errors.finish()
    }
}

/// Body of `POST /auth/change-password`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ChangePasswordRequest {
    /// The current password.
    pub current_password: String,
    /// The new password.
    pub new_password: String,
}

impl ChangePasswordRequest {
    /// Validates the new password.
    pub fn validate(&self) -> Result<(), ValidationErrors> {
        let mut errors = ValidationErrors::default();
        check_password(&mut errors, "new_password", &self.new_password);
        if self.current_password == self.new_password {
            errors.add("new_password", "must differ from the current password");
        }
        errors.finish()
    }
}

// ---------------------------------------------------------------------------
// Projects
// ---------------------------------------------------------------------------

/// A project with task progress.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ProjectResponse {
    /// Unique identifier.
    pub id: Uuid,
    /// Display name.
    pub name: String,
    /// Longer description.
    pub description: String,
    /// Hex color.
    #[cfg_attr(feature = "openapi", schema(example = "#2F7044"))]
    pub color: String,
    /// Non-cancelled tasks in the project.
    pub task_count: i64,
    /// Completed tasks in the project.
    pub completed_task_count: i64,
    /// Creation time.
    pub created_at: DateTime<Utc>,
    /// Last modification time.
    pub updated_at: DateTime<Utc>,
}

/// Body of `POST /projects`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CreateProjectRequest {
    /// Client-generated identifier, used by offline clients. Generated when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Uuid>,
    /// Display name.
    #[cfg_attr(feature = "openapi", schema(example = "Website relaunch"))]
    pub name: String,
    /// Longer description.
    #[serde(default)]
    pub description: String,
    /// Hex color; defaults to `#2F7044`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

impl CreateProjectRequest {
    /// Validates every field.
    pub fn validate(&self) -> Result<(), ValidationErrors> {
        let mut errors = ValidationErrors::default();
        check_title(&mut errors, "name", &self.name, MAX_TITLE_LEN);
        check_description(&mut errors, "description", &self.description);
        if let Some(color) = &self.color {
            check_color(&mut errors, "color", color);
        }
        errors.finish()
    }
}

/// Body of `PATCH /projects/{id}`; omitted fields are unchanged.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UpdateProjectRequest {
    /// New name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// New description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// New hex color.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

impl UpdateProjectRequest {
    /// Validates the provided fields.
    pub fn validate(&self) -> Result<(), ValidationErrors> {
        let mut errors = ValidationErrors::default();
        if let Some(name) = &self.name {
            check_title(&mut errors, "name", name, MAX_TITLE_LEN);
        }
        if let Some(description) = &self.description {
            check_description(&mut errors, "description", description);
        }
        if let Some(color) = &self.color {
            check_color(&mut errors, "color", color);
        }
        errors.finish()
    }
}

// ---------------------------------------------------------------------------
// Tags
// ---------------------------------------------------------------------------

/// Body of `POST /tags`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CreateTagRequest {
    /// Client-generated identifier. Generated when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Uuid>,
    /// Name, unique per user ignoring case.
    #[cfg_attr(feature = "openapi", schema(example = "errands"))]
    pub name: String,
    /// Hex color; defaults to `#64748B`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

impl CreateTagRequest {
    /// Validates every field.
    pub fn validate(&self) -> Result<(), ValidationErrors> {
        let mut errors = ValidationErrors::default();
        check_title(&mut errors, "name", &self.name, MAX_TAG_LEN);
        if let Some(color) = &self.color {
            check_color(&mut errors, "color", color);
        }
        errors.finish()
    }
}

/// Body of `PATCH /tags/{id}`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UpdateTagRequest {
    /// New name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// New hex color.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

impl UpdateTagRequest {
    /// Validates the provided fields.
    pub fn validate(&self) -> Result<(), ValidationErrors> {
        let mut errors = ValidationErrors::default();
        if let Some(name) = &self.name {
            check_title(&mut errors, "name", name, MAX_TAG_LEN);
        }
        if let Some(color) = &self.color {
            check_color(&mut errors, "color", color);
        }
        errors.finish()
    }
}

// ---------------------------------------------------------------------------
// Tasks
// ---------------------------------------------------------------------------

/// A task as returned by the API.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TaskResponse {
    /// Unique identifier.
    pub id: Uuid,
    /// Short summary.
    pub title: String,
    /// Longer notes.
    pub description: String,
    /// Due day.
    pub due_date: Option<NaiveDate>,
    /// Due time of day (`HH:MM:SS`).
    #[cfg_attr(feature = "openapi", schema(value_type = Option<String>, example = "17:30:00"))]
    pub due_time: Option<NaiveTime>,
    /// Importance.
    pub priority: Priority,
    /// Lifecycle state.
    pub status: TaskStatus,
    /// Owning project.
    pub project_id: Option<Uuid>,
    /// Attached tags.
    pub tags: Vec<Tag>,
    /// Checklist items.
    pub subtasks: Vec<Subtask>,
    /// Completion time.
    pub completed_at: Option<DateTime<Utc>>,
    /// Creation time.
    pub created_at: DateTime<Utc>,
    /// Last modification time.
    pub updated_at: DateTime<Utc>,
}

/// Body of `POST /tasks`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CreateTaskRequest {
    /// Client-generated identifier. Generated when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Uuid>,
    /// Short summary.
    #[cfg_attr(feature = "openapi", schema(example = "Draft quarterly report"))]
    pub title: String,
    /// Longer notes.
    #[serde(default)]
    pub description: String,
    /// Due day (`YYYY-MM-DD`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due_date: Option<NaiveDate>,
    /// Due time (`HH:MM:SS`); requires `due_date`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<String>, example = "17:30:00"))]
    pub due_time: Option<NaiveTime>,
    /// Importance; defaults to `normal`.
    #[serde(default)]
    pub priority: Priority,
    /// Lifecycle state; defaults to `todo`.
    #[serde(default)]
    pub status: TaskStatus,
    /// Owning project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<Uuid>,
    /// Tags to attach.
    #[serde(default)]
    pub tag_ids: Vec<Uuid>,
}

impl CreateTaskRequest {
    /// Validates every field.
    pub fn validate(&self) -> Result<(), ValidationErrors> {
        let mut errors = ValidationErrors::default();
        check_title(&mut errors, "title", &self.title, MAX_TITLE_LEN);
        check_description(&mut errors, "description", &self.description);
        check_due(&mut errors, self.due_date, self.due_time);
        if self.tag_ids.len() > MAX_TAGS_PER_TASK {
            errors.add(
                "tag_ids",
                format!("must contain at most {MAX_TAGS_PER_TASK} tags"),
            );
        }
        errors.finish()
    }
}

/// Body of `PATCH /tasks/{id}`.
///
/// Omitted fields are unchanged. `due_date`, `due_time`, and `project_id`
/// accept `null` to clear the value. `tag_ids` replaces the full tag set.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UpdateTaskRequest {
    /// New summary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// New notes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// New due day, or `null` to clear.
    #[serde(
        default,
        deserialize_with = "nullable",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<NaiveDate>, nullable))]
    pub due_date: Option<Option<NaiveDate>>,
    /// New due time, or `null` to clear.
    #[serde(
        default,
        deserialize_with = "nullable",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<String>, nullable))]
    pub due_time: Option<Option<NaiveTime>>,
    /// New importance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
    /// New lifecycle state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<TaskStatus>,
    /// New project, or `null` to move the task to the Inbox.
    #[serde(
        default,
        deserialize_with = "nullable",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<Uuid>, nullable))]
    pub project_id: Option<Option<Uuid>>,
    /// Replacement tag set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag_ids: Option<Vec<Uuid>>,
}

impl UpdateTaskRequest {
    /// Validates the provided fields.
    pub fn validate(&self) -> Result<(), ValidationErrors> {
        let mut errors = ValidationErrors::default();
        if let Some(title) = &self.title {
            check_title(&mut errors, "title", title, MAX_TITLE_LEN);
        }
        if let Some(description) = &self.description {
            check_description(&mut errors, "description", description);
        }
        if let (Some(None), Some(Some(_))) = (self.due_date, self.due_time) {
            errors.add("due_time", "requires a due date");
        }
        if self
            .tag_ids
            .as_ref()
            .is_some_and(|tags| tags.len() > MAX_TAGS_PER_TASK)
        {
            errors.add(
                "tag_ids",
                format!("must contain at most {MAX_TAGS_PER_TASK} tags"),
            );
        }
        errors.finish()
    }
}

// ---------------------------------------------------------------------------
// Subtasks
// ---------------------------------------------------------------------------

/// Body of `POST /tasks/{id}/subtasks`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CreateSubtaskRequest {
    /// Client-generated identifier. Generated when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Uuid>,
    /// Short description of the step.
    #[cfg_attr(feature = "openapi", schema(example = "Collect figures"))]
    pub title: String,
    /// Whether the step is already done.
    #[serde(default)]
    pub completed: bool,
    /// Display order; appended at the end when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<i32>,
}

impl CreateSubtaskRequest {
    /// Validates every field.
    pub fn validate(&self) -> Result<(), ValidationErrors> {
        let mut errors = ValidationErrors::default();
        check_title(&mut errors, "title", &self.title, MAX_TITLE_LEN);
        if self.position.is_some_and(|position| position < 0) {
            errors.add("position", "must not be negative");
        }
        errors.finish()
    }
}

/// Body of `PATCH /subtasks/{id}`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UpdateSubtaskRequest {
    /// New title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// New completion state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed: Option<bool>,
    /// New display order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<i32>,
}

impl UpdateSubtaskRequest {
    /// Validates the provided fields.
    pub fn validate(&self) -> Result<(), ValidationErrors> {
        let mut errors = ValidationErrors::default();
        if let Some(title) = &self.title {
            check_title(&mut errors, "title", title, MAX_TITLE_LEN);
        }
        if self.position.is_some_and(|position| position < 0) {
            errors.add("position", "must not be negative");
        }
        errors.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patch_distinguishes_absent_from_null() {
        let absent: UpdateTaskRequest = serde_json::from_str(r#"{"title":"New"}"#).unwrap();
        assert_eq!(absent.due_date, None);
        assert_eq!(absent.project_id, None);

        let cleared: UpdateTaskRequest =
            serde_json::from_str(r#"{"due_date":null,"project_id":null}"#).unwrap();
        assert_eq!(cleared.due_date, Some(None));
        assert_eq!(cleared.project_id, Some(None));

        let set: UpdateTaskRequest = serde_json::from_str(r#"{"due_date":"2026-04-01"}"#).unwrap();
        assert_eq!(set.due_date, Some(NaiveDate::from_ymd_opt(2026, 4, 1)));
    }

    #[test]
    fn patch_serialization_round_trips_null() {
        let request = UpdateTaskRequest {
            project_id: Some(None),
            ..Default::default()
        };
        let json = serde_json::to_string(&request).unwrap();
        assert_eq!(json, r#"{"project_id":null}"#);
        let back: UpdateTaskRequest = serde_json::from_str(&json).unwrap();
        assert_eq!(back.project_id, Some(None));
    }

    #[test]
    fn create_task_defaults_and_validation() {
        let request: CreateTaskRequest = serde_json::from_str(r#"{"title":"Ship it"}"#).unwrap();
        assert_eq!(request.priority, Priority::Normal);
        assert_eq!(request.status, TaskStatus::Todo);
        assert!(request.validate().is_ok());

        let invalid: CreateTaskRequest =
            serde_json::from_str(r#"{"title":" ","due_time":"10:00:00"}"#).unwrap();
        let errors = invalid.validate().unwrap_err();
        assert!(errors.has("title") && errors.has("due_time"));
    }

    #[test]
    fn clearing_due_date_while_setting_time_is_rejected() {
        let request: UpdateTaskRequest =
            serde_json::from_str(r#"{"due_date":null,"due_time":"09:00:00"}"#).unwrap();
        assert!(request.validate().unwrap_err().has("due_time"));
    }

    #[test]
    fn change_password_requires_a_new_value() {
        let request = ChangePasswordRequest {
            current_password: "same-pass-1".into(),
            new_password: "same-pass-1".into(),
        };
        assert!(request.validate().unwrap_err().has("new_password"));
    }
}
