#!/usr/bin/env python3
"""Turn a complete local run into one package that is ready to upload.

  python3 tools/publish_results.py RUN [--label LABEL] [--out DIR]

The run is only read. The package holds the raw data, summaries,
tables, metadata, measured source, logs, and assembly and figures if the run has them, with

  * SCRUB.json: where each file came from, its original checksum, and every file whose
    content had to change, with the reason;
  * PACKAGE.json: date, platform, OS, compiler, measured libraries, and the commit of this
    repository that made the package. Check that commit out to use the matching harness,
    however old the package is;
  * SHA256SUMS: the checksum of every other file.

The name is made from what the run recorded: harness, date, platform, compiler and library
version. LABEL is added when that isn't enough, such as for a second run on the same day.
A package covers one platform, so all suites must have recorded the same CPU, architecture
and compiler, and the same OS where they record it.

DIR is packages/ by default, which git ignores. Nothing is written to a tracked path and
nothing is uploaded. The entry to add to published-runs.json is printed.

Build output, binaries, fetched upstream source and report pages are left out.
Home directories become <HOME>. Checksums inside metadata.json that cover a changed
file are updated, so they match what is published. Measurements are never edited:
a CSV or sample that contains a home directory is an error.
"""
import argparse
import fnmatch
import gzip
import hashlib
import io
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tarfile
import tempfile

import packages

# Also a home path flattened into one directory name, as in /tmp/x/-home-<NAME>-project/.
REPORT = Path(__file__).resolve().parents[1]/'harness/rust/report/build.py'
HOME = re.compile(rb'/(?:home|Users)/[A-Za-z0-9._-]+|(?<=/)-(?:home|Users)-[A-Za-z0-9._]+')
WITHHELD = {  # the first match wins
    'older run': ['history/**', 'telemetry/**'],
    'build output': ['target/**', '*/target/**'],
    'upstream source; bootstrap.py fetches it': [
        'source-at-run/vendor/**', 'reporting-apis/source-at-run/**', 'owned-merge/source-at-run/library/**',
        '*/source-at-run/source.tar.gz', '*.tar.gz', '*.tar.gz.sha256', '*/histogram-source.tar.gz',
        '*/dependency-snapshot/vendor/**'],
    'compiled benchmark': ['*/bin/**'],
    'report page or prose': ['*.html', '*.md', '*/decision.json'],
    'report tooling; the repository has the current version': [
        'report-tools/**', '*/report-tools/**', '*report-generation.json', 'workflow-generation.json',
        'interactive-generation.json', '*/analysis-generation.json', 'browser-check*.json', '*/generation.json'],
    'replaced by SHA256SUMS': ['MANIFEST.sha256'],
}

def digest(data): return hashlib.sha256(data).hexdigest()

def matches(name, patterns):
    """Like fnmatch, but * stops at a slash unless the pattern starts with it or uses **."""
    for pattern in patterns:
        if '**' in pattern or pattern.startswith('*'):
            if fnmatch.fnmatchcase(name, pattern.replace('**', '*')): return True
        elif pattern.count('/') == name.count('/') and fnmatch.fnmatchcase(name, pattern): return True
    return False

def replace_hashes(value, changed):
    """Update recorded checksums of scrubbed files, wherever metadata lists them."""
    if isinstance(value, dict): return {k: replace_hashes(v, changed) for k, v in value.items()}
    if isinstance(value, list): return [replace_hashes(v, changed) for v in value]
    return changed.get(value, value)

def collect(run, renames):
    files, withheld = {}, {}
    for path in sorted(p for p in run.rglob('*') if p.is_symlink() or p.is_file()):
        source = str(path.relative_to(run))
        name = source
        for old, new in renames.items():
            if name.startswith(old+'/'): name = new+name[len(old):]
        packages.check_member(name)
        reason = next((r for r, patterns in WITHHELD.items() if matches(name, patterns)), None)
        if reason:
            entry = withheld.setdefault(reason, {'files': 0, 'bytes': 0})
            entry['files'] += 1; entry['bytes'] += path.lstat().st_size
        elif path.is_symlink():
            raise ValueError(f'{source} is a link; its target may be outside the run. Replace it with a file, or remove it')
        else:
            if name in files: raise ValueError(f'{source} and {files[name][0]} would both be {name} in the package')
            files[name] = (source, path.read_bytes())
    return files, withheld

