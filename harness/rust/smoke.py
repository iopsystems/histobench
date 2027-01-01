#!/usr/bin/env python3
"""Start and finish every suite with tiny settings, then package the run, to show that the harness works.

  .venv/bin/python smoke.py         every suite, then every step from raw data to a checked package,
                                    and the report page if the chart libraries are there
  python3 smoke.py SUITE ...        only these: primary retention analytics merge owned-merge reporting-apis

This is not a measurement. Output goes to a temporary directory that is deleted.
Run bootstrap.py and `cargo fetch --locked` (see README.md) first.
"""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parent
TOOLS = ROOT.parents[1]/'tools'
SUITES = {
    'primary': ['run.py', '--rounds', '1', '--ms', '0.05', '--architecture', '--architecture-ms', '2'],
    'retention': ['retention/run.py', '--rounds', '1', '--rss-rounds', '1', '--bank', '4'],
    'analytics': ['analytics/run.py', '--rounds', '1'],
    'merge': ['merge/run.py', '--rounds', '1', '--ms', '0.05'],
    'owned-merge': ['owned-merge/run.py', '--quick', '--offline'],
    'reporting-apis': ['reporting-apis/run.py', '--fetch'],
}

def publish(run, work):
    """The documented path from a finished run to a verified package and its report page."""
    out, index = work/'out', work/'index.json'
    def step(*command):
        done = subprocess.run([sys.executable, *command], text=True, capture_output=True)
        if done.returncode: raise RuntimeError(f'{command[0].name}\n{(done.stdout+done.stderr)[-3000:]}')
        return done.stdout
    try:
        step(ROOT/'report/build.py', run)
        entry = json.loads(step(TOOLS/'publish_results.py', run, '--label', 'smoke', '--out', out, '--allow-uncommitted'))
        archive, unpacked = out/entry['file'], work/'fetched'/entry['name']
        index.write_text(json.dumps({'base_url': 'https://unused.invalid', 'runs': [entry]}))
        step(TOOLS/'fetch_results.py', entry['name'], '--index', index, '--from', archive, '--to', unpacked.parent)
        step(ROOT/'verify.py', unpacked, '--harness')
        step(ROOT/'report/build.py', unpacked, '--check')
        step(TOOLS/'check_privacy.py', unpacked, archive)
        print('package: finished')
        if (ROOT/'vendor/charts').is_dir():
            step(ROOT/'report/page.py', unpacked, '--out', work/'page')
            print('report page: finished')
        else: print('report page: skipped; run bootstrap.py --charts to include it')
    except RuntimeError as error:
        print(f'package: FAILED at {error}')
        return False
    return True

def main():
    names = sys.argv[1:] or list(SUITES)
    if set(names) - set(SUITES): raise SystemExit(__doc__)
    failed = []
    if not sys.argv[1:]: import numpy  # noqa: F401  report/build.py needs it; find out before the long part
    with tempfile.TemporaryDirectory(prefix='histobench-smoke-') as temporary:
        for name in names:
            run = Path(temporary)/'run'
            out, log, started = run if name == 'primary' else run/name, Path(temporary)/f'{name}.log', time.monotonic()
            with log.open('w') as file:
                code = subprocess.run([sys.executable, ROOT/SUITES[name][0], *SUITES[name][1:], '--output', out], stdout=file, stderr=subprocess.STDOUT).returncode
            # The runners write "complete" only after their own checks pass.
            meta = out/'metadata.json'
            ok = code == 0 and meta.exists() and json.loads(meta.read_text())['status'] == 'complete'
            print(f'{name}: {"finished" if ok else "FAILED"} in {time.monotonic()-started:.0f} s', flush=True)
            if not ok:
                failed.append(name)
                print('\n'.join(log.read_text(errors='replace').splitlines()[-25:]), flush=True)
        if not failed and not sys.argv[1:] and not publish(run, Path(temporary)): failed.append('package')
    sys.exit(f'Failed: {", ".join(failed)}' if failed else 0)

if __name__ == '__main__':
    main()
