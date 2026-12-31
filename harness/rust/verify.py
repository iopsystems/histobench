#!/usr/bin/env python3
"""Check an unpacked package of a published run.

  python3 verify.py PACKAGE                 against its own records: SHA256SUMS, SCRUB.json and
                                            every checksum the runners recorded. This never uses
                                            the harness's current pins, so it works for old packages
  python3 verify.py PACKAGE --harness       also against this harness: the pinned revisions and the
                                            upstream source in vendor/, the size of each matrix, the
                                            accuracy audits, and that rejected candidates were never timed
  python3 verify.py PACKAGE --provenance    also that its PROVENANCE.md lists exactly the harness
                                            files that differ from the measured ones

The last two hold for the harness commit named in PACKAGE.json, and may fail for a later
one. Summaries and tables are checked separately, by report/build.py --check.
"""
import argparse
import csv
import hashlib
import json
from pathlib import Path
import sys

import bootstrap

sys.path.insert(0, str(Path(__file__).resolve().parent/'report'))
sys.path.insert(0, str(Path(__file__).resolve().parents[2]/'tools'))
from origin import made_with
import publish_results

ROOT = Path(__file__).resolve().parent
SUITES = ['', 'retention', 'analytics', 'merge', 'owned-merge', 'reporting-apis']
# Where each recorded checksum map says its files are.
RECORDED = {
    '': {'files_sha256': 'source-at-run', 'vendor_sources_sha256': 'source-at-run'},
    'retention': {'files_sha256': 'source-at-run'}, 'analytics': {'files_sha256': 'source-at-run'},
    'merge': {'source_sha256': 'source-at-run', 'dependencies_sha256': 'dependency-snapshot', 'raw_sha256': ''},
    'owned-merge': {'files_sha256': '', 'source_sha256': 'source-at-run'},
    'reporting-apis': {'sha256': '', 'source_sha256': 'source-at-run'},
}
REJECTED = ('otel_adaptive', 'dds_collapsing')

def sha(path): return hashlib.sha256(path.read_bytes()).hexdigest()
def rows(path):
    with path.open(newline='') as file: return list(csv.DictReader(file))
def expect(condition, message):
    if not condition: raise SystemExit(f'FAILED: {message}')

def check_sums(root):
    listed = {}
    for line in (root/'SHA256SUMS').read_text().splitlines():
        digest, name = line.split('  ', 1)
        listed[name] = digest
    present = {str(p.relative_to(root)) for p in root.rglob('*') if p.is_file()} - {'SHA256SUMS'}
    expect(present == set(listed), f'SHA256SUMS does not list exactly the files in {root.name}: {sorted(present ^ set(listed))[:5]}')
    for name, digest in listed.items():
        expect(sha(root/name) == digest, f'checksum of {name}')
    return len(listed)

def check_scrub(root):
    record = json.loads((root/'SCRUB.json').read_text())
    for name, entry in record['unchanged'].items():
        expect(sha(root/name) == entry['sha256'], f'{name} differs from the original run')
    for entry in record['changed']:
        expect(not entry['file'].endswith('.csv') and '/raw/' not in entry['file'], f"measurements were scrubbed: {entry['file']}")
        expect(sha(root/entry['file']) == entry['published_sha256'], f"scrubbed file {entry['file']}")
    return len(record['unchanged']), len(record['changed'])

def upstream(name):
    """Map a file the run copied from a pinned upstream to bootstrap's copy of it."""
    for prefix, target in [('source-at-run/vendor/', 'vendor/'), ('dependency-snapshot/vendor/', 'vendor/'),
                           ('owned-merge/source-at-run/library/', 'vendor/iop-current/'), ('merge/dependency-snapshot/vendor/', 'vendor/'),
                           ('reporting-apis/source-at-run/', 'vendor/iop-current/')]:
        if name.startswith(prefix):
            if name == 'reporting-apis/source-at-run/Cargo.lock': return ROOT/'reporting-apis/Cargo.lock'
            return ROOT/target/name[len(prefix):]
    return None

def check_recorded(root, harness):
    """Every recorded checksum must match its file, or cover one that is known to be left out."""
    archive = 'reporting-apis/histogram-source.tar.gz'
    checked, left_upstream, left_out = 0, 0, 0
    for suite in SUITES:
        if not (root/suite/'metadata.json').exists(): continue  # a harness may gain suites later
        meta = json.loads((root/suite/'metadata.json').read_text())
        expect(meta['status'] == 'complete', f'{suite or "primary"} is not a complete run')
        for field, folder in RECORDED[suite].items():
            expect(meta.get(field), f'{suite or "primary"} metadata has no {field}')
            for name, digest in meta[field].items():
                full = '/'.join(filter(None, [suite, folder, name]))
                path = root/full
                if not path.exists():
                    fetched = ROOT/'vendor/iop-current.tar.gz' if full == archive else upstream(full)
                    if fetched and not harness: left_upstream += 1; continue
                    if fetched: path = fetched
                    elif full.startswith('owned-merge/bin/') or full.endswith(('.md', '.tar.gz')): left_out += 1; continue
                if not path.exists() and full.endswith('.tar.gz'): left_out += 1; continue
                expect(path.exists(), f'{full} has a recorded checksum but is missing')
                expect(sha(path) == digest, f'recorded checksum of {full}')
                checked += 1
    return checked, left_upstream, left_out

