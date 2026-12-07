//! Core domain entities shared by the desktop application and the API.

use std::fmt;
use std::str::FromStr;

use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::ParseEnumError;

/// How important a task is.
///
/// The numeric rank is what both databases store, so that sorting by priority
/// is a plain integer comparison.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    /// Can wait.
    Low,
    /// The default priority.
    #[default]
    Normal,
    /// Should be done soon.
    High,
    /// Needs attention now.
    Urgent,
}

impl Priority {
    /// Every priority, from lowest to highest.
    pub const ALL: [Self; 4] = [Self::Low, Self::Normal, Self::High, Self::Urgent];

    /// The stable integer rank stored in the database (0–3).
    #[must_use]
    pub const fn rank(self) -> i16 {
        match self {
            Self::Low => 0,
            Self::Normal => 1,
            Self::High => 2,
            Self::Urgent => 3,
        }
    }

    /// Converts a stored rank back into a priority.
    #[must_use]
    pub const fn from_rank(rank: i64) -> Option<Self> {
        match rank {
            0 => Some(Self::Low),
            1 => Some(Self::Normal),
            2 => Some(Self::High),
            3 => Some(Self::Urgent),
            _ => None,
        }
    }

    /// The machine-readable identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Normal => "normal",
            Self::High => "high",
            Self::Urgent => "urgent",
        }
    }

    /// The human-readable label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::Normal => "Normal",
            Self::High => "High",
            Self::Urgent => "Urgent",
        }
    }
}

impl fmt::Display for Priority {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

impl FromStr for Priority {
    type Err = ParseEnumError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|priority| priority.as_str().eq_ignore_ascii_case(value.trim()))
            .ok_or_else(|| ParseEnumError::new("priority", value))
    }
}

/// Where a task is in its lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    /// Not started.
    #[default]
    Todo,
    /// Being worked on.
    InProgress,
    /// Done.
    Completed,
    /// No longer relevant.
    Cancelled,
}

impl TaskStatus {
    /// Every status in workflow order.
    pub const ALL: [Self; 4] = [
        Self::Todo,
        Self::InProgress,
        Self::Completed,
        Self::Cancelled,
    ];

    /// The machine-readable identifier stored in the database.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Todo => "todo",
            Self::InProgress => "in_progress",
            Self::Completed => "completed",
            Self::Cancelled => "cancelled",
        }
    }

    /// The human-readable label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Todo => "Todo",
            Self::InProgress => "In progress",
            Self::Completed => "Completed",
            Self::Cancelled => "Cancelled",
        }
    }

    /// Whether the task still needs work.
    #[must_use]
    pub const fn is_open(self) -> bool {
        matches!(self, Self::Todo | Self::InProgress)
    }
}

impl fmt::Display for TaskStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

impl FromStr for TaskStatus {
    type Err = ParseEnumError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|status| status.as_str().eq_ignore_ascii_case(value.trim()))
            .ok_or_else(|| ParseEnumError::new("status", value))
    }
}

/// A group of related tasks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Project {
    /// Unique identifier.
    pub id: Uuid,
    /// Display name.
    pub name: String,
    /// Optional longer description.
    pub description: String,
    /// Hex color in `#RRGGBB` form.
    #[cfg_attr(feature = "openapi", schema(example = "#2F7044"))]
    pub color: String,
    /// When the project was created.
    pub created_at: DateTime<Utc>,
    /// When the project was last changed.
    pub updated_at: DateTime<Utc>,
}

/// A label that can be attached to many tasks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Tag {
    /// Unique identifier.
    pub id: Uuid,
    /// Display name, unique per user (case-insensitive).
    pub name: String,
    /// Hex color in `#RRGGBB` form.
    #[cfg_attr(feature = "openapi", schema(example = "#3B82F6"))]
    pub color: String,
    /// When the tag was created.
    pub created_at: DateTime<Utc>,
    /// When the tag was last changed.
    pub updated_at: DateTime<Utc>,
}

/// A checklist item inside a task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Subtask {
    /// Unique identifier.
    pub id: Uuid,
    /// The task this subtask belongs to.
    pub task_id: Uuid,
    /// Short description of the step.
    pub title: String,
    /// Whether the step is done.
    pub completed: bool,
    /// Display order within the task, ascending.
    pub position: i32,
    /// When the subtask was created.
    pub created_at: DateTime<Utc>,
    /// When the subtask was last changed.
    pub updated_at: DateTime<Utc>,
}

