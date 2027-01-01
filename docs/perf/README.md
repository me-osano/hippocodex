# Performance baselines

Benchmark runs land here: one file per run with date, machine, corpus
identity, and the PERFORMANCE.md scenario results. README/docs perf claims
must link a file in this directory — unmeasured claims are treated as doc
bugs.

First recorded baseline: `baseline.json`, generated 2027-01-01 by
`cargo run --release -p hippo-bench` on the development machine
(hippo-bench measures the Hayro engine only — open, first-page raster,
30-page scroll simulation, full text extraction — no GPUI window/texture
costs; window-level budgets in `../PERFORMANCE.md` still need the external
black-box harness).

Headline (all inside the `PERFORMANCE.md` engine budgets on this run):
first-page render ≤ 30 ms (budget 250 ms); scroll ≤ 9.0 ms/page on the
text-dense fixture, ≤ 5.4 ms/page elsewhere (budget 16.7 ms/page);
800-page open 6 ms, full-text extraction 155 ms. Large-format tile
(512 pt @2x) 4.3 ms. No tile/bucket retuning is indicated by this run;
if a future corpus doc busts the scroll budget, tune tiles/buckets
before touching the engine (PERFORMANCE.md fix order).

Nightly re-runs with regression gating are owed (TODO M1); until then,
re-run manually after engine bumps and update this file with
date/machine/corpus noted.
