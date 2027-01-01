#!/usr/bin/env python3
"""Download a published run, check it against the index, and unpack it.

  python3 tools/fetch_results.py --list
  python3 tools/fetch_results.py NAME [--to DIR] [--from FILE]

The size and SHA-256 come from published-runs.json, never from the download. The address
is base_url/release/file, all from there. --from uses a package you already have. DIR is
results/ by default, which git ignores.
"""
import argparse
import hashlib
import io
import os
from pathlib import Path
import sys
import tarfile
import tempfile
import urllib.request

import packages

class HttpsOnly(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, request, response, code, message, headers, address):
        if not address.startswith('https://'): raise ValueError('The server redirects to an address that is not HTTPS')
        return super().redirect_request(request, response, code, message, headers, address)

def download(url, size):
    try:
        with urllib.request.build_opener(HttpsOnly).open(url, timeout=60) as response:
            return response.read(size+1)  # one more byte than expected shows that it is too long
    except OSError as error:
        raise ValueError(f'Could not download {url}: {error}') from error

def unpack(blob, run, destination):
    digest = hashlib.sha256(blob).hexdigest()
    if len(blob) != run['bytes'] or digest != run['sha256']:
        raise ValueError(f"{run['file']}: expected {run['bytes']} bytes with SHA-256 {run['sha256']}, got {len(blob)} with {digest}")
    target = destination/run['name']
    if os.path.lexists(target): raise ValueError(f'{target} already exists')
    destination.mkdir(parents=True, exist_ok=True)
    with tarfile.open(fileobj=io.BytesIO(blob), mode='r:gz') as archive, tempfile.TemporaryDirectory(prefix='.unpacking-', dir=destination) as partial:
        if any(not m.isfile() or m.name.split('/')[0] != run['name'] for m in archive.getmembers()):
            raise ValueError(f"{run['file']} must hold only plain files under {run['name']}/")
        archive.extractall(partial, filter='data')
        (Path(partial)/run['name']).rename(target)  # so an interrupted run leaves nothing half unpacked
    return target

def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument('name', nargs='?')
    p.add_argument('--list', action='store_true')
    p.add_argument('--to', type=Path, default=packages.ROOT/'results')
    p.add_argument('--from', dest='file', type=Path)
    p.add_argument('--index', type=Path, default=packages.INDEX, help='another index, for a run that is not listed yet')
    args = p.parse_args()
    try:
        index = packages.read_index(args.index)
        if args.list:
            for run in index['runs']: print(f"{run['name']}\n  {run['platform']['cpu']}, {run['os']}, {run['compiler']}\n  {run['bytes']} bytes, SHA-256 {run['sha256']}")
            return
        if not args.name: p.error('give the name of a run, or --list')
        run = next((r for r in index['runs'] if r['name'] == args.name), None)
        if run is None: raise ValueError(f'{args.name} is not in {args.index.name}; --list shows the runs that are')
        packages.refuse_repository_path(args.to/run['name'])
        blob = args.file.read_bytes() if args.file else download(packages.address(index, run), run['bytes'])
        print(unpack(blob, run, args.to))
    except ValueError as error:
        sys.exit(f'Refused: {error}')

if __name__ == '__main__':
    main()
