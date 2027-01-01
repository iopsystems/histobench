"""Metadata and tables must state the build that ran, without local paths."""
import importlib.util
from pathlib import Path
import subprocess
import sys
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(ROOT), str(ROOT/'report')]
import bootstrap
import tables

def runner(suite):
    spec = importlib.util.spec_from_file_location(suite.replace('-', '_')+'_run', ROOT/suite/'run.py')
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module

class RunMetadata(unittest.TestCase):
    def test_flags_in_tables_are_the_recorded_ones(self):
        for meta, shown in [({'environment': {'RUSTFLAGS': '-C target-cpu=native'}}, '-C target-cpu=native'),
                            ({'environment': {'RUSTFLAGS': None}}, 'default'), ({}, 'not recorded'),
                            ({'environment': {'RUSTFLAGS': '-O', 'CARGO_ENCODED_RUSTFLAGS': '-C\x1ftarget-cpu=native'}}, '-C target-cpu=native'),
                            ({'environment': {'RUSTFLAGS': '-C target-cpu=native', 'CARGO_ENCODED_RUSTFLAGS': ''}}, 'default')]:
            self.assertEqual(tables.flags(meta), shown)

    def test_flags_that_would_go_unrecorded_are_refused(self):
        self.assertEqual(bootstrap.rust_flags({'RUSTFLAGS': '-O', 'CARGO_TERM_COLOR': 'always'}), '-O')
        self.assertIsNone(bootstrap.rust_flags({}))
        for name in ['CARGO_ENCODED_RUSTFLAGS', 'CARGO_BUILD_RUSTFLAGS', 'CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS']:
            for value in ['-O', '']:
                with self.assertRaisesRegex(SystemExit, name): bootstrap.rust_flags({'RUSTFLAGS': '-O', name: value})

    def test_core_speeds_come_from_the_host(self):
        self.assertFalse(tables.mixed_cores({'topology': 'CPU CORE MAXMHZ\n0 0 3000.0\n1 1 3000.0'}))
        self.assertTrue(tables.mixed_cores({'topology': 'CPU CORE MAXMHZ\n0 0 4700.0\n8 4 3500.0'}))

    def test_target_directory_never_records_a_local_path(self):
        label = runner('reporting-apis').target_label
        self.assertEqual(label(ROOT/'target/reporting-apis'), 'target/reporting-apis')
        self.assertEqual(label(Path('/scratch/volume/target')), '<external>')

class WithoutPackages(unittest.TestCase):
    def test_documented_python3_commands_need_only_the_standard_library(self):
        # -S leaves out installed packages, as on a system where NumPy is only in .venv.
        self.assertNotEqual(subprocess.run([sys.executable, '-S', '-c', 'import numpy'], capture_output=True).returncode, 0)
        for script in ['verify.py', '../../tools/fetch_results.py', '../../tools/check_privacy.py', '../../tools/check_no_results.py']:
            result = subprocess.run([sys.executable, '-S', ROOT/script, *([] if 'privacy' in script else ['--help'])], capture_output=True, text=True)
            self.assertNotIn('Error', result.stderr); self.assertEqual(result.returncode, 0, script)

if __name__ == '__main__':
    unittest.main()
