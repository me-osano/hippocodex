import { open, save } from "@tauri-apps/plugin-dialog";
import { invoke } from "@tauri-apps/api/core";
import { bundleExportFileName } from "./format";

// Mirrors of the Rust DTOs in crates/core (serde rename = field names).

export interface PageSize {
  width: number;
  height: number;
}

export type DocumentKind =
  | "pdf"
  | "markdown"
  | "text"
  | "code"
  | "image"
  | "word"
  | "csv"
  | "xlsx"
  | "pptx"
  | "epub"
  | "html";

export interface DocumentInfo {
  id: string;
  title: string | null;
  author: string | null;
  page_count: number;
  page_sizes: PageSize[];
  needs_password: boolean;
  source_path: string | null;
  kind: DocumentKind;
  /** Recents-list ordering timestamp (unix secs); frontend-derived. */
  opened_at?: number;
  /** Set for external (not-in-library) recents entries: the path to reopen. */
  external_path?: string | null;
}

export interface ExifInfo {
  date_time: string | null;
  make: string | null;
  model: string | null;
  software: string | null;
  description: string | null;
}

export interface OpenFileResult {
  kind: DocumentKind;
  /** Canonical path for external previews; opaque library id (content
   *  hash) for managed documents. */
  path: string;
  document_id: string;
  in_library: boolean;
  title: string | null;
  language: string | null;
  text: string | null;
  format: string | null;
  width: number | null;
  height: number | null;
  file_size: number;
  exif: ExifInfo | null;
  /** Word/EPUB/HTML text blocks; empty for other kinds. */
  word_blocks: WordBlock[];
  /** Spreadsheet/CSV cells; null for other kinds. */
  table: TableData | null;
  /** Presentation viewer model; present only for kind "pptx". */
  presentation?: PresentationModel | null;
}

export interface PresentationModel {
  width: number;
  height: number;
  slides: PresentationSlide[];
  notice?: string | null;
}

export interface PresentationSlide {
  number: number;
  title: string;
  hidden: boolean;
  notes: string;
  background?: Fill | null;
  elements: SlideElement[];
}

export type SlideElement =
  | {
      kind: "text_shape";
      x: number; y: number; w: number; h: number; rot: number;
      flip_h: boolean; flip_v: boolean; geom: string;
      adj: number[]; cust_path?: string | null;
      fill?: Fill | null; line?: LineStyle | null;
      shadow?: Shadow | null; text: TextBody;
    }
  | {
      kind: "picture";
      x: number; y: number; w: number; h: number; rot: number;
      flip_h: boolean; flip_v: boolean; geom: string;
      image: string; crop: number[];
      line?: LineStyle | null; shadow?: Shadow | null;
    }
  | {
      kind: "table";
      x: number; y: number; w: number; h: number; rot: number;
      cols: number[]; rows: TableRow[];
    }
  | {
      kind: "chart";
      x: number; y: number; w: number; h: number; rot: number;
      chart: ChartModel;
    }
  | {
      kind: "placeholder";
      x: number; y: number; w: number; h: number; rot: number;
      label: string;
    };

export type Fill =
  | { kind: "solid"; color: string; alpha: number }
  | { kind: "gradient"; gradient_kind: string; angle: number; stops: GradientStop[] }
  | { kind: "blip"; image: string };

export interface GradientStop { pos: number; color: string; alpha: number; }
export interface LineStyle { color: string; alpha: number; width: number; dash: string; }
export interface Shadow { dx: number; dy: number; blur: number; color: string; alpha: number; }

export interface TextBody {
  paras: TextPara[];
  anchor: string;
  insets: number[];
  font_scale?: number;
  line_reduction?: number;
}

export interface TextPara {
  runs: TextRun[];
  level: number;
  bullet?: string | null;
  align: string;
  rtl: boolean;
  space_before: number;
  space_after: number;
  line_spacing?: number | null;
}

export interface TextRun {
  text: string;
  size: number;
  bold: boolean;
  italic: boolean;
  underline: boolean;
  strike: boolean;
  color?: string | null;
  alpha: number;
  font?: string | null;
  baseline: number;
}

export interface TableRow { height: number; cells: TableCell[]; }
export interface TableCell {
  text: TextBody;
  fill?: Fill | null;
  col_span: number;
  row_span: number;
}

