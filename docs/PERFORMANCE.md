# Performance — budgets and bench plan

Kitab's discipline (measure, publish, admit shortfalls) with Hippocodex v1's
search numbers as reference points. **No number below is a claim about v2
until `hippo-bench` measures it on the target machine.**

## Budgets (targets to verify, not launch claims)

| Scenario | Budget | Reference |
|---|---|---|
| Cold start → window with page 1 visible | ≤250 ms warm, page already drawn when window appears (cloaked-window trick, K) | K S1/S2 guardrails |
| Idle CPU, 1 doc open | 0% (demand-driven frames; nothing polls) | K S14 |
| Scroll 60 Hz | p95 frame ≤16.7 ms; no blank tile >100 ms; stale bitmap shown meanwhile | K S9 |
| Zoom 50%→400% | Same smoothness; time-to-sharp reported, not hidden | K S10 |
| Find first hit | ≤300 ms; UI never stalls | K S11 |
| Library search p95, 10k docs | <300 ms release | v1 measured 198 ms worst-case — re-measure in v2 |
| Memory, 1 doc / long doc | Byte-capped cache (below), independent of page count | K: 107 MB on test machine |

## Policies that make the budgets reachable

1. **Byte-bounded caches, counted in megabytes not pages.** Page/tile LRU
   default cap 256 MiB (configurable 64 MiB–1 GiB); GPUI textures released
   when a tab closes or pages scroll far away (gpui-pdf's `release()` pattern).
   Background tabs surrender their rasters.
2. **Progressive rendering.** Low-scale soft preview → sharp tiles only for
   the visible rect (`render_tile_rgb`). Never rasterise off-screen pages;
   thumbnails are low-priority jobs that yield to visible pages.
3. **Scale bucketing + pixel budget** (v1 scheduler): quantise zoom to
   buckets so small scrolls reuse bitmaps; cap pixels per job; cancel stale
   jobs by epoch instead of queueing re-renders.
4. **UI thread never waits.** File read, Hayro parse, raster, text
   extraction, hashing, FTS writes — all background. Startup defers update
   checks, thumbnails, and indexing until after first paint.
5. **Demand-driven frames.** GPUI redraws only on change/animation. Audit:
   no timers polling scroll position; read-aloud/animation are the only
   continuous sources, and they're opt-in.
6. **Hayro-specific risk — glyph caching.** Hayro lacks glyph caching;
   text-heavy scrolling may cost more than MuPDF. The bench must include a
   text-dense corpus doc, and if Hayro misses budget, the fix order is:
   (a) tile-size tuning, (b) scale buckets, (c) only then revisit engine.

## `hippo-bench` plan (build in M1, grow in M2)

- Black-box harness (fresh profile per run, timed from outside the process,
  K `kitab-bench`/`bench_reading.py` pattern) + in-process timings exported
  as JSON for regression diffing.
- Corpus: small text PDF, 800-page PDF, scanned/image PDF, large-format
  plan/map PDF (tile stress), hostile PDF (caps/quarantine check).
- CI: nightly bench job publishing a trend artifact; **regression >10% median
  vs last main fails the job** (K PLAN §6.4 shape: perf job on S1/S2/S6/S9/S11
  subsets per PR-nightly, full matrix nightly + pre-release; release gate is
  the reference-machine run, hosted runners are the noisy early warning).
  Wire it or delete the promise (COMPARISON.md finding 7).
- Window-level harness still owed: `hippo-bench` today measures the Hayro
  engine only. Startup-to-first-page, idle CPU, and scroll frame percentiles
  need the external black-box pattern (fresh profile, timed outside the
  process; K `kitab-bench` — window-appears timing is the precise column,
  page-visible is a bracket, never a midpoint). Startup anatomy also
  applies (H PERFORMANCE.md): defer indexing/update checks/session-restore
  opening costs until after first paint, and record what was deferred.
- Every perf claim in README/docs must link a bench run (date, machine,
  corpus) — the v1/v2 comparison notes' unmeasured claims are the cautionary tale.
