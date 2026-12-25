//! Dedicated PDFium worker thread.
//!
//! PDFium document handles are not safe for concurrent use, so exactly one
//! thread owns the [`PdfEngine`]. Everything else (commands, the custom
//! protocol) talks to it through a priority queue:
//!
//! - priority 0: open/close/epoch (control plane)
//! - priority 1: visible-page renders
//! - priority 2: overscan neighbours, text lines, outline
//! - priority 3: thumbnails
//! - priority 4: background text indexing (chunked, yields to renders)
//!
//! Opening returns as soon as the document loads; full-text extraction
//! runs in chunked background index sessions (see `submit_index`) so it
//! never blocks first paint. Renders carry an epoch: a stale render is
//! requeued at the current epoch instead of being dropped, so turning
//! pages/zooming never surfaces as a failed image. Duplicate in-flight
//! renders for the same key are coalesced.
//!
//! Completed bitmaps go to a shared in-memory LRU and the on-disk cache.

use hippo_core::*;
use hippo_document::AnyEngine;
use hippo_document::LruCache;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, mpsc};

pub const L1_BUDGET_BYTES: usize = 192 * 1024 * 1024;
/// Memory budget for the tile L1 (encoded tile PNGs alongside full pages).
pub const TILE_L1_BUDGET_BYTES: usize = 96 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CacheKey {
    pub doc_hash: String,
    pub page: u32,
    pub bucket_bits: u32,
    pub rotation: u8,
}

impl CacheKey {
    pub fn new(doc_hash: &str, page: u32, bucket_scale: f32, rotation: u8) -> Self {
        Self {
            doc_hash: doc_hash.to_string(),
            page,
            bucket_bits: bucket_scale.to_bits(),
            rotation: rotation % 4,
        }
    }
    pub fn bucket_scale(&self) -> f32 {
        f32::from_bits(self.bucket_bits)
    }
}

/// Cache identity for one rendered tile: the page render key (whose
/// `bucket_scale` is the exact tile scale here — tiles are not
/// quarter-bucketed) plus the tile's grid indices.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TileCacheKey {
    pub cache: CacheKey,
    pub ix: u32,
    pub iy: u32,
}

impl TileCacheKey {
    pub fn new(cache: CacheKey, ix: u32, iy: u32) -> Self {
        Self { cache, ix, iy }
    }
}

pub type SharedBitmap = Arc<Vec<u8>>;
type RenderReply = mpsc::Sender<Result<SharedBitmap, String>>;
/// Raw RGB raster reply: (width, height, rgb8 bytes).
type RgbRaster = (u32, u32, Vec<u8>);
type RenderRgbReply = mpsc::Sender<Result<RgbRaster, String>>;

pub struct OpenOutcome {
    pub info: DocumentInfo,
}

/// Progress events from a background indexing session (`submit_index`).
pub enum IndexMsg {
    Pages {
        pages: Vec<PageText>,
    },
    /// `ocrd_any`: at least one page's text came from OCR (provenance
    /// stamp for the stored texts).
    Done {
        ocrd_any: bool,
    },
}

/// Index priority: chunk jobs run only when no higher-priority work waits.
const INDEX_PRIORITY: u8 = 4;
/// Pages extracted per indexing chunk before re-checking the queue.
const INDEX_CHUNK_PAGES: u32 = 16;

