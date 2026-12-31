# Methodology

Rules every benchmark in this repository follows, in any language. What is specific to
one study, such as its candidates and pins, is in that harness's `DESIGN.md`. How to
present results is in [reporting.md](reporting.md).

**The question.** How do histogram count, occupancy, precision, counter width and access
phase change the tradeoff between speed and memory? Both matter equally. Memory counts
directly on small systems, and indirectly through caches.

Use **h2histogram** for the design, and each package's real name for its API.

## Phases

There is no overall winner. Choose the candidates for each phase before timing, by the
operations, precision, counts, ownership and memory the phase needs.

| Phase | What matters | Who takes part | Costs to show |
| --- | --- | --- | --- |
| Update | Recording speed, live memory, count headroom | Mutable recorders | Growth, allocation, ownership, synchronization |
| Report in place | Occasional queries, reusable output | Existing recorders, queried without rebuilding | Output allocation, interference with recording |
| Report offline | Repeated reads, retained memory | Stable dense, sparse, cumulative and other representations | Snapshot, conversion, narrowing, compaction, publication |
| Analytics | Merge, downsample, summarize | Representations that support the operation | Input/output overlap, temporary storage, later reads |

Producers and consumers often run in different services. Recording is usually far more
frequent than reporting, so an optimization that adds work to every record must justify
that cost against how often reports really happen.

Two workload shapes motivate the study: many histograms with uneven activity
(Rezolus-shaped) and a few very hot ones (memcached-shaped). They are points on the same
axes, not fixed thread models. Synthetic inputs are always labeled as synthetic.

## Fairness

Before timing, write down for each candidate:

- value range, units, bucket geometry, error guarantee and quantile rank convention;
- limits on per-bucket counts and on totals, and what happens on overflow;
- behavior on empty and invalid input;
- what a query returns: scalar, bucket bounds and count, map, or caller's buffer;
- support for snapshot, reset, drain, merge, downsample, compaction and reuse;
- thread safety and snapshot consistency.

Then:

1. **Admit only fixed error bounds.** A candidate is measured only in a configuration that
   fixes its error bound before any data arrives. Others are audited for accuracy, reported
   as rejected, and never timed.
2. **Give every candidate the same observations and weights.** Verify real bucket
   boundaries, not just bucket counts or nominal digits. Matching an error budget is not
   the same as matching buckets; say which one applies.
3. **Measure native APIs as shipped.** If one library returns metadata or allocates and
   another returns a number, label the difference. Compare equivalent outputs separately.
4. **Never invent a feature.** Unsupported operations are N/A. An adapter that rebuilds a
   result is named and charged separately. Recheck feature gaps at the pinned version.
5. **Keep each library's quantile semantics.** Audit error against its own rank and against
   the common nearest rank, so a rank difference isn't mistaken for bucket error.
6. **Don't change a library to improve its score.** Experimental kernels stay separate from
   native results.
7. **Correctness comes before timing.** Audit empty data, endpoints, weighted counts, wide
   tails in both insertion orders, and overflow. A missing or failed estimate stays
   missing, with a count; it is never zero and never dropped.

Each dense or sparse counter must hold its bucket's count. A cumulative counter must hold
the whole total. The number of observations and the largest value are independent.

## Workloads

Sweep a few axes at a time instead of multiplying them all.

| Axis | Typical cases | Why |
| --- | --- | --- |
| Population | One hot histogram; rotating banks; uniform and skewed routing | Cache pressure, contention |
| Geometry | Several precisions and value ranges | Unused range costs scans and memory |
| Occupancy | Empty, one bucket, sparse, intermediate, full | Drives sparse and packed designs |
| Occupied span | Low cluster, high cluster, spread, at equal occupancy | Separates bucket count from scan distance |
| Values | Constant, narrow, lognormal, bimodal, log-uniform | Same-bucket contention, tails, coverage |
| Order | Shuffled, ascending, descending | Insertion movement, locality |
| Counts | Narrow and wide counters; width boundaries | Adaptive widths, overflow |
| Reports | One quantile, five, repeated reads per window | Scalar against batch APIs, amortization |
| Analytics | Merge 2, 8, 64; shared and growing unions; downsampling | Aggregation cost and size |

Name the distribution actually generated: a uniform sample of bucket indices is not a
uniform sample of values.

## Timing

- Generate values and routing outside the timed region. Consume outputs or check final
  state, so that the work can't be optimized away.
