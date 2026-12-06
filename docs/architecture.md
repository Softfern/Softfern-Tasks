# Architecture

Softfern Tasks is a Cargo workspace with four crates:

```
crates/
  shared/     softfern-tasks-shared    Domain model, validation, query types, API contracts
  database/   softfern-tasks-database  Local SQLite store with change tracking for sync
  desktop/    softfern-tasks           Iced desktop application
  api/        softfern-tasks-api       Axum + PostgreSQL synchronization server
migrations/                            PostgreSQL migrations (embedded in the API binary)
```

```
           +-------------------+          +-------------------+
           |  desktop (Iced)   |          |   api (Axum)      |
           |  ui -> app state  |   HTTP   |  routes -> store  |
           |        |          | <------> |        |          |
           |  sync (reqwest) --+          |   PostgreSQL      |
           |        |          |          +-------------------+
           |  database (SQLite)|                   |
           +---------+---------+                   |
                     |                             |
                     +--------- shared ------------+
```

## shared

The shared crate holds the types both sides agree on:

- `model`: `Task`, `Project`, `Tag`, `Subtask`, `Priority`, `TaskStatus`, and
  statistics types.
- `validation`: field limits and checks (title length, colours, email,
  password rules, at most 20 tags per task). The desktop store and the API run
  the same checks.
- `query`: `TaskQuery` with status, priority, project, tag, and due date
  filters plus sorting. The SQLite store and the API's `GET /tasks` both
  interpret it, so filtering behaves the same everywhere.
- `api`: request and response bodies. With the `openapi` feature they derive
  `utoipa` schemas. The desktop app uses the crate without that feature.

## database (local-first store)

The desktop app's only source of truth is a SQLite file in the user's data
directory (WAL mode, foreign keys on, schema versioned with `user_version`).
The interface never waits on the network.

Synchronization metadata lives next to the data:

- Every project, tag, and task row has `dirty` (changed locally since the last
  push) and `synced` (the server knows the row) flags.
- Subtasks belong to their task. Changing a subtask marks the parent task
  dirty, and the subtask carries its own `synced` flag.
- Deleting a row that the server knows writes a `tombstones` entry, so the
  deletion can be pushed later.
- `sync_state` stores the last sync time and the account the data was synced
  with. Switching accounts or servers resets all flags, so everything is
  uploaded to the new account.

Ids are UUIDs generated on the client, which the API accepts on creation.
Offline-created rows therefore never need id remapping.

## Synchronization

`desktop/src/sync.rs` implements one sync run. It opens its own SQLite
connection, so the interface stays responsive.

1. **Push.** Read `pending_changes()`.
   - Each dirty project, tag, and task is sent with `PATCH`, falling back to
     `POST` with the client id when the server answers 404.
   - A task's subtasks are reconciled the same way.
   - Tombstones become `DELETE` requests. A 404 counts as success.
   - After the server accepts a row, `mark_pushed(kind, id, updated_at)`
     clears its dirty flag, but only if the row was not edited again in the
     meantime.
2. **Pull.** Fetch all projects, tags, and every page of tasks.
   - Server rows overwrite local rows that are not dirty and have no
     tombstone.
   - Clean, previously synced local rows that are missing on the server were
     deleted elsewhere and are removed.
   - A local tag whose name matches a server tag is merged into it.
3. Record the time of the run.

Conflicts resolve as last writer wins at row level. A local edit that is still
pending when sync starts is pushed and replaces the server copy. Server
changes replace local rows that have no pending edits. Rejected changes (for
example, validation errors) are reported to the user and stay pending.
Network failures or an expired session abort the run without losing anything.

Access tokens are renewed automatically from the refresh token. The renewed
session is returned to the interface, which stores it.

## desktop

The app follows Iced's Elm architecture:

- `app.rs`: `App` state, `Message`, `update`, and `subscription`.
  - The state holds the database handle, view and filter state, open
    forms, notifications, and a `Snapshot` of the rows on screen.
  - After every change the snapshot is reloaded from SQLite. These reads
    are indexed and fast, so this keeps the interface simple and always
    consistent.
- `ui/`: pure view functions per screen (sidebar, dashboard, task list,
  editor, projects, tags, settings, dialogs). They are built only from
  `softfern_core::ui` components, `softfern_core::icons`, and theme tokens.
  The app defines no palette or widget styles of its own.
- `config.rs`: preferences persisted with `softfern_core::config`. Writes are
  atomic, and an invalid file is backed up and replaced by defaults.
- `session.rs`: the sign-in session (tokens) in a separate file. It has
  owner-only permissions on Unix and redacted `Debug` output.
- `shortcuts.rs`: keyboard mapping. Ctrl shortcuts work while typing;
  single-key shortcuts only when no widget consumed the key.
- `theme.rs`: builds the Softfern theme (light, dark, or system; compact
  density; high contrast).

The UI does not depend on the backend. Without an account the app is fully
functional, and the sync module is the only code that talks HTTP.

## api

- `routes/`: handlers with `utoipa` annotations. `openapi.rs` assembles the
  document served at `/docs`.
- `store/`: SQLx queries. Dynamic filters are built with `QueryBuilder` and
  bound parameters only.
- `auth/`:
  - Argon2id password hashing runs on the blocking pool. Unknown emails
    still run a dummy verification, so response timing does not reveal
    which accounts exist.
  - JWT access tokens and hashed, rotating refresh tokens.
  - The `AuthUser` extractor validates the token and the session.
- Ownership is enforced twice: every query filters by `user_id`, and the
  composite foreign keys `(id, user_id)` make it impossible to link a task to
  another user's project or tag.
- Middleware (Tower):
  - request ids (set and propagated)
  - a trace span without headers or bodies
  - a 1 MiB body limit
  - a 30 s timeout
  - optional CORS
  - per-IP fixed-window rate limiting on authentication routes
- Migrations in `migrations/` are embedded with `sqlx::migrate!` and applied
  at startup unless `RUN_MIGRATIONS=false`.
