"""Planted examples: each kind of leak must be found, wherever it hides."""
import getpass
import gzip
import io
from pathlib import Path
import socket
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest import mock
import zipfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import check_privacy

# Built from parts, so that this file passes the check it tests.
HOME = b'/ho'+b'me/someone/project/file.rs'
MAIL = b'someone@'+b'example.org'

def tar(members, uname=''):
    out = io.BytesIO()
    with tarfile.open(fileobj=out, mode='w:gz') as archive:
        for name, data in members.items():
            info = tarfile.TarInfo(name); info.size = len(data); info.uname = uname
            archive.addfile(info, io.BytesIO(data))
    return out.getvalue()

def zipped(members):
    out = io.BytesIO()
    with zipfile.ZipFile(out, 'w') as archive:
        for name, data in members.items(): archive.writestr(name, data)
    return out.getvalue()

class Privacy(unittest.TestCase):
    def kinds(self, data, name='file', terms=()):
        return {kind for _, kind, _ in check_privacy.scan(name, data, list(terms))}

    def test_clean_hardware_facts_pass(self):
        self.assertEqual(self.kinds(b'Model name: 13th Gen CPU\nLinux x86_64\nrustc 1.97.1\n<HOME>/workspace\ngit@'+b'github.com:x/y'), set())

    def test_home_paths(self):
        for data in [HOME, HOME.replace(b'/ho'+b'me', b'/Us'+b'ers'), b'C:\\Us'+b'ers\\someone\\x', b'/tmp/x/-ho'+b'me-someone-project/y', b'\x00\x7fELF\x01'+HOME+b'\x00\xff']:
            self.assertEqual(self.kinds(data), {'home path'}, data)

    def test_email(self):
        self.assertEqual(self.kinds(b'\x00'+MAIL), {'email'})

    def test_file_names_count(self):
        self.assertEqual(self.kinds(b'', name=MAIL.decode()), {'email'})

    def test_archives_and_nesting(self):
        for wrapped in [gzip.compress(HOME), tar({'a': HOME}), zipped({'a': HOME}), tar({'inner.zip': zipped({'b.tgz': tar({'c': HOME})})})]:
            self.assertEqual(self.kinds(wrapped), {'home path'})

    def test_gzip_headers_count_but_compressed_noise_does_not(self):
        named = io.BytesIO()
        with gzip.GzipFile(filename=MAIL.decode(), mode='wb', fileobj=named) as file: file.write(b'clean')
        self.assertEqual(self.kinds(named.getvalue()), {'email'})
        self.assertEqual(self.kinds(gzip.compress(b'clean')+named.getvalue()), {'email'})
        self.assertEqual(self.kinds(gzip.compress(b'clean')+gzip.compress(MAIL)), {'email'})
        noise = gzip.compress(b'clean '+MAIL+b' clean', compresslevel=0)  # stored, so the address shows in the raw bytes
        self.assertEqual([where for where, _, _ in check_privacy.scan('f', noise, [])], ['f!gunzip'])

    def test_tar_owner(self):
        self.assertEqual(self.kinds(tar({'a': b'x'}, uname='someone')), {'archive owner'})

    def test_link_text_is_checked_even_when_dangling(self):
        with tempfile.TemporaryDirectory() as directory:
            (Path(directory)/'link').symlink_to(HOME.decode())
            self.assertEqual([f[1] for f in check_privacy.check([Path(directory)], terms=[])[1]], ['home path'])

    def test_links_given_on_the_command_line(self):
        def run(path): return subprocess.run([sys.executable, check_privacy.__file__, path], capture_output=True, text=True)
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            private = root/HOME.decode().lstrip('/'); private.parent.mkdir(parents=True); private.write_text('clean')
            (root/'plain').mkdir(); (root/'plain/leak').write_bytes(HOME); (root/'plain/clean').write_text('clean')
            for name, target, code in [('text', private, 1), ('dangling', HOME.decode(), 1), ('contents', 'plain', 1), ('fine', 'plain/clean', 0)]:
                (root/name).symlink_to(target)
                result = run(root/name)
                self.assertEqual(result.returncode, code, (name, result.stdout, result.stderr))
                self.assertIn('0 findings' if code == 0 else 'home path', result.stdout)
            self.assertIn('Nothing to check', run(root/'absent').stderr)

    def test_unreadable_archive_is_refused(self):
        with self.assertRaises(ValueError): self.kinds(b'\xfd7zXZ\x00rest')

    def test_this_machine_and_local_terms(self):
        with mock.patch.dict('os.environ'), mock.patch.object(socket, 'gethostname', return_value='planted-host.lan'), \
                mock.patch.object(getpass, 'getuser', return_value='planteduser'):
            check_privacy.os.environ.pop('CI', None)
            terms = check_privacy.local_terms()
            self.assertEqual(self.kinds(b'on planted-host today', terms=terms), {'this machine'})
            self.assertEqual(self.kinds(b'planteduser:x', terms=terms), {'this machine'})
            self.assertEqual(self.kinds(b'notplantedusers', terms=terms), set())

if __name__ == '__main__':
    unittest.main()