export interface ChartModel {
  kind: string;
  title: string;
  categories: string[];
  series: ChartSeries[];
  hole_size: number;
}

export interface ChartSeries { name: string; values: number[]; color: string; }

export interface TableSheet {
  name: string;
  rows: string[][];
}

export interface TableData {
  sheets: TableSheet[];
}

export type WordBlockKind = "paragraph" | "heading" | "list";

export interface WordBlock {
  kind: WordBlockKind;
  text: string;
}

export interface ReadingPosition {
  page: number;
  zoom: number;
  scroll_offset: number;
}

export interface SearchHit {
  page: number;
  offset: number;
  snippet: string;
}

export interface OutlineItem {
  title: string;
  page: number | null;
  level: number;
}

export interface Bookmark {
  id: string;
  document_id: string;
  page: number;
  label: string | null;
  created_at: number;
}

export type AnnotationKind =
  | "highlight"
  | "underline"
  | "strikethrough"
  | "squiggly"
  | "note"
  | "sticky_note"
  | "drawing";

export interface NormalizedRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** One quad of a markup annotation, normalized display-space corners
 *  in spec order: upper-left, upper-right, lower-left, lower-right. */
export interface NormalizedQuad {
  x1: number;
  y1: number;
  x2: number;
  y2: number;
  x3: number;
  y3: number;
  x4: number;
  y4: number;
}

/** One point of a freehand stroke, normalized page coordinates. */
export interface NormalizedPoint {
  x: number;
  y: number;
}

export interface Annotation {
  id: string;
  document_id: string;
  page: number;
  kind: AnnotationKind;
  rect: NormalizedRect;
  color: string;
  /** Opacity 0..1 (highlight washes default below 1). */
  opacity: number;
  text: string | null;
  /** User note attached to the mark (popup contents). */
  note: string | null;
  /** Shared by the per-line boxes of one selection-driven mark. */
  group_id?: string | null;
  /** Per-line quad geometry; empty = derive from rect. */
  quads?: NormalizedQuad[];
  /** Freehand stroke points for Drawing marks; empty otherwise. */
  strokes?: NormalizedPoint[];
  created_at: number;
  updated_at: number;
}

/** Annotation embedded in the PDF file itself (read-only listing). */
export interface EmbeddedAnnotation {
  page: number;
  kind: string;
  rect: NormalizedRect;
  quads?: NormalizedQuad[];
  text: string | null;
}

export function listEmbeddedAnnotations(): Promise<EmbeddedAnnotation[]> {
  return invoke<EmbeddedAnnotation[]>("list_embedded_annotations");
}

export interface TextChar {
  rect: NormalizedRect;
  text: string;
}

export interface TextLine {
  rect: NormalizedRect;
  text: string;
  /** Per-character boxes concatenating to `text` (custom selection hit-testing). */
  chars?: TextChar[];
}

export interface EngineStatus {
  compiled_with_pdfium: boolean;
  library_path: string | null;
}

export interface OpenResult {
  info: DocumentInfo;
  position: ReadingPosition | null;
  in_library: boolean;
}

export interface LibraryOpenResult {
  kind: DocumentKind;
  pdf: OpenResult | null;
  file: OpenFileResult | null;
}

const CODE_EXTENSIONS = [
  "rs", "js", "mjs", "cjs", "ts", "tsx", "jsx", "py", "rb", "java", "c", "h", "cpp",
  "cc", "cxx", "hpp", "cs", "go", "php", "sh", "bash", "zsh", "pl", "lua", "r", "sql",
  "swift", "kt", "scala", "hs", "css", "scss", "less", "xml", "json", "yaml",
  "yml", "toml", "ini",
];

// The combined group MUST come first: GTK file choosers default to the
// first filter, which previously hid every non-PDF file behind a group
// switch most users never find.
const DOCUMENT_PICKER_FILTERS = [
  {
    name: "All supported documents",
    extensions: [
      "pdf",
      "md", "markdown", "mkd", "txt", "text", "log", "csv", "tsv",
      ...CODE_EXTENSIONS,
      "png", "jpg", "jpeg", "gif", "webp", "bmp", "svg",
      "docx", "xlsx", "pptx", "epub", "html", "htm",
    ],
  },
  { name: "PDF documents", extensions: ["pdf"] },
  { name: "Markdown & text", extensions: ["md", "markdown", "mkd", "txt", "text", "log"] },
  { name: "Data tables", extensions: ["csv", "tsv", "xlsx"] },
  { name: "Office & EPUB", extensions: ["docx", "xlsx", "pptx", "epub"] },
  { name: "Web pages", extensions: ["html", "htm"] },
  { name: "Code", extensions: CODE_EXTENSIONS },
  { name: "Images", extensions: ["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg"] },
];

