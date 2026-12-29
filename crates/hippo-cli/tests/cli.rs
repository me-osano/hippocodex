//! CLI integration tests via the built `hippo` binary.

use std::path::PathBuf;
use std::process::Command;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/pdf/spike")
        .join(name)
}

fn hippo() -> Command {
    Command::new(env!("CARGO_BIN_EXE_hippo"))
}

#[test]
fn info_text_search_markdown_render() {
    let pdf = fixture("01-text-outline.pdf");

    let out = hippo().args(["info", "--json"]).arg(&pdf).output().unwrap();
    assert!(
        out.status.success(),
        "info failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).expect("info --json parses");
    assert_eq!(json["pages"], 3);
    assert_eq!(json["outline"][1]["title"], "Chapter 2");

    let out = hippo()
        .args(["text", "--page", "0"])
        .arg(&pdf)
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("needle-spike-42"));

    let out = hippo()
        .arg("search")
        .arg(&pdf)
        .args(["needle-spike-42", "--json"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "search failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["hits"].as_array().unwrap().len(), 12); // 4 per page x 3 pages

    let out = hippo().args(["markdown"]).arg(&pdf).output().unwrap();
    assert!(out.status.success());
    let md = String::from_utf8_lossy(&out.stdout);
    assert!(md.contains("## Page 1"), "markdown headings: {md:.120}");

    // Locked without password -> exit 3, no stdout data.
    let out = hippo()
        .args(["info"])
        .arg(fixture("04-encrypted.pdf"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(3));

    // Render writes a real PNG.
    let png = std::env::temp_dir().join(format!("hippo-cli-test-{}.png", std::process::id()));
    let out = hippo()
        .args(["render", "--page", "0", "--scale", "1", "-o"])
        .arg(&png)
        .arg(&pdf)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "render failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let bytes = std::fs::read(&png).unwrap();
    assert_eq!(&bytes[..4], b"\x89PNG");
    let _ = std::fs::remove_file(&png);
}

#[test]
fn library_import_list_search_roundtrip() {
    let ws = std::env::temp_dir().join(format!("hippo-cli-ws-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&ws);

    let out = hippo()
        .args(["library", "import", "--workspace"])
        .arg(&ws)
        .arg(fixture("01-text-outline.pdf"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "import failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let out = hippo()
        .args(["library", "list", "--workspace"])
        .arg(&ws)
        .arg("--json")
        .output()
        .unwrap();
    assert!(out.status.success());
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["documents"].as_array().unwrap().len(), 1);
    assert_eq!(json["documents"][0]["page_count"], 3);

    let out = hippo()
        .args(["library", "search", "needle-spike-42", "--workspace"])
        .arg(&ws)
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("needle-spike-42"),
        "library search: {stdout}"
    );

    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn pages_merge_split_rotate_compress() {
    let dir = std::env::temp_dir().join(format!("hippo-cli-tools-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pdf = fixture("01-text-outline.pdf");

    let info_pages = |path: &std::path::Path| -> serde_json::Value {
        let out = hippo().args(["info", "--json"]).arg(path).output().unwrap();
        assert!(
            out.status.success(),
            "info failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    };

    // pages keep 2-3
    let kept = dir.join("kept.pdf");
    let out = hippo()
        .args(["pages", "keep"])
        .arg(&pdf)
        .arg("2-3")
        .args(["-o"])
        .arg(&kept)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "keep: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(info_pages(&kept)["pages"], 2);

    // pages delete 2
    let deleted = dir.join("deleted.pdf");
    let out = hippo()
        .args(["pages", "delete"])
        .arg(&pdf)
        .arg("2")
        .args(["-o"])
        .arg(&deleted)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "delete: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(info_pages(&deleted)["pages"], 2);

    // rotate 90 -> dims swap
    let rotated = dir.join("rotated.pdf");
    let out = hippo()
        .args(["pages", "rotate", "--degrees", "90"])
        .arg(&pdf)
        .args(["-o"])
        .arg(&rotated)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "rotate: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        info_pages(&rotated)["page_dims"][0],
        serde_json::json!([792.0, 612.0])
    );

    // bad degrees -> usage-ish error exit (non-zero, not a panic)
    let out = hippo()
        .args(["pages", "rotate", "--degrees", "45"])
        .arg(&pdf)
        .args(["-o"])
        .arg(dir.join("x.pdf"))
        .output()
        .unwrap();
    assert!(!out.status.success());

    // merge 01 + 02 -> 4 pages
    let merged = dir.join("merged.pdf");
    let out = hippo()
        .arg("merge")
        .arg(&pdf)
        .arg(fixture("02-rotated.pdf"))
        .args(["-o"])
        .arg(&merged)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "merge: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(info_pages(&merged)["pages"], 4);

    // split ranges + per-page
    let split_dir = dir.join("split");
    let out = hippo()
        .args(["split", "--ranges", "1-2,3"])
        .arg(&pdf)
        .args(["-o"])
        .arg(&split_dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "split: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(split_dir.join("part-001-002.pdf").is_file());
    assert!(split_dir.join("part-003-003.pdf").is_file());

    // compress
    let compressed = dir.join("compressed.pdf");
    let out = hippo()
        .arg("compress")
        .arg(&pdf)
        .args(["-o"])
        .arg(&compressed)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "compress: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(info_pages(&compressed)["pages"], 3);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn annotate_ad_hoc_and_library_empty() {
    let dir = std::env::temp_dir().join(format!("hippo-cli-annot-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let out_pdf = dir.join("annotated.pdf");
    let out = hippo()
        .arg("annotate")
        .arg(fixture("01-text-outline.pdf"))
        .arg("needle-spike-42")
        .args([
            "--page",
            "0",
            "--kind",
            "highlight",
            "--color",
            "yellow",
            "--note",
            "hi",
            "-o",
        ])
        .arg(&out_pdf)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "annotate: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let bytes = std::fs::read(&out_pdf).unwrap();
    assert!(
        bytes.windows(10).any(|w| w == b"/Highlight"),
        "annotated PDF contains a Highlight annotation"
    );

    // Library annotate with no marks is a clean error, not a panic.
    let ws = dir.join("ws");
    let out = hippo()
        .args(["library", "import", "--workspace"])
        .arg(&ws)
        .arg(fixture("01-text-outline.pdf"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "import: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out = hippo()
        .args(["library", "annotate", "1", "--workspace"])
        .arg(&ws)
        .args(["-o"])
        .arg(dir.join("lib-annotated.pdf"))
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("no marks"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn workspaces_create_switch_isolate_libraries() {
    let root = std::env::temp_dir().join(format!("hippo-cli-wsroot-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let ws_args = ["--workspace"];
    let run = |args: &[&str]| {
        let out = hippo()
            .args(args)
            .args(ws_args)
            .arg(&root)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        out
    };

    let out = run(&["workspaces", "create", "Research Papers"]);
    assert!(String::from_utf8_lossy(&out.stdout).contains("research-papers"));

    // Import into the (still active) default workspace.
    let out = hippo()
        .args(["library", "import", "--workspace"])
        .arg(&root)
        .arg(fixture("01-text-outline.pdf"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "import: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // Switch to the new workspace: its library is empty.
    run(&["workspaces", "use", "research-papers"]);
    let out = run(&["library", "list", "--json"]);
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["documents"].as_array().unwrap().len(), 0);

    // Switch back: the document is in the default workspace.
    run(&["workspaces", "use", "default"]);
    let out = run(&["library", "list", "--json"]);
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["documents"].as_array().unwrap().len(), 1);

    // Listing shows both, active marked via JSON.
    let out = hippo()
        .args(["workspaces", "list", "--workspace"])
        .arg(&root)
        .arg("--json")
        .output()
        .unwrap();
    assert!(out.status.success());
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["active"], "default");
    assert_eq!(json["workspaces"].as_array().unwrap().len(), 2);

    // Unknown workspace is a clean error.
    let out = hippo()
        .args(["workspaces", "use", "nope", "--workspace"])
        .arg(&root)
        .output()
        .unwrap();
    assert!(!out.status.success());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn watermark_and_number_commands() {
    let dir = std::env::temp_dir().join(format!("hippo-cli-stamp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pdf = fixture("01-text-outline.pdf");

    let wm = dir.join("wm.pdf");
    let out = hippo()
        .arg("watermark")
        .arg(&pdf)
        .arg("DRAFT")
        .args(["--opacity", "0.3", "-o"])
        .arg(&wm)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "watermark: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(wm.is_file());

    let numbered = dir.join("numbered.pdf");
    let out = hippo()
        .arg("number")
        .arg(&pdf)
        .args(["-o"])
        .arg(&numbered)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "number: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out = hippo()
        .args(["text", "--page", "1"])
        .arg(&numbered)
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("2 / 3"),
        "page number stamp visible: {text:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
