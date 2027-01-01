//! Command implementations: dispatch (`run`) and shared helpers.

use std::path::PathBuf;
use std::sync::Arc;

use crate::cli::{Cli, Command, LibraryAction, PagesAction, WorkspacesAction};
use crate::error::CliError;

/// Open the *active* workspace's store under the data root
/// (`--workspace` now means the data root, as in the app).
fn open_library_store(
    explicit: Option<PathBuf>,
) -> Result<(hippo_store::Store, hippo_store::WorkspaceInfo), CliError> {
    let root = workspace_dir(explicit);
    let registry = hippo_store::WorkspaceRegistry::load(&root)?;
    let info = registry.active().clone();
    Ok((registry.open_active_store()?, info))
}

fn workspace_dir(explicit: Option<PathBuf>) -> PathBuf {
    explicit.unwrap_or_else(hippo_store::data_root)
}

fn open_pdf(path: &PathBuf) -> Result<hippo_pdf::PdfDocument, CliError> {
    let bytes = Arc::new(std::fs::read(path)?);
    let password = std::env::var("HIPPO_PDF_PASSWORD").unwrap_or_default();
    Ok(hippo_pdf::PdfDocument::open_with_password(
        bytes, &password,
    )?)
}

fn page_or_default(page: Option<usize>) -> u32 {
    page.unwrap_or(0) as u32
}

fn to_markdown(doc: &hippo_pdf::PdfDocument) -> String {
    let mut out = String::new();
    for page in 0..doc.page_count() {
        out.push_str(&format!("## Page {}\n\n", page + 1));
        if let Some(text) = doc.page_text(page as u32) {
            out.push_str(text.text.trim());
            out.push('\n');
        }
        out.push('\n');
    }
    out
}

fn parse_kind(s: &str) -> Result<hippo_core::MarkKind, CliError> {
    use hippo_core::MarkKind;
    match s.to_ascii_lowercase().as_str() {
        "highlight" => Ok(MarkKind::Highlight),
        "underline" => Ok(MarkKind::Underline),
        "strikethrough" | "strikeout" => Ok(MarkKind::Strikethrough),
        "squiggle" | "squiggly" => Ok(MarkKind::Squiggle),
        other => Err(CliError::Message(format!("unknown kind: {other}"))),
    }
}

