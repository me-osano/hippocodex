# hippo-bench

Non-shipped headless engine bench (open / first render / scroll simulation /
full text extraction over the spike corpus, JSON out). Window-level timings
(startup-to-page, scroll frame times) still need the external black-box
harness described in `docs/PERFORMANCE.md` — this crate measures the Hayro
engine only.

```sh
cargo run --release -p hippo-bench -- --out docs/perf/baseline.json
cargo run --release -p hippo-bench -- --strict   # exit 1 if over budget
```

Corpus roles: `01` text+outline · `15` text-dense · `06` large-format
(+ tile stress) · `07` many-pages (800 pp) · `12` CMYK. Budgets come from
`docs/PERFORMANCE.md`; the first recorded baseline lives in `docs/perf/`
with date/machine notes. Nightly CI wiring is owed (see TODO M1).
