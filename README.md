# histobench

Benchmarks for histograms: how fast different histogram designs and
implementations record, report and analyze data, and how much memory they use.

It starts with the Rust study behind [h2histogram](https://h2histogram.org).

| Path | Contents |
| --- | --- |
| [`docs/methodology.md`](docs/methodology.md) | The rules every comparison follows |
| [`docs/reporting.md`](docs/reporting.md) | How results are refreshed and presented |
| [`harness/rust/`](harness/rust/README.md) | The Rust benchmarks, and how to run them |
| [`published-runs.json`](published-runs.json) | The published runs: date, platform, compiler, library versions, and where to download them |
| `tools/` | Packaging and fetching runs, and the checks for privacy and committed results |

Results are not in this repository. Each published run is one package with its raw data,
tables and metadata, attached to a
[release](https://github.com/iopsystems/histobench/releases).
[These commands](harness/rust/README.md#check-a-published-run) fetch and check it.

The first run is a pilot: one x86-64 host with synthetic inputs. Read its
[limits](harness/rust/DESIGN.md#limits-of-the-2026-10-31-run) before using a number.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.
