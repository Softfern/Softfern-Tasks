//! Ordered, idempotent schema migrations tracked with `PRAGMA user_version`.

use rusqlite::Connection;

use crate::DbResult;

/// Each entry upgrades the schema from its index to index + 1.
const MIGRATIONS: &[&str] = &[include_str!("../migrations/0001_initial.sql")];

pub(crate) fn migrate(conn: &mut Connection) -> DbResult<()> {
    let current: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    let current = usize::try_from(current).unwrap_or(0);
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(current) {
        let transaction = conn.transaction()?;
        transaction.execute_batch(sql)?;
        transaction.pragma_update(None, "user_version", (index + 1) as i64)?;
        transaction.commit()?;
        tracing::info!(version = index + 1, "applied local database migration");
    }
    Ok(())
}
