//! Application synchronization choices, reported separately from representation costs.
use crate::adapters::{OhStandard, Query, Recorder, populated};
use histogram_study::{Geometry, QUANTILES, Rng, dds, values};
use std::{
    hint::black_box,
    io::{self, Write},
    sync::{Arc, Barrier, Mutex},
    thread,
    time::{Duration, Instant},
};

enum Bank {
    Atomic(Vec<iop::AtomicHistogram>),
    Shards(Vec<iop::AtomicHistogram>, usize),
    Iop(Vec<Mutex<iop::Histogram>>),
    Hdr(Vec<Mutex<hdr::Histogram<u64>>>),
    Packed(Vec<Mutex<hdr_pr::packed::PackedHistogram>>),
    Immutable(Vec<iop::CumulativeROHistogram32>),
    DdsDense(Vec<Mutex<dds::Dense>>),
    DdsSparse(Vec<Mutex<dds::Sparse>>),
    ImmutableDdsDense(Vec<dds::Dense>),
    ImmutableDdsSparse(Vec<dds::Sparse>),
    /// One OTel instrument per histogram, shared by every writer: the SDK
    /// synchronizes recording internally, which is how OTel is used.
    Otel(Vec<histogram_study::otel::Otel>),
    Oh(Vec<Mutex<histogram_study::oh::OpenHistogram>>),
    ImmutableOh(Vec<histogram_study::oh::OpenHistogram>),
    ImmutableOtel(Vec<histogram_study::otel::Snapshot>),
    Local,
}

impl Bank {
    fn new(strategy: &str, g: Geometry, bank: usize, writers: usize) -> Self {
        match strategy {
            "atomic_shared" => Self::Atomic(
                (0..bank)
                    .map(|_| iop::AtomicHistogram::new(g.gp, g.max_power).unwrap())
                    .collect(),
            ),
            "atomic_sharded" => Self::Shards(
                (0..bank * writers)
                    .map(|_| iop::AtomicHistogram::new(g.gp, g.max_power).unwrap())
                    .collect(),
                bank,
            ),
            "mutex_iop" => Self::Iop(
                (0..bank)
                    .map(|_| Mutex::new(iop::Histogram::new(g.gp, g.max_power).unwrap()))
                    .collect(),
            ),
            "mutex_hdr" => Self::Hdr(
                (0..bank)
                    .map(|_| Mutex::new(<hdr::Histogram<u64> as Recorder>::new(g)))
                    .collect(),
            ),
            "mutex_packed" => Self::Packed(
                (0..bank)
                    .map(|_| Mutex::new(<hdr_pr::packed::PackedHistogram as Recorder>::new(g)))
                    .collect(),
            ),
            "immutable_cumulative32" => {
                let data = values("lognormal", 4096, g, 42);
                Self::Immutable(
                    (0..bank)
                        .map(|_| {
                            iop::CumulativeROHistogram32::try_from(&populated::<iop::Histogram>(
                                g, &data,
                            ))
                            .unwrap()
                        })
                        .collect(),
                )
            }
            "mutex_dds_dense" => {
                Self::DdsDense((0..bank).map(|_| Mutex::new(dds::dense(g))).collect())
            }
            "mutex_dds_sparse" => {
                Self::DdsSparse((0..bank).map(|_| Mutex::new(dds::sparse(g))).collect())
            }
            "immutable_dds_dense" => Self::ImmutableDdsDense(
                (0..bank)
                    .map(|_| populated::<dds::Dense>(g, &values("lognormal", 4096, g, 42)))
                    .collect(),
            ),
            "immutable_dds_sparse" => Self::ImmutableDdsSparse(
                (0..bank)
                    .map(|_| populated::<dds::Sparse>(g, &values("lognormal", 4096, g, 42)))
                    .collect(),
            ),
            "shared_otel" => Self::Otel(
                (0..bank)
                    .map(|_| histogram_study::otel::Otel::matched(g.gp, g.max_power))
                    .collect(),
            ),
            "mutex_oh" => Self::Oh(
                (0..bank)
                    .map(|_| Mutex::new(<OhStandard as Recorder>::new(g).0))
                    .collect(),
            ),
            "immutable_oh" => Self::ImmutableOh(
                (0..bank)
                    .map(|_| populated::<OhStandard>(g, &values("lognormal", 4096, g, 42)).0)
                    .collect(),
            ),
            "immutable_otel_export" => {
                let data = values("lognormal", 4096, g, 42);
                Self::ImmutableOtel(
                    (0..bank)
                        .map(|_| {
                            let h = histogram_study::otel::Otel::matched(g.gp, g.max_power);
                            for &v in &data {
                                h.record(v);
                            }
                            h.snapshot()
                        })
                        .collect(),
                )
            }
            "local_iop" => Self::Local,
            _ => panic!("unknown strategy"),
        }
    }

