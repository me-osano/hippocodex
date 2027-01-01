//! Schema versioning: forward-only migrations, version-gated, newer-than-
//! build databases refused (docs/DATA_MODEL.md invariant 4).

use rusqlite::Connection;

use crate::store::StoreError;

pub const SCHEMA_VERSION: i64 = 2;

const MIGRATION_0001: &str = include_str!("migrations/0001.sql");
const MIGRATION_0002: &str = include_str!("migrations/0002_document_search.sql");

const MIGRATIONS: [(i64, &str); 2] = [(1, MIGRATION_0001), (2, MIGRATION_0002)];

pub fn current_version(conn: &Connection) -> Result<i64, StoreError> {
    conn.execute(
        "CREATE TABLE IF NOT EXISTS schema_version (version INTEGER NOT NULL)",
        [],
    )?;
    let mut stmt = conn.prepare("SELECT version FROM schema_version LIMIT 1")?;
    let row = stmt.query_row([], |r| r.get::<_, i64>(0));
    match row {
        Ok(v) => Ok(v),
        Err(rusqlite::Error::QueryReturnedNoRows) => {
            conn.execute("INSERT INTO schema_version (version) VALUES (0)", [])?;
            Ok(0)
        }
        Err(e) => Err(e.into()),
    }
}

pub fn migrate(conn: &mut Connection) -> Result<i64, StoreError> {
    let mut version = current_version(conn)?;
    if version > SCHEMA_VERSION {
        return Err(StoreError::NewerSchema {
            found: version,
            supported: SCHEMA_VERSION,
        });
    }
    for (ver, sql) in MIGRATIONS {
        if ver > version {
            let tx = conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.execute(
                "UPDATE schema_version SET version = ?1",
                rusqlite::params![ver],
            )?;
            tx.commit()?;
            version = ver;
        }
    }
    Ok(version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_db_migrates_to_v2_and_refuses_newer() {
        let mut conn = Connection::open_in_memory().unwrap();
        assert_eq!(migrate(&mut conn).unwrap(), 2);
        // Idempotent second run.
        assert_eq!(migrate(&mut conn).unwrap(), 2);

        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_version (version INTEGER NOT NULL);
             INSERT INTO schema_version VALUES (999);",
        )
        .unwrap();
        assert!(matches!(
            migrate(&mut conn),
            Err(StoreError::NewerSchema {
                found: 999,
                supported: 2
            })
        ));
    }

    #[test]
    fn migration_v2_rebuilds_title_and_page_indexes() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(MIGRATION_0001).unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_version (version INTEGER NOT NULL);
             INSERT INTO schema_version VALUES (1);
             INSERT INTO blobs (sha256, size_bytes) VALUES ('hash', 1);
             INSERT INTO documents (id, blob_sha256, title, display_name, size_bytes)
                 VALUES (7, 'hash', 'Renamed title', 'original.pdf', 1);
             INSERT INTO page_texts (doc_id, page, text) VALUES (7, 0, 'body needle');
             INSERT INTO pages_fts (doc_id, page, title, body)
                 VALUES (7, 0, 'original.pdf', 'body needle');",
        )
        .unwrap();

        assert_eq!(migrate(&mut conn).unwrap(), 2);
        let title: String = conn
            .query_row(
                "SELECT title FROM documents_fts WHERE documents_fts MATCH 'title : renamed'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let body: String = conn
            .query_row(
                "SELECT body FROM pages_fts WHERE pages_fts MATCH 'body : needle'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(title, "Renamed title original.pdf");
        assert_eq!(body, "body needle");
    }
}
