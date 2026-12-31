#!/usr/bin/env python3
"""Fail if benchmark results are committed. They belong in a published package.

  python3 tools/check_no_results.py                 files tracked now, including staged ones
  python3 tools/check_no_results.py --since COMMIT  also every commit after COMMIT, because a
                                                    file that is added and then deleted stays
                                                    in the repository's history

A file counts as a result by its directory, its name, its type, or its size.
"""
import argparse
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
DIRECTORIES = {'results', 'packages', 'raw', 'source-at-run', 'criterion', 'figures'}
# Written by the runners, the report tools, Criterion or tools/publish_results.py.
NAMES = {'metadata.json', 'TABLES.md', 'SHA256SUMS', 'MANIFEST.sha256', 'SCRUB.json', 'PACKAGE.json', 'PROVENANCE.md', 'report.html',
         'estimates.json', 'sample.json', 'tukey.json', 'benchmark.json'}
TYPES = re.compile(r'\.(csv|tsv|jsonl|ndjson|parquet|arrow|feather|npy|npz|db|sqlite3?|log|svg|tar|tgz|t?gz|xz|zst|bz2|zip|7z)$', re.I)
LARGEST = 128*1024  # nearly three times the largest source file; a result in an unknown format is caught here

def reason(path, size):
    *folders, name = path.split('/')
    if DIRECTORIES & set(folders): return 'in a directory for results'
    if name in NAMES: return 'a file that runs and packages contain'
    if TYPES.search(name): return 'a data, log, figure or archive file'
    if size > LARGEST and path != 'published-runs.json': return f'{size} bytes, more than {LARGEST}'
    return None

def git(root, *args): return subprocess.run(['git', *args], cwd=root, check=True, capture_output=True, text=True).stdout

def files(root, tree):
    for line in git(root, 'ls-tree', '-r', '-l', '-z', tree).split('\0'):
        if line:
            details, path = line.split('\t', 1)
            size = details.split()[3]
            yield path, 0 if size == '-' else int(size)

def check(root=ROOT, since=None):
    trees = [('tracked now', git(root, 'write-tree').strip())]  # the index, as it would be committed
    if since: trees += [(commit[:12], commit) for commit in git(root, 'rev-list', f'{since}..HEAD').split()]
    found = {}
    for label, tree in trees:
        for path, size in files(root, tree):
            why = reason(path, size)
            if why: found.setdefault((path, why), label)
    return len(trees)-1, found

def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument('--since', metavar='COMMIT')
    args = p.parse_args()
    try: commits, found = check(since=args.since)
    except subprocess.CalledProcessError as error: sys.exit(f'git failed: {error.stderr.strip()}')
    for (path, why), label in found.items(): print(f'{path} ({label}): {why}')
    print(f'Tracked files and {commits} commits checked, {len(found)} result files')
    if found: sys.exit('Results are never committed. Package them with tools/publish_results.py; see docs/reporting.md')

if __name__ == '__main__':
    main()