    fn write_batch(&self, writer: usize, offset: usize, data: &[u64], routing: &[usize]) {
        macro_rules! batch {
            ($f:expr) => {
                for j in 0..256 {
                    let p = (offset + j) % data.len();
                    let idx = routing[p];
                    $f(idx, black_box(data[p]));
                }
            };
        }
        match self {
            Self::Atomic(h) => batch!(|idx: usize, v| h[idx].increment(v).unwrap()),
            Self::Shards(h, n) => batch!(|idx: usize, v| h[writer * n + idx].increment(v).unwrap()),
            Self::Iop(h) => batch!(|idx: usize, v| h[idx].lock().unwrap().increment(v).unwrap()),
            Self::Hdr(h) => batch!(|idx: usize, v| h[idx].lock().unwrap().record(v).unwrap()),
            Self::Packed(h) => batch!(|idx: usize, v| h[idx].lock().unwrap().record(v).unwrap()),
            Self::DdsDense(h) => batch!(|idx: usize, v: u64| h[idx].lock().unwrap().add(v as f64)),
            Self::DdsSparse(h) => batch!(|idx: usize, v: u64| h[idx].lock().unwrap().add(v as f64)),
            Self::Otel(h) => batch!(|idx: usize, v| h[idx].record(v)),
            Self::Oh(h) => batch!(|idx: usize, v| h[idx].lock().unwrap().add(v, 1)),
            _ => unreachable!(),
        }
    }

    fn read(&self, idx: usize, g: Geometry) -> u64 {
        match self {
            Self::Atomic(h) => iop::CumulativeROHistogram::from(&h[idx].load()).query(&QUANTILES),
            Self::Shards(h, n) => {
                let mut merged = iop::Histogram::new(g.gp, g.max_power).unwrap();
                for shard in h.chunks(*n) {
                    merged = merged.checked_add(&shard[idx].load()).unwrap();
                }
                iop::CumulativeROHistogram::from(&merged).query(&QUANTILES)
            }
            Self::Iop(h) => h[idx].lock().unwrap().query(&QUANTILES),
            Self::Hdr(h) => h[idx].lock().unwrap().query(&QUANTILES),
            Self::Packed(h) => h[idx].lock().unwrap().query(&QUANTILES),
            Self::Immutable(h) => h[idx].query(&QUANTILES),
            Self::DdsDense(h) => h[idx].lock().unwrap().query(&QUANTILES),
            Self::DdsSparse(h) => h[idx].lock().unwrap().query(&QUANTILES),
            Self::ImmutableDdsDense(h) => h[idx].query(&QUANTILES),
            Self::ImmutableDdsSparse(h) => h[idx].query(&QUANTILES),
            Self::Otel(h) => histogram_study::otel::query(&h[idx].snapshot(), &QUANTILES),
            Self::Oh(h) => oh_query(&h[idx].lock().unwrap()),
            Self::ImmutableOh(h) => oh_query(&h[idx]),
            Self::ImmutableOtel(h) => histogram_study::otel::query(&h[idx], &QUANTILES),
            Self::Local => unreachable!(),
        }
    }

    fn total(&self) -> u64 {
        match self {
            Self::Atomic(h) | Self::Shards(h, _) => h
                .iter()
                .map(|x| x.load().as_slice().iter().sum::<u64>())
                .sum(),
            Self::Iop(h) => h.iter().map(|x| x.lock().unwrap().total()).sum(),
            Self::Hdr(h) => h.iter().map(|x| x.lock().unwrap().len()).sum(),
            Self::Packed(h) => h.iter().map(|x| x.lock().unwrap().len()).sum(),
            Self::DdsDense(h) => h.iter().map(|x| x.lock().unwrap().count()).sum(),
            Self::DdsSparse(h) => h.iter().map(|x| x.lock().unwrap().count()).sum(),
            Self::Otel(h) => h.iter().map(|x| x.total()).sum(),
            Self::Oh(h) => h.iter().map(|x| x.lock().unwrap().total()).sum(),
            Self::ImmutableOh(_)
            | Self::ImmutableOtel(_)
            | Self::Immutable(_)
            | Self::ImmutableDdsDense(_)
            | Self::ImmutableDdsSparse(_)
            | Self::Local => 0,
        }
    }
}

