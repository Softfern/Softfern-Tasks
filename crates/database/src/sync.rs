//! Bookkeeping that lets a synchronization client exchange changes with the
//! Softfern Tasks API without the rest of the app knowing about the network.
//!
//! The protocol is deliberately simple and last-writer-wins:
//!
//! 1. Push: [`Database::pending_changes`] returns every locally modified row
//!    and every tombstone. After the server accepts a row, the client calls
//!    [`Database::mark_pushed`] (which only clears the flag if the row was not
//!    edited again in the meantime) or [`Database::clear_tombstone`].
//! 2. Pull: the client downloads the server state and applies it with the
//!    `apply_remote_*` methods. Rows with unpushed local edits are left
//!    untouched. [`Database::remove_missing_remote`] deletes rows that were
//!    synchronized before but no longer exist on the server.

use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension, params};
use softfern_tasks_shared::{Project, Tag, Task};
use uuid::Uuid;

use crate::convert::{date, parse_ts, parse_uuid, text, time, ts};
use crate::projects::project_from_row;
use crate::tags::tag_from_row;
use crate::{Database, DbError, DbResult};

/// The kind of a synchronized row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EntityKind {
    /// A project.
    Project,
    /// A tag.
    Tag,
    /// A task.
    Task,
    /// A subtask.
    Subtask,
}

impl EntityKind {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Tag => "tag",
            Self::Task => "task",
            Self::Subtask => "subtask",
        }
    }

    const fn table(self) -> &'static str {
        match self {
            Self::Project => "projects",
            Self::Tag => "tags",
            Self::Task => "tasks",
            Self::Subtask => "subtasks",
        }
    }

    fn parse(value: &str) -> DbResult<Self> {
        match value {
            "project" => Ok(Self::Project),
            "tag" => Ok(Self::Tag),
            "task" => Ok(Self::Task),
            "subtask" => Ok(Self::Subtask),
            other => Err(DbError::Corrupt {
                column: "tombstones.entity",
                value: other.into(),
            }),
        }
    }
}

/// A row deleted locally that the server still has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tombstone {
    /// What was deleted.
    pub kind: EntityKind,
    /// Its identifier.
    pub id: Uuid,
    /// When it was deleted.
    pub deleted_at: chrono::DateTime<chrono::Utc>,
}

/// Everything that has to be sent to the server.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PendingChanges {
    /// New or modified projects.
    pub projects: Vec<Project>,
    /// New or modified tags.
    pub tags: Vec<Tag>,
    /// New or modified tasks, including their subtasks.
    pub tasks: Vec<Task>,
    /// Ids of subtasks that already exist on the server.
    pub synced_subtasks: HashSet<Uuid>,
    /// Deletions, ordered subtasks first and projects last.
    pub tombstones: Vec<Tombstone>,
}

impl PendingChanges {
    /// Whether there is nothing to push.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.projects.is_empty()
            && self.tags.is_empty()
            && self.tasks.is_empty()
            && self.tombstones.is_empty()
    }

    /// The number of changes waiting to be pushed.
    #[must_use]
    pub fn len(&self) -> usize {
        self.projects.len() + self.tags.len() + self.tasks.len() + self.tombstones.len()
    }
}

pub(crate) fn record_tombstone(
    conn: &Connection,
    entity: &str,
    id: Uuid,
    stamp: &str,
) -> DbResult<()> {
    conn.execute(
        "INSERT OR REPLACE INTO tombstones (entity, id, deleted_at) VALUES (?1, ?2, ?3)",
        params![entity, id.to_string(), stamp],
    )?;
    Ok(())
}

impl Database {
    /// Collects every unsynchronized change.
    pub fn pending_changes(&self) -> DbResult<PendingChanges> {
        let mut changes = PendingChanges::default();

        let mut statement = self.conn.prepare(
            "SELECT id, name, description, color, created_at, updated_at FROM projects WHERE dirty = 1",
        )?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            changes.projects.push(project_from_row(row)?);
        }

