# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project
uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.1.0] - 2026-12-06

First release.

### Desktop app

- Local-first task management on SQLite. Everything works offline.
- Dashboard:
  - overdue, today, and next-seven-days lists
  - statistics (open, due today, overdue, completed today, completion rate)
  - project progress, and recently updated and completed tasks
  - quick create
- Tasks:
  - fields: title, description, due date and time, priority, status,
    project, tags, and subtasks
  - complete and reopen
  - created and updated timestamps
- Views: Inbox, Today, Upcoming, All tasks, Completed, and one view per
  project and per tag.
- Projects with colours, descriptions, and progress; tags with colours and
  usage counts.
- Search and filtering:
  - search titles and descriptions
  - filter by status, priority, project, tags, and due date
  - sort by created, updated, due date, priority, or title
- Quick add that uses the current view's project, tag, or date.
- Keyboard shortcuts, confirmation dialogs, notifications, and empty, loading,
  and error states.
- Light, dark, and system themes; compact density; high contrast; a layout
  that adapts to narrow windows.
- Settings:
  - theme, default priority, start screen, finished tasks in lists, and
    delete confirmation
  - server address and account
- Export to JSON, and import to merge or replace.
- Optional synchronization with a Softfern Tasks server:
  - pushes offline changes and pulls server state, last writer wins
  - automatic token renewal and periodic sync

### API server

- Axum, SQLx, and PostgreSQL REST API under `/api/v1` for projects, tasks,
  tags, and subtasks.
- Filtering, sorting, and pagination for tasks.
- Accounts with Argon2id password hashing.
- Short-lived JWT access tokens. Refresh tokens rotate, and reusing one
  revokes its session. Sign-out and password changes take effect
  immediately.
- Rate limiting on authentication endpoints, CORS, request ids, body size
  limit, timeouts, and structured JSON errors.
- OpenAPI document with Swagger UI at `/docs`. Health checks at `/health`
  and `/health/ready`.
- Docker image and Docker Compose setup with generated secrets.

[Unreleased]: https://github.com/Softfern/Softfern-Tasks/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/Softfern/Softfern-Tasks/releases/tag/v0.1.0
