# tools/

Dev/CI scripts (Python, Kitab-pattern but fresh code):

- `generate_fixtures.py` / `verify_fixtures.py` — build + verify the
  `tests/fixtures/` corpus and its `expected.json` oracle (M0/M1).
- `check_source.py` — SPDX headers, no colour literals outside
  `hippo-theme`, file-size budget (CI gate, TESTING.md).
- `bench_reading.py` — external timing driver for `hippo-bench` (M1).

No tool may require network downloads of binaries; Python deps are declared
in a `requirements.txt` next to the scripts that need them.
