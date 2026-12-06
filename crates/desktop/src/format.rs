//! Human-friendly dates and parsing of typed dates and times.

use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveTime, Utc};

/// The user's local calendar date.
#[must_use]
pub fn today() -> NaiveDate {
    Local::now().date_naive()
}

/// The UTC instant at which the user's local day began.
#[must_use]
pub fn start_of_today() -> DateTime<Utc> {
    let now = Local::now();
    now.date_naive()
        .and_hms_opt(0, 0, 0)
        .and_then(|midnight| midnight.and_local_timezone(Local).earliest())
        .map_or_else(
            || now.with_timezone(&Utc),
            |local| local.with_timezone(&Utc),
        )
}

/// Describes a due date relative to `today`: "Today", "Tomorrow",
/// "Yesterday", a weekday within the next week, or a date.
#[must_use]
pub fn relative_date(date: NaiveDate, today: NaiveDate) -> String {
    let days = (date - today).num_days();
    match days {
        0 => "Today".into(),
        1 => "Tomorrow".into(),
        -1 => "Yesterday".into(),
        2..=6 => date.format("%A").to_string(),
        _ if date.year() == today.year() => date.format("%b %-d").to_string(),
        _ => date.format("%b %-d, %Y").to_string(),
    }
}

/// Formats a due date and optional time.
#[must_use]
pub fn due_label(date: NaiveDate, time: Option<NaiveTime>, today: NaiveDate) -> String {
    let day = relative_date(date, today);
    match time {
        Some(time) => format!("{day} {}", time.format("%H:%M")),
        None => day,
    }
}

/// Formats a timestamp in local time.
#[must_use]
pub fn timestamp(value: DateTime<Utc>) -> String {
    value
        .with_timezone(&Local)
        .format("%b %-d, %Y %H:%M")
        .to_string()
}

/// Parses a typed date. Accepts `YYYY-MM-DD`, `today`, `tomorrow`, and
/// `+N` (days from today). Empty input means no date.
///
/// # Errors
///
/// Returns a message describing the accepted formats.
pub fn parse_date(input: &str, today: NaiveDate) -> Result<Option<NaiveDate>, String> {
    let value = input.trim().to_ascii_lowercase();
    if value.is_empty() {
        return Ok(None);
    }
    let parsed = match value.as_str() {
        "today" => Some(today),
        "tomorrow" => today.succ_opt(),
        other => {
            if let Some(days) = other.strip_prefix('+') {
                days.parse::<u64>()
                    .ok()
                    .filter(|days| *days <= 3650)
                    .and_then(|days| today.checked_add_days(chrono::Days::new(days)))
            } else {
                NaiveDate::parse_from_str(other, "%Y-%m-%d").ok()
            }
        }
    };
    parsed
        .map(Some)
        .ok_or_else(|| "Use YYYY-MM-DD, today, tomorrow, or +days".to_owned())
}

/// Parses a typed time in 24-hour `HH:MM` form. Empty input means no time.
///
/// # Errors
///
/// Returns a message describing the accepted format.
pub fn parse_time(input: &str) -> Result<Option<NaiveTime>, String> {
    let value = input.trim();
    if value.is_empty() {
        return Ok(None);
    }
    NaiveTime::parse_from_str(value, "%H:%M")
        .map(Some)
        .map_err(|_| "Use 24-hour HH:MM".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(text: &str) -> NaiveDate {
        NaiveDate::parse_from_str(text, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn relative_dates() {
        let today = day("2026-03-10"); // a Tuesday
        assert_eq!(relative_date(today, today), "Today");
        assert_eq!(relative_date(day("2026-03-11"), today), "Tomorrow");
        assert_eq!(relative_date(day("2026-03-09"), today), "Yesterday");
        assert_eq!(relative_date(day("2026-03-13"), today), "Friday");
        assert_eq!(relative_date(day("2026-04-02"), today), "Apr 2");
        assert_eq!(relative_date(day("2027-01-05"), today), "Jan 5, 2027");
        assert_eq!(
            due_label(today, NaiveTime::from_hms_opt(9, 30, 0), today),
            "Today 09:30"
        );
    }

    #[test]
    fn parses_dates() {
        let today = day("2026-03-10");
        assert_eq!(parse_date("", today), Ok(None));
        assert_eq!(parse_date("Today", today), Ok(Some(today)));
        assert_eq!(parse_date("tomorrow", today), Ok(Some(day("2026-03-11"))));
        assert_eq!(parse_date("+7", today), Ok(Some(day("2026-03-17"))));
        assert_eq!(parse_date("2026-12-24", today), Ok(Some(day("2026-12-24"))));
        assert!(parse_date("24/12/2026", today).is_err());
        assert!(parse_date("+99999", today).is_err());
    }

    #[test]
    fn parses_times() {
        assert_eq!(parse_time(" "), Ok(None));
        assert_eq!(parse_time("07:05"), Ok(NaiveTime::from_hms_opt(7, 5, 0)));
        assert!(parse_time("25:00").is_err());
        assert!(parse_time("7pm").is_err());
    }
}
