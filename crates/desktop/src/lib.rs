//! Softfern Tasks desktop application.
//!
//! The application is local-first: every feature works against the SQLite
//! store in [`softfern_tasks_database`], and the optional [`sync`] module
//! exchanges changes with a Softfern Tasks API server when the user signs in.
//! The interface never talks to the server directly.

#![warn(missing_docs)]

pub mod app;
pub mod config;
pub mod format;
pub mod paths;
pub mod session;
pub mod shortcuts;
pub mod sync;
pub mod theme;
pub mod ui;

pub use softfern_tasks_shared::{APP_NAME, ORGANIZATION, VERSION};

/// Reverse-DNS application identifier.
pub const APP_IDENTIFIER: &str = "com.softfern.tasks";
/// Short product description.
pub const APP_DESCRIPTION: &str =
    "A simple, modern task manager with projects, deadlines, priorities, and synchronization.";
/// Source repository.
pub const REPOSITORY: &str = "https://github.com/Softfern/Softfern-Tasks";
/// Project website.
pub const WEBSITE: &str = "https://softfern.sumox.net";
/// The Softfern philosophy shown on the About page.
pub const SLOGAN: &str = "Simple software for everyone.";

/// Application identity shared by the About page and diagnostics.
#[must_use]
pub fn metadata() -> softfern_core::AppMetadata {
    softfern_core::AppMetadata::new(APP_NAME, VERSION, APP_IDENTIFIER, ORGANIZATION)
        .with_description(APP_DESCRIPTION)
        .with_repository(REPOSITORY)
        .with_license("MIT")
        .with_copyright("Copyright 2026 Softfern")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_is_valid() {
        let metadata = metadata();
        assert!(metadata.validate().is_ok());
        assert_eq!(metadata.identifier, APP_IDENTIFIER);
        let about = softfern_core::about_info(&metadata);
        assert_eq!(about.name, "Softfern Tasks");
        assert_eq!(about.license, "MIT");
    }
}
