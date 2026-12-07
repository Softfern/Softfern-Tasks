<p align="center">
  <img src="https://github.com/Softfern.png?size=200" width="100" alt="Softfern" />
</p>

<h1 align="center">Softfern Tasks</h1>

<p align="center">
  A simple, modern task manager with projects, deadlines, priorities, and synchronization.<br />
  <em>Simple software for everyone.</em>
</p>

<p align="center">
  <a href="https://softfern.sumox.net">Website</a> ·
  <a href="https://github.com/Softfern">GitHub</a> ·
  <a href="docs/api.md">API</a> ·
  <a href="docs/architecture.md">Architecture</a> ·
  <a href="docs/development.md">Development</a>
</p>

---

Softfern Tasks is a desktop app for Windows, macOS, and Linux, written in Rust
with [Iced](https://iced.rs) and the Softfern design system. Your tasks are
stored on your computer and everything works offline. An optional,
self-hostable server keeps several devices in sync.

## Features

- **Dashboard**: what is overdue, due today, and coming up, plus statistics,
  project progress, and recent activity.
- **Tasks**:
  - Fields: title, description, due date and time, priority (Low, Normal,
    High, Urgent), status (To do, In progress, Completed, Cancelled),
    project, tags, and subtasks.
  - Create, edit, complete, and reopen tasks.
- **Views**: Inbox (tasks without a project), Today (including overdue),
  Upcoming (next seven days), All tasks, Completed, and one view per project
  or tag.
- **Projects**: each with a colour and description, a progress bar, and a
  filtered task list. Deleting a project moves its tasks to the inbox.
- **Tags**: several tags per task, filter by one or more tags, rename and
  recolour.
- **Search, filters, and sorting**:
  - Search titles and descriptions.
  - Filter by status, priority, project, tags, and due date.
  - Sort by created, updated, due date, priority, or title.
- **Quick add**: type a title and press Enter. The new task picks up the
  current view's project, tag, or due date.
- **Keyboard first**:
  - Ctrl+N new task, Ctrl+F search, Ctrl+L quick add, Ctrl+S save.
  - Ctrl+1 to Ctrl+8 switch views, Esc closes dialogs.
  - F1 shows the full list.
- **Comfortable**:
  - Light, dark, or system theme; compact density; high contrast.
  - Adapts to narrow windows.
  - Confirmation before deleting, notifications, and clear empty and error
    states.
- **Your data**: export everything to JSON, then import it to merge or
  replace.
- **Sync (optional)**: sign in to a Softfern Tasks server. Changes made
  offline are kept and sent the next time the app synchronizes.

## Install

Pre-built packages for Windows x64, Linux x64, and macOS (Apple Silicon and
Intel) are attached to each [GitHub Release](https://github.com/Softfern/Softfern-Tasks/releases),
with SHA-256 checksums.

Or build from source with Rust 1.94 or newer:

```bash
cargo install --path crates/desktop --locked
softfern-tasks
```

On Linux, install `libxkbcommon-dev` and `libwayland-dev` first.

## Run the sync server

```bash
docker compose up --build
```

This starts PostgreSQL and the API on <http://localhost:8080>. Interactive API
docs are at <http://localhost:8080/docs>. On first start, a database password
and a token signing key are generated and stored in a Docker volume. To use
your own values, copy `.env.example` to `.env`.

In the desktop app, open **Settings, Account and sync**, enter the server
address, and create an account.

## Project layout

| Path | Contents |
| --- | --- |
| `crates/desktop` | The Iced desktop app (`softfern-tasks`). |
| `crates/database` | Local SQLite storage with change tracking for sync. |
| `crates/shared` | Domain model, validation, and API types shared by client and server. |
| `crates/api` | Axum, SQLx, and PostgreSQL server with JWT authentication and OpenAPI. |
| `migrations` | PostgreSQL migrations. |
| `docs` | [API](docs/api.md), [architecture](docs/architecture.md), [development](docs/development.md). |

## Development

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
```

See [docs/development.md](docs/development.md) for running the API locally
and for the PostgreSQL integration tests.

## Privacy

The desktop app sends nothing anywhere unless you sign in to a sync server
you choose. Passwords are hashed with Argon2id on the server and are never
stored by the app. Tokens are kept in a file only your user account can read.

## License

[MIT](LICENSE) © Softfern