export async function openDocumentDialog(): Promise<string | null> {
  const selected = await open({
    multiple: false,
    filters: DOCUMENT_PICKER_FILTERS,
  });
  return typeof selected === "string" ? selected : null;
}

/** Multi-file picker for the import-review flow. */
export async function openDocumentsDialog(): Promise<string[]> {
  const selected = await open({
    multiple: true,
    filters: DOCUMENT_PICKER_FILTERS,
  });
  if (typeof selected === "string") return [selected];
  return Array.isArray(selected) ? selected : [];
}

export interface ImportPreviewItem {
  path: string;
  original_name: string;
  kind: DocumentKind | null;
  size: number | null;
  status: "new" | "exists" | "unsupported" | "error";
  message: string | null;
}

export interface ImportFilesReport {
  imported: number;
  existing: number;
  failed: number;
  /** Ids of newly inserted documents (collection assignment, etc.). */
  imported_ids: string[];
}

export interface IndexJob {
  id: string;
  document_id: string;
  kind: string;
  status: string;
  pages_done: number;
  pages_total: number;
  error: string | null;
  created_at: number;
  updated_at: number;
}

export function previewImport(paths: string[]): Promise<ImportPreviewItem[]> {
  return invoke<ImportPreviewItem[]>("preview_import", { paths });
}

export function importFiles(paths: string[]): Promise<ImportFilesReport> {
  return invoke<ImportFilesReport>("import_files", { paths });
}

/** Recursively list supported documents under a picked folder (paths only;
 * the import dialog previews and confirms them like picked files). */
export function scanImportFolder(dir: string): Promise<string[]> {
  return invoke<string[]>("scan_import_folder", { dir });
}

export function exportDocument(id: string, dest: string): Promise<void> {
  return invoke<void>("export_document", { id, dest });
}

export async function exportDocumentDialog(defaultName: string): Promise<string | null> {
  const selected = await save({ defaultPath: defaultName });
  return typeof selected === "string" ? selected : null;
}

export function listJobs(documentId: string): Promise<IndexJob[]> {
  return invoke<IndexJob[]>("list_jobs", { documentId });
}

// ---------------------------------------------------------------------------
// Document tools (Phase 3): inputs are library ids or picked files; outputs
// always go through native save/folder dialogs chosen by the user.
// ---------------------------------------------------------------------------

export type ToolSource =
  | { kind: "library"; id: string }
  | { kind: "file"; path: string };

export interface ToolReport {
  outputs: number;
  message: string;
}

export interface ToolImportResult {
  id: string;
  name: string;
  is_new: boolean;
}

/** Unique temp output path for a tool run whose result will be
 *  imported into the library (empty name = the temp directory). */
export function toolTempOutputPath(name: string): Promise<string> {
  return invoke<string>("tool_temp_output_path", { name });
}

/** Store tool output file(s) under the temp workspace as library
 *  documents and clean the temp files up. */
export function importToolOutputs(path: string): Promise<ToolImportResult[]> {
  return invoke<ToolImportResult[]>("import_tool_outputs", { path });
}

export async function pickDirectoryDialog(): Promise<string | null> {
  const selected = await open({ multiple: false, directory: true });
  return typeof selected === "string" ? selected : null;
}

export function toolMerge(sources: ToolSource[], dest: string): Promise<ToolReport> {
  return invoke<ToolReport>("tool_merge", { sources, dest });
}

export function toolSplit(
  source: ToolSource,
  spec: string,
  destDir: string,
): Promise<ToolReport> {
  return invoke<ToolReport>("tool_split", { source, spec, destDir });
}

export function toolOrganize(
  source: ToolSource,
  order: number[],
  rotations: Array<[number, number]>,
  dest: string,
): Promise<ToolReport> {
  return invoke<ToolReport>("tool_organize", { source, order, rotations, dest });
}

export function toolRotate(
  source: ToolSource,
  quarterTurns: number,
  dest: string,
): Promise<ToolReport> {
  return invoke<ToolReport>("tool_rotate", { source, quarterTurns, dest });
}