        let mut statement = self
            .conn
            .prepare("SELECT id, name, color, created_at, updated_at FROM tags WHERE dirty = 1")?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            changes.tags.push(tag_from_row(row)?);
        }

        let mut statement = self.conn.prepare("SELECT id FROM tasks WHERE dirty = 1")?;
        let ids: Vec<String> = statement
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        for id in ids {
            changes
                .tasks
                .push(self.get_task(parse_uuid("tasks.id", &id)?)?);
        }

        let mut statement = self
            .conn
            .prepare("SELECT id FROM subtasks WHERE synced = 1")?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            changes
                .synced_subtasks
                .insert(parse_uuid("subtasks.id", &text(row, "id")?)?);
        }

        let mut statement = self.conn.prepare(
            "SELECT entity, id, deleted_at FROM tombstones
             ORDER BY CASE entity WHEN 'subtask' THEN 0 WHEN 'task' THEN 1
                                  WHEN 'tag' THEN 2 ELSE 3 END, deleted_at",
        )?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            changes.tombstones.push(Tombstone {
                kind: EntityKind::parse(&text(row, "entity")?)?,
                id: parse_uuid("tombstones.id", &text(row, "id")?)?,
                deleted_at: parse_ts("tombstones.deleted_at", &text(row, "deleted_at")?)?,
            });
        }
        Ok(changes)
    }

    /// Records that the server accepted a row as it was at `pushed_updated_at`.
    ///
    /// Returns `false` when the row changed again since and stays dirty.
    pub fn mark_pushed(
        &self,
        kind: EntityKind,
        id: Uuid,
        pushed_updated_at: chrono::DateTime<chrono::Utc>,
    ) -> DbResult<bool> {
        if kind == EntityKind::Subtask {
            self.mark_subtask_synced(id)?;
            return Ok(true);
        }
        let sql = format!(
            "UPDATE {} SET dirty = 0, synced = 1 WHERE id = ?1 AND updated_at = ?2",
            kind.table()
        );
        let changed = self
            .conn
            .execute(&sql, params![id.to_string(), ts(pushed_updated_at)])?;
        if changed == 0 {
            let sql = format!("UPDATE {} SET synced = 1 WHERE id = ?1", kind.table());
            self.conn.execute(&sql, [id.to_string()])?;
        }
        Ok(changed > 0)
    }

    /// Records that a subtask exists on the server.
    pub fn mark_subtask_synced(&self, id: Uuid) -> DbResult<()> {
        self.conn.execute(
            "UPDATE subtasks SET synced = 1 WHERE id = ?1",
            [id.to_string()],
        )?;
        Ok(())
    }

    /// Forgets a tombstone after the server processed the deletion.
    pub fn clear_tombstone(&self, kind: EntityKind, id: Uuid) -> DbResult<()> {
        self.conn.execute(
            "DELETE FROM tombstones WHERE entity = ?1 AND id = ?2",
            params![kind.as_str(), id.to_string()],
        )?;
        Ok(())
    }

    fn is_dirty(&self, kind: EntityKind, id: Uuid) -> DbResult<Option<bool>> {
        let sql = format!("SELECT dirty FROM {} WHERE id = ?1", kind.table());
        Ok(self
            .conn
            .query_row(&sql, [id.to_string()], |row| row.get(0))
            .optional()?)
    }

    fn has_tombstone(&self, kind: EntityKind, id: Uuid) -> DbResult<bool> {
        Ok(self
            .conn
            .query_row(
                "SELECT 1 FROM tombstones WHERE entity = ?1 AND id = ?2",
                params![kind.as_str(), id.to_string()],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    /// Stores a project received from the server. Returns whether it was applied.
    pub fn apply_remote_project(&self, project: &Project) -> DbResult<bool> {
        if self.is_dirty(EntityKind::Project, project.id)? == Some(true)
            || self.has_tombstone(EntityKind::Project, project.id)?
        {
            return Ok(false);
        }
        self.conn.execute(
            "INSERT INTO projects (id, name, description, color, created_at, updated_at, dirty, synced)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, 1)
             ON CONFLICT (id) DO UPDATE SET name = excluded.name,
                 description = excluded.description, color = excluded.color,
                 created_at = excluded.created_at, updated_at = excluded.updated_at,
                 dirty = 0, synced = 1",
            params![
                project.id.to_string(),
                project.name,
                project.description,
                project.color,
                ts(project.created_at),
                ts(project.updated_at),
            ],
        )?;
        Ok(true)
    }

    /// Stores a tag received from the server. A local, never-synchronized tag
    /// with the same name is merged into it.
    pub fn apply_remote_tag(&mut self, tag: &Tag) -> DbResult<bool> {
        if self.is_dirty(EntityKind::Tag, tag.id)? == Some(true)
            || self.has_tombstone(EntityKind::Tag, tag.id)?
        {
            return Ok(false);
        }
        let transaction = self.conn.transaction()?;
        let duplicate: Option<String> = transaction
            .query_row(
                "SELECT id FROM tags WHERE name = ?1 COLLATE NOCASE AND id != ?2",
                params![tag.name, tag.id.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(duplicate) = &duplicate {
            transaction.execute(
                "UPDATE tags SET name = name || ' (' || id || ')' WHERE id = ?1",
                [duplicate],
            )?;
        }
        transaction.execute(
            "INSERT INTO tags (id, name, color, created_at, updated_at, dirty, synced)
             VALUES (?1, ?2, ?3, ?4, ?5, 0, 1)
             ON CONFLICT (id) DO UPDATE SET name = excluded.name, color = excluded.color,
                 created_at = excluded.created_at, updated_at = excluded.updated_at,
                 dirty = 0, synced = 1",
            params![
                tag.id.to_string(),
                tag.name,
                tag.color,
                ts(tag.created_at),
                ts(tag.updated_at)
            ],
        )?;
        if let Some(duplicate) = duplicate {
            transaction.execute(
                "INSERT OR IGNORE INTO task_tags (task_id, tag_id)
                 SELECT task_id, ?2 FROM task_tags WHERE tag_id = ?1",
                params![duplicate, tag.id.to_string()],
            )?;
            transaction.execute("DELETE FROM tags WHERE id = ?1", [&duplicate])?;
            transaction.execute(
                "DELETE FROM tombstones WHERE entity = 'tag' AND id = ?1",
                [&duplicate],
            )?;
        }
        transaction.commit()?;
        Ok(true)
    }

    /// Stores a task, its tag links, and its subtasks as received from the server.
    pub fn apply_remote_task(&mut self, task: &Task) -> DbResult<bool> {
        if self.is_dirty(EntityKind::Task, task.id)? == Some(true)
            || self.has_tombstone(EntityKind::Task, task.id)?
        {
            return Ok(false);
        }
        let transaction = self.conn.transaction()?;
        let project_id = match task.project_id {
            Some(id) => transaction
                .query_row(
                    "SELECT id FROM projects WHERE id = ?1",
                    [id.to_string()],
                    |row| row.get::<_, String>(0),
                )
                .optional()?,
            None => None,
        };
        transaction.execute(
            "INSERT INTO tasks (id, title, description, due_date, due_time, priority, status,
                                project_id, completed_at, created_at, updated_at, dirty, synced)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 0, 1)
             ON CONFLICT (id) DO UPDATE SET title = excluded.title,
                 description = excluded.description, due_date = excluded.due_date,
                 due_time = excluded.due_time, priority = excluded.priority,
                 status = excluded.status, project_id = excluded.project_id,
                 completed_at = excluded.completed_at, created_at = excluded.created_at,
                 updated_at = excluded.updated_at, dirty = 0, synced = 1",
            params![
                task.id.to_string(),
                task.title,
                task.description,
                task.due_date.map(date),
                task.due_time.map(time),
                task.priority.rank(),
                task.status.as_str(),
                project_id,
                task.completed_at.map(ts),
                ts(task.created_at),
                ts(task.updated_at),
            ],
        )?;
        transaction.execute(
            "DELETE FROM task_tags WHERE task_id = ?1",
            [task.id.to_string()],
        )?;
        for tag in &task.tags {
            transaction.execute(
                "INSERT OR IGNORE INTO task_tags (task_id, tag_id)
                 SELECT ?1, id FROM tags WHERE id = ?2",
                params![task.id.to_string(), tag.id.to_string()],
            )?;
        }
        transaction.execute(
            "DELETE FROM subtasks WHERE task_id = ?1",
            [task.id.to_string()],
        )?;
        for subtask in &task.subtasks {
            transaction.execute(
                "INSERT INTO subtasks (id, task_id, title, completed, position, created_at,
                                       updated_at, synced)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1)
                 ON CONFLICT (id) DO NOTHING",
                params![
                    subtask.id.to_string(),
                    task.id.to_string(),
                    subtask.title,
                    subtask.completed,
                    subtask.position,
                    ts(subtask.created_at),
                    ts(subtask.updated_at),
                ],
            )?;
        }
        transaction.commit()?;
        Ok(true)
    }

    /// Deletes clean, previously synchronized rows of `kind` that the server
    /// no longer has. Returns how many rows were removed.
    pub fn remove_missing_remote(
        &self,
        kind: EntityKind,
        remote_ids: &HashSet<Uuid>,
    ) -> DbResult<usize> {
        let sql = format!(
            "SELECT id FROM {} WHERE synced = 1 AND dirty = 0",
            kind.table()
        );
        let mut statement = self.conn.prepare(&sql)?;
        let ids: Vec<String> = statement
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        let mut removed = 0;
        let delete = format!("DELETE FROM {} WHERE id = ?1", kind.table());
        for id in ids {
            if !remote_ids.contains(&parse_uuid("id", &id)?) {
                removed += self.conn.execute(&delete, [&id])?;
            }
        }
        Ok(removed)
    }

    /// Reads a synchronization setting, such as the last sync time.
    pub fn sync_value(&self, key: &str) -> DbResult<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT value FROM sync_state WHERE key = ?1",
                [key],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Writes a synchronization setting.
    pub fn set_sync_value(&self, key: &str, value: &str) -> DbResult<()> {
        self.conn.execute(
            "INSERT INTO sync_state (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    /// Forgets all server state, e.g. after switching accounts or servers.
    /// Every local row becomes a pending change again.
    pub fn reset_sync_state(&mut self) -> DbResult<()> {
        let transaction = self.conn.transaction()?;
        transaction.execute_batch(
            "UPDATE projects SET dirty = 1, synced = 0;
             UPDATE tags SET dirty = 1, synced = 0;
             UPDATE tasks SET dirty = 1, synced = 0;
             UPDATE subtasks SET synced = 0;
             DELETE FROM tombstones;
             DELETE FROM sync_state;",
        )?;
        transaction.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ProjectDraft, TagDraft, TaskDraft};

    #[test]
    fn local_changes_are_pending_until_pushed() {
        let mut database = Database::open_in_memory().unwrap();
        let project = database
            .create_project(&ProjectDraft::named("Work"))
            .unwrap();
        let task = database
            .create_task(&TaskDraft {
                project_id: Some(project.id),
                ..TaskDraft::titled("Plan")
            })
            .unwrap();
        let pending = database.pending_changes().unwrap();
        assert_eq!((pending.projects.len(), pending.tasks.len()), (1, 1));

        assert!(
            database
                .mark_pushed(EntityKind::Project, project.id, project.updated_at)
                .unwrap()
        );
        // The task is edited after it was read for pushing: it must stay dirty.
        let edited = database.complete_task(task.id).unwrap();
        assert!(
            !database
                .mark_pushed(EntityKind::Task, task.id, task.updated_at)
                .unwrap()
        );
        assert_eq!(database.pending_changes().unwrap().tasks.len(), 1);
        assert!(
            database
                .mark_pushed(EntityKind::Task, task.id, edited.updated_at)
                .unwrap()
        );
        assert!(database.pending_changes().unwrap().is_empty());

        // Deleting synchronized rows leaves tombstones, children first.
        database.delete_task(task.id).unwrap();
        database.delete_project(project.id).unwrap();
        let kinds: Vec<_> = database
            .pending_changes()
            .unwrap()
            .tombstones
            .iter()
            .map(|t| t.kind)
            .collect();
        assert_eq!(kinds, [EntityKind::Task, EntityKind::Project]);
        database.clear_tombstone(EntityKind::Task, task.id).unwrap();
        assert_eq!(database.pending_changes().unwrap().tombstones.len(), 1);
    }

    #[test]
    fn unsynced_deletions_leave_no_tombstone() {
        let mut database = Database::open_in_memory().unwrap();
        let task = database
            .create_task(&TaskDraft::titled("Local only"))
            .unwrap();
        database.delete_task(task.id).unwrap();
        assert!(database.pending_changes().unwrap().is_empty());
    }

    #[test]
    fn remote_rows_never_overwrite_local_edits() {
        let mut database = Database::open_in_memory().unwrap();
        let local = database
            .create_task(&TaskDraft::titled("Local title"))
            .unwrap();
        let mut remote = local.clone();
        remote.title = "Remote title".into();
        assert!(!database.apply_remote_task(&remote).unwrap());
        assert_eq!(database.get_task(local.id).unwrap().title, "Local title");

        database
            .mark_pushed(EntityKind::Task, local.id, local.updated_at)
            .unwrap();
        assert!(database.apply_remote_task(&remote).unwrap());
        assert_eq!(database.get_task(local.id).unwrap().title, "Remote title");
        assert!(database.pending_changes().unwrap().is_empty());
    }

    #[test]
    fn remote_tag_merges_local_duplicate_and_missing_rows_are_removed() {
        let mut database = Database::open_in_memory().unwrap();
        let local = database.create_tag(&TagDraft::named("Home")).unwrap();
        let task = database
            .create_task(&TaskDraft {
                tag_ids: vec![local.id],
                ..TaskDraft::titled("Paint")
            })
            .unwrap();
        let remote = Tag {
            id: Uuid::new_v4(),
            name: "home".into(),
            ..local.clone()
        };
        assert!(database.apply_remote_tag(&remote).unwrap());
        let tags = database.list_tags().unwrap();
        assert_eq!(tags.len(), 1);
        assert_eq!(tags[0].id, remote.id);
        assert_eq!(database.get_task(task.id).unwrap().tags[0].id, remote.id);

        let removed = database
            .remove_missing_remote(EntityKind::Tag, &HashSet::new())
            .unwrap();
        assert_eq!(removed, 1);
        assert!(database.list_tags().unwrap().is_empty());
    }

    #[test]
    fn reset_marks_everything_pending_again() {
        let mut database = Database::open_in_memory().unwrap();
        let project = database.create_project(&ProjectDraft::named("P")).unwrap();
        database
            .mark_pushed(EntityKind::Project, project.id, project.updated_at)
            .unwrap();
        database.set_sync_value("last_sync", "now").unwrap();
        database.reset_sync_state().unwrap();
        assert_eq!(database.pending_changes().unwrap().projects.len(), 1);
        assert_eq!(database.sync_value("last_sync").unwrap(), None);
    }
}
