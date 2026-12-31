# Rust histogram study

Measures the Rust [`histogram`](https://github.com/iopsystems/histogram) crate, an
implementation of [h2histogram](https://h2histogram.org), against HDR Histogram, DDSketch,
OpenHistogram and the OpenTelemetry SDK.

[Design](DESIGN.md) · [Methodology](../../docs/methodology.md) ·
[Published runs](../../published-runs.json)

| Suite | Directory | Measures |
| --- | --- | --- |
| Primary | `src/`, `run.py` | Recording, queries, snapshots, merges, thread architectures, memory, accuracy |
| Retention | `retention/` | Compacting retained snapshots: time, allocation, RSS |
| Analytics | `analytics/` | Merging 2 to 64 cumulative windows, downsampling, repeated reads |
| Checked-merge kernels | `merge/` | Experimental kernels against the library's checked merge |
| Owned merge | `owned-merge/` | `checked_sum` against other ways to produce a new merged histogram |
| Reporting APIs | `reporting-apis/` | Allocation-free queries and reused destinations; uses the library's own Criterion benchmark |

## Set up

Needs Linux with glibc, Rust, a C compiler, `protoc`, `taskset`, and Python 3.12 or newer.
The largest query bank holds 96 MiB of counters. The 2026-10-31 run used Rust 1.97.1; use
the same version to compare with it, because the compiler affects these timings:
`rustup toolchain install 1.97.1 && export RUSTUP_TOOLCHAIN=1.97.1`.

```sh
cd harness/rust
python3 bootstrap.py          # pinned upstream source, checksums verified
for d in . retention analytics merge owned-merge; do cargo fetch --locked --manifest-path $d/Cargo.toml; done
python3 -m venv .venv && .venv/bin/python -m pip install -r requirements-lock.txt
```

If an upstream archive disappears, put a copy in `vendor/` under the name `bootstrap.py`
asks for; its checksum is still verified. The package of the 2026-10-31 run carries the
archive most at risk, a fork with an unmerged HDR change, as `upstream/hdr-pr154.tar.gz`.

## Check the harness

```sh
cargo test --locked --offline                                   # and in each suite directory
.venv/bin/python -m unittest discover -s tests
.venv/bin/python smoke.py                                       # every suite, then packaging; not a measurement
```

None of this needs a published run, and neither does CI.

## Check a published run

`fetch_results.py` takes the checksum from `published-runs.json` and unpacks into `results/`.

```sh
python3 ../../tools/fetch_results.py --list
N=rust-2026-10-31-x86_64-linux-13th-gen-intel-core-i5-13500h-rustc-1.97.1-histogram-v1.6.4
python3 ../../tools/fetch_results.py $N
python3 verify.py ../../results/$N                              # the package's own records
```

These also compare it with the harness: pins, upstream source, matrix sizes, audits, and
summaries and tables recomputed from the raw data.

```sh
python3 verify.py ../../results/$N --harness
.venv/bin/python report/build.py ../../results/$N --check
```

They can fail for an old package after the harness has moved on. `PACKAGE.json` names the
commit that made the package; use that harness instead:

```sh
git worktree add ../../../histobench-then "$(python3 -c "import json; print(json.load(open('../../results/$N/PACKAGE.json'))['harness_commit'])")"
```

## Measure

Close other programs, and pick physical cores of one type from
`lscpu -e=CPU,CORE,MAXMHZ`. These are the settings of the 2026-10-31 run. Run them in order,
never in parallel.

```sh
O=../../results/my-run
python3 run.py --output $O --rounds 7 --ms 10 --cpu 0 \
  --architecture --architecture-cpus 0,2,4,6 --architecture-ms 150
python3 retention/run.py --output $O/retention --rounds 7 --rss-rounds 3 --bank 256 --cpu 0
python3 analytics/run.py --output $O/analytics --rounds 7 --cpu 0
python3 reporting-apis/run.py --fetch --output $O/reporting-apis      # always CPU 0
python3 merge/run.py --output $O/merge --rounds 7 --ms 5 --cpu 0
env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS \
  python3 owned-merge/run.py --offline --output $O/owned-merge        # not pinned to a CPU
.venv/bin/python report/build.py $O
```

Pass extra compiler flags only in `RUSTFLAGS`, which each run records. Flags set in a Cargo
configuration file aren't recorded, so remove them first.

`results/` is ignored by git. Never commit a run: it is large, and it contains local paths.

## Package a run

Commit any harness change first, because the package records the commit.

```sh
.venv/bin/python ../../tools/publish_results.py $O
```

This writes `packages/histobench-NAME.tar.gz`, which git ignores, and prints the run's entry
for `published-runs.json`. The name comes from what the run recorded: harness, date, platform,
compiler and library version. Add `--label` if that isn't enough to tell two runs apart. A
package must be under 2 GiB, GitHub's limit for a release file; the tool refuses a larger one.

Add the entry to `published-runs.json`, set `N` to its name, then check the package the way a
reader will:

```sh
python3 ../../tools/fetch_results.py $N --from ../../packages/histobench-$N.tar.gz
python3 verify.py ../../results/$N --harness
.venv/bin/python report/build.py ../../results/$N --check
python3 ../../tools/check_privacy.py ../../packages/histobench-$N.tar.gz
```

Commit only the index entry. Each run date has one release, `run-DATE`, with one package per
platform. Upload the file unchanged:

```sh
gh release create run-DATE ../../packages/histobench-$N.tar.gz --title "Run of DATE" --notes "Listed in published-runs.json."
gh release upload run-DATE ../../packages/histobench-$N.tar.gz     # if that release exists
```

## Charts

Needs Node, and a run or an unpacked package.

```sh
R=../../results/$N
python3 bootstrap.py --charts                                   # ECharts, D3 and Observable Plot from npm
.venv/bin/python report/page.py $R --out target/report          # target/report/report.html
node report/charts/verify.cjs $R target/report                  # needs Playwright 1.58 and Chromium
```