enum Job {
    Open {
        path: PathBuf,
        password: Option<String>,
        reply: mpsc::Sender<Result<OpenOutcome, String>>,
    },
    Close {
        reply: mpsc::Sender<()>,
    },
    SetEpoch(u64),
    Render {
        key: CacheKey,
        epoch: u64,
    },
    /// Raw-RGB render for conversion pipelines (no cache, no PNG).
    RenderRgb {
        key: CacheKey,
        epoch: u64,
        reply: RenderRgbReply,
    },
    /// One tile of a page at an exact scale (deep-zoom sharpening over
    /// the capped full-page render). Raw RGB back; the protocol handler
    /// owns PNG encoding/caching so the worker never blocks on it.
    TileRender {
        key: TileCacheKey,
        rect: hippo_document::TileRect,
        scale: f32,
        epoch: u64,
        reply: RenderRgbReply,
    },
    TextLines {
        page: u32,
        reply: mpsc::Sender<Result<Vec<TextLine>, String>>,
    },
    Outline {
        reply: mpsc::Sender<Result<Vec<OutlineItem>, String>>,
    },
    EmbeddedAnnotations {
        reply: mpsc::Sender<Result<Vec<EmbeddedAnnotation>, String>>,
    },
    SetOcrLanguage {
        language: String,
        reply: mpsc::Sender<()>,
    },
    /// OCR an arbitrary raster (standalone image indexing); runs on
    /// this thread so the Tesseract recognizer stays single-owner.
    OcrRaster {
        width: u32,
        height: u32,
        rgb: Vec<u8>,
        reply: mpsc::Sender<Result<Vec<OcrLine>, String>>,
    },
    StartIndex {
        total_pages: u32,
        tx: mpsc::Sender<IndexMsg>,
    },
}

struct QueuedJob {
    priority: u8,
    seq: u64,
    job: Job,
    enqueued: std::time::Instant,
}

impl PartialEq for QueuedJob {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for QueuedJob {}
impl PartialOrd for QueuedJob {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for QueuedJob {
    fn cmp(&self, other: &Self) -> Ordering {
        // BinaryHeap is max-first: invert priority so lower number wins.
        other
            .priority
            .cmp(&self.priority)
            .then(other.seq.cmp(&self.seq))
    }
}

struct QueueState {
    heap: BinaryHeap<QueuedJob>,
    seq: u64,
    /// Coalescing: responders waiting on an in-flight render, by key only
    /// (epoch changes requeue the single job instead of dropping waiters).
    pending: HashMap<CacheKey, Vec<RenderReply>>,
}

#[derive(Clone)]
pub struct WorkerHandle {
    state: Arc<(Mutex<QueueState>, Condvar)>,
}

impl WorkerHandle {
    fn push(&self, priority: u8, job: Job) {
        let (lock, cvar) = &*self.state;
        let mut st = lock.lock().unwrap();
        st.seq += 1;
        let seq = st.seq;
        st.heap.push(QueuedJob {
            priority,
            seq,
            job,
            enqueued: std::time::Instant::now(),
        });
        cvar.notify_one();
    }

    pub fn submit_open(
        &self,
        path: PathBuf,
        password: Option<String>,
    ) -> mpsc::Receiver<Result<OpenOutcome, String>> {
        let (tx, rx) = mpsc::channel();
        self.push(
            0,
            Job::Open {
                path,
                password,
                reply: tx,
            },
        );
        rx
    }

    pub fn submit_close(&self) -> mpsc::Receiver<()> {
        let (tx, rx) = mpsc::channel();
        self.push(0, Job::Close { reply: tx });
        rx
    }

    pub fn set_epoch(&self, epoch: u64) {
        self.push(0, Job::SetEpoch(epoch));
    }

    /// Enqueue a render (coalesced by key) and return its receiver.
    pub fn submit_render(
        &self,
        key: CacheKey,
        epoch: u64,
        priority: u8,
    ) -> mpsc::Receiver<Result<SharedBitmap, String>> {
        let (tx, rx) = mpsc::channel();
        let (lock, cvar) = &*self.state;
        let mut st = lock.lock().unwrap();
        let is_new = !st.pending.contains_key(&key);
        st.pending.entry(key.clone()).or_default().push(tx);
        if is_new {
            st.seq += 1;
            let seq = st.seq;
            st.heap.push(QueuedJob {
                priority,
                seq,
                job: Job::Render { key, epoch },
                enqueued: std::time::Instant::now(),
            });
            cvar.notify_one();
        }
        rx
    }

    /// Enqueue a raw-RGB render (uncached; conversion pipelines).
    pub fn submit_render_rgb(
        &self,
        key: CacheKey,
        epoch: u64,
    ) -> mpsc::Receiver<Result<RgbRaster, String>> {
        let (tx, rx) = mpsc::channel();
        self.push(
            1,
            Job::RenderRgb {
                key,
                epoch,
                reply: tx,
            },
        );
        rx
    }

