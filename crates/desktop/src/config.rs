//! Persistent user preferences, stored with `softfern-config`.
//!
//! Loading never fails the application: a missing file yields defaults and a
//! corrupt file is preserved as a backup while defaults are used.

use std::path::Path;

use serde::{Deserialize, Serialize};
use softfern_core::config::{
    ConfigError, ConfigFormat, ConfigManager, ConfigSchema, ConfigValidationError,
};
use softfern_tasks_shared::Priority;

/// Light, dark, or follow the operating system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeChoice {
    /// Always light.
    Light,
    /// Always dark.
    Dark,
    /// Follow the operating system.
    #[default]
    System,
}

impl ThemeChoice {
    /// Every choice, in display order.
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];
}

impl std::fmt::Display for ThemeChoice {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Light => "Light",
            Self::Dark => "Dark",
            Self::System => "System",
        })
    }
}

/// The view shown at startup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartView {
    /// Overview with statistics.
    #[default]
    Dashboard,
    /// Tasks without a project.
    Inbox,
    /// Tasks due today or overdue.
    Today,
    /// Tasks due in the next days.
    Upcoming,
    /// Every task.
    AllTasks,
}

impl StartView {
    /// Every choice, in display order.
    pub const ALL: [Self; 5] = [
        Self::Dashboard,
        Self::Inbox,
        Self::Today,
        Self::Upcoming,
        Self::AllTasks,
    ];
}

impl std::fmt::Display for StartView {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Dashboard => "Dashboard",
            Self::Inbox => "Inbox",
            Self::Today => "Today",
            Self::Upcoming => "Upcoming",
            Self::AllTasks => "All tasks",
        })
    }
}

/// Appearance preferences.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    /// Colour scheme.
    pub theme: ThemeChoice,
    /// Accent colour as `#RRGGBB`.
    pub accent: String,
    /// Tighter spacing.
    pub compact: bool,
    /// Stronger borders and text contrast.
    pub high_contrast: bool,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::System,
            accent: "#2F7044".into(),
            compact: false,
            high_contrast: false,
        }
    }
}

/// Task behaviour preferences.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TaskPreferences {
    /// Priority for new tasks.
    pub default_priority: Priority,
    /// View shown at startup.
    pub default_view: StartView,
    /// Ask before deleting tasks, projects, and tags.
    pub confirm_delete: bool,
    /// Show completed and cancelled tasks in task lists.
    pub show_completed: bool,
}

impl Default for TaskPreferences {
    fn default() -> Self {
        Self {
            default_priority: Priority::Normal,
            default_view: StartView::Dashboard,
            confirm_delete: true,
            show_completed: false,
        }
    }
}

/// Synchronization preferences.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncPreferences {
    /// Base URL of the Softfern Tasks API, without `/api/v1`.
    pub server_url: String,
    /// Synchronize periodically while signed in.
    pub auto_sync: bool,
    /// Minutes between automatic synchronizations.
    pub interval_minutes: u32,
}

impl Default for SyncPreferences {
    fn default() -> Self {
        Self {
            server_url: "http://localhost:8080".into(),
            auto_sync: true,
            interval_minutes: 5,
        }
    }
}

/// Every persisted preference.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Appearance.
    pub appearance: Appearance,
    /// Task behaviour.
    pub tasks: TaskPreferences,
    /// Synchronization.
    pub sync: SyncPreferences,
}

impl ConfigSchema for Settings {
    const CURRENT_VERSION: u64 = 1;

    fn validate(&self) -> Result<(), ConfigValidationError> {
        if !softfern_tasks_shared::validation::is_hex_color(&self.appearance.accent) {
            return Err(ConfigValidationError::new(
                "appearance.accent must be a #RRGGBB colour",
            ));
        }
        if !(1..=1440).contains(&self.sync.interval_minutes) {
            return Err(ConfigValidationError::new(
                "sync.interval_minutes must be between 1 and 1440",
            ));
        }
        Ok(())
    }
}

/// Loads and saves [`Settings`].
pub struct SettingsStore {
    manager: ConfigManager<Settings>,
}

impl SettingsStore {
    /// Creates a store for the given file.
    #[must_use]
    pub fn new(path: &Path) -> Self {
        Self {
            manager: ConfigManager::new(path, ConfigFormat::Json, Settings::default()),
        }
    }

    /// Loads settings. Problems are logged and defaults are returned.
    #[must_use]
    pub fn load(&self) -> Settings {
        match self.manager.load() {
            Ok(loaded) => {
                if let Some(error) = &loaded.recovered_error {
                    tracing::warn!(%error, "settings were invalid; defaults restored");
                }
                loaded.config
            }
            Err(error) => {
                tracing::warn!(%error, "settings could not be loaded; using defaults");
                Settings::default()
            }
        }
    }

    /// Saves settings atomically.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be written.
    pub fn save(&self, settings: &Settings) -> Result<(), ConfigError> {
        self.manager.save(settings)
    }
}

/// Parses a `#RRGGBB` colour, falling back to the Softfern green.
#[must_use]
pub fn parse_color(hex: &str) -> iced::Color {
    let parse = |range: std::ops::Range<usize>| {
        hex.get(range)
            .and_then(|part| u8::from_str_radix(part, 16).ok())
    };
    if softfern_tasks_shared::validation::is_hex_color(hex)
        && let (Some(r), Some(g), Some(b)) = (parse(1..3), parse(3..5), parse(5..7))
    {
        return iced::Color::from_rgb8(r, g, b);
    }
    iced::Color::from_rgb8(0x2F, 0x70, 0x44)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_settings() {
        let directory = tempfile::tempdir().unwrap();
        let store = SettingsStore::new(&directory.path().join("settings.json"));
        assert_eq!(store.load(), Settings::default());

        let mut settings = Settings::default();
        settings.appearance.theme = ThemeChoice::Dark;
        settings.tasks.default_priority = Priority::High;
        settings.tasks.default_view = StartView::Today;
        settings.sync.server_url = "https://tasks.example.com".into();
        store.save(&settings).unwrap();
        assert_eq!(store.load(), settings);
    }

    #[test]
    fn corrupt_settings_fall_back_to_defaults() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        std::fs::write(&path, "{ not json").unwrap();
        assert_eq!(SettingsStore::new(&path).load(), Settings::default());
    }

    #[test]
    fn invalid_values_are_rejected() {
        let mut settings = Settings::default();
        settings.appearance.accent = "green".into();
        assert!(settings.validate().is_err());
        let mut settings = Settings::default();
        settings.sync.interval_minutes = 0;
        assert!(settings.validate().is_err());
    }

    #[test]
    fn parses_colors() {
        assert_eq!(parse_color("#FF0000"), iced::Color::from_rgb8(255, 0, 0));
        assert_eq!(
            parse_color("nope"),
            iced::Color::from_rgb8(0x2F, 0x70, 0x44)
        );
    }
}
