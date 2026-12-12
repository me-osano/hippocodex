//! Background job tracking (text indexing sessions).

use super::{db_err, now_secs, Storage};
use hippo_core::*;
use rusqlite::params;

impl Storage {
    pub fn create_job(
        &mut self,
        id: &str,
        document_id: &str,
        kind: &str,
        pages_total: u32,
    ) -> CoreResult<()> {
        let now = now_secs();
        self.conn
            .execute(
                "INSERT INTO jobs (id, document_id, kind, status, pages_done, pages_total, error, created_at, updated_at)
                 VALUES (?1, ?2, ?3, 'running', 0, ?4, NULL, ?5, ?5)",
                params![id, document_id, kind, pages_total as i64, now],
            )
            .map_err(db_err)?;
        Ok(())
    }

    pub fn update_job_progress(&mut self, id: &str, pages_done: u32) -> CoreResult<()> {
        self.conn
            .execute(
                "UPDATE jobs SET pages_done=?1, updated_at=?2 WHERE id=?3",
                params![pages_done as i64, now_secs(), id],
            )
            .map_err(db_err)?;
        Ok(())
    }

    pub fn finish_job(
        &mut self,
        id: &str,
        status: &str,
        error: Option<&str>,
    ) -> CoreResult<()> {
        self.conn
            .execute(
                "UPDATE jobs SET status=?1, error=?2, updated_at=?3 WHERE id=?4",
                params![status, error, now_secs(), id],
            )
            .map_err(db_err)?;
        Ok(())
    }

    pub fn list_jobs_for_document(
        &self,
        document_id: &str,
        limit: usize,
    ) -> CoreResult<Vec<IndexJob>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, document_id, kind, status, pages_done, pages_total, error, created_at, updated_at
                 FROM jobs WHERE document_id=?1 ORDER BY created_at DESC LIMIT ?2",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![document_id, limit as i64], |r| {
                Ok(IndexJob {
                    id: r.get(0)?,
                    document_id: r.get(1)?,
                    kind: r.get(2)?,
                    status: r.get(3)?,
                    pages_done: r.get::<_, i64>(4)? as u32,
                    pages_total: r.get::<_, i64>(5)? as u32,
                    error: r.get(6)?,
                    created_at: r.get(7)?,
                    updated_at: r.get(8)?,
                })
            })
            .map_err(db_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(db_err)?);
        }
        Ok(out)
    }
}
