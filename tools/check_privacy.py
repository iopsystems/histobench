#!/usr/bin/env python3
"""Fail if a file that is, or could be, published reveals who or where it came from.

  python3 tools/check_privacy.py                 every tracked or unignored file
  python3 tools/check_privacy.py FILE|DIR ...    these paths, for example a package

Files are read as bytes, so binaries count too. Archives are opened, including
nested ones, along with the owner names that tar records. Findings are:

  home path     a home directory of any user
  email         any address outside ALLOWED_EMAILS
  this machine  the host or account name of the machine running the check. They are
                read at run time, so this file never has to state them. Skipped in CI,
                where the host is disposable and its account has a common name.
  local term    a line of .privacy-terms, an ignored file for words that must not be
                published and must not be listed here either
  archive owner an account name in a tar header
"""
import getpass
import hashlib
import io
import os
from pathlib import Path
import re
import socket
import subprocess
import sys
import tarfile
import zipfile
import zlib

ROOT = Path(__file__).resolve().parents[1]
# The last form is a home path flattened into one directory name, /-home-<NAME>-project/.
HOME = re.compile(rb'(?:/(?:home|Users)/|[A-Za-z]:\\+Users\\+|/-(?:home|Users)-)[A-Za-z0-9._-]+')
EMAIL = re.compile(rb'[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}')
ALLOWED_EMAILS = {b'git@github.com'}
# Upstream archives we redistribute unchanged. Their authors' addresses are part of
# the license attribution; everything else is still checked.
UPSTREAM = {'7129dcf6af9eede2aab565e37bf7e9665a3ad18b12c25adefbed706ca2f405f1': 'HDR packed candidate'}
MAX_DEPTH = 12

def local_terms():
    terms = []
    if not os.environ.get('CI'):
        names = {socket.gethostname().split('.')[0], getpass.getuser()} - {'', 'root', 'localhost', 'user', 'runner'}
        terms += [('this machine', n) for n in names]
    extra = ROOT/'.privacy-terms'
    if extra.exists():
        terms += [('local term', t.strip()) for t in extra.read_text().splitlines() if t.strip()]
    return [(kind, re.compile(rb'(?<![A-Za-z0-9])'+re.escape(t.encode())+rb'(?![A-Za-z0-9])')) for kind, t in terms]

def gunzip(data):
    """Return the headers, which can hold a file name and a comment, and the decompressed content."""
    headers, content = [], []
    while data:
        end, flags = 10, data[3]
        if flags & 4: end += 2+int.from_bytes(data[10:12], 'little')
        for flag in (8, 16):
            if flags & flag: end = data.index(b'\0', end)+1
        headers.append(data[:end])
        stream = zlib.decompressobj(31)
        content.append(stream.decompress(data))
        if not stream.eof: raise ValueError('Truncated gzip data')
        data = stream.unused_data.lstrip(b'\0')
    return b'\n'.join(headers), b''.join(content)

def scan(name, data, terms, depth=0, upstream=False):
    """Yield (location, kind, occurrences). Matched text is never printed."""
    zipped = data[:2] == b'\x1f\x8b'
    # Compressed bytes are noise that can look like an address by chance, so only the headers count.
    visible, content = gunzip(data) if zipped else (data, None)
    where = name.encode()+b'\n'+visible
    counts = {'home path': len(HOME.findall(where))}
    if not upstream:
        counts['email'] = sum(m not in ALLOWED_EMAILS for m in EMAIL.findall(where))
    for kind, pattern in terms:
        counts[kind] = counts.get(kind, 0)+len(pattern.findall(where))
    yield from ((name, kind, n) for kind, n in counts.items() if n)
    if depth >= MAX_DEPTH:
        raise ValueError(f'Archive nested too deeply to check: {name}')
    if zipped:
        upstream = upstream or hashlib.sha256(data).hexdigest() in UPSTREAM
        yield from scan(name+'!gunzip', content, terms, depth+1, upstream)
    elif data[:4] == b'PK\x03\x04':
        with zipfile.ZipFile(io.BytesIO(data)) as archive:
            for member in archive.infolist():
                if not member.is_dir():
                    yield from scan(f'{name}!{member.filename}', archive.read(member), terms, depth+1, upstream)
    elif data[257:262] == b'ustar':
        with tarfile.open(fileobj=io.BytesIO(data)) as archive:
            owners = {o for m in archive.getmembers() for o in (m.uname, m.gname)} - {'', 'root'}
            if owners:
                yield name, 'archive owner', len(owners)
            for member in archive.getmembers():
                if member.isfile():
                    yield from scan(f'{name}!{member.name}', archive.extractfile(member).read(), terms, depth+1, upstream)
                elif member.linkname:
                    yield from scan(f'{name}!{member.name}', member.linkname.encode(), terms, depth+1, upstream)
    elif data[:6] in (b'\xfd7zXZ\x00', b'7z\xbc\xaf\x27\x1c') or data[:4] == b'\x28\xb5\x2f\xfd' or data[:3] == b'BZh':
        raise ValueError(f'Cannot look inside this archive format; repack it: {name}')

def repository_files():
    listed = subprocess.check_output(['git', 'ls-files', '-z', '--cached', '--others', '--exclude-standard'], cwd=ROOT)
    return [ROOT/n for n in sorted(set(listed.decode().split('\0'))) if n and ((ROOT/n).is_symlink() or (ROOT/n).is_file())]

def check(paths, terms=None):
    terms = local_terms() if terms is None else terms
    files = [f for p in paths for f in (sorted(q for q in p.rglob('*') if q.is_symlink() or q.is_file()) if p.is_dir() and not p.is_symlink() else [p])]
    findings = []
    for path in files:
        name = str(path.relative_to(ROOT)) if path.is_relative_to(ROOT) else path.name
        # Git publishes a link as the text of its target, so that is what gets checked.
        findings += scan(name, os.readlink(path).encode() if path.is_symlink() else path.read_bytes(), terms)
    return len(files), findings

def main():
    # Keep a link as a link, to check its text; also check what it leads to, if anything.
    paths = [Path(os.path.abspath(a)) for a in sys.argv[1:]] or repository_files()
    missing = [p for p in paths if not os.path.lexists(p)]
    if missing or not paths:
        raise SystemExit(f'Nothing to check at: {", ".join(p.name for p in missing) or "this repository"}')
    if sys.argv[1:]: paths += [p.resolve() for p in paths if p.is_symlink() and p.exists()]
    count, findings = check(paths)
    for name, kind, n in findings:
        print(f'{name}: {kind} ({n})')
    print(f'{count} files checked, {len(findings)} findings')
    return bool(findings)

if __name__ == '__main__':
    sys.exit(main())
