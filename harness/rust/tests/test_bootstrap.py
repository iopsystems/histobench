from pathlib import Path
import sys
import tempfile
import unittest
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from bootstrap import verify_tree

class SourceVerification(unittest.TestCase):
    def test_rejects_modified_missing_and_extra_source(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root/'src').mkdir()
            file = root/'src/lib.rs'
            expected = {'src/lib.rs': b'original'}
            file.write_bytes(b'original')
            verify_tree(root, expected)
            file.write_bytes(b'modified')
            with self.assertRaises(ValueError): verify_tree(root, expected)
            file.unlink()
            with self.assertRaises(ValueError): verify_tree(root, expected)
            file.write_bytes(b'original')
            (root/'src/extra.rs').write_bytes(b'extra')
            with self.assertRaises(ValueError): verify_tree(root, expected)
