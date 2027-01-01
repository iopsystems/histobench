"""Packaging must scrub, keep recorded checksums true, never alter measurements, and stay out of git."""
import hashlib
import io
import json
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest import mock

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))
import check_privacy
import fetch_results
import packages
import publish_results

LOG = b'Compiling in /ho'+b'me/someone/study, /tmp/-ho'+b'me-someone-study/x\n'
sha = lambda data: hashlib.sha256(data).hexdigest()

def run_metadata(**changes):
    return {'status': 'complete', 'started_utc': '2027-01-31T10:00:00+00:00', 'histogram_source_status': 'release v1.2.3 (tag v1.2.3)',
            'dependencies': {'histogram': 'a'*40, 'hdr_release': '7.6.0'}, 'compiler': 'rustc 1.97.1 (8bab26f4f 2026-07-14)\nbinary: rustc',
            'platform': 'Linux-7.0-x86_64-with-glibc2.43', 'cpu': 'Architecture:  x86_64\nModel name:   Example(R) Core(TM) X1 CPU @ 2.00GHz'} | changes
NAME = 'rust-2027-01-31-x86_64-linux-example-core-x1-rustc-1.97.1-histogram-v1.2.3'

class Publish(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(); self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name).resolve(); self.run_dir = self.root/'run'
        (self.run_dir/'merge/bin').mkdir(parents=True)
        self.write('metadata.json', json.dumps(run_metadata(files_sha256={'build.log': sha(LOG)})).encode())
        self.write('build.log', LOG); self.write('timing.csv', b'a,b\n1,2\n')
        self.write('merge/bin/program', b'\x7fELF'+LOG); self.write('REPORT.md', b'prose')

    def write(self, name, data): (self.run_dir/name).write_bytes(data)

    def publish(self, folder, *extra, out=None):
        # This minimal run has no suites to report on; harness/rust/smoke.py packages a real one.
        return subprocess.run([sys.executable, TOOLS/'publish_results.py', self.run_dir, '--out', out or self.root/folder,
                               '--no-report', '--allow-uncommitted', *extra], capture_output=True, text=True)

    def test_scrub_checksums_and_reproducible_package(self):
        entries = []
        for name in ['one', 'two']:
            result = self.publish(name); self.assertEqual(result.returncode, 0, result.stderr); entries.append(json.loads(result.stdout))
        self.assertEqual(entries[0], entries[1])
        entry, archive = entries[0], self.root/f'one/histobench-{NAME}.tar.gz'
        head = subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=TOOLS, text=True).strip()
        self.assertEqual(entry, {'name': NAME, 'release': 'run-2027-01-31', 'date': '2027-01-31', 'harness_commit': head,
                                 'platform': {'cpu': 'Example(R) Core(TM) X1 CPU @ 2.00GHz', 'architecture': 'x86_64'}, 'os': 'Linux-7.0-x86_64-with-glibc2.43',
                                 'compiler': 'rustc 1.97.1 (8bab26f4f 2026-07-14)', 'libraries': {'histogram': f"v1.2.3 ({'a'*40})", 'hdr_release': '7.6.0'}, 'file': archive.name,
                                 'bytes': archive.stat().st_size, 'sha256': sha(archive.read_bytes())})
        self.assertEqual([p.name for p in (self.root/'one').iterdir()], [archive.name])
        unpacked = fetch_results.unpack(archive.read_bytes(), entry, self.root/'out')
        self.assertEqual({str(p.relative_to(unpacked)) for p in unpacked.rglob('*') if p.is_file()},
                         {'metadata.json', 'timing.csv', 'build.log', 'SCRUB.json', 'PACKAGE.json', 'SHA256SUMS'})
        clean = (unpacked/'build.log').read_bytes()
        self.assertEqual(clean, b'Compiling in <HOME>/study, /tmp/<HOME>-study/x\n')
        self.assertEqual(json.loads((unpacked/'metadata.json').read_text())['files_sha256']['build.log'], sha(clean))
        self.assertEqual(json.loads((unpacked/'PACKAGE.json').read_text())['harness_commit'], head)
        self.assertEqual(check_privacy.check([self.root/'one', unpacked], terms=[])[1], [])

    def test_packages_are_never_written_to_a_tracked_path(self):
        for out in [packages.ROOT, packages.ROOT/'docs', packages.ROOT/'published']:
            result = self.publish('', out=out)
            self.assertIn('results are never committed', result.stderr); self.assertFalse(list(out.glob('histobench-*')))
        for allowed in ['packages/x.tar.gz', 'results/x', 'harness/rust/owned-merge/results/x']: packages.refuse_repository_path(packages.ROOT/allowed)

    def test_an_existing_package_is_not_replaced(self):
        self.assertEqual(self.publish('one').returncode, 0)
        self.assertIn('already exists', self.publish('one').stderr)

    def test_names_differ_by_date_platform_compiler_library_and_label(self):
        def name(label=None, **changes): return publish_results.describe({'metadata.json': json.dumps(run_metadata(**changes)).encode()}, label)['name']
        names = [name(), name('second run'), name(started_utc='2027-02-28T00:00:00+00:00'), name(compiler='rustc 1.98.0 (x)'),
                 name(histogram_source_status='release v1.3.0 (tag v1.3.0)'), name(cpu='Architecture: x86_64\nModel name: Other X2'),
                 name(cpu='Architecture: aarch64\nModel name: Big-1\nModel name: Little-1'), name(cpu='Architecture: aarch64\nVendor ID: ARM\nModel name: -')]
        self.assertEqual(len(set(names)), len(names)); self.assertEqual(names[1], NAME+'-second-run')
        for each in names: self.assertTrue(packages.NAME.fullmatch(each), each)

    def test_suites_from_different_platforms_are_refused(self):
        main = run_metadata(); cpu, rustc = main['cpu'], main['compiler']
        def describe(meta, **beside):
            files = {'metadata.json': main, 'other/metadata.json': meta}
            return publish_results.describe({n: json.dumps(m).encode() for n, m in files.items()} | {f'other/{n}.txt': t.encode() for n, t in beside.items()}, None)
        aarch64 = cpu.replace('x86_64', 'aarch64')
        for changes in [{'compiler': 'rustc 1.98.0 (x)'}, {'cpu': 'Architecture: x86_64\nModel name: Other'}, {'cpu': aarch64}, {'platform': 'Linux-8'}]:
            with self.assertRaisesRegex(ValueError, 'covers one platform'): describe(run_metadata(**changes))
        # reporting-apis keeps both facts beside its metadata, where cpu is the affinity.
        beside = {'status': 'complete', 'cpu': 0}
        self.assertEqual(describe(beside, cpu=cpu, rustc=rustc)['name'], NAME)
        for bad in [dict(cpu=cpu.replace('X1', 'X2'), rustc=rustc), dict(cpu=aarch64, rustc=rustc), dict(cpu=cpu, rustc='rustc 1.98.0 (x)')]:
            with self.assertRaisesRegex(ValueError, 'covers one platform'): describe(beside, **bad)
        for missing in [{}, dict(cpu=cpu), dict(rustc=rustc), dict(cpu='', rustc=rustc)]:
            with self.assertRaisesRegex(ValueError, 'its platform is unknown'): describe(beside, **missing)

    def test_nothing_is_written_outside_the_package(self):
        outside = self.root/'outside'; outside.mkdir(); (outside/'program.csv').write_bytes(b'untouched')
        (self.run_dir/'merge/program.csv').write_bytes(b'a\n1\n')
        before = sorted(p for p in self.root.rglob('*'))
        for extra in [['--rename', f'merge={bad}'] for bad in [outside, '../outside', '..', 'x/../../outside', '', '.', 'a\\b']]+\
                     [['--include', f'{bad}={outside}/program.csv'] for bad in [outside/'new', '../new', 'a//b', '']]:
            with mock.patch.object(sys, 'argv', ['x', str(self.run_dir), '--out', str(self.root/'one'), '--allow-uncommitted', *extra]), \
                 mock.patch.object(publish_results, 'add_report', side_effect=AssertionError('staged an unsafe name')):
                with self.assertRaisesRegex(SystemExit, 'Not a safe file name', msg=extra): publish_results.main()
        self.assertEqual((outside/'program.csv').read_bytes(), b'untouched'); self.assertEqual(sorted(self.root.rglob('*')), before)

    def test_recorded_text_cannot_steer_the_output_path(self):
        for bad in [{'started_utc': '../../x/yz'}, {'compiler': 'rustc 1/../../x (y)'}, {'cpu': 'Architecture: ../../x\nModel name: Y'},
                    {'histogram_source_status': '', 'dependencies': {'histogram': '../../../x'}}]:
            self.write('metadata.json', json.dumps(run_metadata(**bad)).encode())
            result = self.publish('one')
            self.assertIn('cannot be in a file name', result.stderr, bad); self.assertFalse((self.root/'one').exists())

    def test_name_clashes_are_refused(self):
        (self.run_dir/'other').mkdir(); (self.run_dir/'other/x.csv').write_bytes(b'1'); (self.run_dir/'merge/x.csv').write_bytes(b'2')
        self.assertIn('would both be', self.publish('one', '--rename', 'other=merge').stderr)
        for name in ['timing.csv', 'PACKAGE.json', 'SHA256SUMS']:
            self.assertIn('two files with these names', self.publish('one', '--include', f'{name}={self.run_dir}/timing.csv').stderr)

    def test_a_package_too_large_for_a_release_is_refused(self):
        with mock.patch.object(packages, 'LARGEST', 100), mock.patch.object(sys, 'argv', ['x', str(self.run_dir), '--out', str(self.root/'big'), '--no-report', '--allow-uncommitted']):
            with self.assertRaisesRegex(SystemExit, 'under 2 GiB'): publish_results.main()
        self.assertEqual(list((self.root/'big').iterdir()), [])

    def test_links_are_refused_before_their_target_is_read(self):
        outside = self.root/'outside.log'; outside.write_bytes(b'harmless sentinel')
        for target in [outside, self.root, self.root/'missing', self.run_dir/'build.log']:
            link = self.run_dir/'latest.log'; link.symlink_to(target)
            result = self.publish('one'); link.unlink()
            self.assertNotEqual(result.returncode, 0); self.assertIn('latest.log is a link', result.stderr)
            self.assertFalse((self.root/'one').exists())

    def test_linked_metadata_is_refused_before_it_is_parsed(self):
        outside = self.root/'outside'; outside.write_bytes(b'harmless sentinel, not JSON')
        (self.run_dir/'metadata.json').unlink(); (self.run_dir/'metadata.json').symlink_to(outside)
        self.assertIn('metadata.json is a link', self.publish('one').stderr)

    def test_incomplete_run_is_refused(self):
        for metadata in [b'{"status": "failed"}', None]:
            (self.run_dir/'metadata.json').unlink()
            if metadata: self.write('metadata.json', metadata)
            self.assertIn('Incomplete run', self.publish('one').stderr)
            self.write('metadata.json', b'{}')

    def test_measurements_are_never_edited(self):
        self.write('timing.csv', b'a,b\n'+LOG)
        result = self.publish('one')
        self.assertNotEqual(result.returncode, 0); self.assertIn('Measurement file contains', result.stderr)