export type CompressLevel = "lossless" | "quality" | "balanced" | "smallest";

export interface ToolProgress {
  run_id: string;
  done: number;
  total: number;
}

export function toolCompress(
  source: ToolSource,
  dest: string,
  level: CompressLevel = "lossless",
  grayscale = false,
  runId?: string,
): Promise<ToolReport> {
  return invoke<ToolReport>("tool_compress", {
    source,
    dest,
    level,
    grayscale,
    runId: runId ?? null,
  });
}

/** Cancel an in-flight tool run (compression) by run id. */
export function toolCancel(runId: string): Promise<void> {
  return invoke<void>("tool_cancel", { runId });
}

export function toolWatermark(
  source: ToolSource,
  dest: string,
  text: string,
  opacity: number,
  diagonal: boolean,
): Promise<ToolReport> {
  return invoke<ToolReport>("tool_watermark", { source, dest, text, opacity, diagonal });
}

export function toolPageNumbers(
  source: ToolSource,
  dest: string,
  align: string,
  atTop: boolean,
  showTotal: boolean,
): Promise<ToolReport> {
  return invoke<ToolReport>("tool_page_numbers", {
    source,
    dest,
    align,
    atTop,
    showTotal,
  });
}

/** Small rendered thumbnails (data URLs, null per failed page) for the
 *  first `maxPages` pages — used by the organize editor. */
export function toolPdfThumbnails(
  source: ToolSource,
  maxPages?: number,
): Promise<(string | null)[]> {
  return invoke<(string | null)[]>("tool_pdf_thumbnails", {
    source,
    maxPages: maxPages ?? null,
  });
}

export function toolPdfToText(source: ToolSource, dest: string): Promise<ToolReport> {
  return invoke<ToolReport>("tool_pdf_to_text", { source, dest });
}

export function toolPdfToMarkdown(source: ToolSource, dest: string): Promise<ToolReport> {
  return invoke<ToolReport>("tool_pdf_to_markdown", { source, dest });
}

export function toolMarkdownToPdf(source: ToolSource, dest: string): Promise<ToolReport> {
  return invoke<ToolReport>("tool_markdown_to_pdf", { source, dest });
}

export function toolWordToPdf(source: ToolSource, dest: string): Promise<ToolReport> {
  return invoke<ToolReport>("tool_word_to_pdf", { source, dest });
}

export function toolPptxToPdf(source: ToolSource, dest: string): Promise<ToolReport> {
  return invoke<ToolReport>("tool_pptx_to_pdf", { source, dest });
}

export function toolXlsxToPdf(source: ToolSource, dest: string): Promise<ToolReport> {
  return invoke<ToolReport>("tool_xlsx_to_pdf", { source, dest });
}

/** Whether a system LibreOffice executable is available for the
 *  PowerPoint/Excel → PDF tools (feature-detected at runtime). */
export function libreofficeAvailable(): Promise<boolean> {
  return invoke<boolean>("libreoffice_available");
}

export interface LibreOfficeInfo {
  path: string;
  version: string;
}

/** Detected LibreOffice executable + version, or null when absent. */
export function libreofficeInfo(): Promise<LibreOfficeInfo | null> {
  return invoke<LibreOfficeInfo | null>("libreoffice_info");
}


export function toolImagesToPdf(
  sources: ToolSource[],
  dest: string,
  runId?: string,
): Promise<ToolReport> {
  return invoke<ToolReport>("tool_images_to_pdf", {
    sources,
    dest,
    runId: runId ?? null,
  });
}

export function toolPdfToJpg(
  source: ToolSource,
  destDir: string,
  scale: number,
  runId?: string,
): Promise<ToolReport> {
  return invoke<ToolReport>("tool_pdf_to_jpg", {
    source,
    destDir,
    scale,
    runId: runId ?? null,
  });
}

export function toolPdfPageCount(source: ToolSource): Promise<number> {
  return invoke<number>("tool_pdf_page_count", { source });
}

/** Open a non-PDF document (or detect a PDF by magic bytes and report
 *  kind "pdf" so the caller routes through the PDF engine). */
export function openAnyDocument(path: string): Promise<OpenFileResult> {
  return invoke<OpenFileResult>("open_any_document", { path });
}

/** Custom-protocol URL for the currently approved non-PDF file (images).
 *  The backend ignores the path segment and serves only that file. */
