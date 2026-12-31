//! Named collections and tags assigned to documents.
use super::*;

impl Store {
    // ---- collections & tags ----

    pub fn collection_id(&mut self, name: &str) -> Result<i64, StoreError> {
        self.named_id("collections", name)
    }

    pub fn tag_id(&mut self, name: &str) -> Result<i64, StoreError> {
        self.named_id("tags", name)
    }

    fn named_id(&mut self, table: &str, name: &str) -> Result<i64, StoreError> {
        let name = canonical_name(name)?;
        // table is always a crate-internal literal ("collections"/"tags").
        self.conn.execute(
            &format!("INSERT INTO {table} (name) VALUES (?1) ON CONFLICT(name) DO NOTHING"),
            params![name],
        )?;
        let id = self.conn.query_row(
            &format!("SELECT id FROM {table} WHERE name = ?1 COLLATE NOCASE"),
            params![name],
            |r| r.get::<_, i64>(0),
        )?;
        Ok(id)
    }

    pub fn assign_collection(
        &mut self,
        doc: DocumentId,
        collection: i64,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT OR IGNORE INTO doc_collections (doc_id, collection_id) VALUES (?1, ?2)",
            params![doc as i64, collection],
        )?;
        Ok(())
    }

    pub fn assign_tag(&mut self, doc: DocumentId, tag: i64) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT OR IGNORE INTO doc_tags (doc_id, tag_id) VALUES (?1, ?2)",
            params![doc as i64, tag],
        )?;
        Ok(())
    }
}

pub(crate) fn canonical_name(name: &str) -> Result<String, StoreError> {
    let cleaned = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.is_empty() {
        return Err(StoreError::InvalidName(name.to_string()));
    }
    Ok(cleaned)
}
