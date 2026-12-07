//! Where the application keeps its files.

use std::path::{Path, PathBuf};

use softfern_core::config::ProjectPaths;

/// Environment variable that overrides every location with one directory.
/// Useful for portable installs and for testing.
pub const HOME_OVERRIDE_VAR: &str = "SOFTFERN_TASKS_HOME";

/// File locations used by the application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    /// Settings file (JSON).
    pub config_file: PathBuf,
    /// Local SQLite database.
    pub database_file: PathBuf,
    /// Sign-in session for synchronization.
    pub session_file: PathBuf,
    /// Log file.
    pub log_file: PathBuf,
}

impl AppPaths {
    /// Puts every file inside `directory`.
    #[must_use]
    pub fn in_directory(directory: &Path) -> Self {
        Self {
            config_file: directory.join("settings.json"),
            database_file: directory.join("tasks.db"),
            session_file: directory.join("session.json"),
            log_file: directory.join("softfern-tasks.log"),
        }
    }

    /// Resolves the platform locations, honouring [`HOME_OVERRIDE_VAR`].
    #[must_use]
    pub fn resolve() -> Self {
        if let Some(home) = std::env::var_os(HOME_OVERRIDE_VAR).filter(|value| !value.is_empty()) {
            return Self::in_directory(Path::new(&home));
        }
        match ProjectPaths::new("com", crate::ORGANIZATION, crate::APP_NAME) {
            Some(paths) => Self {
                config_file: paths.config_file("settings.json"),
                database_file: paths.data_file("tasks.db"),
                session_file: paths.data_file("session.json"),
                log_file: paths.data_file("softfern-tasks.log"),
            },
            None => Self::in_directory(Path::new(".softfern-tasks")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directory_layout() {
        let paths = AppPaths::in_directory(Path::new("/data"));
        assert_eq!(paths.database_file, Path::new("/data/tasks.db"));
        assert_eq!(paths.config_file, Path::new("/data/settings.json"));
        assert_eq!(paths.session_file, Path::new("/data/session.json"));
    }
}