def scrub(files):
    """Return publishable contents and the list of changes."""
    result, changes, new_hash = {}, [], {}
    metadata = [n for n in files if n.endswith('metadata.json')]
    for name in [n for n in files if n not in metadata]+metadata:
        source, data = files[name]
        clean, hits = HOME.subn(b'<HOME>', data)
        reasons = []
        if hits:
            if name.endswith('.csv') or '/raw/' in name:
                raise ValueError(f'Measurement file contains a home directory: {name}')
            reasons.append(f'home directory replaced with <HOME> ({hits})')
        if name in metadata:
            parsed = json.loads(clean)
            updated = replace_hashes(parsed, new_hash)
            if updated != parsed:
                reasons.append('recorded checksums of files listed here updated')
                clean = (json.dumps(updated, indent=2)+'\n').encode()
        if reasons:
            new_hash[digest(data)] = digest(clean)
            changes.append({'file': name, 'original_sha256': digest(data), 'published_sha256': digest(clean), 'reasons': reasons})
        result[name] = clean
    return result, changes

def write_package(path, prefix, files):
    """The same input always gives the same bytes: fixed order, times and ownership."""
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open('xb') as raw, gzip.GzipFile(filename='', mode='wb', fileobj=raw, mtime=0, compresslevel=9) as zipped, \
            tarfile.open(fileobj=zipped, mode='w', format=tarfile.GNU_FORMAT) as archive:
        for name in sorted(files):
            info = tarfile.TarInfo(f'{prefix}/{name}')
            info.size, info.mode = len(files[name]), 0o644
            archive.addfile(info, io.BytesIO(files[name]))

def harness(allow_uncommitted):
    """The commit that makes this package. Uncommitted changes would make the record false."""
    def git(*args): return subprocess.run(['git', *args], cwd=packages.ROOT, check=True, capture_output=True, text=True).stdout.strip()
    changed = bool(git('status', '--porcelain', '--', 'harness', 'tools'))
    if changed and not allow_uncommitted: raise ValueError('Commit the changes under harness/ and tools/ first, so that the package can name the commit that made it')
    return git('rev-parse', 'HEAD'), changed

def slug(text): return re.sub(r'[^a-z0-9._]+', '-', text.lower()).strip('-')

def cpu_model(lscpu):
    """The model names lscpu lists; some ARM machines have several, and some virtual machines none."""
    names = dict.fromkeys(n.strip() for n in re.findall(r'^\s*(?:BIOS )?Model name:(.*)$', lscpu, re.M))
    if any(n != '-' for n in names): return ' + '.join(n for n in names if n != '-')
    vendor = re.search(r'^Vendor ID:(.*)$', lscpu, re.M)
    return f"unnamed {vendor.group(1).strip()} CPU" if vendor else 'unnamed CPU'

def platform_of(files, metadata):
    """(CPU, architecture, compiler) that one suite recorded, in its metadata or in files beside it."""
    meta, folder = json.loads(files[metadata]), metadata[:-len('metadata.json')]
    def text(name): return files.get(folder+name, b'').decode()
    lscpu = meta.get('host', {}).get('lscpu') or meta.get('cpu')
    if not isinstance(lscpu, str) or 'Architecture:' not in lscpu: lscpu = text('cpu.txt')  # reporting-apis: cpu is its affinity
    compiler = (meta.get('compiler') or text('rustc.txt')).strip()
    architecture = re.search(r'^Architecture:\s*(\S+)', lscpu, re.M)
    if not architecture or not re.match(r'rustc \d', compiler):
        raise ValueError(f'{metadata}: no record of the CPU or compiler, so its platform is unknown')
    return cpu_model(lscpu), architecture.group(1), compiler.splitlines()[0]

EVIDENCE = ['metadata.json', '*/metadata.json', '*/cpu.txt', '*/rustc.txt']  # what describe() reads

def describe(files, label):
    """What the index says about a run, from what every suite recorded; files maps names to bytes."""
    platforms, systems = {}, {}
    for name in sorted(n for n in files if n.count('/') < 2 and n.endswith('metadata.json')):
        platforms.setdefault(platform_of(files, name), []).append(name)
        system = json.loads(files[name]).get('platform')
        if system: systems.setdefault(system, []).append(name)
    for found in (platforms, systems):
        if len(found) != 1: raise ValueError(f'One package covers one platform, but the suites recorded {found}')
    (cpu, architecture, rustc), = platforms
    main = json.loads(files['metadata.json'])
    libraries = dict(main['dependencies'])
    version = re.search(r'v\d[\w.+-]*', main.get('histogram_source_status', ''))
    if version: libraries['histogram'] = f"{version.group()} ({libraries['histogram']})"
    histogram = version.group() if version else libraries['histogram'][:12]
    date, system = main['started_utc'][:10], main['platform']
    short_cpu = slug(re.sub(r'\((?:R|TM)\)|\bCPU\b|@.*', ' ', cpu))
    parts = ['rust', date, architecture, slug(system.split('-')[0]), short_cpu, 'rustc-'+rustc.split()[1], 'histogram-'+histogram, slug(label or '')]
    name = '-'.join(p for p in parts if p)
    if not packages.DATE.fullmatch(date) or not packages.NAME.fullmatch(name):
        raise ValueError(f'The run recorded a date, version or architecture that cannot be in a file name: {name!r}')
    return {'name': name, 'release': packages.release_of(date), 'date': date,
            'platform': {'cpu': cpu, 'architecture': architecture}, 'os': system, 'compiler': rustc, 'libraries': libraries}