/// A unit of work.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Task {
    /// Unique identifier.
    pub id: Uuid,
    /// Short summary.
    pub title: String,
    /// Optional longer notes.
    pub description: String,
    /// Optional calendar day the task is due.
    pub due_date: Option<NaiveDate>,
    /// Optional time of day; only meaningful together with `due_date`.
    #[cfg_attr(feature = "openapi", schema(value_type = Option<String>, example = "17:30:00"))]
    pub due_time: Option<NaiveTime>,
    /// Importance.
    pub priority: Priority,
    /// Lifecycle state.
    pub status: TaskStatus,
    /// The owning project, if any. Tasks without a project live in the Inbox.
    pub project_id: Option<Uuid>,
    /// Attached tags.
    pub tags: Vec<Tag>,
    /// Checklist items in display order.
    pub subtasks: Vec<Subtask>,
    /// When the task was completed, if it is completed.
    pub completed_at: Option<DateTime<Utc>>,
    /// When the task was created.
    pub created_at: DateTime<Utc>,
    /// When the task was last changed.
    pub updated_at: DateTime<Utc>,
}

impl Task {
    /// Whether the task is still open and its due date is before `today`.
    #[must_use]
    pub fn is_overdue(&self, today: NaiveDate) -> bool {
        self.status.is_open() && self.due_date.is_some_and(|due| due < today)
    }

    /// Whether the task is due on `today`.
    #[must_use]
    pub fn is_due_on(&self, today: NaiveDate) -> bool {
        self.due_date == Some(today)
    }

    /// The number of completed subtasks and the total number of subtasks.
    #[must_use]
    pub fn subtask_progress(&self) -> (usize, usize) {
        let done = self
            .subtasks
            .iter()
            .filter(|subtask| subtask.completed)
            .count();
        (done, self.subtasks.len())
    }
}

/// Aggregate counts shown on the dashboard.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskStats {
    /// All tasks.
    pub total: u32,
    /// Open tasks (todo or in progress).
    pub open: u32,
    /// Tasks in progress.
    pub in_progress: u32,
    /// Completed tasks.
    pub completed: u32,
    /// Cancelled tasks.
    pub cancelled: u32,
    /// Open tasks due before today.
    pub overdue: u32,
    /// Open tasks due today.
    pub due_today: u32,
    /// Tasks completed today.
    pub completed_today: u32,
}

impl TaskStats {
    /// The share of non-cancelled tasks that are completed, from 0.0 to 1.0.
    #[must_use]
    pub fn completion_rate(&self) -> f32 {
        let relevant = self.total.saturating_sub(self.cancelled);
        if relevant == 0 {
            0.0
        } else {
            self.completed as f32 / relevant as f32
        }
    }
}

/// Task progress for a project.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectProgress {
    /// Non-cancelled tasks in the project.
    pub total: u32,
    /// Completed tasks in the project.
    pub completed: u32,
}

impl ProjectProgress {
    /// Completed share from 0.0 to 1.0.
    #[must_use]
    pub fn ratio(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            self.completed as f32 / self.total as f32
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(status: TaskStatus, due: Option<NaiveDate>) -> Task {
        let now = Utc::now();
        Task {
            id: Uuid::new_v4(),
            title: "Write report".into(),
            description: String::new(),
            due_date: due,
            due_time: None,
            priority: Priority::Normal,
            status,
            project_id: None,
            tags: Vec::new(),
            subtasks: Vec::new(),
            completed_at: None,
            created_at: now,
            updated_at: now,
        }
    }

    #[test]
    fn priority_rank_round_trips_and_orders() {
        for priority in Priority::ALL {
            assert_eq!(Priority::from_rank(priority.rank().into()), Some(priority));
            assert_eq!(priority.as_str().parse::<Priority>().unwrap(), priority);
        }
        assert!(Priority::Urgent > Priority::High && Priority::Low < Priority::Normal);
        assert_eq!(Priority::from_rank(9), None);
        assert!("critical".parse::<Priority>().is_err());
    }

    #[test]
    fn status_parsing_accepts_case_and_whitespace() {
        assert_eq!(
            " In_Progress ".parse::<TaskStatus>().unwrap(),
            TaskStatus::InProgress
        );
        assert!("done".parse::<TaskStatus>().is_err());
    }

    #[test]
    fn overdue_only_applies_to_open_tasks() {
        let today = NaiveDate::from_ymd_opt(2026, 3, 10).unwrap();
        let yesterday = today.pred_opt().unwrap();
        assert!(task(TaskStatus::Todo, Some(yesterday)).is_overdue(today));
        assert!(task(TaskStatus::InProgress, Some(yesterday)).is_overdue(today));
        assert!(!task(TaskStatus::Completed, Some(yesterday)).is_overdue(today));
        assert!(!task(TaskStatus::Todo, Some(today)).is_overdue(today));
        assert!(!task(TaskStatus::Todo, None).is_overdue(today));
    }

    #[test]
    fn completion_rate_ignores_cancelled_tasks() {
        let stats = TaskStats {
            total: 5,
            completed: 2,
            cancelled: 1,
            ..TaskStats::default()
        };
        assert!((stats.completion_rate() - 0.5).abs() < f32::EPSILON);
        assert!(TaskStats::default().completion_rate().abs() < f32::EPSILON);
    }
}
