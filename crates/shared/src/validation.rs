//! Validation rules applied identically by the desktop app and the API.

use chrono::{NaiveDate, NaiveTime};

use crate::error::ValidationErrors;

/// Maximum task, subtask, and project title length in characters.
pub const MAX_TITLE_LEN: usize = 200;
/// Maximum tag name length in characters.
pub const MAX_TAG_LEN: usize = 50;
/// Maximum description length in characters.
pub const MAX_DESCRIPTION_LEN: usize = 10_000;
/// Maximum number of tags on one task.
pub const MAX_TAGS_PER_TASK: usize = 20;
/// Minimum password length in characters.
pub const MIN_PASSWORD_LEN: usize = 8;
/// Maximum password length in characters; bounds hashing cost.
pub const MAX_PASSWORD_LEN: usize = 128;
/// Maximum display name length in characters.
pub const MAX_DISPLAY_NAME_LEN: usize = 100;
/// Maximum email length, per RFC 5321.
pub const MAX_EMAIL_LEN: usize = 254;

/// Default project color, the Softfern fern green.
pub const DEFAULT_PROJECT_COLOR: &str = "#2F7044";
/// Default tag color.
pub const DEFAULT_TAG_COLOR: &str = "#64748B";

/// Colors offered by the desktop color picker.
pub const COLOR_CHOICES: [&str; 10] = [
    "#2F7044", "#0F766E", "#2563EB", "#4F46E5", "#7C3AED", "#BE185D", "#DC2626", "#EA580C",
    "#CA8A04", "#64748B",
];

/// Validates a required, single-line name such as a task title.
pub fn check_title(errors: &mut ValidationErrors, field: &str, value: &str, max: usize) {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        errors.add(field, "must not be empty");
    } else if trimmed.chars().count() > max {
        errors.add(field, format!("must be at most {max} characters"));
    } else if trimmed.chars().any(char::is_control) {
        errors.add(field, "must not contain control characters");
    }
}

/// Validates an optional multi-line description.
pub fn check_description(errors: &mut ValidationErrors, field: &str, value: &str) {
    if value.chars().count() > MAX_DESCRIPTION_LEN {
        errors.add(
            field,
            format!("must be at most {MAX_DESCRIPTION_LEN} characters"),
        );
    }
}

/// Returns whether `value` is a `#RRGGBB` hex color.
#[must_use]
pub fn is_hex_color(value: &str) -> bool {
    value.len() == 7
        && value.starts_with('#')
        && value[1..]
            .chars()
            .all(|character| character.is_ascii_hexdigit())
}

/// Validates a `#RRGGBB` color.
pub fn check_color(errors: &mut ValidationErrors, field: &str, value: &str) {
    if !is_hex_color(value) {
        errors.add(field, "must be a hex color such as #2F7044");
    }
}

/// Validates that a due time is only set together with a due date.
pub fn check_due(errors: &mut ValidationErrors, date: Option<NaiveDate>, time: Option<NaiveTime>) {
    if time.is_some() && date.is_none() {
        errors.add("due_time", "requires a due date");
    }
}

/// Performs a pragmatic email syntax check.
///
/// Full RFC 5322 validation is intentionally not attempted; the address must
/// have one `@`, a non-empty local part, and a dotted domain without spaces.
#[must_use]
pub fn is_valid_email(value: &str) -> bool {
    let value = value.trim();
    if value.len() > MAX_EMAIL_LEN || value.chars().any(char::is_whitespace) {
        return false;
    }
    let Some((local, domain)) = value.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !domain.contains('@')
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !domain.contains("..")
}

/// Validates an email address.
pub fn check_email(errors: &mut ValidationErrors, value: &str) {
    if !is_valid_email(value) {
        errors.add("email", "must be a valid email address");
    }
}

/// Validates a new password.
pub fn check_password(errors: &mut ValidationErrors, field: &str, value: &str) {
    let length = value.chars().count();
    if length < MIN_PASSWORD_LEN {
        errors.add(
            field,
            format!("must be at least {MIN_PASSWORD_LEN} characters"),
        );
    } else if length > MAX_PASSWORD_LEN {
        errors.add(
            field,
            format!("must be at most {MAX_PASSWORD_LEN} characters"),
        );
    } else if !value.chars().any(char::is_alphabetic) || !value.chars().any(|c| !c.is_alphabetic())
    {
        errors.add(field, "must contain a letter and a digit or symbol");
    }
}

/// Validates a display name.
pub fn check_display_name(errors: &mut ValidationErrors, value: &str) {
    check_title(errors, "display_name", value, MAX_DISPLAY_NAME_LEN);
}

/// Normalizes an email address for storage and lookup.
#[must_use]
pub fn normalize_email(value: &str) -> String {
    value.trim().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_trimmed_and_bounded() {
        let mut errors = ValidationErrors::default();
        check_title(&mut errors, "title", "   ", MAX_TITLE_LEN);
        check_title(
            &mut errors,
            "name",
            &"x".repeat(MAX_TITLE_LEN + 1),
            MAX_TITLE_LEN,
        );
        check_title(&mut errors, "ok", "  Buy milk  ", MAX_TITLE_LEN);
        check_title(&mut errors, "ctrl", "bad\u{7}", MAX_TITLE_LEN);
        assert!(errors.has("title") && errors.has("name") && errors.has("ctrl"));
        assert!(!errors.has("ok"));
    }

    #[test]
    fn colors_must_be_six_digit_hex() {
        assert!(is_hex_color("#2f7044"));
        for bad in ["2F7044", "#2F704", "#2F70444", "#GGGGGG", ""] {
            assert!(!is_hex_color(bad), "{bad} should be rejected");
        }
        assert!(COLOR_CHOICES.iter().all(|color| is_hex_color(color)));
    }

    #[test]
    fn emails_require_local_part_and_dotted_domain() {
        assert!(is_valid_email("ada@example.org"));
        for bad in [
            "ada",
            "@example.org",
            "ada@example",
            "a b@example.org",
            "a@@b.org",
            "a@b..org",
        ] {
            assert!(!is_valid_email(bad), "{bad} should be rejected");
        }
        assert_eq!(normalize_email("  Ada@Example.ORG "), "ada@example.org");
    }

    #[test]
    fn passwords_need_length_and_variety() {
        let check = |value: &str| {
            let mut errors = ValidationErrors::default();
            check_password(&mut errors, "password", value);
            errors.is_empty()
        };
        assert!(check("correct horse 7"));
        assert!(!check("short1"));
        assert!(!check("onlyletters"));
        assert!(!check("12345678"));
        assert!(!check(&"a1".repeat(65)));
    }

    #[test]
    fn due_time_requires_date() {
        let mut errors = ValidationErrors::default();
        check_due(&mut errors, None, NaiveTime::from_hms_opt(9, 0, 0));
        assert!(errors.has("due_time"));
    }
}
