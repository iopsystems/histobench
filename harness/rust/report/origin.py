"""Which harness made a package. Standard library only, because verify.py runs without NumPy."""
import json

def made_with(root):
    """For error messages: which harness to use when a package is older than this one."""
    path = root/'PACKAGE.json'
    if not path.exists(): return ''
    return f"\nThis package was made with histobench commit {json.loads(path.read_text())['harness_commit']}; check that commit out to use its own harness"
