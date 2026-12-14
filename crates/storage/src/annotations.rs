//! Annotation CRUD.

use super::{Storage, db_err};
use hippo_core::*;
use rusqlite::params;

impl Storage {
    pub fn create_annotation(&mut self, ann: &Annotation) -> CoreResult<()> {
        self.conn
            .execute(
                "INSERT INTO annotations (id, document_id, page, kind, x, y, width, height, color, opacity, text, note, group_id, created_at, updated_at)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
                params![
                    ann.id, ann.document_id, ann.page as i64, kind_str(ann.kind),
                    ann.rect.x, ann.rect.y, ann.rect.width, ann.rect.height,
                    ann.color, ann.opacity.clamp(0.0, 1.0), ann.text, ann.note,
                    ann.group_id, ann.created_at, ann.updated_at
                ],
            )
            .map_err(db_err)?;
        Ok(())
    }

    /// Restyle/re-note an existing annotation (colour, opacity, popup
    /// note, quote text). Geometry and kind never change here — text
    /// marks are anchored to their text.
    pub fn update_annotation(&mut self, ann: &Annotation) -> CoreResult<()> {
        let changed = self
            .conn
            .execute(
                "UPDATE annotations SET color=?1, opacity=?2, text=?3, note=?4, updated_at=?5 WHERE id=?6",
                params![
                    ann.color,
                    ann.opacity.clamp(0.0, 1.0),
                    ann.text,
                    ann.note,
                    ann.updated_at,
                    ann.id
                ],
            )
            .map_err(db_err)?;
        if changed == 0 {
            return Err(CoreError::NotFound(format!(
                "annotation {} not found",
                ann.id
            )));
        }
        Ok(())
    }
    pub fn list_annotations(
        &self,
        document_id: &str,
        page: Option<PageIndex>,
    ) -> CoreResult<Vec<Annotation>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, document_id, page, kind, x, y, width, height, color, opacity, text, note, group_id, created_at, updated_at
                 FROM annotations WHERE document_id=?1 AND (?2 IS NULL OR page=?2) ORDER BY page, created_at",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![document_id, page.map(|p| p as i64)], |r| {
                Ok(Annotation {
                    id: r.get(0)?,
                    document_id: r.get(1)?,
                    page: r.get::<_, i64>(2)? as u32,
                    kind: kind_from_str(&r.get::<_, String>(3)?),
                    rect: NormalizedRect {
                        x: r.get(4)?,
                        y: r.get(5)?,
                        width: r.get(6)?,
                        height: r.get(7)?,
                    },
                    color: r.get(8)?,
                    opacity: r.get(9)?,
                    text: r.get(10)?,
                    note: r.get(11)?,
                    group_id: r.get(12)?,
                    created_at: r.get(13)?,
                    updated_at: r.get(14)?,
                })
            })
            .map_err(db_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(db_err)?);
        }
        Ok(out)
    }
    pub fn delete_annotation(&mut self, id: &str) -> CoreResult<()> {
        self.conn
            .execute("DELETE FROM annotations WHERE id=?1", params![id])
            .map_err(db_err)?;
        Ok(())
    }
}

fn kind_str(k: AnnotationKind) -> &'static str {
    match k {
        AnnotationKind::Highlight => "highlight",
        AnnotationKind::Underline => "underline",
        AnnotationKind::Strikethrough => "strikethrough",
        AnnotationKind::Note => "note",
        AnnotationKind::StickyNote => "sticky_note",
        AnnotationKind::Drawing => "drawing",
    }
}

fn kind_from_str(s: &str) -> AnnotationKind {
    match s {
        "underline" => AnnotationKind::Underline,
        "strikethrough" => AnnotationKind::Strikethrough,
        "note" => AnnotationKind::Note,
        "sticky_note" => AnnotationKind::StickyNote,
        "drawing" => AnnotationKind::Drawing,
        _ => AnnotationKind::Highlight,
    }
}