export function docFileUrl(): string {
  if (typeof window !== "undefined" && navigator.userAgent.includes("Windows")) {
    return "http://hippodoc.localhost/image";
  }
  return "hippodoc://localhost/image";
}

export function engineStatus(): Promise<EngineStatus> {
  return invoke<EngineStatus>("engine_status");
}

export function openDocument(path: string, password?: string): Promise<OpenResult> {
  return invoke<OpenResult>("open_document", { path, password: password ?? null });
}

export function closeDocument(): Promise<void> {
  return invoke<void>("close_document");
}

/** Build the pdfpage:// URL for a page render (priority 1 = visible,
 *  2 = overscan, 3 = thumbnail). The custom protocol renders on demand:
 *  L1 memory cache -> disk cache -> priority worker queue. The URL embeds
 *  the server-side render epoch; after `setRenderEpoch` resolves, URLs
 *  must be regenerated so they carry the new epoch. */
export function pageUrl(page: number, scale: number, rotation = 0, priority = 1): Promise<string> {
  return invoke<string>("page_url", { page, scale, rotation, priority });
}

/** Display-point rect (final rotation space) for tile renders. */
export interface TileRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** Build the pdfpage:// URL for one tile at an exact scale (device px
 *  per point). Tiles sharpen deep zooms where the capped full-page
 *  render under-supplies pixels; cached in tile L1/disk server-side. */
export function tileUrl(
  page: number,
  rect: TileRect,
  scale: number,
  rotation = 0,
  priority = 1,
  ix = 0,
  iy = 0,
): Promise<string> {
  return invoke<string>("tile_url", {
    page,
    x: rect.x,
    y: rect.y,
    width: rect.width,
    height: rect.height,
    scale,
    rotation,
    priority,
    ix,
    iy,
  });
}

/** Bump the render epoch: queued stale renders are dropped by the worker. */
export function setRenderEpoch(): Promise<number> {
  return invoke<number>("set_render_epoch");
}

/** Extracted text lines (unrotated-page normalized rects) for selection/search overlay. */
export function getDocumentPageText(documentId: string, page: number): Promise<string | null> {
  return invoke<string | null>("get_document_page_text", { documentId, page });
}

export function getPageTextLines(page: number, documentId: string): Promise<TextLine[]> {
  return invoke<TextLine[]>("get_page_text_lines", { documentId, page });
}

export interface OcrStatus {
  enabled: boolean;
  languages: string[];
}

export function ocrStatus(): Promise<OcrStatus> {
  return invoke<OcrStatus>("ocr_status");
}

export function setOcrLanguage(language: string): Promise<void> {
  return invoke<void>("set_ocr_language", { language });
}

export function getOutline(): Promise<OutlineItem[]> {
  return invoke<OutlineItem[]>("get_outline");
}

export function listBookmarks(documentId: string): Promise<Bookmark[]> {
  return invoke<Bookmark[]>("list_bookmarks", { documentId });
}

export function addBookmark(
  id: string,
  documentId: string,
  page: number,
  label: string | null,
): Promise<void> {
  return invoke<void>("add_bookmark", { id, documentId, page, label });
}

export function deleteBookmark(id: string): Promise<void> {
  return invoke<void>("delete_bookmark", { id });
}

export interface Note {
  id: string;
  title: string;
  body: string;
  revision: number;
  created_at: number;
  updated_at: number;
  /** Library document this note was registered from; null for created notes. */
  document_id: string | null;
  tags: string[];
}

export interface NoteSummary {
  id: string;
  title: string;
  revision: number;
  updated_at: number;
  /** Library document this note was registered from; null for created notes. */
  document_id: string | null;
  tags: string[];
  /** Body snippet after the title line (list-row preview); may be empty. */
  preview?: string;
}

export function createNote(id: string, body: string): Promise<Note> {
  return invoke<Note>("create_note", { id, body });
}

export function getNote(id: string): Promise<Note | null> {
  return invoke<Note | null>("get_note", { id });
}

export function listNotes(): Promise<NoteSummary[]> {
  return invoke<NoteSummary[]>("list_notes");
}

/** Resolve (registering on first use) the editable note linked to a
 *  library Markdown document; null when the document is too large. */
export function ensureDocumentNoteId(documentId: string): Promise<string | null> {
  return invoke<string | null>("ensure_document_note_id", { documentId });
}