    /// Enqueue one tile render at an exact scale (uncached here; the
    /// protocol handler caches encoded PNGs). Priority follows the
    /// caller's page priority (1 = visible).
    #[allow(clippy::too_many_arguments)]
    pub fn submit_tile_rgb(
        &self,
        key: TileCacheKey,
        rect: hippo_document::TileRect,
        scale: f32,
        epoch: u64,
        priority: u8,
    ) -> mpsc::Receiver<Result<RgbRaster, String>> {
        let (tx, rx) = mpsc::channel();
        self.push(
            priority,
            Job::TileRender {
                key,
                rect,
                scale,
                epoch,
                reply: tx,
            },
        );
        rx
    }

    pub fn submit_text_lines(&self, page: u32) -> mpsc::Receiver<Result<Vec<TextLine>, String>> {
        let (tx, rx) = mpsc::channel();
        // Below visible-page renders: selection/search overlay must never
        // starve first paint of scrolled-to pages.
        self.push(2, Job::TextLines { page, reply: tx });
        rx
    }

    pub fn submit_outline(&self) -> mpsc::Receiver<Result<Vec<OutlineItem>, String>> {
        let (tx, rx) = mpsc::channel();
        self.push(2, Job::Outline { reply: tx });
        rx
    }

    pub fn submit_embedded_annotations(
        &self,
    ) -> mpsc::Receiver<Result<Vec<EmbeddedAnnotation>, String>> {
        let (tx, rx) = mpsc::channel();
        self.push(2, Job::EmbeddedAnnotations { reply: tx });
        rx
    }

    /// Queue OCR of an arbitrary RGB raster (image indexing).
    /// Priority 3: yields to renders, runs ahead of index chunks.
    pub fn submit_ocr_raster(
        &self,
        width: u32,
        height: u32,
        rgb: Vec<u8>,
    ) -> mpsc::Receiver<Result<Vec<OcrLine>, String>> {
        let (tx, rx) = mpsc::channel();
        self.push(
            3,
            Job::OcrRaster {
                width,
                height,
                rgb,
                reply: tx,
            },
        );
        rx
    }

    pub fn submit_set_ocr_language(&self, language: String) -> mpsc::Receiver<()> {
        let (tx, rx) = mpsc::channel();
        self.push(
            0,
            Job::SetOcrLanguage {
                language,
                reply: tx,
            },
        );
        rx
    }