pub(crate) fn run(cli: Cli) -> Result<(), CliError> {
    match cli.command {
        Command::Info { path, json } => {
            let doc = open_pdf(&path)?;
            if json {
                println!(
                    "{}",
                    serde_json::json!({
                        "path": path.display().to_string(),
                        "pages": doc.page_count(),
                        "page_dims": doc.page_dims(),
                        "outline": doc.outline().iter().map(|o| serde_json::json!({
                            "title": o.title, "level": o.level, "page": o.page
                        })).collect::<Vec<_>>(),
                    })
                );
            } else {
                println!("{}: {} page(s)", path.display(), doc.page_count());
                for (i, (w, h)) in doc.page_dims().iter().enumerate() {
                    println!("  page {}: {w} x {h} pt", i + 1);
                }
                for entry in doc.outline() {
                    println!("  {} {}", "  ".repeat(entry.level), entry.title);
                }
            }
        }
        Command::Text { path, page, json } => {
            let doc = open_pdf(&path)?;
            let pages: Vec<u32> = match page {
                Some(p) => vec![p as u32],
                None => (0..doc.page_count() as u32).collect(),
            };
            if json {
                let texts: Vec<_> = pages
                    .iter()
                    .map(|&p| {
                        serde_json::json!({
                            "page": p,
                            "text": doc.page_text(p).map(|t| t.text).unwrap_or_default(),
                        })
                    })
                    .collect();
                println!(
                    "{}",
                    serde_json::json!({ "path": path.display().to_string(), "pages": texts })
                );
            } else {
                for &p in &pages {
                    if let Some(t) = doc.page_text(p) {
                        println!("{}", t.text);
                    }
                }
            }
        }
        Command::Markdown { path, out, json } => {
            let doc = open_pdf(&path)?;
            let md = to_markdown(&doc);
            match &out {
                Some(dest) => {
                    std::fs::write(dest, &md)?;
                    if json {
                        println!(
                            "{}",
                            serde_json::json!({ "out": dest.display().to_string(), "bytes": md.len() })
                        );
                    }
                }
                None => {
                    if json {
                        println!(
                            "{}",
                            serde_json::json!({ "path": path.display().to_string(), "markdown": md })
                        );
                    } else {
                        print!("{md}");
                    }
                }
            }
        }
        Command::Search { path, query, json } => {
            let doc = open_pdf(&path)?;
            let mut hits = Vec::new();
            for page in 0..doc.page_count() {
                for rects in doc.find(page as u32, &query) {
                    hits.push(serde_json::json!({ "page": page, "rects": rects }));
                }
            }
            if json {
                println!(
                    "{}",
                    serde_json::json!({
                        "path": path.display().to_string(),
                        "query": query,
                        "hits": hits,
                    })
                );
            } else {
                for hit in &hits {
                    println!("page {}", hit["page"].as_u64().unwrap_or(0) + 1);
                }
                eprintln!("{} hit(s)", hits.len());
            }
        }
        Command::Render {
            path,
            out,
            page,
            scale,
            force_interpolation,
        } => {
            let doc = open_pdf(&path)?;
            let bmp = doc.render_page_with(page_or_default(page), scale, force_interpolation)?;
            let mut rgba = bmp.bgra.clone();
            for px in rgba.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
            }
            let img = image::RgbaImage::from_raw(bmp.width, bmp.height, rgba)
                .ok_or_else(|| CliError::Message("internal: bad bitmap size".into()))?;
            img.save_with_format(&out, image::ImageFormat::Png)?;
        }
        Command::Pages { action } => match action {
            PagesAction::Keep { path, ranges, out } => {
                let total = open_pdf(&path)?.page_count() as u32;
                let order = hippo_pdf::tools::parse_ranges(&ranges, total)?;
                let bytes = std::fs::read(&path)?;
                std::fs::write(&out, hippo_pdf::tools::reorganize_pdf(&bytes, &order, &[])?)?;
            }
            PagesAction::Delete { path, ranges, out } => {
                let total = open_pdf(&path)?.page_count() as u32;
                let delete: std::collections::HashSet<u32> =
                    hippo_pdf::tools::parse_ranges(&ranges, total)?
                        .into_iter()
                        .collect();
                let order: Vec<u32> = (1..=total).filter(|p| !delete.contains(p)).collect();
                if order.is_empty() {
                    return Err(CliError::Message("cannot delete every page".into()));
                }
                let bytes = std::fs::read(&path)?;
                std::fs::write(&out, hippo_pdf::tools::reorganize_pdf(&bytes, &order, &[])?)?;
            }
            PagesAction::Rotate { path, degrees, out } => {
                let quarters = match degrees {
                    90 => 1,
                    180 => 2,
                    270 => 3,
                    other => {
                        return Err(CliError::Message(format!(
                            "degrees must be 90, 180, or 270 (got {other})"
                        )));
                    }
                };
                let total = open_pdf(&path)?.page_count() as u32;
                let order: Vec<u32> = (1..=total).collect();
                let rotations: Vec<(u32, u8)> = order.iter().map(|&p| (p, quarters)).collect();
                let bytes = std::fs::read(&path)?;
                std::fs::write(
                    &out,
                    hippo_pdf::tools::reorganize_pdf(&bytes, &order, &rotations)?,
                )?;
            }
        },
        Command::Merge { inputs, out } => {
            let mut all = Vec::new();
            for input in &inputs {
                all.push(std::fs::read(input)?);
            }
            std::fs::write(&out, hippo_pdf::tools::merge_pdfs(&all)?)?;
        }
        Command::Split {
            path,
            ranges,
            out_dir,
        } => {
            let total = open_pdf(&path)?.page_count() as u32;
            let groups: Vec<(u32, u32)> = match &ranges {
                Some(spec) => {
                    // One output per comma-separated part ("1-2,3" -> two files).
                    let mut groups = Vec::new();
                    for part in spec.split(',') {
                        let pages = hippo_pdf::tools::parse_ranges(part, total)?;
                        groups.push((*pages.first().unwrap(), *pages.last().unwrap()));
                    }
                    groups
                }
                None => (1..=total).map(|p| (p, p)).collect(),
            };
            let bytes = std::fs::read(&path)?;
            let parts = hippo_pdf::tools::split_pdf(&bytes, &groups)?;
            std::fs::create_dir_all(&out_dir)?;
            for ((start, end), part) in groups.iter().zip(&parts) {
                std::fs::write(out_dir.join(format!("part-{start:03}-{end:03}.pdf")), part)?;
            }
        }
        Command::Compress { path, out } => {
            let bytes = std::fs::read(&path)?;
            std::fs::write(&out, hippo_pdf::tools::compress_pdf(&bytes)?)?;
        }
        Command::Annotate {
            path,
            page,
            text,
            kind,
            color,
            note,
            out,
        } => {
            let bytes = std::fs::read(&path)?;
            let doc = open_pdf(&path)?;
            let rects = doc.find(page, &text).into_iter().next().ok_or_else(|| {
                CliError::Message(format!("quote not found on page {}", page + 1))
            })?;
            let spec = hippo_pdf::tools::AnnotationSpec {
                page,
                rects,
                kind: parse_kind(&kind)?,
                color,
                opacity: 1.0,
                contents: note,
            };
            let (annotated, _) = hippo_pdf::tools::export_annotated_pdf(&bytes, &[spec])?;
            std::fs::write(&out, annotated)?;
        }
        Command::Watermark {
            path,
            text,
            opacity,
            out,
        } => {
            let bytes = std::fs::read(&path)?;
            std::fs::write(
                &out,
                hippo_pdf::tools::watermark_pdf(&bytes, &text, opacity)?,
            )?;
        }
        Command::Number { path, format, out } => {
            let bytes = std::fs::read(&path)?;
            std::fs::write(&out, hippo_pdf::tools::page_numbers_pdf(&bytes, &format)?)?;
        }
        Command::Workspaces { action } => match action {
            WorkspacesAction::List { workspace, json } => {
                let reg = hippo_store::WorkspaceRegistry::load(&workspace_dir(workspace))?;
                if json {
                    let arr: Vec<_> = reg
                        .list()
                        .iter()
                        .map(|w| {
                            serde_json::json!({
                                "id": w.id,
                                "name": w.name,
                                "is_default": w.is_default,
                                "active": w.id == reg.active_id(),
                            })
                        })
                        .collect();
                    println!(
                        "{}",
                        serde_json::json!({ "active": reg.active_id(), "workspaces": arr })
                    );
                } else {
                    for w in reg.list() {
                        let marker = if w.id == reg.active_id() { "*" } else { " " };
                        println!("{marker} {} ({})", w.id, w.name);
                    }
                }
            }
            WorkspacesAction::Create { name, workspace } => {
                let mut reg = hippo_store::WorkspaceRegistry::load(&workspace_dir(workspace))?;
                let info = reg.create(&name)?;
                println!("created workspace {} ({})", info.id, info.name);
            }
            WorkspacesAction::Use { id, workspace } => {
                let mut reg = hippo_store::WorkspaceRegistry::load(&workspace_dir(workspace))?;
                let info = reg.switch(&id)?;
                println!("active workspace: {} ({})", info.id, info.name);
            }
        },
        Command::Library { action } => match action {
            LibraryAction::Import { file, workspace } => {
                let bytes = std::fs::read(&file)?;
                let display_name = file
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "document".into());
                let extension = display_name
                    .rsplit('.')
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let (page_count, page_texts) = if extension == "pdf" {
                    let doc = open_pdf(&file)?;
                    let texts = (0..doc.page_count() as u32)
                        .map(|page| {
                            doc.page_text(page)
                                .map(|text| (page, text.text))
                                .ok_or_else(|| {
                                    CliError::Message(format!(
                                        "Could not extract text from PDF page {}",
                                        page + 1
                                    ))
                                })
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    (Some(doc.page_count() as u32), texts)
                } else if hippo_formats::is_supported(&display_name) {
                    let pages = hippo_formats::extract_for_index(&bytes, &display_name)
                        .map_err(CliError::Message)?;
                    let count = (!pages.is_empty()).then_some(pages.len() as u32);
                    (count, pages)
                } else {
                    (None, Vec::new())
                };
                let mime = match display_name
                    .rsplit('.')
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "epub" => "application/epub+zip",
                    "docx" => {
                        "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
                    }
                    "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                    "md" | "markdown" => "text/markdown",
                    "txt" | "text" => "text/plain",
                    _ => "application/octet-stream",
                };
                let mut store = open_library_store(workspace)?.0;
                let meta = hippo_store::ImportMeta {
                    display_name,
                    title: None,
                    mime: Some(mime.into()),
                    page_count,
                    page_texts,
                };
                let rec = store.import_bytes(&bytes, meta)?;
                println!("imported document {} ({})", rec.id, rec.display_name);
            }
            LibraryAction::List { workspace, json } => {
                let store = open_library_store(workspace)?.0;
                let docs = store.list_documents(false)?;
                if json {
                    let arr: Vec<_> = docs
                        .iter()
                        .map(|d| {
                            serde_json::json!({
                                "id": d.id,
                                "display_name": d.display_name,
                                "blob": d.blob.to_hex(),
                                "page_count": d.page_count,
                                "size_bytes": d.size_bytes,
                            })
                        })
                        .collect();
                    println!("{}", serde_json::json!({ "documents": arr }));
                } else {
                    for d in &docs {
                        println!(
                            "{}\t{}\t{} page(s)",
                            d.id,
                            d.display_name,
                            d.page_count.unwrap_or(0)
                        );
                    }
                }
            }
            LibraryAction::Annotate {
                doc,
                out,
                workspace,
            } => {
                let store = open_library_store(workspace)?.0;
                let rec = store
                    .get_document(doc)?
                    .ok_or_else(|| CliError::Message(format!("no document {doc}")))?;
                let bytes = store.blobs().read(rec.blob)?;
                let marks = store.list_marks(doc)?;
                if marks.is_empty() {
                    return Err(CliError::Message(format!("document {doc} has no marks")));
                }
                let pdf = hippo_pdf::PdfDocument::open_with_password(
                    Arc::new(bytes.clone()),
                    &std::env::var("HIPPO_PDF_PASSWORD").unwrap_or_default(),
                )?;
                let mut specs = Vec::new();
                for mark in &marks {
                    let Some(rects) = pdf
                        .find(mark.page, &mark.quote)
                        .into_iter()
                        .nth(mark.occurrence as usize)
                    else {
                        eprintln!(
                            "hippo: skipping unlocatable mark {} (quote not found)",
                            mark.id
                        );
                        continue;
                    };
                    specs.push(hippo_pdf::tools::AnnotationSpec {
                        page: mark.page,
                        rects,
                        kind: parse_kind(&mark.kind)?,
                        color: mark.color.clone(),
                        opacity: mark.opacity,
                        contents: mark.note.clone(),
                    });
                }
                let (annotated, _) = hippo_pdf::tools::export_annotated_pdf(&bytes, &specs)?;
                std::fs::write(&out, annotated)?;
            }
            LibraryAction::Search {
                query,
                workspace,
                json,
            } => {
                let store = open_library_store(workspace)?.0;
                let hits = store.search(&query, 20)?;
                if json {
                    println!("{}", serde_json::to_string(&hits).unwrap_or_default());
                } else {
                    for h in &hits {
                        println!(
                            "doc {} p{}: {}",
                            h.document,
                            h.page
                                .map(|p| (p + 1).to_string())
                                .unwrap_or_else(|| "?".into()),
                            h.snippet
                        );
                    }
                }
            }
        },
    }
    Ok(())
}
