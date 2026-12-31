#!/usr/bin/env python3
"""Build a self-contained page with every table and chart of a result directory.

  python3 report/page.py RESULTS --out DIR

Needs Node, and the chart libraries from `python3 bootstrap.py --charts`. RESULTS is
only read. The page is a view of the data; it makes no claims about the results.
"""
import argparse
import csv
import html
import json
from pathlib import Path
import re
import subprocess
import sys

HERE = Path(__file__).resolve().parent
LIBRARIES = HERE.parent/'vendor/charts'
sys.path.insert(0, str(HERE))
import tables
from common import metadata

INPUTS = {
    'operations': 'summary.csv', 'architecture': 'architecture-summary.csv', 'memory': 'memory.csv',
    'queryMemory': 'query-memory.csv', 'retention': 'retention/census.csv', 'retentionTiming': 'retention/timing-summary.csv',
    'analytics': 'analytics/timing-summary.csv', 'analyticsMemory': 'analytics/census.csv', 'accuracy': 'accuracy.csv',
}
# Static figure -> interactive chart groups that replace it when JavaScript runs.
INTERACTIVE = {
    '01-recording': ['recording'], '07-cardinality': ['banks', 'recorder-memory'], '10-write-architecture': ['writers'],
    '02-analytics-queries': ['native-report'], '03-conversion': ['snapshot-build'], '12-query-hot': ['query-apis'],
    '13-query-rotation': [], '14-query-allocations': ['query-allocation'], 'retention/01-retained-memory': ['retention'],
    'analytics/01-merge-time': ['merge'], 'analytics/02-merge-memory': ['merge-memory'],
    'analytics/03-transform-and-read': [], 'analytics/04-downsample': ['downsample'], '11-read-architecture': ['readers'],
}

def build(results, out):
    meta = metadata(results)
    commits = {meta['dependencies']['histogram'], metadata(results/'merge')['histogram_commit'], metadata(results/'reporting-apis')['commit'],
               metadata(results/'owned-merge')['comparison_library_pin'],
               *[metadata(results/d)['source']['commit'] for d in ['retention', 'analytics']]}
    if len(commits) != 1:
        raise ValueError(f'Suites measured different library revisions: {commits}')
    if not LIBRARIES.is_dir():
        raise SystemExit('Chart libraries are missing; run: python3 bootstrap.py --charts')
    subprocess.run(['node', HERE/'plots/render.mjs', results, '--out', out], check=True)
    data = {'metadata': {k: meta[k] for k in ['cpu', 'platform', 'dependencies', 'histogram_source_status', 'started_utc']}}
    for key, name in INPUTS.items():
        with (results/name).open(newline='') as file:
            data[key] = list(csv.DictReader(file))
    captions = json.loads((HERE/'interactive_captions.json').read_text())
    found = set()
    def replace_figure(match):
        key = match.group(1)
        if key not in INTERACTIVE:
            return match.group(0)
        found.add(key)
        slots = ''.join(f'<section id="{name}" class="chart-group"></section>' for name in INTERACTIVE[key])
        caption = html.escape(captions[key]) if key in captions else re.search(r'<figcaption>(.*?)</figcaption>', match.group(0), re.S).group(1)
        context = f'<div class="figure-context">{caption}</div>' if caption else ''
        return slots+context+'<noscript>'+match.group(0)+'</noscript>'
    body = re.sub(r'<figure data-chart="([^"]+)">.*?</figure>', replace_figure, tables.build(results).html(out), flags=re.S)
    if found != set(INTERACTIVE):
        raise ValueError(f'Missing figures: {set(INTERACTIVE)-found}')
    script = lambda path: path.read_text().replace('</script', '<\\/script')
    parts = {
        'STYLE': (HERE/'charts/style.css').read_text(), 'BODY': body,
        'DATA': json.dumps(data, separators=(',', ':')).replace('<', '\\u003c'),
        'D3': script(LIBRARIES/'d3-7.9.0.min.js'), 'PLOT': script(LIBRARIES/'plot-0.6.17.min.js'), 'APP': script(HERE/'charts/app.js'),
    }
    page = re.sub(r'\{\{([A-Z0-9]+)\}\}', lambda m: parts[m.group(1)], (HERE/'charts/template.html').read_text())
    (out/'report.html').write_text(page)
    print(f'Built {out/"report.html"}')

def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument('results', type=Path)
    p.add_argument('--out', type=Path, required=True)
    args = p.parse_args()
    results, out = args.results.resolve(), args.out.resolve()
    if out == results: p.error('--out must not be the results directory')
    out.mkdir(parents=True, exist_ok=True)
    build(results, out)

if __name__ == '__main__':
    main()
