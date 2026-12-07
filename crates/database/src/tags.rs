//! Tag storage.

use rusqlite::{OptionalExtension, params};
use softfern_tasks_shared::validation::{DEFAULT_TAG_COLOR, MAX_TAG_LEN, check_color, check_title};
use softfern_tasks_shared::{Tag, ValidationErrors};
use uuid::Uuid;

use crate::convert::{now, parse_ts, parse_uuid, text, ts};
use crate::{Database, DbError, DbResult, map_unique};

/// The editable fields of a tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagDraft {
    /// Name, unique ignoring case.
    pub name: String,
    /// Hex color.
    pub color: String,
}

impl TagDraft {
    /// A draft with the given name and default color.
    #[must_use]
    pub fn named(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            color: DEFAULT_TAG_COLOR.into(),
        }
    }

    fn validate(&self) -> Result<(), ValidationErrors> {
        let mut errors = ValidationErrors::default();
        check_title(&mut errors, "name", &self.name, MAX_TAG_LEN);
        check_color(&mut errors, "color", &self.color);
        errors.finish()
    }
}

pub(crate) fn tag_from_row(row: &rusqlite::Row<'_>) -> DbResult<Tag> {
    Ok(Tag {
        id: parse_uuid("tags.id", &text(row, "id")?)?,
        name: text(row, "name")?,
        color: text(row, "color")?,
        created_at: parse_ts("tags.created_at", &text(row, "created_at")?)?,
        updated_at: parse_ts("tags.updated_at", &text(row, "updated_at")?)?,
    })
}

const DUPLICATE: &str = "A tag with this name already exists";

impl Database {
    /// All tags, alphabetically.
    pub fn list_tags(&self) -> DbResult<Vec<Tag>> {
        let mut statement = self.conn.prepare(
            "SELECT id, name, color, created_at, updated_at FROM tags ORDER BY name COLLATE NOCASE",
        )?;
        let mut rows = statement.query([])?;
        let mut tags = Vec::new();
        while let Some(row) = rows.next()? {
            tags.push(tag_from_row(row)?);
        }
        Ok(tags)
    }

    /// Fetches one tag.
    pub fn get_tag(&self, id: Uuid) -> DbResult<Tag> {
        let mut statement = self
            .conn
            .prepare("SELECT id, name, color, created_at, updated_at FROM tags WHERE id = ?1")?;
        let mut rows = statement.query([id.to_string()])?;
        match rows.next()? {
            Some(row) => tag_from_row(row),
            None => Err(DbError::NotFound("tag")),
        }
    }

    /// Creates a tag.
    pub fn create_tag(&self, draft: &TagDraft) -> DbResult<Tag> {
        draft.validate()?;
        let id = Uuid::new_v4();
        self.conn
            .execute(
                "INSERT INTO tags (id, name, color, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?4)",
                params![id.to_string(), draft.name.trim(), draft.color, ts(now())],
            )
            .map_err(|error| map_unique(error, DUPLICATE))?;
        self.get_tag(id)
    }

    /// Replaces a tag's name and color.
    pub fn update_tag(&mut self, id: Uuid, draft: &TagDraft) -> DbResult<Tag> {
        draft.validate()?;
        let transaction = self.conn.transaction()?;
        let stamp = ts(now());
        let changed = transaction
            .execute(
                "UPDATE tags SET name = ?2, color = ?3, updated_at = ?4, dirty = 1 WHERE id = ?1",
                params![id.to_string(), draft.name.trim(), draft.color, stamp],
            )
            .map_err(|error| map_unique(error, DUPLICATE))?;
        if changed == 0 {
            return Err(DbError::NotFound("tag"));
        }
        transaction.commit()?;
        self.get_tag(id)
    }

    /// Deletes a tag and detaches it from every task.
    pub fn delete_tag(&mut self, id: Uuid) -> DbResult<()> {
        let transaction = self.conn.transaction()?;
        let synced: Option<bool> = transaction
            .query_row(
                "SELECT synced FROM tags WHERE id = ?1",
                [id.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        let Some(synced) = synced else {
            return Err(DbError::NotFound("tag"));
        };
        let stamp = ts(now());
        transaction.execute(
            "UPDATE tasks SET updated_at = ?2, dirty = 1
             WHERE id IN (SELECT task_id FROM task_tags WHERE tag_id = ?1)",
            params![id.to_string(), stamp],
        )?;
        transaction.execute("DELETE FROM tags WHERE id = ?1", [id.to_string()])?;
        if synced {
            crate::sync::record_tombstone(&transaction, "tag", id, &stamp)?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Number of tasks carrying each tag.
    pub fn tag_usage(&self) -> DbResult<std::collections::HashMap<Uuid, u32>> {
        let mut statement = self
            .conn
            .prepare("SELECT tag_id, COUNT(*) FROM task_tags GROUP BY tag_id")?;
        let mut rows = statement.query([])?;
        let mut usage = std::collections::HashMap::new();
        while let Some(row) = rows.next()? {
            let id = parse_uuid("task_tags.tag_id", &row.get::<_, String>(0)?)?;
            let count: i64 = row.get(1)?;
            usage.insert(id, u32::try_from(count).unwrap_or(0));
        }
        Ok(usage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TaskDraft;

    #[test]
    fn tag_names_are_unique_ignoring_case() {
        let mut database = Database::open_in_memory().unwrap();
        let errands = database.create_tag(&TagDraft::named("Errands")).unwrap();
        assert!(matches!(
            database.create_tag(&TagDraft::named("errands")),
            Err(DbError::Conflict(_))
        ));
        let work = database.create_tag(&TagDraft::named("Work")).unwrap();
        assert!(matches!(
            database.update_tag(work.id, &TagDraft::named("ERRANDS")),
            Err(DbError::Conflict(_))
        ));
        let renamed = database
            .update_tag(
                errands.id,
                &TagDraft {
                    name: "Shopping".into(),
                    color: "#2563EB".into(),
                },
            )
            .unwrap();
        assert_eq!(renamed.color, "#2563EB");
        let names: Vec<_> = database
            .list_tags()
            .unwrap()
            .into_iter()
            .map(|tag| tag.name)
            .collect();
        assert_eq!(names, ["Shopping", "Work"]);
    }

    #[test]
    fn deleting_a_tag_detaches_it_from_tasks() {
        let mut database = Database::open_in_memory().unwrap();
        let home = database.create_tag(&TagDraft::named("Home")).unwrap();
        let mut draft = TaskDraft::titled("Fix shelf");
        draft.tag_ids = vec![home.id];
        let task = database.create_task(&draft).unwrap();
        assert_eq!(database.tag_usage().unwrap()[&home.id], 1);
        database.delete_tag(home.id).unwrap();
        assert!(database.get_task(task.id).unwrap().tags.is_empty());
        assert!(matches!(
            database.get_tag(home.id),
            Err(DbError::NotFound(_))
        ));
    }
}