def archive(members):
    out = io.BytesIO()
    with tarfile.open(fileobj=out, mode='w:gz') as tar:
        for name, link in members:
            info = tarfile.TarInfo(name)
            if link: info.type, info.linkname = tarfile.SYMTYPE, link
            tar.addfile(info, io.BytesIO(b''))
    return out.getvalue()

class Fetch(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory(); self.addCleanup(temporary.cleanup); self.root = Path(temporary.name).resolve()

    def entry(self, blob): return {'name': 'r', 'release': 'run-2027-01-31', 'date': '2027-01-31', 'platform': {'cpu': 'X', 'architecture': 'x'}, 'os': 'o', 'compiler': 'c',
                                  'libraries': {'l': '1'}, 'harness_commit': 'a'*40, 'file': 'r.tar.gz', 'bytes': len(blob), 'sha256': sha(blob)}

    def write_index(self, runs, base='https://x/y/'):
        path = self.root/'index.json'; path.write_text(json.dumps({'base_url': base, 'runs': runs})); return path

    def test_repository_index_is_valid(self): packages.read_index()

    def test_address_comes_from_one_setting(self):
        for base in ['https://x/y/', 'https://x/y']:
            index = packages.read_index(self.write_index([self.entry(b'x')], base))
            self.assertEqual(packages.address(index, index['runs'][0]), 'https://x/y/run-2027-01-31/r.tar.gz')

    def test_malformed_index_is_refused(self):
        good = self.entry(b'x'); packages.read_index(self.write_index([good, {**good, 'name': 's', 'file': 's.tar.gz'}]))
        for runs in [[good, good], [good, {**good, 'name': 's'}], *[[{**good, **bad}] for bad in [
                {'file': '../r.tar.gz'}, {'sha256': 'x'}, {'extra': 1}, {'bytes': '3'}, {'bytes': 2*1024**3}, {'release': 'run-2027-02-01'},
                {'harness_commit': 'abc'}, {'platform': {'cpu': 'X'}}, {'libraries': {}}]]]:
            with self.assertRaises(ValueError, msg=runs): packages.read_index(self.write_index(runs))
        for base in ['http://x', '', None]:
            with self.assertRaisesRegex(ValueError, 'https'): packages.read_index(self.write_index([good], base))

    def test_redirect_away_from_https_is_refused(self):
        with self.assertRaisesRegex(ValueError, 'not HTTPS'):
            fetch_results.HttpsOnly().redirect_request(mock.Mock(), None, 302, '', {}, 'http://elsewhere/r')

    def test_only_the_indexed_bytes_are_unpacked(self):
        blob = archive([('r/a', None)]); run = self.entry(blob)
        for bad in [blob+b'x', blob[:-1], b'']:
            with self.assertRaisesRegex(ValueError, 'expected'): fetch_results.unpack(bad, run, self.root/'out')
        self.assertFalse((self.root/'out').exists())
        fetch_results.unpack(blob, run, self.root/'out')
        with self.assertRaisesRegex(ValueError, 'already exists'): fetch_results.unpack(blob, run, self.root/'out')

    def test_links_and_stray_paths_are_refused(self):
        for members in [[('r/a', '/etc/hosts')], [('other/a', None)], [('r/a', None), ('b', None)], [('../r/a', None)]]:
            blob = archive(members)
            with self.assertRaisesRegex(ValueError, 'plain files'): fetch_results.unpack(blob, self.entry(blob), self.root/'out')
            self.assertEqual(list((self.root/'out').iterdir()), [])

if __name__ == '__main__':
    unittest.main()