def add_report(published, name):
    """Add TABLES.md. The run's own summaries must already be what its raw data gives."""
    with tempfile.TemporaryDirectory(prefix='histobench-package-') as temporary:
        staged = Path(temporary)/name
        for file, data in published.items():
            path = staged/file
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
        subprocess.run([sys.executable, REPORT, staged], check=True, stdout=sys.stderr)
        built = {str(f.relative_to(staged)): f.read_bytes() for f in staged.rglob('*') if f.is_file()}
    stale = sorted(n for n, d in built.items() if published.get(n) != d and n != 'TABLES.md')
    if stale: raise ValueError(f'Run report/build.py on the run first, then package it again; its summaries are missing or stale: {stale}')
    return {'TABLES.md': built['TABLES.md']}

def package(args):
    includes = dict(i.split('=', 1) for i in args.include)
    for name in includes: packages.check_member(name)
    files, withheld = collect(args.run, dict(r.split('=', 1) for r in args.rename))  # refuses links, so nothing in the run is read before this
    metadata = json.loads(files['metadata.json'][1]) if 'metadata.json' in files else {}
    if metadata.get('status') != 'complete': raise ValueError('Incomplete run')
    about = describe({n: d for n, (_, d) in files.items()}, args.label)
    out = args.out/f"histobench-{about['name']}.tar.gz"
    packages.refuse_repository_path(out)
    if os.path.lexists(out): raise ValueError(f'{out} already exists')
    published, changes = scrub(files)
    changed = {c['file'] for c in changes}
    generated = {} if args.no_report else add_report(published, about['name'])
    generated['SCRUB.json'] = (json.dumps({
        'placeholder': '<HOME> stands for the home directory of the account that ran the study.',
        'changed': changes,
        'unchanged': {n: {'original_name': files[n][0], 'sha256': digest(files[n][1])} for n in sorted(files) if n not in changed},
        'withheld': withheld,
    }, indent=2)+'\n').encode()
    commit, changed_harness = harness(args.allow_uncommitted)
    about['harness_commit'] = commit
    generated['PACKAGE.json'] = (json.dumps({**about, 'harness_repository': 'https://github.com/iopsystems/histobench', 'harness_has_uncommitted_changes': changed_harness}, indent=2)+'\n').encode()
    clash = sorted((set(generated) | {'SHA256SUMS'}) & (set(published) | set(includes)) | set(published) & set(includes))
    if clash: raise ValueError(f'The package would have two files with these names: {clash}')
    bundle = published | generated | {n: Path(f).read_bytes() for n, f in includes.items()}
    bundle['SHA256SUMS'] = ''.join(f'{digest(d)}  {n}\n' for n, d in sorted(bundle.items())).encode()
    write_package(out, about['name'], bundle)
    size = out.stat().st_size
    if size > packages.LARGEST:
        out.unlink()
        raise ValueError(f'The package has {size} bytes. A release file must be under 2 GiB')
    data = out.read_bytes()
    if about['name'] in [r['name'] for r in packages.read_index()['runs']]:
        print('This name is already in the index. If this is another run, use --label', file=sys.stderr)
    print(f'{out}: {len(bundle)} files, {sum(map(len, bundle.values()))} bytes unpacked, {len(changes)} scrubbed', file=sys.stderr)
    return {**about, 'file': out.name, 'bytes': len(data), 'sha256': digest(data)}

def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument('run', type=Path)
    p.add_argument('--label', help='extra words for the name')
    p.add_argument('--out', type=Path, default=packages.ROOT/'packages')
    p.add_argument('--rename', action='append', default=[], metavar='OLD=NEW', help='suite directory renamed since the run')
    p.add_argument('--include', action='append', default=[], metavar='NAME=FILE', help='extra file, such as an upstream archive')
    p.add_argument('--no-report', action='store_true', help='leave out TABLES.md')
    p.add_argument('--allow-uncommitted', action='store_true', help='for trying the tool; the package says so')
    args = p.parse_args()
    try: print(json.dumps(package(args), indent=2))
    except ValueError as error: sys.exit(f'Refused: {error}')

if __name__ == '__main__':
    main()