    /// Start (or restart) a background indexing session for the open
    /// document. Pages stream back in chunks on the returned channel;
    /// the session is dropped when the document is closed/replaced.
    pub fn submit_index(&self, total_pages: u32) -> mpsc::Receiver<IndexMsg> {
        let (tx, rx) = mpsc::channel();
        self.push(INDEX_PRIORITY, Job::StartIndex { total_pages, tx });
        rx
    }
}

pub type SharedL1 = Arc<Mutex<LruCache<CacheKey, SharedBitmap>>>;
pub type SharedTileL1 = Arc<Mutex<LruCache<TileCacheKey, SharedBitmap>>>;

pub fn disk_file(cache_dir: &Path, key: &CacheKey) -> PathBuf {
    cache_dir.join(&key.doc_hash).join(format!(
        "{}@{}r{}.png",
        key.page,
        bucket_label(key.bucket_scale()),
        key.rotation
    ))
}

/// Disk cache file for one tile PNG (under a `tiles/` sibling of the
/// full-page cache so the two layouts never collide).
pub fn tile_disk_file(cache_dir: &Path, key: &TileCacheKey) -> PathBuf {
    cache_dir
        .join("tiles")
        .join(&key.cache.doc_hash)
        .join(format!(
            "{}@{}r{}t{}x{}.png",
            key.cache.page,
            bucket_label(key.cache.bucket_scale()),
            key.cache.rotation,
            key.ix,
            key.iy
        ))
}

pub fn bucket_label(scale: f32) -> String {
    scale.to_string().replace('.', "p")
}

pub fn parse_bucket_label(label: &str) -> Option<f32> {
    label.replace('p', ".").parse::<f32>().ok()
}

/// Spawn the worker thread owning `engine`.
pub fn spawn_worker(engine: AnyEngine, l1: SharedL1, cache_dir: PathBuf) -> WorkerHandle {
    let state = Arc::new((
        Mutex::new(QueueState {
            heap: BinaryHeap::new(),
            seq: 0,
            pending: HashMap::new(),
        }),
        Condvar::new(),
    ));
    let handle = WorkerHandle {
        state: state.clone(),
    };
    std::thread::Builder::new()
        .name("hippo-pdf-worker".into())
        .spawn(move || worker_loop(engine, state, l1, cache_dir))
        .expect("spawn pdf worker thread");
    handle
}

fn err_string(e: CoreError) -> String {
    e.to_string()
}

/// Panic payload -> message (worker jobs must never unwind past the loop:
/// a panicking engine call previously killed the worker thread and left
/// every queued reply unsent. C++ segfaults (PDFium) cannot be caught
/// this way — Hayro panics can, which is one of its Phase 1 advantages.)
fn panic_message(label: &str, payload: &Box<dyn std::any::Any + Send>) -> String {
    let msg = if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        // Fallback for non-string payloads (downcast the Box, not a
        // `dyn Any` reference — the latter loses the concrete type).
        format!("{payload:?}")
    };
    eprintln!("[worker] engine panic in {label}: {msg}");
    format!("engine panic in {label}: {msg}")
}

/// Run an engine call behind `catch_unwind`, mapping errors to strings
/// (the worker's reply currency).
fn guard<T>(label: &str, f: impl FnOnce() -> Result<T, CoreError>) -> Result<T, String> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(err_string(e)),
        Err(payload) => Err(panic_message(label, &payload)),
    }
}

fn debug_log() -> bool {
    std::env::var_os("HIPPO_DEBUG_LOG").is_some()
}

struct IndexSession {
    next: u32,
    total: u32,
    tx: mpsc::Sender<IndexMsg>,
    started: std::time::Instant,
    ocrd_any: bool,
}