def changed_since(bundle):
    """Harness files that differ from the ones the run measured, and how many don't."""
    differing, same = set(), 0
    for measured, here in [('source-at-run', ''), ('retention/source-at-run', 'retention/'), ('analytics/source-at-run', 'analytics/'),
                           ('merge/source-at-run', 'merge/'), ('owned-merge/source-at-run/benchmark', 'owned-merge/')]:
        for path in (bundle/measured).rglob('*'):
            name = here+str(path.relative_to(bundle/measured))
            if path.is_file() and (ROOT/name).is_file():
                if sha(path) == sha(ROOT/name): same += 1
                else: differing.add(name)
    if sha(bundle/'reporting-apis/run.py') != sha(ROOT/'reporting-apis/run.py'): differing.add('reporting-apis/run.py')
    return differing, same

def check_study(root):
    primary, retention, analytics, merge, owned, reporting = (json.loads((root/s/'metadata.json').read_text()) for s in SUITES)
    pins = {primary['dependencies']['histogram'], retention['source']['commit'], analytics['source']['commit'],
            merge['histogram_commit'], owned['comparison_library_pin'], reporting['commit']}
    expect(len(pins) == 1 and owned['library_matches_pin'], f'the suites measured different library revisions: {sorted(pins)}')
    rounds = primary['effective']['rounds']
    counts = {'summary.csv': 1137, 'operations.csv': 1137*rounds, 'memory.csv': 1215, 'query-memory.csv': 60, 'architecture.csv': 282*rounds,
              'accuracy.csv': 180, 'accuracy-all.csv': 1392, 'retention/timing.csv': 84*retention['arguments']['rounds'], 'retention/census.csv': 56,
              'retention/rss.csv': 84*retention['arguments']['rss_rounds'], 'analytics/timing.csv': 210*analytics['arguments']['rounds'],
              'analytics/timing-summary.csv': 210, 'analytics/census.csv': 66, 'merge/summary.csv': 624, 'merge/timing.csv': 624*merge['arguments']['rounds'],
              'merge/census.csv': 48, 'owned-merge/timing.csv': 480*owned['blocks'], 'reporting-apis/summary.csv': 88}
    for name, count in counts.items():
        found = len(rows(root/name))
        expect(found == count, f'{name} has {found} rows, expected {count}')
    audit, every = rows(root/'accuracy.csv'), rows(root/'accuracy-all.csv')
    expect(all(r['within_native_bound'] == 'true' for r in every), 'accuracy-all.csv has a bound failure')
    failures = [r for r in audit if r['within_native_bound'] != 'true']
    expect(len(failures) == 15 and {r['implementation'] for r in failures} == {'dds_collapsing_2048'}, 'accuracy.csv bound failures')
    expect(not any(r['quantile_panicked'] == 'true' for r in audit), 'a quantile query panicked')
    for name, key in [('operations.csv', 'implementation'), ('memory.csv', 'implementation'), ('query-memory.csv', 'implementation'), ('architecture.csv', 'strategy')]:
        expect(not any(r[key].startswith(REJECTED) for r in rows(root/name)), f'{name} times a rejected candidate')

def check_description(root):
    """PACKAGE.json, and so the index, must say what every suite recorded."""
    files = {str(p.relative_to(root)): p.read_bytes() for pattern in publish_results.EVIDENCE for p in root.glob(pattern)}
    about = json.loads((root/'PACKAGE.json').read_text())
    try: recorded = publish_results.describe(files, None)
    except ValueError as error: expect(False, str(error))
    wrong = [k for k in recorded if k != 'name' and about[k] != recorded[k]]
    expect(not wrong, f'PACKAGE.json does not say what the suites recorded about: {wrong}')

def check_pins(root):
    expect((ROOT/'vendor/iop-current').is_dir(), 'run bootstrap.py first; upstream source is checked too')
    measured = json.loads((root/'metadata.json').read_text())['dependencies']
    for key, pin in [('histogram', bootstrap.IOP_REV), ('saluki_ddsketch', bootstrap.SALUKI_REV), ('openhistogram', bootstrap.OH_REV), ('opentelemetry_sdk', bootstrap.OTEL_VERSION)]:
        expect(measured[key] == pin, f'this run measured {key} {measured[key]}, but this harness pins {pin}')

def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument('package', type=Path)
    p.add_argument('--harness', action='store_true')
    p.add_argument('--provenance', action='store_true')
    args = p.parse_args()
    root = args.package.resolve()
    print(f'{check_sums(root)} files match SHA256SUMS')
    unchanged, scrubbed = check_scrub(root)
    print(f'{unchanged} files are unchanged from the original run; {scrubbed} had local paths removed')
    try:
        if args.harness: check_pins(root)
        checked, left_upstream, left_out = check_recorded(root, args.harness)
        print(f'{checked} checksums recorded by the runners match; {left_out} cover files that are left out')
        if left_upstream: print(f'{left_upstream} more cover upstream source, which --harness checks')
        if args.harness:
            check_description(root)
            check_study(root)
            print('Platform, pins, upstream source, matrix sizes, accuracy audits and candidate exclusions are what this harness expects')
        if args.provenance:
            differing, same = changed_since(root)
            listed = {line.split('`')[1] for line in (root/'PROVENANCE.md').read_text().splitlines() if line.startswith('| `')}
            expect(differing == listed, f'PROVENANCE.md is wrong about: {sorted(differing ^ listed)}')
            print(f'{same} harness files are the ones this run measured; PROVENANCE.md lists exactly the {len(differing)} that differ')
    except SystemExit as error:
        raise SystemExit(f'{error}{made_with(root) if args.harness or args.provenance else ""}')

if __name__ == '__main__':
    main()
