#!/usr/bin/env python3
"""Derive a result directory's summaries and tables from its raw data.

  python3 report/build.py RESULTS           write summary CSVs and TABLES.md
  python3 report/build.py RESULTS --check   compare them with the files present; write nothing

A published package stays reproducible with the harness commit its PACKAGE.json names,
even after this code changes.
"""
import argparse
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import tables
from origin import made_with
from suites import SUITES

def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument('results', type=Path)
    p.add_argument('--check', action='store_true')
    args = p.parse_args()
    root, different, count = args.results.resolve(), [], 0
    def emit(name, text):
        nonlocal count
        count += 1
        path = root/name
        if not args.check: path.write_bytes(text.encode())
        elif not path.is_file() or path.read_bytes() != text.encode(): different.append(name)
    for suite, derive in SUITES.items():
        for name, text in derive(root/suite).items():
            emit(f'{suite}/{name}' if suite else name, text)
    if different:
        raise SystemExit('Not what the raw data gives: '+', '.join(different)+made_with(root))
    emit('TABLES.md', tables.build(root).markdown())
    if different:
        raise SystemExit('TABLES.md is not what this version of the report code gives'+made_with(root))
    print(f'{"Reproduced" if args.check else "Wrote"} {count} files from raw data in {root.name}')

if __name__ == '__main__':
    main()