fn worker_loop(
    mut engine: AnyEngine,
    state: Arc<(Mutex<QueueState>, Condvar)>,
    l1: SharedL1,
    cache_dir: PathBuf,
) {
    use hippo_core::DocumentRenderer;
    let (lock, cvar) = &*state;
    let mut worker_epoch: u64 = 0;
    let mut current_doc_hash: Option<String> = None;
    let mut index_session: Option<IndexSession> = None;
    let mut lines_cache: HashMap<u32, Vec<TextLine>> = HashMap::new();

    loop {
        // Pop the best job — but only interrupt an indexing session for
        // higher-priority work; indexing chunks run between queued jobs.
        let queued = {
            let mut st = lock.lock().unwrap();
            loop {
                let peek_prio = st.heap.peek().map(|j| j.priority);
                match peek_prio {
                    Some(p) if index_session.is_none() || p < INDEX_PRIORITY => {
                        break Some(st.heap.pop().expect("peeked job"));
                    }
                    Some(_) => break None,
                    None => {
                        if index_session.is_some() {
                            break None;
                        }
                        st = cvar.wait(st).unwrap();
                    }
                }
            }
        };

        let Some(queued) = queued else {
            // No higher-priority work: extract one indexing chunk.
            if let Some(sess) = index_session.as_mut() {
                let start = sess.next;
                let end = (start + INDEX_CHUNK_PAGES).min(sess.total);
                let mut pages = Vec::with_capacity((end - start) as usize);
                for page in start..end {
                    let text =
                        guard("index-page-text", || engine.page_text(page)).unwrap_or_default();
                    let ocr_lines = if engine.page_was_ocrd(page) {
                        sess.ocrd_any = true;
                        #[cfg(all(feature = "ocr", feature = "pdfium"))]
                        {
                            engine.cached_ocr_lines(page).unwrap_or_default()
                        }
                        #[cfg(not(all(feature = "ocr", feature = "pdfium")))]
                        {
                            Vec::new()
                        }
                    } else {
                        Vec::new()
                    };
                    pages.push(PageText {
                        page,
                        text,
                        ocr_lines,
                    });
                }
                sess.next = end;
                let finished = sess.next >= sess.total;
                let _ = sess.tx.send(IndexMsg::Pages { pages });
                if finished {
                    if debug_log() {
                        eprintln!(
                            "[timing] indexed {} pages in {}ms",
                            sess.total,
                            sess.started.elapsed().as_millis()
                        );
                    }
                    let _ = sess.tx.send(IndexMsg::Done {
                        ocrd_any: sess.ocrd_any,
                    });
                    index_session = None;
                }
            }
            continue;
        };

        let job_priority = queued.priority;
        let waited_ms = queued.enqueued.elapsed().as_millis();
        if debug_log() && waited_ms >= 5 {
            eprintln!("[timing] queue wait {waited_ms}ms prio={job_priority}");
        }

        match queued.job {
            Job::Open {
                path,
                password,
                reply,
            } => {
                index_session = None;
                lines_cache.clear();
                let t0 = std::time::Instant::now();
                let outcome =
                    guard("open", || engine.open(&path, password.as_deref())).map(|info| {
                        current_doc_hash = Some(doc_hash_of(&info.id));
                        OpenOutcome { info }
                    });
                match &outcome {
                    Ok(out) => {
                        drain_pending_foreign(&state, &doc_hash_of(&out.info.id));
                        if debug_log() {
                            eprintln!(
                                "[timing] open {} ({} pp.) in {}ms (texts deferred to index session)",
                                path.display(),
                                out.info.page_count,
                                t0.elapsed().as_millis()
                            );
                        }
                    }
                    Err(_) => {
                        current_doc_hash = None;
                    }
                }
                let _ = reply.send(outcome);
            }
            Job::Close { reply } => {
                engine.close();
                current_doc_hash = None;
                index_session = None;
                lines_cache.clear();
                drain_pending_all(&state, "cancelled: document closed");
                let _ = reply.send(());
            }
            Job::SetEpoch(epoch) => {
                // No drain: queued renders requeue at the new epoch when
                // popped, so waiters are never failed by an epoch bump.
                worker_epoch = epoch;
            }
            Job::StartIndex { total_pages, tx } => {
                index_session = Some(IndexSession {
                    next: 0,
                    total: total_pages,
                    tx,
                    started: std::time::Instant::now(),
                    ocrd_any: false,
                });
            }
            Job::Render { key, epoch } => {
                if epoch != worker_epoch {
                    push_queued(
                        &state,
                        job_priority,
                        Job::Render {
                            key,
                            epoch: worker_epoch,
                        },
                    );
                    continue;
                }
                if current_doc_hash.as_deref() != Some(key.doc_hash.as_str()) {
                    drain_pending_key(&state, &key, "cancelled: document changed");
                    continue;
                }
                let result = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    render_with_caches(&engine, &l1, &cache_dir, &key)
                })) {
                    Ok(r) => r,
                    Err(payload) => Err(panic_message("render", &payload)),
                };
                drain_pending_key_result(&state, &key, result);
            }
            Job::RenderRgb { key, epoch, reply } => {
                if epoch != worker_epoch {
                    push_queued(
                        &state,
                        job_priority,
                        Job::RenderRgb {
                            key,
                            epoch: worker_epoch,
                            reply,
                        },
                    );
                    continue;
                }
                let result = if current_doc_hash.as_deref() != Some(key.doc_hash.as_str()) {
                    Err("cancelled: document changed".to_string())
                } else {
                    guard("render_rgb", || {
                        engine.render_page_rgb(key.page, key.bucket_scale(), key.rotation)
                    })
                };
                let _ = reply.send(result);
            }
            Job::TileRender {
                key,
                rect,
                scale,
                epoch,
                reply,
            } => {
                if epoch != worker_epoch {
                    push_queued(
                        &state,
                        job_priority,
                        Job::TileRender {
                            key,
                            rect,
                            scale,
                            epoch: worker_epoch,
                            reply,
                        },
                    );
                    continue;
                }
                let result = if current_doc_hash.as_deref() != Some(key.cache.doc_hash.as_str()) {
                    Err("cancelled: document changed".to_string())
                } else {
                    guard("render_tile", || {
                        engine.render_tile_rgb(key.cache.page, rect, scale, key.cache.rotation)
                    })
                };
                let _ = reply.send(result);
            }
            Job::TextLines { page, reply } => {
                if let Some(lines) = lines_cache.get(&page) {
                    let _ = reply.send(Ok(lines.clone()));
                    continue;
                }
                match guard("text_lines", || engine.page_text_lines(page)) {
                    Ok(lines) => {
                        lines_cache.insert(page, lines.clone());
                        let _ = reply.send(Ok(lines));
                    }
                    Err(e) => {
                        let _ = reply.send(Err(e));
                    }
                }
            }
            Job::Outline { reply } => {
                let _ = reply.send(guard("outline", || engine.outline()));
            }
            Job::EmbeddedAnnotations { reply } => {
                let _ = reply.send(guard("embedded_annotations", || {
                    engine.embedded_annotations()
                }));
            }
            Job::SetOcrLanguage { language, reply } => {
                let _ = &language; // used only in ocr builds below
                #[cfg(all(feature = "ocr", feature = "pdfium"))]
                engine.set_ocr_language(&language);
                let _ = reply.send(());
            }
            Job::OcrRaster {
                width,
                height,
                rgb,
                reply,
            } => {
                #[cfg(feature = "ocr")]
                let result = guard("ocr_raster", || {
                    engine.recognize_raster(width, height, &rgb)
                });
                #[cfg(not(feature = "ocr"))]
                let result: Result<Vec<OcrLine>, String> =
                    Err("OCR is not compiled into this build".to_string());
                let _ = (width, height, &rgb);
                let _ = reply.send(result);
            }
        }
    }
}

