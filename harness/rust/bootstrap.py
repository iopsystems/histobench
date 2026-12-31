#!/usr/bin/env python3
"""Fetch every third-party source at its pinned revision and verify its checksum.

  python3 bootstrap.py            library sources that the benchmarks build
  python3 bootstrap.py --charts   also the JavaScript libraries that draw charts

A verified archive already in vendor/ is used instead of a download. If an upstream
disappears, put a copy of its archive there under the same name.
"""
import hashlib
import io
from pathlib import Path
import sys
import tarfile
import urllib.error
import urllib.request

ROOT = Path(__file__).resolve().parent
REV = "386b65506ce1889c36007cd46b7fe535249e9d1c"
SHA256 = "7129dcf6af9eede2aab565e37bf7e9665a3ad18b12c25adefbed706ca2f405f1"

IOP_REV = "9bcb40c2750d9e23d4732fd1d2ca077d71f1cee5"
IOP_STATUS = "release v1.6.4 (tag v1.6.4)"
IOP_SHA256 = "e9bae1da9f0c8c8456e97d6234bc5e8b5bff80fb57b6fd153059cc84f5647715"

SALUKI_REV = "cdb44bbf6fd7720fc7d0c41adb1aeab41127b3b3"  # includes the collapsing-store fix for saluki#2596 (PR 2654)
SALUKI_SHA256 = "1fd704ddd6462bd2d43b8cbb5afa3182fea8b51fd3280e64403181e014ce9549"

# Canonical OpenHistogram (libcircllhist) C source; built unchanged by build.rs.
OH_REV = "fabd83fdec7fec2c594c870475f634ede8bb6671"
OH_SHA256 = "7f489768ef66b601b867192eccf766c67fe6da587a009380778f9109b2026e4b"
OTEL_VERSION = "0.33.1"

# Chart libraries: npm package, tarball checksum, and the files used from it.
NPM = {
    "echarts-5.4.3": ("echarts", "89f6b509a83b3694645a8ec0dc8808999bb96610eac9e718fbda4726bb694eaf", {"package/dist/echarts.min.js": "echarts-5.4.3.min.js", "package/LICENSE": "LICENSE-echarts"}),
    "d3-7.9.0": ("d3", "7e36605710a2ba54846797c8c6d888911341b215ae53257dc32a49a0b824355e", {"package/dist/d3.min.js": "d3-7.9.0.min.js", "package/LICENSE": "LICENSE-d3"}),
    "plot-0.6.17": ("@observablehq/plot", "4dcc9f7afd10caee8b2283c0075a5765610cfbbf6d7d93cdb153b3b5d3501afc", {"package/dist/plot.umd.min.js": "plot-0.6.17.min.js", "package/LICENSE": "LICENSE-plot"}),
}
CHARTS = ROOT / "vendor/charts"

def download(url, cached):
    if cached.exists():
        return cached.read_bytes()
    try:
        return urllib.request.urlopen(url, timeout=60).read()
    except urllib.error.URLError as error:
        raise SystemExit(f"Cannot download {url}: {error}\n"
                         f"If you have a copy of this archive, save it as {cached}; its checksum is verified.")

def verify_tree(destination, expected):
    for name, content in expected.items():
        path = destination / name
        if not path.is_file() or path.read_bytes() != content:
            raise ValueError(f"Vendor source differs from pinned archive: {path}")
    for path in destination.rglob('*'):
        if path.is_file() and (path.suffix == '.rs' or path.name == 'Cargo.toml'):
            if 'target' not in path.relative_to(destination).parts and str(path.relative_to(destination)) not in expected:
                raise ValueError(f"Unexpected vendor source: {path}")

def fetch(name, repository, revision, checksum):
    destination = ROOT / "vendor" / name
    cached = ROOT / "vendor" / f"{name}.tar.gz"
    url = f"https://codeload.github.com/{repository}/tar.gz/{revision}"
    blob = download(url, cached)
    if hashlib.sha256(blob).hexdigest() != checksum:
        raise ValueError("Source archive checksum mismatch")
    cached.parent.mkdir(parents=True, exist_ok=True)
    if not cached.exists(): cached.write_bytes(blob)
    with tarfile.open(fileobj=io.BytesIO(blob), mode="r:gz") as archive:
        expected = {str(Path(*Path(member.name).parts[1:])): archive.extractfile(member).read()
                    for member in archive.getmembers() if member.isfile()}
        if destination.exists():
            verify_tree(destination, expected)
            print(f"Verified existing {name} against {revision}")
            return
        destination.mkdir(parents=True)
        for member in archive.getmembers():
            relative = Path(*Path(member.name).parts[1:])
            if not relative.parts:
                continue
            member.name = str(relative)
            archive.extract(member, destination, filter="data")
    verify_tree(destination, expected)
    print(f"Verified and extracted {revision}")

def rust_flags(env):
    """The compiler flags a suite is built with, for its metadata.

    Cargo lets several other variables replace or extend RUSTFLAGS. They are refused,
    so that the recorded flags are the ones used. An empty one is refused too: Cargo
    ignores RUSTFLAGS whenever CARGO_ENCODED_RUSTFLAGS exists.
    """
    hidden = sorted(k for k in env if k != "RUSTFLAGS" and k.endswith("RUSTFLAGS") and k.startswith("CARGO_"))
    if hidden:
        raise SystemExit(f"Unset {', '.join(hidden)}; pass flags in RUSTFLAGS, which is recorded")
    return env.get("RUSTFLAGS")

def fetch_charts():
    CHARTS.mkdir(parents=True, exist_ok=True)
    for name, (package, checksum, members) in NPM.items():
        cached = ROOT / "vendor" / f"{name}.tgz"
        blob = download(f"https://registry.npmjs.org/{package}/-/{name}.tgz", cached)
        if hashlib.sha256(blob).hexdigest() != checksum:
            raise ValueError(f"{name}: package checksum mismatch")
        if not cached.exists(): cached.write_bytes(blob)
        with tarfile.open(fileobj=io.BytesIO(blob), mode="r:gz") as archive:
            for member, target in members.items():
                (CHARTS / target).write_bytes(archive.extractfile(member).read())
        print(f"Verified {name}")

def main():
    fetch("saluki", "DataDog/saluki", SALUKI_REV, SALUKI_SHA256)
    fetch("hdr-pr154", "fcostaoliveira/HdrHistogram_rust", REV, SHA256)
    fetch("iop-current", "iopsystems/histogram", IOP_REV, IOP_SHA256)
    fetch("openhistogram", "openhistogram/libcircllhist", OH_REV, OH_SHA256)

if __name__ == "__main__":
    if set(sys.argv[1:]) - {"--charts"}:
        raise SystemExit(__doc__)
    main()
    if "--charts" in sys.argv[1:]:
        fetch_charts()
