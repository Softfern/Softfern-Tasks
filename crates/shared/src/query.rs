//! Task search, filter, and sort options understood by both storage layers.

use std::fmt;
use std::str::FromStr;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::ParseEnumError;
use crate::model::{Priority, TaskStatus};

/// Which tasks to include by status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StatusFilter {
    /// Every status.
    #[default]
    Any,
    /// Todo and in-progress tasks.
    Open,
    /// Exactly one status.
    Only(TaskStatus),
}

impl StatusFilter {
    /// Returns whether `status` passes the filter.
    #[must_use]
    pub fn matches(self, status: TaskStatus) -> bool {
        match self {
            Self::Any => true,
            Self::Open => status.is_open(),
            Self::Only(expected) => status == expected,
        }
    }
}

impl FromStr for StatusFilter {
    type Err = ParseEnumError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "" | "any" | "all" => Ok(Self::Any),
            "open" => Ok(Self::Open),
            other => other
                .parse::<TaskStatus>()
                .map(Self::Only)
                .map_err(|_| ParseEnumError::new("status filter", value)),
        }
    }
}

/// Which tasks to include by project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ProjectFilter {
    /// Every project, including tasks without one.
    #[default]
    Any,
    /// Only tasks without a project (the Inbox).
    NoProject,
    /// Only tasks in the given project.
    Project(Uuid),
}

impl FromStr for ProjectFilter {
    type Err = ParseEnumError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim() {
            "" | "any" => Ok(Self::Any),
            "none" | "inbox" => Ok(Self::NoProject),
            other => Uuid::parse_str(other)
                .map(Self::Project)
                .map_err(|_| ParseEnumError::new("project filter", value)),
        }
    }
}

/// Which tasks to include by due date.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DueFilter {
    /// Every due date, including none.
    #[default]
    Any,
    /// Open tasks due before today.
    Overdue,
    /// Tasks due today.
    Today,
    /// Tasks due after today, up to and including `today + days`.
    Upcoming {
        /// How many days ahead to look.
        days: u32,
    },
    /// Tasks with no due date.
    NoDate,
    /// Tasks due within an inclusive range; either bound may be open.
    Range {
        /// Earliest due date, inclusive.
        from: Option<NaiveDate>,
        /// Latest due date, inclusive.
        to: Option<NaiveDate>,
    },
}

impl DueFilter {
    /// The default look-ahead for upcoming tasks.
    pub const UPCOMING_DAYS: u32 = 7;

    /// Returns whether a task with `due` and `status` passes the filter.
    #[must_use]
    pub fn matches(self, due: Option<NaiveDate>, status: TaskStatus, today: NaiveDate) -> bool {
        match self {
            Self::Any => true,
            Self::Overdue => status.is_open() && due.is_some_and(|date| date < today),
            Self::Today => due == Some(today),
            Self::Upcoming { days } => due.is_some_and(|date| {
                date > today && date <= today + chrono::Days::new(u64::from(days))
            }),
            Self::NoDate => due.is_none(),
            Self::Range { from, to } => due.is_some_and(|date| {
                from.is_none_or(|from| date >= from) && to.is_none_or(|to| date <= to)
            }),
        }
    }
}

/// The field tasks are ordered by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum TaskSort {
    /// Creation time.
    #[default]
    CreatedAt,
    /// Last modification time.
    UpdatedAt,
    /// Due date; tasks without one sort last.
    DueDate,
    /// Priority rank.
    Priority,
    /// Title, case-insensitive.
    Title,
}

impl TaskSort {
    /// Every sort key.
    pub const ALL: [Self; 5] = [
        Self::CreatedAt,
        Self::UpdatedAt,
        Self::DueDate,
        Self::Priority,
        Self::Title,
    ];

    /// The machine-readable identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CreatedAt => "created_at",
            Self::UpdatedAt => "updated_at",
            Self::DueDate => "due_date",
            Self::Priority => "priority",
            Self::Title => "title",
        }
    }

    /// The human-readable label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::CreatedAt => "Date created",
            Self::UpdatedAt => "Last updated",
            Self::DueDate => "Due date",
            Self::Priority => "Priority",
            Self::Title => "Title",
        }
    }

    /// The direction that reads most naturally for this key.
    #[must_use]
    pub const fn natural_order(self) -> SortOrder {
        match self {
            Self::CreatedAt | Self::UpdatedAt | Self::Priority => SortOrder::Desc,
            Self::DueDate | Self::Title => SortOrder::Asc,
        }
    }
}

