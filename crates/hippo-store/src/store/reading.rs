//! Per-document reading state (page/zoom/rotation/layout/scroll).
use super::*;

impl Store {
    // ---- reading state ----

    pub fn set_reading_state(
        &mut self,
        state: &ReadingState,
        doc: DocumentId,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO reading_state (doc_id, page, zoom, rotation, layout, scroll_px) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
             ON CONFLICT(doc_id) DO UPDATE SET page=excluded.page, zoom=excluded.zoom, \
             rotation=excluded.rotation, layout=excluded.layout, scroll_px=excluded.scroll_px",
            params![
                doc as i64,
                state.page as i64,
                state.zoom,
                state.rotation,
                state.layout,
                state.scroll_px
            ],
        )?;
        Ok(())
    }

    pub fn reading_state(&self, doc: DocumentId) -> Result<Option<ReadingState>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT page, zoom, rotation, layout, scroll_px FROM reading_state WHERE doc_id = ?1",
                params![doc as i64],
                |r| {
                    Ok(ReadingState {
                        page: r.get::<_, i64>(0)? as u32,
                        zoom: r.get(1)?,
                        rotation: r.get(2)?,
                        layout: r.get(3)?,
                        scroll_px: r.get(4)?,
                    })
                },
            )
            .optional()?)
    }
}