- Time these separately: recording into empty allocated storage, recording into occupied
  buckets, and whole windows from construction to destruction. Growth and allocation
  caused by an insertion stay inside its time.
- Separate merge only, merge plus report, preparation, and repeated reads.
- Charge construction, conversion, output allocation, destruction, handoff, clearing and
  reuse where they occur, and state each boundary.
- Snapshot keeps a window; reset starts a new one; drain moves counts out and clears;
  merge combines writers or windows. Show who supports what.
- Use optimized, comparable builds. Calibrate, warm up, randomize case order in each block,
  and keep raw samples. Run timed suites one at a time on an otherwise idle machine.
- Summarize block estimates, with intervals. Inner-loop iterations are not independent
  samples. Pair ratios only within matched blocks. Don't subtract an empty loop, and don't
  combine unrelated workloads into one score.
- Don't compare times from suites built with different flags or pinned to different cores.

For amortization: window cost = records × record cost + reports × report cost +
preparation and handoff. Give a source for each ratio, or label it as an assumption. Tell
weighted observations from record calls, and exports from quantile queries.

## Concurrency

Concurrent access is an application design choice, not something every histogram must
accept. State writers, readers, ownership, synchronization, consistency and read rate
separately. By default, measure writers alone and readers alone.

- Compare thread-local recorders, atomics, locks and shards as architectures. Thread-local
  results leave out merge and handoff unless timed, so they don't show a pipeline win.
- An atomic snapshot can be fuzzy, a locked query blocks writers, and immutable readers
  need publication. These are different contracts.
- Use a start barrier and a common interval, exclude thread creation, and verify final
  counts. Say when threads share cores or exceed them.
- Readers running back to back are a stress test. Periodic exporters need a rate per
  histogram, a count of missed deadlines, and an offered load. Closed-loop latency says
  nothing about application request latency.

## Memory

Report these separately, because none stands in for another:

- requested capacity, including the object itself and spare capacity;
- bytes the allocator can use;
- temporary peaks, including source and output held together;
- process RSS.

Count allocations in a separate build, never in the timed one. Allocator hooks can't see an
overlap inside `realloc`; label a modeled peak as modeled. Claims about cache misses need
hardware counters. Wire size needs a real encoding.

## Provenance and claims

Record source pins, lockfiles, checksums, compiler and flags, CPU model, features and
topology, affinity, OS, allocator, frequency policy and run arguments. Portable builds with
runtime dispatch and builds for one CPU are separate experiments.

Results are never committed to this repository. They are published as packages, checked
against their own raw data and records; see
[reporting.md](reporting.md#where-results-live).

One host with synthetic inputs is a pilot. General claims need independent processes and
more hosts, including x86-64 and ARM64. An old run is never a control for a new one, and a
prototype's result is not a result for the released API.

## Comparing languages

Publish two separate views:

| View | Question | Meaning |
| --- | --- | --- |
| Within a language | Which histogram should an application use? | Includes that language's API and runtime costs |
| Matched across languages | What does the same operation cost? | Includes language, runtime and API; doesn't isolate the algorithm |

- Share fixtures as checksummed files, with units, weighted counts, expected buckets and
  quantile requests. A shared seed isn't enough: generators differ. Store large integers
  losslessly, not as JSON numbers.
- Start with values and counts every candidate supports. Show wider counts and vectorized
  paths separately. Equal byte width doesn't mean equal numeric behavior.
- Run on the same host with matched workload and affinity, and interleave languages from
  one outer runner. Separate runs of separate harnesses aren't paired samples.
- A library called through another language's wrapper is an integration measurement.
- Runtime costs such as garbage collection stay in lifecycle runs. Report startup apart
  from warmed-up speed.

### Proposed result fields

**This is a proposal.** No harness writes this format yet.

| Group | Contents |
| --- | --- |
| Identity | Run and scenario ID, language, candidate, API, source commit, uncommitted changes |
| Environment | Toolchain, runtime, dependencies, OS, CPU and features, flags, allocator or GC, affinity |
| Workload | Fixture checksum, units and range, geometry or error budget, counts, occupancy, bank, routing |
| Access | Phase, writers, readers, ownership, rate, consistency, merge fan-in |
| Timing | Boundary, unit of operation, batch size, process/block/sample ID, elapsed time |
| Memory | Metric, scope, method, bytes, retained population, limits of the method |
| Validation | Contract checks, output checksum, overflow and failure counts, completion |

Missing measurements stay missing, never zero.
