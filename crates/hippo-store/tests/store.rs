//! Store integration tests (temp workspace per test).

use std::fs;
use std::path::PathBuf;

use hippo_store::{ImportMeta, ReadingState, Store};

fn temp_workspace(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("hippo-store-test-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn meta() -> ImportMeta {
    ImportMeta {
        display_name: "paper.pdf".into(),
        title: Some("A Paper".into()),
        mime: Some("application/pdf".into()),
        page_count: Some(2),
        page_texts: vec![
            (0, "the needle-spike-42 sits here".into()),
            (1, "second page mentions needle again".into()),
        ],
    }
}

#[test]
fn import_search_and_dedupe() {
    let dir = temp_workspace("import");
    let mut store = Store::open(&dir).unwrap();
    assert_eq!(store.schema_version().unwrap(), 1);

    let doc = store.import_bytes(b"pdf-bytes", meta()).unwrap();
    assert_eq!(doc.display_name, "paper.pdf");
    assert_eq!(doc.size_bytes, 9);
    assert!(store.blobs().contains(doc.blob));

    let hits = store.search("needle-spike-42", 10).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].document, doc.id);
    assert_eq!(hits[0].page, Some(0));
    assert!(hits[0].snippet.contains("needle-spike-42"));
    let (s, e) = hits[0].char_range.expect("provenance range");
    let text = store.page_text(doc.id, 0).unwrap().unwrap();
    let sliced: String = text
        .chars()
        .skip(s as usize)
        .take((e - s) as usize)
        .collect();
    assert!(
        sliced.contains("needle-spike-42"),
        "range slices the hit: {sliced:?}"
    );

    // FTS phrase + title search, invalid syntax is a typed error (no panic).
    assert_eq!(store.search("\"needle again\"", 10).unwrap().len(), 1);
    assert_eq!(store.search("paper", 10).unwrap().len(), 2);
    assert!(store.search("AND (", 10).is_err());

    // Same bytes again: shared blob, distinct document row.
    let doc2 = store.import_bytes(b"pdf-bytes", meta()).unwrap();
    assert_ne!(doc2.id, doc.id);
    assert_eq!(doc2.blob, doc.blob);
    assert_eq!(store.list_documents(false).unwrap().len(), 2);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn page_text_update_keeps_fts_in_sync() {
    let dir = temp_workspace("fts-sync");
    let mut store = Store::open(&dir).unwrap();
    let doc = store.import_bytes(b"x", meta()).unwrap();
    store
        .set_page_text(doc.id, 0, "completely replaced alpha")
        .unwrap();
    assert_eq!(store.search("needle-spike-42", 10).unwrap().len(), 0);
    assert_eq!(store.search("alpha", 10).unwrap().len(), 1);
    assert!(matches!(
        store.set_page_text(9999, 0, "nope"),
        Err(hippo_store::StoreError::DocumentNotFound(9999))
    ));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn reading_state_trash_and_collections() {
    let dir = temp_workspace("state");
    let mut store = Store::open(&dir).unwrap();
    let doc = store.import_bytes(b"y", meta()).unwrap();

    store
        .set_reading_state(
            &ReadingState {
                page: 1,
                zoom: 1.5,
                rotation: 90,
                layout: "spread".into(),
                scroll_px: 42.0,
            },
            doc.id,
        )
        .unwrap();
    let st = store.reading_state(doc.id).unwrap().unwrap();
    assert_eq!((st.page, st.rotation), (1, 90));

    let coll = store.collection_id("  Research   Papers ").unwrap();
    assert_eq!(coll, store.collection_id("research papers").unwrap());
    store.assign_collection(doc.id, coll).unwrap();
    let tag = store.tag_id("ml").unwrap();
    store.assign_tag(doc.id, tag).unwrap();

    store.trash_document(doc.id).unwrap();
    assert!(store.list_documents(false).unwrap().is_empty());
    assert_eq!(store.list_documents(true).unwrap().len(), 1);
    store.restore_document(doc.id).unwrap();
    assert_eq!(store.list_documents(false).unwrap().len(), 1);

    store.set_setting("theme", "noctua").unwrap();
    assert_eq!(
        store.get_setting("theme").unwrap().as_deref(),
        Some("noctua")
    );
    assert!(matches!(
        store.trash_document(424242),
        Err(hippo_store::StoreError::DocumentNotFound(424242))
    ));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn schema_v1_tables_match_snapshot() {
    let dir = temp_workspace("snapshot");
    {
        let _store = Store::open(&dir).unwrap();
    }
    let conn = rusqlite::Connection::open(dir.join("hippo.db")).unwrap();
    let mut stmt = conn
        .prepare(
            "SELECT name FROM sqlite_master WHERE type = 'table' \
             AND name NOT LIKE 'pages_fts_%' AND name != 'sqlite_sequence' ORDER BY name",
        )
        .unwrap();
    let names: Vec<String> = stmt
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "blobs",
            "bookmarks",
            "collections",
            "doc_collections",
            "doc_tags",
            "documents",
            "jobs",
            "marks",
            "note_attachments",
            "note_versions",
            "notes",
            "page_texts",
            "pages_fts",
            "reading_state",
            "schema_version",
            "settings",
            "tags",
        ]
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn reopen_persists_and_refuses_newer_schema() {
    let dir = temp_workspace("reopen");
    let id;
    {
        let mut store = Store::open(&dir).unwrap();
        id = store.import_bytes(b"z", meta()).unwrap().id;
    }
    {
        let store = Store::open(&dir).unwrap();
        assert_eq!(store.list_documents(false).unwrap().len(), 1);
        assert!(store.get_document(id).unwrap().is_some());
    }
    // Simulate a newer build's database.
    let conn = rusqlite::Connection::open(dir.join("hippo.db")).unwrap();
    conn.execute("UPDATE schema_version SET version = 999", [])
        .unwrap();
    drop(conn);
    assert!(matches!(
        Store::open(&dir),
        Err(hippo_store::StoreError::NewerSchema { found: 999, .. })
    ));
    let _ = fs::remove_dir_all(&dir);
}
