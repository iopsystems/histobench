"""Committed results must be found, now and in a pull request's earlier commits."""
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import check_no_results

class NoResults(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory(); self.addCleanup(temporary.cleanup); self.root = Path(temporary.name)
        self.git('init', '-q'); self.add('src/main.rs'); self.base = self.commit()

    def git(self, *args):
        return subprocess.run(['git', '-c', 'user.name=t', '-c', 'user.email=t', '-c', 'commit.gpgsign=false', *args],
                              cwd=self.root, check=True, capture_output=True, text=True).stdout.strip()
    def add(self, name, size=1):
        path = self.root/name; path.parent.mkdir(parents=True, exist_ok=True); path.write_bytes(b'x'*size); self.git('add', '-f', name)
    def commit(self): self.git('commit', '-q', '-m', 'x'); return self.git('rev-parse', 'HEAD')
    def found(self, since=None): return {path for path, _ in check_no_results.check(self.root, since)[1]}

    def test_each_kind_is_found_when_staged(self):
        for name, size in [('results/rust/x/anything.txt', 1), ('docs/summary.csv', 1), ('metadata.json', 1), ('docs/TABLES.md', 1),
                           ('harness/x/raw/case.json', 1), ('a.tar.gz', 1), ('docs/plot.svg', 1), ('data.json', 200*1024)]:
            self.add(name, size); self.assertEqual(self.found(), {name}); self.git('rm', '-q', '--cached', name)

    def test_source_is_not_mistaken_for_results(self):
        for name in ['harness/rust/report/tables.py', 'tools/publish_results.py', 'published-runs.json', 'x/Cargo.lock', 'reporting-apis/recording-reference.json']: self.add(name)
        self.assertEqual(self.found(), set())

    def test_deleted_results_are_found_in_history(self):
        self.add('results/a.csv'); self.commit(); self.git('rm', '-q', 'results/a.csv'); clean = self.commit()
        self.assertEqual(self.found(), set())
        self.assertEqual(self.found(since=self.base), {'results/a.csv'})
        self.assertEqual(self.found(since=clean), set())

if __name__ == '__main__':
    unittest.main()
