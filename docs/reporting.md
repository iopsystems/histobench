# Running and reporting

How to refresh results and present them. What makes a comparison valid is in
[methodology.md](methodology.md). Commands are in each harness's README.

## Refreshing results

1. Decide the scope: rendering only, one suite, or everything. Rendering changes reuse the
   measurements and need no new run.
2. For a new library version, update every pin, lockfile and expected count together.
   Change the counts in `verify.py` to match a reviewed run, never to silence a failure.
   Older packages stay checkable: each names the harness commit that made it.
3. Run the tests and accuracy audits before timing anything.
4. Give each run a new directory. Run suites one at a time, on an idle machine. Don't edit
   an old run or relabel it as a newer version.
5. Derive summaries and tables with the report tools, never by hand.
6. Package with `tools/publish_results.py`. It removes personal paths, keeps recorded
   checksums true, and writes the tables and `SHA256SUMS`. Check the package, attach it
   to the release for its date, and add its entry to `published-runs.json`. The exact commands are in the harness README,
   such as [the Rust one](../harness/rust/README.md#package-a-run). Never share a run
   directory itself: it contains local paths.

Suites reported together must have measured the same library revision. Label anything else
with its own version and host.

## Where results live

**Never commit results**: no raw data, summaries, tables, figures, logs or run metadata. They
grow large and say little per byte, and git keeps them forever. They go in packages attached to
GitHub releases. The repository keeps only an entry per package in `published-runs.json`.
`tools/check_no_results.py` enforces this in CI, for every commit of a pull request. Documents
may state a run's conditions and limits, but don't carry result tables.

| In the package | Left out |
| --- | --- |
| Raw and summary CSVs, metadata, tables, measured source, logs, assembly and figures if the run has them, `SCRUB.json`, `PACKAGE.json`, `SHA256SUMS` | Build output, binaries, upstream source, older runs |

`SCRUB.json` lists every file changed for publication; a measurement file is never changed.
`PACKAGE.json` names the harness commit that made the package. A published package is never
replaced: a correction gets a new name.

Runs are repeated over time, on other platforms and with newer compilers and libraries. Each run
date has one release, named `run-DATE`, holding one package per platform. The date is the UTC
day the primary suite started. A package's name gives its harness, date, platform, compiler and
library version. The index adds the OS, the version of every measured library, the harness
commit, the size and the checksum. `base_url` there is the only place that says where the
packages are, so they can move.

GitHub sends no CORS header with release files, so a web page can't load them directly. A
website has to fetch the packages when it is built.

## Tables

- Order: Update, Report in place, Report offline, Analytics.
- Show units, and what each number includes.
- Keep recommendations and ratings out of generated tables. In prose, let the wording
  follow the size of the gap: similar results get mild words.
- Unsupported is N/A. Zero means a measured zero.

## Charts

- Put a reading guide at the top left: "Lower is better", "Higher is better" or "Bottom
  left is better", with units on the axes.
- Show benchmark parameters as facets or sections. Use controls only for presentation, such
  as a log axis.
- Sort numeric X values within each series before joining points, and test with reversed
  input.
- Keep one color per candidate across charts. Show uncertainty.
- Log axes can't show zero. Say what is left out, and keep it in a linear view.
- Give each chart a table, CSV and SVG export, and a static version that works without
  JavaScript. Pages work offline.