fn push_queued(state: &Arc<(Mutex<QueueState>, Condvar)>, priority: u8, job: Job) {
    let (lock, cvar) = &**state;
    let mut st = lock.lock().unwrap();
    st.seq += 1;
    let seq = st.seq;
    st.heap.push(QueuedJob {
        priority,
        seq,
        job,
        enqueued: std::time::Instant::now(),
    });
    cvar.notify_one();
}

fn drain_pending_all(state: &Arc<(Mutex<QueueState>, Condvar)>, message: &str) {
    let (lock, _) = &**state;
    let mut st = lock.lock().unwrap();
    let keys: Vec<CacheKey> = st.pending.keys().cloned().collect();
    for k in keys {
        if let Some(senders) = st.pending.remove(&k) {
            for tx in senders {
                let _ = tx.send(Err(message.to_string()));
            }
        }
    }
}

fn drain_pending_foreign(state: &Arc<(Mutex<QueueState>, Condvar)>, keep_hash: &str) {
    let (lock, _) = &**state;
    let mut st = lock.lock().unwrap();
    let keys: Vec<CacheKey> = st
        .pending
        .keys()
        .filter(|k| k.doc_hash != keep_hash)
        .cloned()
        .collect();
    for k in keys {
        if let Some(senders) = st.pending.remove(&k) {
            for tx in senders {
                let _ = tx.send(Err("cancelled: document changed".to_string()));
            }
        }
    }
}

fn drain_pending_key(state: &Arc<(Mutex<QueueState>, Condvar)>, key: &CacheKey, message: &str) {
    let (lock, _) = &**state;
    let mut st = lock.lock().unwrap();
    if let Some(senders) = st.pending.remove(key) {
        for tx in senders {
            let _ = tx.send(Err(message.to_string()));
        }
    }
}

