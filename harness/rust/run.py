#!/usr/bin/env python3
"""Run sequentially: correctness, operations, optional architecture, allocation census."""
import argparse
from contextlib import nullcontext
import datetime
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
from bootstrap import rust_flags, IOP_REV, IOP_STATUS, SALUKI_REV, OH_REV, OTEL_VERSION

ROOT = Path(__file__).resolve().parent

def capture(*cmd):
    p = subprocess.run(cmd, cwd=ROOT, text=True, capture_output=True)
    return p.stdout.strip() if p.returncode == 0 else f"Unavailable: {p.stderr.strip()}"

def fingerprint(paths):
    return {str(p.relative_to(ROOT)): hashlib.sha256(p.read_bytes()).hexdigest() for p in paths}

def run(cmd, *, env, output=None, stderr=None):
    print("Running:", " ".join(map(str, cmd)), flush=True)
    if output:
        with output.open("w") as f, (stderr.open("w") if stderr else nullcontext(None)) as error_log:
            subprocess.run(cmd, cwd=ROOT, env=env, stdout=f, stderr=error_log, check=True)
    else:
        subprocess.run(cmd, cwd=ROOT, env=env, check=True)

def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--output", type=Path, required=True)
    p.add_argument("--full", action="store_true", help="Longer/broader run, not the entire publication matrix")
    p.add_argument("--rounds", type=int, default=None)
    p.add_argument("--ms", type=float, default=None, help="Target timed milliseconds per operation case/block")
    p.add_argument("--cpu", default="0")
    p.add_argument("--architecture-cpus", default="0,2,4,6")
    p.add_argument("--architecture", action="store_true")
    p.add_argument("--architecture-ms", type=int, default=None)
    args = p.parse_args()
    out = args.output.resolve()
    if out.exists() and any(out.iterdir()):
        p.error("Output directory must be empty; existing runs are never overwritten")
    flags = rust_flags(os.environ)
    out.mkdir(parents=True, exist_ok=True)
    env = os.environ.copy()
    env["CARGO_INCREMENTAL"] = "0"
    # Align every loop head to 64 bytes in all crates. Sub-2 ns record loops are
    # otherwise at the mercy of code placement: in the default build the
    # h2histogram u32 loop straddled an extra cache line and measured 1.6 ns
    # against 0.9 ns for byte-identical u64 code. Alignment applies to every
    # candidate equally and is recorded in metadata.environment.RUSTFLAGS.
    align = "-C llvm-args=-align-loops=64"
    env["RUSTFLAGS"] = ((flags or "") + " " + align).strip()
    # Keep comparable compiler defaults; explicitly disclose externally supplied RUSTFLAGS.
    for name, value in [("STUDY_ROUNDS", args.rounds), ("STUDY_MS", args.ms), ("STUDY_CONCURRENCY_MS", args.architecture_ms)]:
        if value is not None:
            if value <= 0:
                p.error(f"{name} must be positive")
            env[name] = str(value)
    now = datetime.datetime.now(datetime.timezone.utc).isoformat()
    metadata = {
        "started_utc": now, "status": "running", "profile": "long" if args.full else "pilot",
        "arguments": {k: str(v) if isinstance(v, Path) else v for k, v in vars(args).items()},
        "compiler": capture("rustc", "-Vv"), "cargo": capture("cargo", "-V"),
        "platform": platform.platform(), "cpu": capture("lscpu"), "topology": capture("lscpu", "-e=CPU,CORE,MAXMHZ"),
        "parent_head": capture("git", "rev-parse", "HEAD"),
        "environment": {k: env.get(k) for k in ["RUSTFLAGS", "STUDY_ROUNDS", "STUDY_MS", "STUDY_CONCURRENCY_MS"]},
        "affinity_available": sorted(os.sched_getaffinity(0)),
        "frequency_policy": {},
        "histogram_source_status": IOP_STATUS,
        "dependencies": {"histogram": IOP_REV, "hdr_release": "7.6.0", "saluki_ddsketch": SALUKI_REV, "hdr_pr": "386b65506ce1889c36007cd46b7fe535249e9d1c", "openhistogram": OH_REV, "opentelemetry": OTEL_VERSION, "opentelemetry_sdk": OTEL_VERSION},
        "effective": {
            "rounds": int(env.get("STUDY_ROUNDS", 21 if args.full else 7)),
            "operation_target_ms": float(env.get("STUDY_MS", 25 if args.full else 3)),
            "architecture_trial_ms": int(env.get("STUDY_CONCURRENCY_MS", 2000 if args.full else 150)),
        },
    }
    for path in ["/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor", "/sys/devices/system/cpu/intel_pstate/no_turbo", "/proc/loadavg"]:
        try:
            metadata["frequency_policy"][path] = Path(path).read_text().strip()
        except OSError:
            metadata["frequency_policy"][path] = "unavailable"
    def save():
        (out / "metadata.json").write_text(json.dumps(metadata, indent=2) + "\n")
    save()
    try:
        run([sys.executable, "bootstrap.py"], env=env)
        measured_files = sorted((ROOT / "src").glob("*.rs")) + sorted((ROOT / "tests").glob("*.rs")) + [ROOT / "Cargo.toml", ROOT / "Cargo.lock", ROOT / "build.rs"]
        tool_files = sorted(ROOT.glob("*.py")) + sorted((ROOT / "tests").glob("test_*.py")) + [ROOT / "requirements-lock.txt"]
        metadata["files_sha256"] = fingerprint(measured_files + tool_files)
        vendor_files = sorted(path for name in ["hdr-pr154", "iop-current", "saluki", "openhistogram"] for path in (ROOT / "vendor" / name).rglob("*") if path.is_file() and "target" not in path.parts)
        metadata["vendor_sources_sha256"] = fingerprint(vendor_files)
        for source in measured_files + tool_files:
            destination = out / "source-at-run" / source.relative_to(ROOT)
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(source, destination)
        # Archive complete trees: bootstrap also verifies licenses/docs from the
        # pinned archive, so source-only copies cannot be replayed directly.
        for name in ["hdr-pr154", "iop-current", "saluki", "openhistogram"]:
            shutil.copytree(ROOT / "vendor" / name, out / "source-at-run/vendor" / name,
                            ignore=shutil.ignore_patterns('target', '.git', '__pycache__'))
            shutil.copyfile(ROOT / "vendor" / f"{name}.tar.gz",
                            out / "source-at-run/vendor" / f"{name}.tar.gz")
        save()
        run(["cargo", "test", "--locked", "--offline"], env=env)
        run(["cargo", "build", "--release", "--locked", "--offline"], env=env)
        binary = ROOT / "target/release/histogram-study"
        metadata["timing_binary_sha256"] = hashlib.sha256(binary.read_bytes()).hexdigest()
        run([str(binary), "accuracy"], env=env, output=out / "accuracy.csv", stderr=out / "accuracy-stderr.log")
        run([str(binary), "audit"], env=env, output=out / "accuracy-all.csv")
        mode = ["--full"] if args.full else []
        run(["taskset", "-c", args.cpu, str(binary), "operations", *mode], env=env, output=out / "operations.csv")
        if args.architecture:
            run(["taskset", "-c", args.architecture_cpus, str(binary), "concurrency", *mode], env=env, output=out / "architecture.csv")
        run(["cargo", "build", "--release", "--locked", "--offline", "--features", "memory"], env=env)
        metadata["memory_binary_sha256"] = hashlib.sha256(binary.read_bytes()).hexdigest()
        run(["taskset", "-c", args.cpu, str(binary), "memory"], env=env, output=out / "memory.csv")
        run(["taskset", "-c", args.cpu, str(binary), "query-memory"], env=env, output=out / "query-memory.csv")
        if any(metadata["files_sha256"][name] != digest for name, digest in fingerprint(measured_files).items()):
            raise RuntimeError("Measured sources changed during the run; refusing complete status")
        if metadata["vendor_sources_sha256"] != fingerprint(vendor_files):
            raise RuntimeError("Vendor sources changed during the run")
        metadata["finished_utc"] = datetime.datetime.now(datetime.timezone.utc).isoformat()
        metadata["status"] = "complete"
        save()
    except BaseException:
        metadata["status"] = "failed"
        save()
        raise
    print(f"Raw data saved to {out}. See README.md for the other suites and the report.")

if __name__ == "__main__":
    main()
