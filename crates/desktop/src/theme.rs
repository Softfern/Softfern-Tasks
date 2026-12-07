//! Builds the Softfern UI theme from the user's settings.
//!
//! All colours, spacing, and typography come from `softfern_core::ui`; this
//! module only selects the mode, accent, density, and accessibility options.

use softfern_core::ui::theme::{Accessibility, Radii, Spacing, Theme, ThemeMode, ThemePreference};
use softfern_tasks_shared::Priority;

use crate::config::{Appearance, ThemeChoice, parse_color};

/// Resolves the configured choice against the operating system mode.
#[must_use]
pub fn effective_mode(choice: ThemeChoice, system_dark: bool) -> ThemeMode {
    let preference = match choice {
        ThemeChoice::Light => ThemePreference::Light,
        ThemeChoice::Dark => ThemePreference::Dark,
        ThemeChoice::System => ThemePreference::System,
    };
    preference.resolve(if system_dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    })
}

/// Builds the theme for the current appearance settings.
#[must_use]
pub fn build(appearance: &Appearance, system_dark: bool) -> Theme {
    let mut theme = Theme::for_mode(effective_mode(appearance.theme, system_dark))
        .with_accent(parse_color(&appearance.accent));
    if appearance.compact {
        theme.spacing = Spacing {
            xs: 3.0,
            sm: 6.0,
            md: 9.0,
            lg: 12.0,
            xl: 18.0,
            xxl: 24.0,
            section: 32.0,
        };
        theme.radii = Radii {
            sm: 4.0,
            md: 6.0,
            lg: 9.0,
            xl: 12.0,
            pill: 999.0,
        };
    }
    theme.accessibility = Accessibility {
        high_contrast: appearance.high_contrast,
        ..theme.accessibility
    }
    .normalized();
    theme
}

/// The colour that marks a priority. Normal priority stays neutral so that
/// only tasks that need attention draw the eye.
#[must_use]
pub fn priority_color(theme: &Theme, priority: Priority) -> iced::Color {
    let palette = theme.ui_palette();
    match priority {
        Priority::Low => palette.text_muted,
        Priority::Normal => palette.text_secondary,
        Priority::High => palette.warning,
        Priority::Urgent => palette.danger,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_system_only_when_asked() {
        assert_eq!(effective_mode(ThemeChoice::System, true), ThemeMode::Dark);
        assert_eq!(effective_mode(ThemeChoice::System, false), ThemeMode::Light);
        assert_eq!(effective_mode(ThemeChoice::Light, true), ThemeMode::Light);
        assert_eq!(effective_mode(ThemeChoice::Dark, false), ThemeMode::Dark);
    }

    #[test]
    fn applies_accessibility_and_density() {
        let appearance = Appearance {
            theme: ThemeChoice::Light,
            compact: true,
            high_contrast: true,
            ..Appearance::default()
        };
        let theme = build(&appearance, false);
        assert!(theme.accessibility.high_contrast);
        assert_eq!(theme.spacing.md, 9.0);
        assert_eq!(theme.ui_palette().border, theme.palette.border_strong);
    }

    #[test]
    fn urgent_tasks_use_the_danger_colour() {
        let theme = build(&Appearance::default(), false);
        assert_eq!(
            priority_color(&theme, Priority::Urgent),
            theme.ui_palette().danger
        );
    }
}