fn drain_pending_key_result(
    state: &Arc<(Mutex<QueueState>, Condvar)>,
    key: &CacheKey,
    result: Result<SharedBitmap, String>,
) {
    let (lock, _) = &**state;
    let mut st = lock.lock().unwrap();
    if let Some(senders) = st.pending.remove(key) {
        for tx in senders {
            let _ = tx.send(match &result {
                Ok(bytes) => Ok(bytes.clone()),
                Err(e) => Err(e.clone()),
            });
        }
    }
}

fn render_with_caches(
    engine: &AnyEngine,
    l1: &SharedL1,
    cache_dir: &Path,
    key: &CacheKey,
) -> Result<SharedBitmap, String> {
    if let Some(hit) = l1.lock().unwrap().get(key) {
        return Ok(hit.clone());
    }
    let file = disk_file(cache_dir, key);
    if file.exists()
        && let Ok(bytes) = std::fs::read(&file)
    {
        let shared = Arc::new(bytes);
        l1.lock()
            .unwrap()
            .insert(key.clone(), shared.clone(), shared.len());
        return Ok(shared);
    }
    let png = engine
        .render_page_png(key.page, key.bucket_scale(), key.rotation)
        .map_err(err_string)?;
    if let Some(parent) = file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = file.with_extension("png.tmp");
    if std::fs::write(&tmp, &png).is_ok() {
        let _ = std::fs::rename(&tmp, &file);
    }
    let shared = Arc::new(png);
    l1.lock()
        .unwrap()
        .insert(key.clone(), shared.clone(), shared.len());
    Ok(shared)
}