fn oh_query(h: &histogram_study::oh::OpenHistogram) -> u64 {
    let mut out = [0.0; 5];
    h.query_into(&QUANTILES, &mut out);
    out.iter().map(|v| v.to_bits()).fold(0, u64::wrapping_add)
}

#[derive(Clone)]
struct Config {
    gp: u8,
    strategy: &'static str,
    writers: usize,
    readers: usize,
    bank: usize,
    shape: &'static str,
}

struct Outcome {
    elapsed: f64,
    writes: u64,
    reads: u64,
    latencies: Vec<u64>,
    min_writer: u64,
    max_writer: u64,
    verified: bool,
}

fn trial(c: &Config, ms: u64) -> Outcome {
    let g = *Geometry::PROFILES
        .iter()
        .find(|g| g.gp == c.gp)
        .expect("architecture profile");
    let state = Arc::new(Bank::new(c.strategy, g, c.bank, c.writers));
    let data = Arc::new(values(c.shape, 32768, g, 42));
    let route = Arc::new(
        (0..data.len())
            .map(|i| (i.wrapping_mul(2654435761) >> 8) % c.bank)
            .collect::<Vec<_>>(),
    );
    let barrier = Arc::new(Barrier::new(c.writers + c.readers + 1));
    let start_shared = Arc::new(std::sync::OnceLock::<Instant>::new());
    let mut writers = Vec::new();
    let mut readers = Vec::new();
    for id in 0..c.writers {
        let (h, d, r, b, s) = (
            state.clone(),
            data.clone(),
            route.clone(),
            barrier.clone(),
            start_shared.clone(),
        );
        let (local, bank) = (c.strategy == "local_iop", c.bank);
        writers.push(thread::spawn(move || {
            let mut locals: Vec<iop::Histogram> = if local {
                (0..bank)
                    .map(|_| iop::Histogram::new(g.gp, g.max_power).unwrap())
                    .collect()
            } else {
                Vec::new()
            };
            b.wait(); // All thread-local setup is complete.
            b.wait(); // Timed release.
            let start = *s.get().unwrap();
            let mut count = 0u64;
            while start.elapsed() < Duration::from_millis(ms) {
                let offset = count as usize + id * 8191;
                if local {
                    for j in 0..256 {
                        let p = (offset + j) % d.len();
                        locals[r[p]].increment(black_box(d[p])).unwrap();
                    }
                } else {
                    h.write_batch(id, offset, &d, &r);
                }
                count += 256;
            }
            let end = start.elapsed().as_secs_f64();
            if local {
                assert_eq!(locals.iter().map(Recorder::total).sum::<u64>(), count);
            }
            (count, end)
        }));
    }
    for id in 0..c.readers {
        let (h, b, s, bank) = (state.clone(), barrier.clone(), start_shared.clone(), c.bank);
        readers.push(thread::spawn(move || {
            // Bounded deterministic reservoir; latency is sampled on every report up to 8192.
            let mut latency = Vec::with_capacity(8192);
            let mut rng = Rng(id as u64 + 300);
            b.wait();
            b.wait();
            let start = *s.get().unwrap();
            let mut count = 0u64;
            while start.elapsed() < Duration::from_millis(ms) {
                let t = Instant::now();
                black_box(h.read((count as usize + id) % bank, g));
                let ns = t.elapsed().as_nanos() as u64;
                count += 1;
                if latency.len() < 8192 {
                    latency.push(ns);
                } else {
                    let j = rng.next_u64() % count;
                    if j < 8192 {
                        latency[j as usize] = ns;
                    }
                }
            }
            (count, start.elapsed().as_secs_f64(), latency)
        }));
    }
    // Threads are created before the timed interval. Barrier release skew remains in pilot.
    barrier.wait();
    start_shared.set(Instant::now()).unwrap();
    barrier.wait();
    let w: Vec<_> = writers.into_iter().map(|h| h.join().unwrap()).collect();
    let r: Vec<_> = readers.into_iter().map(|h| h.join().unwrap()).collect();
    let writes = w.iter().map(|x| x.0).sum();
    let reads = r.iter().map(|x| x.0).sum();
    let elapsed = w
        .iter()
        .map(|x| x.1)
        .chain(r.iter().map(|x| x.1))
        .fold(0.0, f64::max);
    let verified = c.writers == 0 || c.strategy == "local_iop" || state.total() == writes;
    assert!(verified, "lost writes: {}", c.strategy);
    let mut latency: Vec<_> = r.into_iter().flat_map(|x| x.2).collect();
    latency.sort_unstable();
    Outcome {
        elapsed,
        writes,
        reads,
        latencies: latency,
        min_writer: w.iter().map(|x| x.0).min().unwrap_or(0),
        max_writer: w.iter().map(|x| x.0).max().unwrap_or(0),
        verified,
    }
}

