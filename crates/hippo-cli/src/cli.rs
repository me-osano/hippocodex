//! Clap command definitions for the `hippo` CLI.

use std::path::PathBuf;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "hippo", version, about = "Hippocodex command-line tools", long_about = None)]
pub(crate) struct Cli {
    #[command(subcommand)]
    pub(crate) command: Command,
}

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Show document metadata (pages, outline).
    Info {
        path: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Extract text (one page with --page, else all pages).
    Text {
        path: PathBuf,
        #[arg(long)]
        page: Option<usize>,
        #[arg(long)]
        json: bool,
    },
    /// Convert to Markdown (## Page headings + extracted text). Writes to
    /// stdout unless -o is given.
    Markdown {
        path: PathBuf,
        #[arg(short, long)]
        out: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Find all occurrences of a query string in a PDF.
    Search {
        path: PathBuf,
        query: String,
        #[arg(long)]
        json: bool,
    },
    /// Render a page to PNG.
    Render {
        path: PathBuf,
        #[arg(short, long)]
        out: PathBuf,
        #[arg(long)]
        page: Option<usize>,
        #[arg(long, default_value_t = 2.0)]
        scale: f32,
        /// Force bilinear interpolation for embedded images.
        #[arg(long)]
        force_interpolation: bool,
    },
    /// Page operations: keep/delete/rotate page ranges (writes a new PDF).
    Pages {
        #[command(subcommand)]
        action: PagesAction,
    },
    /// Merge PDFs into one (inputs in order).
    Merge {
        inputs: Vec<PathBuf>,
        #[arg(short, long)]
        out: PathBuf,
    },
    /// Split a PDF into files per range (--ranges "1-3,7") or per page.
    Split {
        path: PathBuf,
        #[arg(long)]
        ranges: Option<String>,
        #[arg(short, long)]
        out_dir: PathBuf,
    },
    /// Lossless stream compression (+ prune unreachable objects).
    Compress {
        path: PathBuf,
        #[arg(short, long)]
        out: PathBuf,
    },
    /// Write one markup annotation (--kind highlight|underline|strikethrough|
    /// squiggle, --color name/#rrggbb) into a copy of a PDF.
    Annotate {
        path: PathBuf,
        /// 0-based page.
        #[arg(long, default_value_t = 0)]
        page: u32,
        /// Quote text to locate (first occurrence).
        text: String,
        #[arg(long, default_value = "highlight")]
        kind: String,
        #[arg(long, default_value = "yellow")]
        color: String,
        #[arg(long)]
        note: Option<String>,
        #[arg(short, long)]
        out: PathBuf,
    },
    /// Stamp a rotated watermark on every page.
    Watermark {
        path: PathBuf,
        text: String,
        #[arg(long, default_value_t = 0.35)]
        opacity: f32,
        #[arg(short, long)]
        out: PathBuf,
    },
    /// Stamp page numbers ({n} / {total} format) on every page.
    Number {
        path: PathBuf,
        #[arg(long, default_value = "{n} / {total}")]
        format: String,
        #[arg(short, long)]
        out: PathBuf,
    },
    /// Manage workspaces (separate libraries under one data root).
    Workspaces {
        #[command(subcommand)]
        action: WorkspacesAction,
    },
    /// Manage the local library (SQLite + blob store).
    Library {
        #[command(subcommand)]
        action: LibraryAction,
    },
}

#[derive(Subcommand)]
pub(crate) enum PagesAction {
    /// Keep only the given pages ("1-3,7").
    Keep {
        path: PathBuf,
        ranges: String,
        #[arg(short, long)]
        out: PathBuf,
    },
    /// Delete the given pages ("2,4-6").
    Delete {
        path: PathBuf,
        ranges: String,
        #[arg(short, long)]
        out: PathBuf,
    },
    /// Rotate all pages clockwise by 90, 180, or 270 degrees.
    Rotate {
        path: PathBuf,
        #[arg(long)]
        degrees: u32,
        #[arg(short, long)]
        out: PathBuf,
    },
}

#[derive(Subcommand)]
pub(crate) enum WorkspacesAction {
    /// List workspaces (active marked).
    List {
        #[arg(long)]
        workspace: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Create a workspace (slug id allocated from the name).
    Create {
        name: String,
        #[arg(long)]
        workspace: Option<PathBuf>,
    },
    /// Switch the active workspace.
    Use {
        id: String,
        #[arg(long)]
        workspace: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
pub(crate) enum LibraryAction {
    /// Import a file (copied into the store; original untouched).
    Import {
        file: PathBuf,
        /// Workspace directory (default: $HIPPO_WORKSPACE or XDG data dir).
        #[arg(long)]
        workspace: Option<PathBuf>,
    },
    /// List documents in the workspace.
    List {
        #[arg(long)]
        workspace: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Export a library document with its stored marks as live annotations.
    Annotate {
        /// Document id (see `library list`).
        doc: u64,
        #[arg(short, long)]
        out: PathBuf,
        #[arg(long)]
        workspace: Option<PathBuf>,
    },
    /// Full-text search the library.
    Search {
        query: String,
        #[arg(long)]
        workspace: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
}
