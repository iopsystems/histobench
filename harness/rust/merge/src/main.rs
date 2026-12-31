mod kernels;
use fixtures::{Geometry, Rng, values};
use std::{
    hint::black_box,
    io::{self, Write},
    rc::Rc,
    time::Instant,
};

struct Case {
    width: &'static str,
    gp: u8,
    shape: &'static str,
    windows: usize,
    method: &'static str,
    phase: &'static str,
    iterations: usize,
    run: Box<dyn FnMut(usize) -> u128>,
}
fn timed(n: usize, mut f: impl FnMut()) -> u128 {
    let t = Instant::now();
    for _ in 0..n {
        f();
    }
    t.elapsed().as_nanos()
}

macro_rules! cases_for {
    ($cases:expr,$width:literal,$hist:ty,$count:ty,$reduce:path,$carry:path,$bulk:path,$blocked:path,$owned:path,$trim:ty,$g:expr,$shape:expr,$windows:expr,$census:expr) => {{
        let g=$g;let shape=$shape;let windows=$windows;
        let mut sources=Vec::new();
        for window in 0..windows {
            let mut h=<$hist>::new(g.gp,g.max_power).unwrap();
            if shape=="full" { h.as_mut_slice().fill(1); }
            else { for v in values(shape,512,g,42+window as u64) { h.increment(v).unwrap(); } }
            sources.push(h);
        }
        let expected_total:u128=sources.iter().flat_map(|h|h.as_slice()).map(|&v|v as u128).sum();
        let sources=Rc::new(sources);
        let trimmed=Rc::new(sources.iter().map(|h|<$trim>::from_dense(h.as_slice())).collect::<Vec<_>>());
        let expected={let mut h=<$hist>::new(g.gp,g.max_power).unwrap();for source in sources.iter(){h.checked_add_assign(source).unwrap();}h};
        let mut reduced=<$hist>::new(g.gp,g.max_power).unwrap();for source in sources.iter(){$reduce(reduced.as_mut_slice(),source.as_slice()).unwrap();}
        assert_eq!(reduced,expected);
        let refs:Vec<_>=sources.iter().map(|h|h.as_slice()).collect();
        let mut bulk=<$hist>::new(g.gp,g.max_power).unwrap();$bulk(bulk.as_mut_slice(),&refs).unwrap();assert_eq!(bulk,expected);
        let mut carry=<$hist>::new(g.gp,g.max_power).unwrap();for source in sources.iter(){$carry(carry.as_mut_slice(),source.as_slice()).unwrap();}assert_eq!(carry,expected);
        let mut blocked=<$hist>::new(g.gp,g.max_power).unwrap();$blocked(blocked.as_mut_slice(),&refs).unwrap();assert_eq!(blocked,expected);
        assert_eq!($owned(&refs).unwrap(),expected.as_slice());
        let compact=<$trim>::checked_merge_many(&trimmed).unwrap();
        assert_eq!(compact.counts.iter().map(|&v|v as u128).sum::<u128>(),expected_total);
        let mut replay=vec![0 as $count;expected.as_slice().len()];replay[compact.offset..compact.offset+compact.counts.len()].copy_from_slice(&compact.counts);assert_eq!(replay,expected.as_slice());
        if $census {
            println!("{},{},{},{},{},{},{},{},{},{}",$width,g.gp,shape,windows,expected.as_slice().len(),sources.iter().map(|h|h.as_slice().len()*std::mem::size_of::<$count>()+std::mem::size_of::<$hist>()).sum::<usize>(),trimmed.iter().map(|h|h.counts.len()).sum::<usize>(),trimmed.iter().map(|h|h.counts.capacity()*std::mem::size_of::<$count>()+std::mem::size_of::<$trim>()).sum::<usize>(),compact.counts.len(),compact.counts.capacity()*std::mem::size_of::<$count>()+std::mem::size_of::<$trim>());
        }
        for phase in ["kernel", "fresh_merge"] {
            for method in ["native_checked","reduced_checked","carry_checked","bulk_checked","blocked_checked","owned_checked","trimmed_checked"] {
                // Trimmed output is dynamically sized: its construction belongs in fresh_merge.
                if phase=="kernel" && (method=="trimmed_checked" || method=="owned_checked") {continue;}
                let sources=sources.clone();let trimmed=trimmed.clone();
                $cases.push(Case{width:$width,gp:g.gp,shape,windows,method,phase,iterations:1,run:Box::new(move |n| {
                    // Borrow descriptors are prepared once per block, outside every measured call.
                    let slices:Vec<_>=sources.iter().map(|h|h.as_slice()).collect();
                    if phase=="kernel" {
                        let mut elapsed=0;
                        for _ in 0..n {
                            let mut out=<$hist>::new(g.gp,g.max_power).unwrap();
                            let start=Instant::now();
                            match method {
                                "native_checked"=>for h in sources.iter(){out.checked_add_assign(black_box(h)).unwrap();},
                                "reduced_checked"=>for h in sources.iter(){$reduce(out.as_mut_slice(),black_box(h.as_slice())).unwrap();},
                                "carry_checked"=>for h in sources.iter(){$carry(out.as_mut_slice(),black_box(h.as_slice())).unwrap();},
                                "blocked_checked"=>$blocked(out.as_mut_slice(),black_box(&slices)).unwrap(),
                                "bulk_checked"=>$bulk(out.as_mut_slice(),black_box(&slices)).unwrap(),
                                _=>unreachable!(),
                            }
                            black_box(&out);elapsed+=start.elapsed().as_nanos();
                        }
                        elapsed
                    } else {
                        timed(n,||{
                            if method=="trimmed_checked" {black_box(<$trim>::checked_merge_many(black_box(&trimmed)).unwrap());}
                            else if method=="owned_checked" {black_box($owned(black_box(&slices)).unwrap());}
                            else {
                                let mut out=<$hist>::new(g.gp,g.max_power).unwrap();
                                match method {
                                    "native_checked"=>for h in sources.iter(){out.checked_add_assign(black_box(h)).unwrap();},
                                    "reduced_checked"=>for h in sources.iter(){$reduce(out.as_mut_slice(),black_box(h.as_slice())).unwrap();},
                                    "carry_checked"=>for h in sources.iter(){$carry(out.as_mut_slice(),black_box(h.as_slice())).unwrap();},
                                "blocked_checked"=>$blocked(out.as_mut_slice(),black_box(&slices)).unwrap(),
                                "bulk_checked"=>$bulk(out.as_mut_slice(),black_box(&slices)).unwrap(),
                                    _=>unreachable!(),
                                }
                                black_box(out);
                            }
                        })
                    }
                })});
            }
        }
        let sources=sources.clone();
        $cases.push(Case{width:$width,gp:g.gp,shape,windows,method:"trim_prepare",phase:"prepare",iterations:1,run:Box::new(move |n|timed(n,||{black_box(sources.iter().map(|h|<$trim>::from_dense(black_box(h.as_slice()))).collect::<Vec<_>>());}))});
    }};
}
fn main() {
    let args: Vec<_> = std::env::args().collect();
    let census = args.iter().any(|s| s == "census");
    let rounds: usize = std::env::var("MERGE_ROUNDS")
        .unwrap_or("7".into())
        .parse()
        .unwrap();
    let ms: f64 = std::env::var("MERGE_MS")
        .unwrap_or("5".into())
        .parse()
        .unwrap();
    let mut cases = Vec::new();
    if census {
        println!(
            "width,gp,shape,windows,dense_bins,dense_input_bytes,trimmed_input_bins,trimmed_input_bytes,trimmed_output_bins,trimmed_output_bytes"
        );
    }
    for (gp, sigfig) in [(7, 2), (10, 3)] {
        let g = Geometry {
            gp,
            sigfig,
            max_power: 30,
        };
        for shape in ["constant", "lognormal", "log_uniform", "full"] {
            for windows in [2, 8, 64] {
                cases_for!(
                    cases,
                    "u64",
                    iop::Histogram,
                    u64,
                    kernels::checked_add_reduce_u64,
                    kernels::checked_add_carry_u64,
                    kernels::checked_merge_many_u64,
                    kernels::checked_merge_blocked_u64,
                    kernels::checked_sum_dense_u64,
                    kernels::Trimmed64,
                    g,
                    shape,
                    windows,
                    census
                );
                cases_for!(
                    cases,
                    "u32",
                    iop::Histogram32,
                    u32,
                    kernels::checked_add_reduce_u32,
                    kernels::checked_add_carry_u32,
                    kernels::checked_merge_many_u32,
                    kernels::checked_merge_blocked_u32,
                    kernels::checked_sum_dense_u32,
                    kernels::Trimmed32,
                    g,
                    shape,
                    windows,
                    census
                );
            }
        }
    }
    if census {
        return;
    }
    eprintln!("Calibrating {} checked merge cases", cases.len());
    for c in &mut cases {
        let t = (c.run)(1).max(1);
        c.iterations = ((ms * 1e6 / t as f64).ceil() as usize).clamp(1, 100000);
        black_box((c.run)(c.iterations));
    }
    let mut out = io::BufWriter::new(io::stdout().lock());
    writeln!(
        out,
        "round,width,gp,shape,windows,method,phase,iterations,elapsed_ns,ns_per_operation"
    )
    .unwrap();
    for round in 0..rounds {
        Rng(8120 + round as u64).shuffle(&mut cases);
        for c in &mut cases {
            let ns = (c.run)(c.iterations);
            writeln!(
                out,
                "{round},{},{},{},{},{},{},{},{},{:.6}",
                c.width,
                c.gp,
                c.shape,
                c.windows,
                c.method,
                c.phase,
                c.iterations,
                ns,
                ns as f64 / c.iterations as f64
            )
            .unwrap();
        }
        out.flush().unwrap();
        eprintln!("Checked merge block {}/{rounds}", round + 1);
    }
}