/// Same FNV-1a hash the desktop shell uses for cache dirs/URLs.
pub fn doc_hash_of(document_id: &str) -> String {
    crate::doc_hash(document_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hippo_document::PdfEngine;

    /// Worker panic isolation: a panicking engine call surfaces as an
    /// `Err` reply string instead of killing the worker thread.
    #[test]
    fn guard_converts_panic_to_error() {
        let err = guard::<()>("test-panic", || panic!("boom")).unwrap_err();
        assert!(err.contains("engine panic in test-panic: boom"), "{err}");
        let ok: Result<u32, String> = guard("test-ok", || Ok(7));
        assert_eq!(ok.unwrap(), 7);
    }

    #[test]
    fn queue_orders_by_priority_then_seq() {
        let mk = |priority, seq| QueuedJob {
            priority,
            seq,
            job: Job::SetEpoch(0),
            enqueued: std::time::Instant::now(),
        };
        let mut heap = BinaryHeap::new();
        heap.push(mk(3, 1));
        heap.push(mk(1, 2));
        heap.push(mk(2, 3));
        heap.push(mk(1, 4));
        let order: Vec<(u8, u64)> = heap.drain().map(|j| (j.priority, j.seq)).collect();
        assert_eq!(order, vec![(1, 2), (1, 4), (2, 3), (3, 1)]);
    }

    /// Worker-level check of the raw-RGB job used by PDF→JPG:
    /// open through the queue, render one page, expect exact raster.
    #[test]
    fn render_rgb_job_returns_raster() {
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let lib = std::env::var_os("PDFIUM_LIB_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|| manifest_dir.join("../../../third_party/pdfium/libpdfium.so"));
        if !lib.exists() {
            return; // native library not fetched on this machine
        }
        let dir =
            std::env::temp_dir().join(format!("hippo-worker-rgb-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let stream = "BT /F1 24 Tf 100 700 Td (Hello) Tj ET";
        let pdf = format!(
            "%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
             2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
             3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
             /Resources << /Font << /F1 5 0 R >> >> >>\nendobj\n\
             4 0 obj\n<< /Length {} >>\nstream\n{}\nendstream\nendobj\n\
             5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n\
             trailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n",
            stream.len(),
            stream
        );
        let pdf_path = dir.join("one-page.pdf");
        std::fs::write(&pdf_path, pdf).unwrap();
        let engine = AnyEngine::pdfium_with_library(lib);
        let l1: SharedL1 = Arc::new(Mutex::new(hippo_document::LruCache::new(L1_BUDGET_BYTES)));
        let worker = spawn_worker(engine, l1, dir.join("cache"));
        let outcome = worker
            .submit_open(pdf_path, None)
            .recv()
            .expect("open reply")
            .expect("open minimal pdf");
        assert_eq!(outcome.info.page_count, 1);
        let key = CacheKey::new(
            &doc_hash_of(&outcome.info.id),
            0,
            hippo_document::bucket_scale(1.0),
            0,
        );
        let (w, h, rgb) = worker
            .submit_render_rgb(key, 0)
            .recv()
            .expect("render reply")
            .expect("rgb render");
        assert_eq!((w, h), (612, 792));
        assert_eq!(rgb.len(), 612 * 792 * 3);
        let _ = worker.submit_close().recv();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Tile job through the queue: raster must match a direct engine
    /// tile render, and the tile disk path must be deterministic.
    #[test]
    fn tile_job_returns_raster_matching_engine() {
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let lib = std::env::var_os("PDFIUM_LIB_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|| manifest_dir.join("../../../third_party/pdfium/libpdfium.so"));
        if !lib.exists() {
            return; // native library not fetched on this machine
        }
        let dir =
            std::env::temp_dir().join(format!("hippo-worker-tile-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let stream = "1 0 0 rg 100 600 200 80 re f BT /F1 24 Tf 100 700 Td (Hello) Tj ET";
        let pdf = format!(
            "%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
             2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
             3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
             /Resources << /Font << /F1 5 0 R >> >> >>\nendobj\n\
             4 0 obj\n<< /Length {} >>\nstream\n{}\nendstream\nendobj\n\
             5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n\
             trailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n",
            stream.len(),
            stream
        );
        let pdf_path = dir.join("one-page.pdf");
        std::fs::write(&pdf_path, pdf).unwrap();
        let rect = hippo_document::TileRect {
            x: 100.0,
            y: 100.0,
            width: 100.0,
            height: 80.0,
        };
        // Direct engine render as reference (own engine instance).
        let mut direct = PdfEngine::new().with_library(lib);
        direct.open(&pdf_path, None).expect("direct open");
        let expected = direct
            .render_tile_rgb(0, rect, 2.0, 0)
            .expect("direct tile");
        direct.close();

        let engine = AnyEngine::pdfium_with_library(
            std::env::var_os("PDFIUM_LIB_PATH")
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("../../../third_party/pdfium/libpdfium.so")
                }),
        );
        let l1: SharedL1 = Arc::new(Mutex::new(hippo_document::LruCache::new(L1_BUDGET_BYTES)));
        let worker = spawn_worker(engine, l1, dir.join("cache"));
        let outcome = worker
            .submit_open(pdf_path, None)
            .recv()
            .expect("open reply")
            .expect("open minimal pdf");
        let key = TileCacheKey::new(
            CacheKey::new(&doc_hash_of(&outcome.info.id), 0, 2.0, 0),
            1,
            2,
        );
        let got = worker
            .submit_tile_rgb(key, rect, 2.0, 0, 1)
            .recv()
            .expect("tile reply")
            .expect("tile render");
        assert_eq!(got, expected);
        assert_eq!((got.0, got.1), (200, 160));
        let _ = worker.submit_close().recv();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tile_disk_file_is_deterministic() {
        let key = TileCacheKey::new(CacheKey::new("abc123", 3, 2.53, 1), 4, 5);
        let a = tile_disk_file(Path::new("/cache"), &key);
        let b = tile_disk_file(Path::new("/cache"), &key);
        assert_eq!(a, b);
        assert!(
            a.ends_with("tiles/abc123/3@2p53r1t4x5.png"),
            "{}",
            a.display()
        );
    }

    #[test]
    fn disk_file_is_deterministic() {
        let key = CacheKey::new("abc123", 3, 1.5, 1);
        let a = disk_file(Path::new("/cache"), &key);
        let b = disk_file(Path::new("/cache"), &key);
        assert_eq!(a, b);
        assert!(a.ends_with("3@1p5r1.png"));
    }
}