export interface NoteVersionEntry {
  revision: number;
  created_at: number;
  preview: string;
}

export function listNoteVersions(id: string): Promise<NoteVersionEntry[]> {
  return invoke<NoteVersionEntry[]>("list_note_versions", { id });
}

export function getNoteVersion(id: string, revision: number): Promise<string | null> {
  return invoke<string | null>("get_note_version", { id, revision });
}

export function setNoteTags(id: string, tags: string[]): Promise<string[]> {
  return invoke<string[]>("set_note_tags", { id, tags });
}

export function saveNote(
  id: string,
  body: string,
  revision: number,
  maxVersions: number,
): Promise<Note> {
  return invoke<Note>("save_note", { id, body, revision, maxVersions });
}

export function deleteNote(id: string): Promise<void> {
  return invoke<void>("delete_note", { id });
}

export function trashNote(id: string): Promise<void> {
  return invoke<void>("trash_note", { id });
}

export function restoreNote(id: string): Promise<void> {
  return invoke<void>("restore_note", { id });
}

export function listTrashedNotes(): Promise<NoteSummary[]> {
  return invoke<NoteSummary[]>("list_trashed_notes");
}

export function exportNote(id: string, dest: string): Promise<void> {
  return invoke<void>("export_note", { id, dest });
}

export function listAnnotations(documentId: string, page?: number): Promise<Annotation[]> {
  return invoke<Annotation[]>("list_annotations", { documentId, page: page ?? null });
}

export function createAnnotation(annotation: Annotation): Promise<void> {
  return invoke<void>("create_annotation", { annotation });
}

export function deleteAnnotation(id: string): Promise<void> {
  return invoke<void>("delete_annotation", { id });
}

export function updateAnnotation(annotation: Annotation): Promise<void> {
  return invoke<void>("update_annotation", { annotation });
}

/** Write this document's marks into a copy of the PDF at `dest`:
 *  live annotations, or flattened into page content when `flattened`. */
export function exportAnnotatedPdf(
  documentId: string,
  dest: string,
  flattened: boolean,
): Promise<number> {
  return invoke<number>("export_annotated_pdf", { documentId, dest, flattened });
}

export function searchDocument(query: string): Promise<SearchHit[]> {
  return invoke<SearchHit[]>("search_document", { query });
}

export function saveReadingPosition(
  documentId: string,
  page: number,
  zoom: number,
  scrollOffset: number,
): Promise<void> {
  return invoke<void>("save_reading_position", {
    documentId,
    page,
    zoom,
    scrollOffset,
  });
}

export function listRecent(limit = 10): Promise<DocumentInfo[]> {
  return invoke<DocumentInfo[]>("list_recent", { limit });
}

export function listAllDocuments(): Promise<DocumentInfo[]> {
  return invoke<DocumentInfo[]>("list_all_documents");
}

export function deleteDocument(id: string): Promise<void> {
  return invoke<void>("delete_document", { id });
}

export function createCollection(id: string, name: string): Promise<void> {
  return invoke<void>("create_collection", { id, name });
}

export function listCollections(): Promise<[string, string][]> {
  return invoke<[string, string][]>("list_collections");
}

export function deleteCollection(id: string): Promise<void> {
  return invoke<void>("delete_collection", { id });
}

export function addDocumentToCollection(documentId: string, collectionId: string): Promise<void> {
  return invoke<void>("add_document_to_collection", { documentId, collectionId });
}

export function removeDocumentFromCollection(documentId: string, collectionId: string): Promise<void> {
  return invoke<void>("remove_document_from_collection", { documentId, collectionId });
}

export function listDocumentCollections(documentId: string): Promise<string[]> {
  return invoke<string[]>("list_document_collections", { documentId });
}

export function createTag(id: string, name: string): Promise<void> {
  return invoke<void>("create_tag", { id, name });
}

export function listTags(): Promise<[string, string][]> {
  return invoke<[string, string][]>("list_tags");
}

export function deleteTag(id: string): Promise<void> {
  return invoke<void>("delete_tag", { id });
}

export function addTagToDocument(documentId: string, tagId: string): Promise<void> {
  return invoke<void>("add_tag_to_document", { documentId, tagId });
}

export function removeTagFromDocument(documentId: string, tagId: string): Promise<void> {
  return invoke<void>("remove_tag_from_document", { documentId, tagId });
}

