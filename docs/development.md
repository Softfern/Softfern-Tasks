# Development

## Requirements

- Rust 1.94 or newer (`rustup update stable`).
- Linux only: `libxkbcommon-dev` and `libwayland-dev` (or your distribution's
  equivalents) for the desktop app. File dialogs use the XDG desktop portal.
- PostgreSQL 15 or newer for the API and its integration tests, or Docker.

## Running

Desktop app:

```bash
cargo run -p softfern-tasks
```

Settings go to the platform configuration directory and the database to the
platform data directory, as resolved by the `directories` crate (for example
`~/.config/softferntasks` and `~/.local/share/softferntasks` on Linux). The
app shows the exact database path under Settings, Data. Set
`SOFTFERN_TASKS_HOME=/some/dir` to keep settings, database, session, and log
in one directory instead. `RUST_LOG=debug` raises the log level. The log is
written to `softfern-tasks.log` in the data directory.

API with Docker:

```bash
docker compose up --build
```

API without Docker:

```bash
createdb softfern_tasks
export DATABASE_URL=postgres://localhost/softfern_tasks
export JWT_SECRET=$(openssl rand -base64 48)
cargo run -p softfern-tasks-api
```

Then point the desktop app at `http://localhost:8080` under Settings, Account
and sync.

## Checks

These must pass before merging; CI runs them on every pull request:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
```

The API integration tests (`crates/api/tests`) need PostgreSQL. They run when
`DATABASE_URL` is set and are skipped otherwise. Set
`REQUIRE_DATABASE_TESTS=1` to make a missing database a failure, as CI does:

```bash
DATABASE_URL=postgres://softfern:softfern@localhost/softfern_tasks \
REQUIRE_DATABASE_TESTS=1 cargo test --workspace
```

The tests create users with random emails. They never delete data, so use a
disposable database.

## Database changes

- **PostgreSQL:** add a new file `migrations/NNNN_description.sql`. Never edit
  a migration that has been released. The API embeds migrations at compile
  time, so rebuild after adding one.
- **SQLite:** append a step to `crates/database/src/schema.rs`, which
  migrates with `PRAGMA user_version`.

## Project conventions

- The desktop UI uses Softfern Core (`softfern_core::ui`, `icons`, `config`)
  for every component, colour, and spacing value. Do not add custom palettes
  or re-implement components that Softfern UI provides.
- Validation rules belong in `crates/shared/src/validation.rs`, so the client
  and the server agree.
- Never log passwords, tokens, or secret values. `Config` and `Session`
  redact them in `Debug` output.
- Edition 2024, `unsafe` forbidden, Clippy warnings are errors.

## Releasing

1. Update `version` in the root `Cargo.toml`, `CHANGELOG.md`, and add
   `docs/release-notes/vX.Y.Z.md`.
2. Commit, then tag: `git tag -a vX.Y.Z -m "Softfern Tasks vX.Y.Z"` and
   `git push origin vX.Y.Z`.
3. The Release workflow builds Windows x64, Linux x64, and macOS (Apple
   Silicon and Intel) packages with SHA-256 checksums. It attaches them to a
   **draft** GitHub Release.
4. Review the draft on GitHub and publish it manually.