pub fn run(full: bool, rounds: usize) {
    let ms = std::env::var("STUDY_CONCURRENCY_MS")
        .ok()
        .map(|s| s.parse().unwrap())
        .unwrap_or(if full { 2000 } else { 150 });
    let mut cases = Vec::new();
    // gp7 is the original architecture profile; the coarse profile repeats every
    // strategy so OpenHistogram, which only meets that precision, has peers.
    for gp in [4u8, 7] {
        let oh = gp == 4;
        for bank in [1, 64] {
            for shape in ["constant", "lognormal"] {
                for writers in [1, 2, 4] {
                    for strategy in [
                        "local_iop",
                        "atomic_shared",
                        "atomic_sharded",
                        "mutex_iop",
                        "mutex_hdr",
                        "mutex_packed",
                        "mutex_dds_dense",
                        "mutex_dds_sparse",
                        "shared_otel",
                        "mutex_oh",
                    ] {
                        if strategy == "mutex_oh" && !oh {
                            continue;
                        }
                        cases.push(Config {
                            gp,
                            strategy,
                            writers,
                            readers: 0,
                            bank,
                            shape,
                        });
                        if full && strategy != "local_iop" {
                            for readers in [1, 2] {
                                cases.push(Config {
                                    gp,
                                    strategy,
                                    writers,
                                    readers,
                                    bank,
                                    shape,
                                });
                            }
                        }
                    }
                }
            }
            for readers in [1, 2, 4] {
                for strategy in [
                    "immutable_cumulative32",
                    "immutable_dds_dense",
                    "immutable_dds_sparse",
                    "immutable_otel_export",
                    "immutable_oh",
                ] {
                    if strategy == "immutable_oh" && !oh {
                        continue;
                    }
                    cases.push(Config {
                        gp,
                        strategy,
                        writers: 0,
                        readers,
                        bank,
                        shape: "lognormal",
                    });
                }
            }
        }
    }
    let mut out = io::BufWriter::new(io::stdout().lock());
    writeln!(out, "round,gp,strategy,writers,readers,bank,shape,elapsed_s,writes,reads,writes_per_s,reads_per_s,read_p50_ns,read_p99_ns,min_writer,max_writer,count_verified").unwrap();
    for round in 0..rounds {
        Rng(6000 + round as u64).shuffle(&mut cases);
        for c in &cases {
            let o = trial(c, ms);
            let percentile = |q: f64| {
                if o.latencies.is_empty() {
                    0
                } else {
                    o.latencies[((q * o.latencies.len() as f64).ceil() as usize).max(1) - 1]
                }
            };
            writeln!(
                out,
                "{round},{},{},{},{},{},{},{:.9},{},{},{:.3},{:.3},{},{},{},{},{}",
                c.gp,
                c.strategy,
                c.writers,
                c.readers,
                c.bank,
                c.shape,
                o.elapsed,
                o.writes,
                o.reads,
                o.writes as f64 / o.elapsed,
                o.reads as f64 / o.elapsed,
                percentile(0.5),
                percentile(0.99),
                o.min_writer,
                o.max_writer,
                o.verified
            )
            .unwrap();
        }
        out.flush().unwrap();
        eprintln!("architecture block {}/{}", round + 1, rounds);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_and_sharded_paths_preserve_writes_with_a_reader() {
        for strategy in [
            "atomic_shared",
            "atomic_sharded",
            "mutex_iop",
            "mutex_hdr",
            "mutex_packed",
            "mutex_dds_dense",
            "mutex_dds_sparse",
            "shared_otel",
            "mutex_oh",
        ] {
            let o = trial(
                &Config {
                    gp: 4,
                    strategy,
                    writers: 2,
                    readers: 1,
                    bank: 2,
                    shape: "lognormal",
                },
                20,
            );
            assert!(o.verified && o.writes > 0 && o.reads > 0);
        }
    }
}