export function listDocumentTags(documentId: string): Promise<string[]> {
  return invoke<string[]>("list_document_tags", { documentId });
}

// ---------------------------------------------------------------------------
// Library (Phase 2): enriched listing, trash lifecycle, labels, search,
// hippobundle export/import.
// ---------------------------------------------------------------------------

export interface LibraryDocument {
  id: string;
  kind: DocumentKind;
  title: string | null;
  author: string | null;
  original_name: string;
  page_count: number;
  file_size: number | null;
  needs_password: boolean;
  created_at: number;
  last_opened_at: number;
  deleted_at_unix: number | null;
  extraction_quality: number | null;
  collections: string[];
  tags: string[];
  /** Markdown only: title derived from document content (linked note
   *  or first text line) when there is no explicit rename. */
  content_title?: string | null;
  /** An editable note is linked to this document (library Notes filter). */
  has_linked_note?: boolean;
  /** "created" for notes authored in Hippocodex (note:<uuid> entries),
   *  "imported" for files brought into the library. */
  origin?: string;
}

export interface LibrarySearchHit {
  document_id: string;
  page: number | null;
  snippet: string;
  /** "document" | "note" (created-note hits open the Notes workspace). */
  kind: string;
  title: string | null;
  score: number;
  /** Char offsets into the hit page's text (chunk provenance). */
  char_start: number | null;
  char_end: number | null;
}

export interface ImportReport {
  imported: number;
  skipped: number;
  deduped: number;
  annotations: number;
  pages: number;
  labelsLinked: number;
  notes: number;
  attachments: number;
}

export interface ExportReport {
  documents: number;
  annotations: number;
  pages: number;
  bytes: number;
  notes: number;
  attachments: number;
}

export async function pickAvatarDialog(): Promise<string | null> {
  const selected = await open({
    multiple: false,
    filters: [{ name: "Picture", extensions: ["png", "jpg", "jpeg", "webp"] }],
  });
  return typeof selected === "string" ? selected : null;
}

export function loadAvatar(path: string): Promise<string> {
  return invoke<string>("load_avatar", { path });
}

export async function pickImageFileDialog(): Promise<string | null> {
  const selected = await open({
    multiple: false,
    filters: [{ name: "Images", extensions: ["png", "jpg", "jpeg", "gif", "webp"] }],
  });
  return typeof selected === "string" ? selected : null;
}

export function saveAttachment(id: string, dataBase64: string): Promise<string> {
  return invoke<string>("save_attachment", { id, dataBase64 });
}

export function importAttachmentFile(id: string, path: string): Promise<string> {
  return invoke<string>("import_attachment_file", { id, path });
}

export function rebuildSearchIndex(): Promise<number> {
  return invoke<number>("rebuild_search_index");
}

/** Storage-health report: blob integrity verification, missing /
 *  corrupt sample ids (first 20), orphaned blobs, and usage sizes. */
export interface StorageHealth {
  documents: number;
  referenced_bytes: number;
  checked: number;
  ok: number;
  missing_count: number;
  corrupt_count: number;
  missing: string[];
  corrupt: string[];
  orphan_blobs: number;
  orphan_bytes: number;
  blobs_bytes: number;
  cache_bytes: number;
  db_bytes: number;
}

export function verifyLibraryStorage(): Promise<StorageHealth> {
  return invoke<StorageHealth>("verify_library_storage");
}

export interface WorkspaceStorageUsage {
  id: string;
  active: boolean;
  locked_vault: boolean;
  total_bytes: number;
  database_bytes: number;
  blobs_bytes: number;
  attachments_bytes: number;
  /** Active unlocked workspace only; null otherwise. */
  documents: number | null;
}

export interface StorageUsage {
  total_bytes: number;
  data_bytes: number;
  cache_bytes: number;
  other_bytes: number;
  active_workspace_id: string;
  data_dir: string;
  workspaces: WorkspaceStorageUsage[];
}

export function getStorageUsage(): Promise<StorageUsage> {
  return invoke<StorageUsage>("get_storage_usage");
}

export function listLibrary(): Promise<LibraryDocument[]> {
  return invoke<LibraryDocument[]>("list_library");
}

/** First-page (PDF) / first-frame (image) thumbnail as a data URL,
 *  generated lazily and cached server-side; null for other kinds or
 *  when generation isn't possible (callers fall back to the badge). */
