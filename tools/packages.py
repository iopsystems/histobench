"""What the publishing and fetching tools share: the index of runs, and where local files may go."""
import json
from pathlib import Path
import re
import subprocess

ROOT = Path(__file__).resolve().parents[1]
INDEX = ROOT/'published-runs.json'
NAME = re.compile(r'[A-Za-z0-9][A-Za-z0-9._-]*')
HEX = {n: re.compile(f'[0-9a-f]{{{n}}}') for n in (40, 64)}
DATE = re.compile(r'\d{4}-\d{2}-\d{2}')
FIELDS = {'name': str, 'release': str, 'date': str, 'platform': dict, 'os': str, 'compiler': str, 'libraries': dict,
          'harness_commit': str, 'file': str, 'bytes': int, 'sha256': str}
LARGEST = 2*1024**3-1  # GitHub: each file in a release must be under 2 GiB

def release_of(date): return f'run-{date}'

def address(index, run): return f"{index['base_url'].rstrip('/')}/{run['release']}/{run['file']}"

def read_index(path=INDEX):
    index = json.loads(path.read_text())
    if not str(index.get('base_url')).startswith('https://'): raise ValueError(f'{path.name}: base_url must start with https://')
    for run in index['runs']:
        where = f"{path.name}: run {run.get('name')}"
        if set(run) != set(FIELDS) or any(type(run[k]) is not t for k, t in FIELDS.items()):
            raise ValueError(f"{where} needs exactly these fields: {', '.join(FIELDS)}")
        if set(run['platform']) != {'cpu', 'architecture'} or not run['libraries']: raise ValueError(f'{where} needs a CPU, an architecture and libraries')
        for field, pattern in [('name', NAME), ('file', NAME), ('sha256', HEX[64]), ('harness_commit', HEX[40]), ('date', DATE)]:
            if not pattern.fullmatch(run[field]): raise ValueError(f'{where} has a malformed {field}')
        if run['release'] != release_of(run['date']): raise ValueError(f"{where} belongs in release {release_of(run['date'])}")
        if not 0 < run['bytes'] <= LARGEST: raise ValueError(f'{where} is not under 2 GiB')
    for field in ['name', 'file']:
        values = [r[field] for r in index['runs']]
        if len(set(values)) != len(values): raise ValueError(f'{path.name} gives two runs the same {field}')
    return index

def check_member(name):
    """A file name inside a package: relative, and unable to leave the directory it is written to."""
    if not name.isprintable() or '\\' in name or any(part in ('', '.', '..') for part in name.split('/')):
        raise ValueError(f'Not a safe file name inside a package: {name!r}')

def refuse_repository_path(path, root=ROOT):
    """Results may be written outside the repository, or where git ignores them."""
    path = Path(path).resolve()
    if not path.is_relative_to(root): return
    if path == root or subprocess.run(['git', 'check-ignore', '-q', str(path)], cwd=root).returncode != 0:
        raise ValueError(f'{path.relative_to(root)} is in the repository, and results are never committed. '
                         'Use results/, packages/ or a directory outside it')
