//! Subtask (checklist) storage. Changing a subtask also marks its task as
//! modified, so the task is synchronized together with its checklist.

use rusqlite::{Connection, OptionalExtension, params};
use softfern_tasks_shared::validation::{MAX_TITLE_LEN, check_title};
use softfern_tasks_shared::{Subtask, ValidationErrors};
use uuid::Uuid;

use crate::convert::{now, parse_ts, parse_uuid, text, ts};
use crate::{Database, DbError, DbResult};

pub(crate) fn subtask_from_row(row: &rusqlite::Row<'_>) -> DbResult<Subtask> {
    Ok(Subtask {
        id: parse_uuid("subtasks.id", &text(row, "id")?)?,
        task_id: parse_uuid("subtasks.task_id", &text(row, "task_id")?)?,
        title: text(row, "title")?,
        completed: row.get("completed")?,
        position: row.get("position")?,
        created_at: parse_ts("subtasks.created_at", &text(row, "created_at")?)?,
        updated_at: parse_ts("subtasks.updated_at", &text(row, "updated_at")?)?,
    })
}

fn validate_title(title: &str) -> Result<(), ValidationErrors> {
    let mut errors = ValidationErrors::default();
    check_title(&mut errors, "title", title, MAX_TITLE_LEN);
    errors.finish()
}

fn touch_task(conn: &Connection, task_id: &str, stamp: &str) -> DbResult<()> {
    conn.execute(
        "UPDATE tasks SET updated_at = ?2, dirty = 1 WHERE id = ?1",
        params![task_id, stamp],
    )?;
    Ok(())
}

impl Database {
    /// Fetches one subtask.
    pub fn get_subtask(&self, id: Uuid) -> DbResult<Subtask> {
        let mut statement = self.conn.prepare(
            "SELECT id, task_id, title, completed, position, created_at, updated_at
             FROM subtasks WHERE id = ?1",
        )?;
        let mut rows = statement.query([id.to_string()])?;
        match rows.next()? {
            Some(row) => subtask_from_row(row),
            None => Err(DbError::NotFound("subtask")),
        }
    }

    /// Appends a subtask to the end of a task's checklist.
    pub fn add_subtask(&mut self, task_id: Uuid, title: &str) -> DbResult<Subtask> {
        validate_title(title)?;
        let transaction = self.conn.transaction()?;
        let exists = transaction
            .query_row(
                "SELECT 1 FROM tasks WHERE id = ?1",
                [task_id.to_string()],
                |_| Ok(()),
            )
            .optional()?;
        if exists.is_none() {
            return Err(DbError::NotFound("task"));
        }
        let position: i32 = transaction.query_row(
            "SELECT COALESCE(MAX(position) + 1, 0) FROM subtasks WHERE task_id = ?1",
            [task_id.to_string()],
            |row| row.get(0),
        )?;
        let id = Uuid::new_v4();
        let stamp = ts(now());
        transaction.execute(
            "INSERT INTO subtasks (id, task_id, title, completed, position, created_at, updated_at)
             VALUES (?1, ?2, ?3, 0, ?4, ?5, ?5)",
            params![
                id.to_string(),
                task_id.to_string(),
                title.trim(),
                position,
                stamp
            ],
        )?;
        touch_task(&transaction, &task_id.to_string(), &stamp)?;
        transaction.commit()?;
        self.get_subtask(id)
    }

    fn change_subtask(
        &mut self,
        id: Uuid,
        sql: &str,
        value: &dyn rusqlite::ToSql,
    ) -> DbResult<Subtask> {
        let transaction = self.conn.transaction()?;
        let task_id: Option<String> = transaction
            .query_row(
                "SELECT task_id FROM subtasks WHERE id = ?1",
                [id.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        let Some(task_id) = task_id else {
            return Err(DbError::NotFound("subtask"));
        };
        let stamp = ts(now());
        transaction.execute(sql, params![id.to_string(), value, stamp])?;
        touch_task(&transaction, &task_id, &stamp)?;
        transaction.commit()?;
        self.get_subtask(id)
    }

    /// Renames a subtask.
    pub fn rename_subtask(&mut self, id: Uuid, title: &str) -> DbResult<Subtask> {
        validate_title(title)?;
        self.change_subtask(
            id,
            "UPDATE subtasks SET title = ?2, updated_at = ?3 WHERE id = ?1",
            &title.trim(),
        )
    }

    /// Checks or unchecks a subtask.
    pub fn set_subtask_completed(&mut self, id: Uuid, completed: bool) -> DbResult<Subtask> {
        self.change_subtask(
            id,
            "UPDATE subtasks SET completed = ?2, updated_at = ?3 WHERE id = ?1",
            &completed,
        )
    }

    /// Deletes a subtask.
    pub fn delete_subtask(&mut self, id: Uuid) -> DbResult<()> {
        let transaction = self.conn.transaction()?;
        let row: Option<(String, bool)> = transaction
            .query_row(
                "SELECT task_id, synced FROM subtasks WHERE id = ?1",
                [id.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((task_id, synced)) = row else {
            return Err(DbError::NotFound("subtask"));
        };
        let stamp = ts(now());
        transaction.execute("DELETE FROM subtasks WHERE id = ?1", [id.to_string()])?;
        touch_task(&transaction, &task_id, &stamp)?;
        if synced {
            crate::sync::record_tombstone(&transaction, "subtask", id, &stamp)?;
        }
        transaction.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TaskDraft;

    #[test]
    fn subtasks_keep_order_and_touch_their_task() {
        let mut database = Database::open_in_memory().unwrap();
        let task = database
            .create_task(&TaskDraft::titled("Move house"))
            .unwrap();
        let first = database.add_subtask(task.id, "Pack books").unwrap();
        let second = database.add_subtask(task.id, "Book van").unwrap();
        assert_eq!((first.position, second.position), (0, 1));

        database.set_subtask_completed(first.id, true).unwrap();
        database.rename_subtask(second.id, "Book a van").unwrap();
        let loaded = database.get_task(task.id).unwrap();
        assert_eq!(loaded.subtask_progress(), (1, 2));
        assert_eq!(loaded.subtasks[1].title, "Book a van");
        assert!(loaded.updated_at > task.updated_at);

        assert!(matches!(
            database.rename_subtask(second.id, " "),
            Err(DbError::Validation(_))
        ));
        assert!(matches!(
            database.add_subtask(Uuid::new_v4(), "x"),
            Err(DbError::NotFound("task"))
        ));

        database.delete_subtask(first.id).unwrap();
        database.delete_task(task.id).unwrap();
        assert!(matches!(
            database.get_subtask(second.id),
            Err(DbError::NotFound(_))
        ));
    }
}
