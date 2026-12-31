"""Statistics, CSV access and a small document model shared by every suite's report."""
import csv
import html
import io
import json

import numpy as np

def read(path):
    with path.open(newline='') as file:
        return list(csv.DictReader(file))

def metadata(directory):
    result = json.loads((directory/'metadata.json').read_text())
    if result['status'] != 'complete':
        raise ValueError(f'Incomplete run: {directory}')
    return result

def made_with(root):
    """For error messages: which harness to use when a package is older than this one."""
    path = root/'PACKAGE.json'
    if not path.exists(): return ''
    return f"\nThis package was made with histobench commit {json.loads(path.read_text())['harness_commit']}; check that commit out to use its own harness"

def interval(values):
    """Median and bootstrap 95% interval of block estimates; the seed is fixed."""
    a = np.asarray(values, dtype=float)
    if not len(a) or not np.isfinite(a).all():
        raise ValueError("Missing or nonfinite observations")
    rng = np.random.default_rng(42)
    medians = np.median(rng.choice(a, size=(4000, len(a)), replace=True), axis=1)
    lo, hi = np.quantile(medians, [0.025, 0.975])
    return float(np.median(a)), float(lo), float(hi)

def grouped(rows, keys, metric):
    groups = {}
    for row in rows:
        groups.setdefault(tuple(row[k] for k in keys), []).append(float(row[metric]))
    return {key: interval(values) for key, values in groups.items()}

def select(rows, **where):
    return [r for r in rows if all(r[k] == str(v) for k, v in where.items())]

def one(rows, **where):
    found = select(rows, **where)
    if len(found) != 1:
        raise ValueError(f'Expected one row for {where}, got {len(found)}')
    return found[0]

def csv_text(header, rows):
    out = io.StringIO(newline='')
    writer = csv.writer(out)
    writer.writerow(header)
    writer.writerows(rows)
    return out.getvalue()

class Document:
    """Headings, tables, figure slots and measurement notes, in reading order."""
    def __init__(self):
        self.parts = []
    def heading(self, text, level=2, anchor=None):
        self.parts.append(('heading', text, level, anchor or text.split()[0].lower()))
    def note(self, text):
        self.parts.append(('note', text))
    def table(self, headers, rows):
        self.parts.append(('table', headers, [list(map(str, r)) for r in rows]))
    def figure(self, name, caption):
        self.parts.append(('figure', name, caption))

    def markdown(self):
        out = []
        for kind, *part in self.parts:
            if kind == 'heading': out.append('#'*part[1]+' '+part[0])
            elif kind == 'note': out.append(part[0])
            elif kind == 'table':
                headers, rows = part
                out.append('\n'.join('| '+' | '.join(r)+' |' for r in [headers, ['---']*len(headers), *rows]))
        return '\n\n'.join(out)+'\n'

    def html(self, root):
        """Page body with rendered figures inlined; figures must exist."""
        out = []
        for kind, *part in self.parts:
            if kind == 'heading': out.append(f'<h{part[1]} id="{part[2]}">{html.escape(part[0])}</h{part[1]}>')
            elif kind == 'note': out.append('<p>'+html.escape(part[0])+'</p>')
            elif kind == 'table':
                row = lambda cells, tag: '<tr>'+''.join(f'<{tag}>{html.escape(c)}</{tag}>' for c in cells)+'</tr>'
                out.append('<div class="table"><table><thead>'+row(part[0], 'th')+'</thead><tbody>'+''.join(row(r, 'td') for r in part[1])+'</tbody></table></div>')
            else:
                name, caption = part
                suite, _, stem = name.rpartition('/')
                svg = (root/suite/'figures'/f'{stem}.svg').read_text()
                out.append(f'<figure data-chart="{name}">{svg}<figcaption>{html.escape(caption)}</figcaption></figure>')
        return ''.join(out)
