//! Shared domain model, validation rules, and API contracts for
//! [Softfern Tasks](https://github.com/Softfern/Softfern-Tasks).
//!
//! This crate performs no I/O. It is used by the desktop application, its
//! local SQLite store, and the REST API server so that every layer agrees on
//! the same entities, limits, and wire format.

#![warn(missing_docs)]

pub mod api;
pub mod error;
pub mod model;
pub mod query;
pub mod validation;

pub use error::{FieldError, ParseEnumError, ValidationErrors};
pub use model::{Priority, Project, ProjectProgress, Subtask, Tag, Task, TaskStats, TaskStatus};
pub use query::{DueFilter, ProjectFilter, SortOrder, StatusFilter, TaskQuery, TaskSort};

/// The application name.
pub const APP_NAME: &str = "Softfern Tasks";
/// The organization that publishes Softfern Tasks.
pub const ORGANIZATION: &str = "Softfern";
/// The current version of the workspace.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
