-- Softfern Tasks local schema, version 1.
-- Identifiers are UUID strings, timestamps are RFC 3339 UTC strings,
-- dates are YYYY-MM-DD, and times are HH:MM:SS.
-- `dirty` = changed locally since the last successful sync.
-- `synced` = the row is known to exist on the server.

CREATE TABLE projects (
    id          TEXT PRIMARY KEY NOT NULL,
    name        TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    color       TEXT NOT NULL,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL,
    dirty       INTEGER NOT NULL DEFAULT 1,
    synced      INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE tags (
    id         TEXT PRIMARY KEY NOT NULL,
    name       TEXT NOT NULL COLLATE NOCASE UNIQUE,
    color      TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    dirty      INTEGER NOT NULL DEFAULT 1,
    synced     INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE tasks (
    id           TEXT PRIMARY KEY NOT NULL,
    title        TEXT NOT NULL,
    description  TEXT NOT NULL DEFAULT '',
    due_date     TEXT,
    due_time     TEXT,
    priority     INTEGER NOT NULL DEFAULT 1 CHECK (priority BETWEEN 0 AND 3),
    status       TEXT NOT NULL DEFAULT 'todo'
                 CHECK (status IN ('todo', 'in_progress', 'completed', 'cancelled')),
    project_id   TEXT REFERENCES projects (id) ON DELETE SET NULL,
    completed_at TEXT,
    created_at   TEXT NOT NULL,
    updated_at   TEXT NOT NULL,
    dirty        INTEGER NOT NULL DEFAULT 1,
    synced       INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX idx_tasks_project ON tasks (project_id);
CREATE INDEX idx_tasks_status_due ON tasks (status, due_date);
CREATE INDEX idx_tasks_updated ON tasks (updated_at);

CREATE TABLE task_tags (
    task_id TEXT NOT NULL REFERENCES tasks (id) ON DELETE CASCADE,
    tag_id  TEXT NOT NULL REFERENCES tags (id) ON DELETE CASCADE,
    PRIMARY KEY (task_id, tag_id)
);

CREATE INDEX idx_task_tags_tag ON task_tags (tag_id);

CREATE TABLE subtasks (
    id         TEXT PRIMARY KEY NOT NULL,
    task_id    TEXT NOT NULL REFERENCES tasks (id) ON DELETE CASCADE,
    title      TEXT NOT NULL,
    completed  INTEGER NOT NULL DEFAULT 0,
    position   INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    synced     INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX idx_subtasks_task ON subtasks (task_id, position);

-- Deleted rows that the server still has to be told about.
CREATE TABLE tombstones (
    entity     TEXT NOT NULL CHECK (entity IN ('project', 'tag', 'task', 'subtask')),
    id         TEXT NOT NULL,
    deleted_at TEXT NOT NULL,
    PRIMARY KEY (entity, id)
);

CREATE TABLE sync_state (
    key   TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL
);
