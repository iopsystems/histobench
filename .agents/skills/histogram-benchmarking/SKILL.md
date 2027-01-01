---
name: histogram-benchmarking
description: Use when designing, running, refreshing, interpreting or reporting the histogram benchmarks in this repository, including h2histogram, HDR, DDSketch, OpenHistogram and OpenTelemetry comparisons of speed, memory, concurrency and merging.
---

# Histogram benchmarking

Read what the task needs. The rules live in these files and are not repeated here.

| Task | Read |
| --- | --- |
| Design or change an experiment, or interpret a result | [docs/methodology.md](../../../docs/methodology.md) |
| Refresh results, or make a table or chart | [docs/reporting.md](../../../docs/reporting.md) |
| Run or change the Rust study | [harness/rust/README.md](../../../harness/rust/README.md), then [DESIGN.md](../../../harness/rust/DESIGN.md) |
| Quote a published number | `TABLES.md` and `metadata.json` in the run's package; [fetch it](../../../harness/rust/README.md#check-a-published-run) first |

- Take versions, counts and hosts from a run's `metadata.json`, not from prose or memory.
- If a harness or a measurement doesn't exist, say so. Don't invent commands or numbers.
- Don't start a timed run to answer a question about method or to change a document.
- Never commit results: no CSVs, tables, figures, logs or run metadata, even small ones. Runs
  and packages stay in the ignored `results/` and `packages/`. Commit only a run's entry in
  `published-runs.json`.
- Before committing, run the checks listed in the harness README,
  `python3 tools/check_privacy.py` and `python3 tools/check_no_results.py`.
