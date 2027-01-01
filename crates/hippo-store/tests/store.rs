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
    assert_eq!(store.schema_version().unwrap(), 2);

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
    let title_hits = store.search("paper", 10).unwrap();
    assert_eq!(title_hits.len(), 1);
    assert_eq!(title_hits[0].page, None);
    assert_eq!(title_hits[0].snippet, "A Paper");
    assert!(store.search("AND (", 10).is_err());

    // Same bytes again: shared blob, distinct document row.
    let doc2 = store.import_bytes(b"pdf-bytes", meta()).unwrap();
    assert_ne!(doc2.id, doc.id);
    assert_eq!(doc2.blob, doc.blob);
    assert_eq!(store.list_documents(false).unwrap().len(), 2);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn search_provenance_targets_match_in_long_text_with_literal_markers() {
    let dir = temp_workspace("search-provenance");
    let mut store = Store::open(&dir).unwrap();
    let doc = store.import_bytes(b"provenance", meta()).unwrap();
    let text = format!(
        "{} needle-spike-42 {} needle-spike-42",
        "prefix [literal] … ".repeat(20),
        "middle [literal] … ".repeat(20)
    );
    store.set_page_text(doc.id, 0, &text).unwrap();

    let hits = store.search("needle-spike-42", 10).unwrap();
    assert_eq!(hits.len(), 1);
    let (start, end) = hits[0].char_range.expect("match location");
    let matched: String = text
        .chars()
        .skip(start as usize)
        .take((end - start) as usize)
        .collect();
    assert_eq!(matched, "needle-spike-42");
    assert!(hits[0].snippet.contains(&matched));
    assert!(hits[0].snippet.contains("[literal] …"));
    let (snippet_start, snippet_end) = hits[0].snippet_range.expect("snippet match range");
    assert_eq!(
        hits[0]
            .snippet
            .chars()
            .skip(snippet_start as usize)
            .take((snippet_end - snippet_start) as usize)
            .collect::<String>(),
        "needle-spike-42"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn search_provenance_matches_fts_diacritics_and_token_boundaries() {
    let dir = temp_workspace("search-normalization");
    let mut store = Store::open(&dir).unwrap();
    let doc = store.import_bytes(b"normalization", meta()).unwrap();
    store
        .set_page_text(doc.id, 0, "A café and a foo bar phrase")
        .unwrap();

    let accent_hit = store.search("cafe", 10).unwrap();
    let (start, end) = accent_hit[0].char_range.unwrap();
    assert_eq!(
        "A café and a foo bar phrase"
            .chars()
            .skip(start as usize)
            .take((end - start) as usize)
            .collect::<String>(),
        "café"
    );

    let phrase_hit = store.search("foo-bar", 10).unwrap();
    let (start, end) = phrase_hit[0].char_range.unwrap();
    assert_eq!(
        "A café and a foo bar phrase"
            .chars()
            .skip(start as usize)
            .take((end - start) as usize)
            .collect::<String>(),
        "foo"
    );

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
fn document_title_search_tracks_renames_and_keeps_filename_searchable() {
    let dir = temp_workspace("title-search");
    let mut store = Store::open(&dir).unwrap();
    let doc = store.import_bytes(b"title-search", meta()).unwrap();

    store.rename_document(doc.id, "Renamed handbook").unwrap();
    for query in ["Renamed handbook", "paper.pdf"] {
        let hits = store.search(query, 10).unwrap();
        assert_eq!(hits.len(), 1, "query {query:?} returned {hits:?}");
        assert_eq!(hits[0].document, doc.id);
        assert_eq!(hits[0].page, None);
        assert_eq!(hits[0].snippet, "Renamed handbook");
    }

    let title_only = store
        .import_bytes(
            b"title-without-page-text",
            ImportMeta {
                display_name: "image.bin".into(),
                title: Some("Searchable standalone title".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let hits = store.search("standalone", 10).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].document, title_only.id);
    assert_eq!(hits[0].page, None);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn search_excludes_trashed_documents_for_body_and_title_matches() {
    let dir = temp_workspace("trash-search");
    let mut store = Store::open(&dir).unwrap();
    let doc = store.import_bytes(b"trash-search", meta()).unwrap();
    store.trash_document(doc.id).unwrap();

    assert!(store.search("needle-spike-42", 10).unwrap().is_empty());
    assert!(store.search("paper.pdf", 10).unwrap().is_empty());
    store.restore_document(doc.id).unwrap();
    assert!(!store.search("needle-spike-42", 10).unwrap().is_empty());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn list_all_notes_includes_document_and_standalone_notes() {
    let dir = temp_workspace("all-notes");
    let mut store = Store::open(&dir).unwrap();
    let document = store.import_bytes(b"notes-document", meta()).unwrap();
    let associated = store
        .create_note(Some(document.id), Some("Attached"), "{}", "attached")
        .unwrap();
    let standalone = store
        .create_note(None, Some("Standalone"), "{}", "standalone")
        .unwrap();

    let all = store.list_all_notes().unwrap();
    assert_eq!(all.len(), 2);
    assert!(all.iter().any(|note| note.id == associated.id));
    assert!(all.iter().any(|note| note.id == standalone.id));
    let summaries = store.list_note_summaries().unwrap();
    assert_eq!(summaries.len(), 2);
    assert!(summaries.iter().any(|note| note.id == associated.id));
    assert!(summaries.iter().any(|note| note.id == standalone.id));
    let standalone_only = store.list_notes(None).unwrap();
    assert_eq!(
        standalone_only
            .iter()
            .map(|note| note.id)
            .collect::<Vec<_>>(),
        vec![standalone.id]
    );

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
fn schema_v2_tables_match_snapshot() {
    let dir = temp_workspace("snapshot");
    {
        let _store = Store::open(&dir).unwrap();
    }
    let conn = rusqlite::Connection::open(dir.join("hippo.db")).unwrap();
    let mut stmt = conn
        .prepare(
            "SELECT name FROM sqlite_master WHERE type = 'table' \
             AND name NOT LIKE 'pages_fts_%' AND name NOT LIKE 'notes_fts_%' \
             AND name NOT LIKE 'documents_fts_%' \
             AND name != 'sqlite_sequence' ORDER BY name",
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
            "documents_fts",
            "jobs",
            "marks",
            "note_attachments",
            "note_versions",
            "notes",
            "notes_fts",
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

#[test]
fn notes_lifecycle_revision_and_fts() {
    let dir = temp_workspace("notes");
    let mut store = Store::open(&dir).unwrap();
    let doc = store.import_bytes(b"n", meta()).unwrap();

    let note = store
        .create_note(
            None,
            Some("Standalone"),
            r#"{"type":"doc","content":[]}"#,
            "alpha beta",
        )
        .unwrap();
    assert_eq!((note.revision, note.schema_version), (1, 1));
    assert_eq!(store.search_notes("alpha", 10).unwrap().len(), 1);

    let linked = store
        .create_note(
            Some(doc.id),
            None,
            r#"{"type":"doc","content":[]}"#,
            "linked gamma",
        )
        .unwrap();
    assert_eq!(linked.doc_id, Some(doc.id));
    assert_eq!(store.list_notes(Some(doc.id)).unwrap().len(), 1);
    assert_eq!(store.list_notes(None).unwrap()[0].id, note.id);

    let updated = store
        .update_note(note.id, r#"{"type":"doc","content":[1]}"#, "gamma delta", 1)
        .unwrap();
    assert_eq!(updated.revision, 2);
    assert_eq!(store.search_notes("alpha", 10).unwrap().len(), 0);
    assert_eq!(store.search_notes("delta", 10).unwrap().len(), 1);
    assert_eq!(store.note_versions(note.id).unwrap().len(), 2);

    // Stale revision is a typed conflict; missing note is typed too.
    assert!(matches!(
        store.update_note(note.id, r#"{"type":"doc"}"#, "x", 1),
        Err(hippo_store::StoreError::RevisionConflict { current: 2, .. })
    ));
    assert!(matches!(
        store.update_note(9999, r#"{"type":"doc"}"#, "x", 1),
        Err(hippo_store::StoreError::NoteNotFound(9999))
    ));
    // Body validation: must be a JSON object, capped at 2 MiB.
    assert!(matches!(
        store.create_note(None, None, "not json", ""),
        Err(hippo_store::StoreError::InvalidBody(_))
    ));
    assert!(matches!(
        store.create_note(None, None, "[1,2]", ""),
        Err(hippo_store::StoreError::InvalidBody(_))
    ));
    let huge = "x".repeat(hippo_store::MAX_BODY_JSON_BYTES + 1);
    assert!(matches!(
        store.create_note(None, None, &huge, ""),
        Err(hippo_store::StoreError::BodyTooLarge { .. })
    ));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn note_search_preserves_source_text_and_match_provenance() {
    let dir = temp_workspace("note-search-provenance");
    let mut store = Store::open(&dir).unwrap();
    let body = format!("{}needle [literal] …", "prefix [literal] … ".repeat(20));
    store
        .create_note(None, Some("Search note"), "{}", &body)
        .unwrap();

    let hits = store.search_notes("needle", 10).unwrap();
    assert_eq!(hits.len(), 1);
    assert!(hits[0].snippet.contains("[literal] …"));
    let (start, end) = hits[0].snippet_range.expect("note snippet match range");
    assert_eq!(
        hits[0]
            .snippet
            .chars()
            .skip(start as usize)
            .take((end - start) as usize)
            .collect::<String>(),
        "needle"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn marks_and_bookmarks() {
    let dir = temp_workspace("marks");
    let mut store = Store::open(&dir).unwrap();
    let doc = store.import_bytes(b"m", meta()).unwrap();

    let loc = hippo_core::TextLocator {
        document: doc.id,
        page: 0,
        quote: "needle-spike-42".into(),
        occurrence: 0,
        char_range: Some((4, 19)),
    };
    let mark = store
        .add_mark(
            &loc,
            hippo_core::MarkKind::Highlight,
            "yellow",
            0.5,
            Some("important"),
        )
        .unwrap();
    assert_eq!(mark.kind, "highlight");
    assert_eq!(store.list_marks(doc.id).unwrap().len(), 1);
    assert!(store.delete_mark(mark.id).unwrap());
    assert!(!store.delete_mark(mark.id).unwrap());
    assert!(store.list_marks(doc.id).unwrap().is_empty());

    let bm = store.add_bookmark(doc.id, 1, Some("Ch 2")).unwrap();
    assert_eq!(store.list_bookmarks(doc.id).unwrap()[0].page, 1);
    assert!(store.delete_bookmark(bm.id).unwrap());
    assert!(store.list_bookmarks(doc.id).unwrap().is_empty());
    let _ = fs::remove_dir_all(&dir);
}

fn rewrite_zip(src: &std::path::Path, dst: &std::path::Path, tamper: impl Fn(&str, &mut Vec<u8>)) {
    use std::io::{Read, Write};
    let mut archive = zip::ZipArchive::new(fs::File::open(src).unwrap()).unwrap();
    let mut out = zip::ZipWriter::new(fs::File::create(dst).unwrap());
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).unwrap();
        let name = entry.name().to_string();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).unwrap();
        tamper(&name, &mut bytes);
        out.start_file(name, options).unwrap();
        out.write_all(&bytes).unwrap();
    }
    out.finish().unwrap();
}

#[test]
fn bundle_roundtrip_preserves_library() {
    let dir_a = temp_workspace("bundle-a");
    let bundle = dir_a.join("bundle.zip");
    let (doc_id, blob) = {
        let mut a = Store::open(&dir_a).unwrap();
        let doc = a.import_bytes(b"bundle-payload", meta()).unwrap();
        let note = a
            .create_note(
                Some(doc.id),
                Some("N"),
                r#"{"type":"doc","content":[]}"#,
                "findme text",
            )
            .unwrap();
        a.update_note(
            note.id,
            r#"{"type":"doc","content":[1]}"#,
            "findme updated",
            1,
        )
        .unwrap();
        let loc = hippo_core::TextLocator {
            document: doc.id,
            page: 0,
            quote: "needle-spike-42".into(),
            occurrence: 0,
            char_range: None,
        };
        a.add_mark(&loc, hippo_core::MarkKind::Highlight, "yellow", 1.0, None)
            .unwrap();
        a.add_bookmark(doc.id, 1, Some("ch2")).unwrap();
        let coll = a.collection_id("Research").unwrap();
        a.assign_collection(doc.id, coll).unwrap();
        a.set_setting("theme", "noctua").unwrap();
        a.export_bundle(&bundle).unwrap();
        (doc.id, doc.blob)
    };

    let dir_b = temp_workspace("bundle-b");
    let mut b = Store::open(&dir_b).unwrap();
    let report = b.import_bundle(&bundle).unwrap();
    assert_eq!((report.documents, report.notes), (1, 1));
    let docs = b.list_documents(false).unwrap();
    assert_eq!(docs.len(), 1);
    assert_eq!(docs[0].id, doc_id);
    assert_eq!(b.blobs().read(blob).unwrap(), b"bundle-payload");
    assert_eq!(b.search("needle-spike-42", 10).unwrap().len(), 1);
    assert_eq!(b.search_notes("findme", 10).unwrap().len(), 1);
    let notes = b.list_notes(Some(doc_id)).unwrap();
    assert_eq!(notes[0].revision, 2);
    assert_eq!(b.note_versions(notes[0].id).unwrap().len(), 2);
    assert_eq!(b.list_marks(doc_id).unwrap().len(), 1);
    assert_eq!(b.list_bookmarks(doc_id).unwrap().len(), 1);
    assert_eq!(b.get_setting("theme").unwrap().as_deref(), Some("noctua"));

    // Non-empty workspace refuses a second import.
    assert!(matches!(
        b.import_bundle(&bundle),
        Err(hippo_store::StoreError::BundleConflict(_))
    ));
    let _ = fs::remove_dir_all(&dir_a);
    let _ = fs::remove_dir_all(&dir_b);
}

#[test]
fn bundle_tamper_and_version_rejected() {
    let dir_a = temp_workspace("bundle-tamper-a");
    let bundle = dir_a.join("bundle.zip");
    {
        let mut a = Store::open(&dir_a).unwrap();
        a.import_bytes(b"payload", meta()).unwrap();
        a.export_bundle(&bundle).unwrap();
    }

    // Flip a byte in the blob entry -> hash mismatch, dest stays empty.
    let bad_blob = dir_a.join("bad-blob.zip");
    rewrite_zip(&bundle, &bad_blob, |name, bytes| {
        if name.starts_with("blobs/") && !bytes.is_empty() {
            bytes[0] ^= 0xFF;
        }
    });
    let dir_b = temp_workspace("bundle-tamper-b");
    let mut b = Store::open(&dir_b).unwrap();
    assert!(matches!(
        b.import_bundle(&bad_blob),
        Err(hippo_store::StoreError::BundleInvalid(_))
    ));
    assert!(b.list_documents(true).unwrap().is_empty());

    // Unsupported manifest version -> rejected before touching the DB.
    let bad_ver = dir_a.join("bad-ver.zip");
    rewrite_zip(&bundle, &bad_ver, |name, bytes| {
        if name == "manifest.json" {
            let text = String::from_utf8(bytes.clone())
                .unwrap()
                .replace("\"version\": 2", "\"version\": 99");
            *bytes = text.into_bytes();
        }
    });
    assert!(matches!(
        b.import_bundle(&bad_ver),
        Err(hippo_store::StoreError::BundleInvalid(_))
    ));
    let _ = fs::remove_dir_all(&dir_a);
    let _ = fs::remove_dir_all(&dir_b);
}

#[test]
fn document_by_hash_and_recent_ordering() {
    let dir = temp_workspace("byhash");
    let mut store = Store::open(&dir).unwrap();
    let a = store
        .import_bytes(
            b"aaa",
            ImportMeta {
                display_name: "a.pdf".into(),
                ..meta()
            },
        )
        .unwrap();
    let b = store
        .import_bytes(
            b"bbb",
            ImportMeta {
                display_name: "b.pdf".into(),
                ..meta()
            },
        )
        .unwrap();
    let found = store.document_by_hash(a.blob).unwrap().unwrap();
    assert_eq!(found.id, a.id);
    assert!(
        store
            .document_by_hash(hippo_core::BlobHash([9u8; 32]))
            .unwrap()
            .is_none()
    );

    store.touch_opened(a.id).unwrap();
    let recent = store.list_recent(10).unwrap();
    assert_eq!(recent[0].id, a.id, "touched doc sorts first");
    assert_eq!(recent.len(), 2);
    let _ = b;
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn rename_delete_and_hash_file() {
    let dir = temp_workspace("rename-delete");
    let mut store = Store::open(&dir).unwrap();
    let doc = store.import_bytes(b"pdf-bytes", meta()).unwrap();

    // hash_file agrees with the stored blob without storing anything.
    let src = dir.join("loose.pdf");
    fs::write(&src, b"pdf-bytes").unwrap();
    assert_eq!(store.blobs().hash_file(&src).unwrap(), doc.blob);

    // Rename sets the display title; blank names are rejected.
    store.rename_document(doc.id, "  Renamed Paper  ").unwrap();
    assert_eq!(
        store
            .get_document(doc.id)
            .unwrap()
            .unwrap()
            .title
            .as_deref(),
        Some("Renamed Paper")
    );
    assert!(store.rename_document(doc.id, "   ").is_err());

    // A linked note survives deletion, unlinked.
    let linked = store
        .create_note(
            Some(doc.id),
            None,
            r#"{"type":"doc","content":[]}"#,
            "linked gamma",
        )
        .unwrap();

    // Delete: doc + FTS rows gone, blob collected, note kept standalone.
    store.delete_document(doc.id).unwrap();
    assert!(store.get_document(doc.id).unwrap().is_none());
    assert!(store.search("needle-spike-42", 10).unwrap().is_empty());
    assert!(!store.blobs().contains(doc.blob));
    assert_eq!(store.get_note(linked.id).unwrap().unwrap().doc_id, None);
    assert!(store.delete_document(doc.id).is_err());
    let _ = fs::remove_dir_all(&dir);
}
