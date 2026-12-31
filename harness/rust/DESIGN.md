# Design of the Rust study

What is specific to this study. Shared rules are in
[docs/methodology.md](../../docs/methodology.md). Revisions are pinned in `bootstrap.py` and
`Cargo.lock`, and each run records the ones it used.

## Candidates

| Candidate | Version | Configurations |
| --- | --- | --- |
| `histogram` (h2histogram) | v1.6.4, `9bcb40c` | Dense, sparse and cumulative, u32 and u64; atomic in the thread suites |
| `hdrhistogram` | 7.6.0 | Dense, with one-by-one and batch queries |
| HDR candidate | `386b655`, [PR 154](https://github.com/HdrHistogram/HdrHistogram_rust/pull/154), unmerged when pinned | Dense and packed |
| DDSketch, from Saluki | `cdb44bb` | Full signed sketch, logarithmic mapping, non-collapsing dense and sparse stores |
| OpenHistogram C (`libcircllhist`) | `fabd83f` | Standard and fast-index recorders |
| OpenTelemetry Rust SDK | 0.33.1 | Exponential histogram, with enough buckets never to change scale |

Sparse and cumulative `histogram` snapshots are read-only, so they take part in retention,
offline reads and analytics, not recording. DDSketch's sparse store is a mutable recorder.

**Rejected before timing.** Two shipped settings have no fixed error bound: the
OpenTelemetry SDK's adaptive 160-bucket setting, whose scale follows the data, and
DDSketch's default 2,048-bin store, which collapses its lowest bins. The accuracy audits
include them, and `verify.py` checks that no timing or memory file does. The SDK's default
explicit-bucket histogram has no relative bound by construction and isn't measured.

## Precision profiles

| Profile | `histogram` grouping power | HDR digits | DDSketch alpha | OTel scale |
| --- | --- | --- | --- | --- |
| Coarse, within 10% | 4 | 1 | 2^-4 | 4 |
| Medium | 7 | 2 | 2^-7 | 7 |
| Fine | 10 | 3 | 2^-10 | 10 |

`histogram` and HDR bucket boundaries match across the shared range, and tests verify every
one. DDSketch matches the error budget, not the buckets. OpenHistogram's decimal buckets
meet only the coarse profile, so it is measured only there. These pairings hold for these
settings; they aren't a general conversion.

## Different semantics

- **Quantile rank.** `histogram` and HDR use nearest rank and return a bucket bound.
  DDSketch uses the zero-based rank `round_ties_even(q × (N − 1))` and returns a floating
  representative. `accuracy.csv` has the error against both ranks.
- **Query output.** `histogram`'s native query returns a map with bucket metadata; HDR
  returns a number. The `query_buckets` cases compare `histogram`'s own map, scalar and
  caller-buffer APIs with identical output.
- **Counter overflow.** `histogram` recording wraps; HDR saturates. Test inputs stay within
  bounds. u32 cumulative snapshots need the whole total to fit in 32 bits.
- **Missing operations.** The HDR packed candidate has no reset or merge. The OpenTelemetry
  SDK has no quantile query or offline merge; its report cost is an export plus a study
  adapter that reads five nearest-rank values.
- **Merging DDSketch** changes the accumulator, and the caller must ensure equal alpha.
  Clearing the dense store keeps its capacity; clearing the sparse store frees its nodes.
- **`nnz` in the memory files** counts occupied buckets on the `histogram`/HDR grid. The
  same input can fill a different number of DDSketch bins.
- **Wide-tail audits** use 4,095 ones and one maximum, in both insertion orders. At this pin
  no quantile call panics; the collapsing store returns estimates outside its bound.

## Timing boundaries by suite

- **Primary.** Records exclude construction, except the full-window cases. Snapshot builds
  include destruction. `analytics_merge8` produces a new owned histogram.
- **Threads.** Writers alone and readers alone, at 1, 2 and 4 threads and banks of 1 and 64.
  Threads may move among the allowed CPUs. Report latency is sampled per reader, up to 8,192
  samples, and pooled, so it weights readers equally once the samples fill.
- **Retention.** One geometry (gp10, maximum 2^30 − 1), seven occupancies, banks of 256
  snapshots. RSS is sampled in new processes.
- **Checked-merge kernels.** Prototypes, not library APIs. The owned full-size sum is a
  control that separates the saving from private output from the saving from trimming.
- **Owned merge.** `fused` in the CSV files is `checked_sum`. Every fixture is checked
  against 128-bit sums before timing. Only successful merges are timed.
- **Reporting APIs.** Runs `benches/report_reuse.rs` from the library at its pin, with 20
  samples per case.

## Limits of the 2026-10-31 run

The run of `histogram` v1.6.4 in release `run-2026-10-31`.

- One x86-64 host, synthetic inputs, short intervals: a pilot. No ARM data for the released
  API.
- **Don't compare times across suites.** The primary suite aligns loops to 64 bytes, because
  code placement alone changed sub-2 ns loops. Owned merge, checked-merge kernels and
  reporting APIs recorded default flags. Retention and analytics didn't record theirs; the
  study's notes say they were default.
- **`record_fresh` and `record_existing` understate `histogram`'s cost on unpredictable
  input**, at gp7 and gp10. They replay 4,096 values, few enough for the CPU to learn the
  pattern. `histogram`'s index code branches on whether a value is below a cutoff, and on a
  longer random stream the CPU often guesses that branch wrong. The `bank_record` cases use
  32,768 values and show it: at gp10 with one histogram, u64 recording takes 4.15 ns, against
  0.93 ns in `record_existing`, while HDR 7.6.0 goes from 3.36 to 3.51 ns. Bank cases also
  time a routing lookup, so not all of the gap is the branch. A separate test supports this
  cause, because removing the branch or ordering the input removed most of the slowdown, but
  mispredictions weren't counted directly.
- **Owned merge wasn't pinned to a CPU**, on a processor with fast and slow cores. Its cases
  can include both.
- The frequency governor was `powersave` with turbo on.
- Intervals come from blocks within one process, so they don't show variation between
  processes, builds or hosts.
- The log of the published primary run wasn't kept. The logs in the package are from an
  earlier primary run and the other suites.

## Not measured

- Captured Rezolus or memcached workloads, and recording under an offered load.
- Real ratios of records to reports for typical uses.
- Paced exporters and missed deadlines; mixed readers and writers.
- Handoff between threads through local buffers or epochs; copying under a lock, then
  querying.
- Encoding time and wire size.
- Cycles, instructions and cache misses.
- Growth and counter-width changes during a window; long retention; other allocators.
- ARM64, more x86 hosts, and embedded systems.
