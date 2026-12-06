//! Conversions between domain values and their SQLite text representation.

use chrono::{DateTime, NaiveDate, NaiveTime, SecondsFormat, Utc};
use rusqlite::Row;
use softfern_tasks_shared::{Priority, TaskStatus};
use uuid::Uuid;

use crate::{DbError, DbResult};

pub(crate) fn now() -> DateTime<Utc> {
    // Truncate to microseconds so values survive a text round trip unchanged.
    let now = Utc::now();
    DateTime::from_timestamp_micros(now.timestamp_micros()).unwrap_or(now)
}

pub(crate) fn ts(value: DateTime<Utc>) -> String {
    value.to_rfc3339_opts(SecondsFormat::Micros, true)
}

pub(crate) fn date(value: NaiveDate) -> String {
    value.format("%Y-%m-%d").to_string()
}

pub(crate) fn time(value: NaiveTime) -> String {
    value.format("%H:%M:%S").to_string()
}

fn corrupt(column: &'static str, value: &str) -> DbError {
    DbError::Corrupt {
        column,
        value: value.to_owned(),
    }
}

pub(crate) fn parse_uuid(column: &'static str, value: &str) -> DbResult<Uuid> {
    Uuid::parse_str(value).map_err(|_| corrupt(column, value))
}

pub(crate) fn parse_ts(column: &'static str, value: &str) -> DbResult<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .map(|value| value.with_timezone(&Utc))
        .map_err(|_| corrupt(column, value))
}

pub(crate) fn parse_date(column: &'static str, value: &str) -> DbResult<NaiveDate> {
    NaiveDate::parse_from_str(value, "%Y-%m-%d").map_err(|_| corrupt(column, value))
}

pub(crate) fn parse_time(column: &'static str, value: &str) -> DbResult<NaiveTime> {
    NaiveTime::parse_from_str(value, "%H:%M:%S").map_err(|_| corrupt(column, value))
}

pub(crate) fn parse_priority(value: i64) -> DbResult<Priority> {
    Priority::from_rank(value).ok_or_else(|| corrupt("priority", &value.to_string()))
}

pub(crate) fn parse_status(value: &str) -> DbResult<TaskStatus> {
    value.parse().map_err(|_| corrupt("status", value))
}

/// Reads a text column by name.
pub(crate) fn text(row: &Row<'_>, column: &str) -> rusqlite::Result<String> {
    row.get(column)
}

/// Reads a nullable text column by name.
pub(crate) fn opt_text(row: &Row<'_>, column: &str) -> rusqlite::Result<Option<String>> {
    row.get(column)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_round_trip_and_sort_lexically() {
        let earlier = now();
        let later = earlier + chrono::Duration::milliseconds(5);
        assert_eq!(parse_ts("t", &ts(earlier)).unwrap(), earlier);
        assert!(ts(earlier) < ts(later));
    }

    #[test]
    fn corrupt_values_are_reported() {
        assert!(matches!(
            parse_uuid("id", "nope"),
            Err(DbError::Corrupt { column: "id", .. })
        ));
        assert!(parse_priority(7).is_err());
        assert!(parse_status("done").is_err());
        assert!(parse_date("due_date", "2026-13-01").is_err());
    }
}
