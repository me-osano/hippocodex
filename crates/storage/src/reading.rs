//! Reading-position persistence.

use super::{db_err, Storage};
use hippo_core::*;
use rusqlite::{params, OptionalExtension};

impl Storage {
    pub fn save_reading_position(
        &mut self,
        pos: &ReadingPosition,
        document_id: &str,
    ) -> CoreResult<()> {
        self.conn
            .execute(
                "INSERT INTO reading_progress (document_id, page, zoom, scroll_offset) VALUES (?1,?2,?3,?4)
                 ON CONFLICT(document_id) DO UPDATE SET page=excluded.page, zoom=excluded.zoom, scroll_offset=excluded.scroll_offset",
                params![document_id, pos.page as i64, pos.zoom, pos.scroll_offset],
            )
            .map_err(db_err)?;
        Ok(())
    }
    pub fn get_reading_position(&self, document_id: &str) -> CoreResult<Option<ReadingPosition>> {
        self.conn
            .query_row(
                "SELECT page, zoom, scroll_offset FROM reading_progress WHERE document_id=?1",
                params![document_id],
                |r| {
                    Ok(ReadingPosition {
                        page: r.get::<_, i64>(0)? as u32,
                        zoom: r.get(1)?,
                        scroll_offset: r.get(2)?,
                    })
                },
            )
            .optional()
            .map_err(db_err)
    }
}
