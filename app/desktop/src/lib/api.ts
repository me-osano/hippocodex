import { open } from "@tauri-apps/plugin-dialog";
import { invoke } from "@tauri-apps/api/core";

// Mirrors of the Rust DTOs in crates/core (serde rename = field names).

export interface PageSize {
  width: number;
  height: number;
}

export interface DocumentInfo {
  id: string;
  title: string | null;
  author: string | null;
  page_count: number;
  page_sizes: PageSize[];
  needs_password: boolean;
  source_path: string | null;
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
  | "note"
  | "sticky_note"
  | "drawing";

export interface NormalizedRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface Annotation {
  id: string;
  document_id: string;
  page: number;
  kind: AnnotationKind;
  rect: NormalizedRect;
  color: string;
  text: string | null;
  created_at: number;
  updated_at: number;
}

export interface TextLine {
  rect: NormalizedRect;
  text: string;
}

export interface EngineStatus {
  compiled_with_pdfium: boolean;
  library_path: string | null;
}

export interface OpenResult {
  info: DocumentInfo;
  position: ReadingPosition | null;
}

export async function openDocumentDialog(): Promise<string | null> {
  const selected = await open({
    multiple: false,
    filters: [{ name: "PDF documents", extensions: ["pdf"] }],
  });
  return typeof selected === "string" ? selected : null;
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

/** Bump the render epoch: queued stale renders are dropped by the worker. */
export function setRenderEpoch(): Promise<number> {
  return invoke<number>("set_render_epoch");
}

/** Extracted text lines (unrotated-page normalized rects) for selection/search overlay. */
export function getPageTextLines(page: number): Promise<TextLine[]> {
  return invoke<TextLine[]>("get_page_text_lines", { page });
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

export function listAnnotations(documentId: string, page?: number): Promise<Annotation[]> {
  return invoke<Annotation[]>("list_annotations", { documentId, page: page ?? null });
}

export function createAnnotation(annotation: Annotation): Promise<void> {
  return invoke<void>("create_annotation", { annotation });
}

export function deleteAnnotation(id: string): Promise<void> {
  return invoke<void>("delete_annotation", { id });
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