impl fmt::Display for TaskSort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

impl FromStr for TaskSort {
    type Err = ParseEnumError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|sort| sort.as_str() == value.trim())
            .ok_or_else(|| ParseEnumError::new("sort field", value))
    }
}

/// Sort direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum SortOrder {
    /// Smallest first.
    Asc,
    /// Largest first.
    #[default]
    Desc,
}

impl SortOrder {
    /// The SQL keyword for this direction.
    #[must_use]
    pub const fn sql(self) -> &'static str {
        match self {
            Self::Asc => "ASC",
            Self::Desc => "DESC",
        }
    }
}

impl FromStr for SortOrder {
    type Err = ParseEnumError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "asc" => Ok(Self::Asc),
            "desc" => Ok(Self::Desc),
            _ => Err(ParseEnumError::new("sort order", value)),
        }
    }
}

/// A complete task query.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TaskQuery {
    /// Case-insensitive text matched against title and description.
    pub search: Option<String>,
    /// Status filter.
    pub status: StatusFilter,
    /// Exact priority, if any.
    pub priority: Option<Priority>,
    /// Project filter.
    pub project: ProjectFilter,
    /// Tasks must carry every one of these tags.
    pub tag_ids: Vec<Uuid>,
    /// Due date filter.
    pub due: DueFilter,
    /// Sort key.
    pub sort: TaskSort,
    /// Sort direction.
    pub order: SortOrder,
}

impl TaskQuery {
    /// Returns the trimmed search text, if it is not empty.
    #[must_use]
    pub fn search_text(&self) -> Option<&str> {
        self.search
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
    }
}

/// Escapes `%`, `_`, and `\` so user input is matched literally by `LIKE`.
///
/// Use together with `ESCAPE '\'` in the SQL statement.
#[must_use]
pub fn like_pattern(text: &str) -> String {
    let mut pattern = String::with_capacity(text.len() + 2);
    pattern.push('%');
    for character in text.chars() {
        if matches!(character, '%' | '_' | '\\') {
            pattern.push('\\');
        }
        pattern.push(character);
    }
    pattern.push('%');
    pattern
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_parse_from_query_strings() {
        assert_eq!("open".parse::<StatusFilter>().unwrap(), StatusFilter::Open);
        assert_eq!(
            "completed".parse::<StatusFilter>().unwrap(),
            StatusFilter::Only(TaskStatus::Completed)
        );
        assert_eq!(
            "none".parse::<ProjectFilter>().unwrap(),
            ProjectFilter::NoProject
        );
        assert!("not-a-uuid".parse::<ProjectFilter>().is_err());
        assert_eq!("due_date".parse::<TaskSort>().unwrap(), TaskSort::DueDate);
        assert_eq!("ASC".parse::<SortOrder>().unwrap(), SortOrder::Asc);
    }

    #[test]
    fn due_filter_windows() {
        let today = NaiveDate::from_ymd_opt(2026, 5, 1).unwrap();
        let in_three = NaiveDate::from_ymd_opt(2026, 5, 4).unwrap();
        let in_ten = NaiveDate::from_ymd_opt(2026, 5, 11).unwrap();
        let upcoming = DueFilter::Upcoming { days: 7 };
        assert!(upcoming.matches(Some(in_three), TaskStatus::Todo, today));
        assert!(!upcoming.matches(Some(in_ten), TaskStatus::Todo, today));
        assert!(!upcoming.matches(Some(today), TaskStatus::Todo, today));
        let range = DueFilter::Range {
            from: Some(today),
            to: None,
        };
        assert!(range.matches(Some(in_ten), TaskStatus::Todo, today));
        assert!(!range.matches(None, TaskStatus::Todo, today));
    }

    #[test]
    fn like_pattern_escapes_wildcards() {
        assert_eq!(like_pattern("50%_off\\"), "%50\\%\\_off\\\\%");
    }
}