export function documentThumbnail(documentId: string): Promise<string | null> {
  return invoke<string | null>("document_thumbnail", { documentId });
}

/** Copy a local file into the library (managed blob + row) and open it. */
export function importDocument(path: string): Promise<LibraryOpenResult> {
  return invoke<LibraryOpenResult>("import_document", { path });
}

/** Open a managed library document by id (no path crosses the boundary). */
export function openLibraryDocument(
  id: string,
  password?: string,
): Promise<LibraryOpenResult> {
  return invoke<LibraryOpenResult>("open_library_document", {
    id,
    password: password ?? null,
  });
}

export function renameDocument(id: string, title: string): Promise<void> {
  return invoke<void>("rename_document", { id, title });
}

export function ensureWorkspace(id: string): Promise<void> {
  return invoke<void>("ensure_workspace", { id });
}

export function switchWorkspace(id: string): Promise<void> {
  return invoke<void>("switch_workspace", { id });
}

// ---------------------------------------------------------------------------
// Encrypted vault (per-workspace passphrase encryption at rest).
// ---------------------------------------------------------------------------

export interface VaultStatus {
  is_vault: boolean;
  locked: boolean;
  workspace_id: string;
}

export function vaultStatus(): Promise<VaultStatus> {
  return invoke<VaultStatus>("vault_status");
}

export function unlockVault(passphrase: string): Promise<void> {
  return invoke<void>("unlock_vault", { passphrase });
}

export function lockVault(): Promise<void> {
  return invoke<void>("lock_vault");
}

/** Encrypt the active plain workspace in place (irreversible without
 *  the passphrase; conversion is resumable after interruption). */
export function encryptCurrentWorkspace(passphrase: string): Promise<void> {
  return invoke<void>("encrypt_current_workspace", { passphrase });
}

export function changeVaultPassphrase(oldPassphrase: string, newPassphrase: string): Promise<void> {
  return invoke<void>("change_vault_passphrase", { oldPassphrase, newPassphrase });
}

/** Wipe session-decrypted blob copies before the window closes. */
export function prepareForExit(): Promise<void> {
  return invoke<void>("prepare_for_exit");
}

export function deleteWorkspace(id: string): Promise<void> {
  return invoke<void>("delete_workspace", { id });
}

export function trashDocument(id: string): Promise<void> {
  return invoke<void>("trash_document", { id });
}

export function restoreDocument(id: string): Promise<void> {
  return invoke<void>("restore_document", { id });
}

export function emptyTrash(): Promise<number> {
  return invoke<number>("empty_trash");
}

export function renameCollection(id: string, name: string): Promise<void> {
  return invoke<void>("rename_collection", { id, name });
}

export function renameTag(id: string, name: string): Promise<void> {
  return invoke<void>("rename_tag", { id, name });
}

export function searchLibrary(query: string): Promise<LibrarySearchHit[]> {
  return invoke<LibrarySearchHit[]>("search_library", { query });
}

export interface FacetCount {
  name: string;
  count: number;
}

/** Facet counts over the documents/notes matching a text search. */
export interface SearchFacets {
  documents: number;
  notes: number;
  kinds: FacetCount[];
  collections: FacetCount[];
  tags: FacetCount[];
}

export function searchFacets(query: string): Promise<SearchFacets> {
  return invoke<SearchFacets>("search_facets", { query });
}

export function exportBundle(
  dest: string,
  passphrase?: string,
  collection?: string,
): Promise<ExportReport> {
  return invoke<ExportReport>("export_bundle", {
    dest,
    passphrase: passphrase ?? null,
    collection: collection ?? null,
  });
}

export function importBundle(path: string, passphrase?: string): Promise<ImportReport> {
  return invoke<ImportReport>("import_bundle", { path, passphrase: passphrase ?? null });
}

export async function exportBundleDialog(
  collection?: string | null,
): Promise<string | null> {
  const selected = await save({
    defaultPath: bundleExportFileName(collection),
    filters: [{ name: "Hippocodex bundle", extensions: ["hippobundle", "zip"] }],
  });
  return typeof selected === "string" ? selected : null;
}

export async function importBundleDialog(): Promise<string | null> {
  const selected = await open({
    multiple: false,
    filters: [{ name: "Hippocodex bundle", extensions: ["hippobundle", "zip"] }],
  });
  return typeof selected === "string" ? selected : null;
}
