"""Catch broken denominators or silently incomplete evidence in generated reports."""
import sys
from pathlib import Path
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]/'report'))
from common import interval
from suites import effective_rounds, validate_operations

def row(**changes):
    result = dict(operation="record_fresh", implementation="example", shape="constant",
                  gp="7", max_power="30", samples="100", bank="1", reports="0",
                  unit="ns/record", round="0", iterations="10", units="100",
                  elapsed_ns="5000", ns_per_unit="5.000000")
    result.update(changes)
    return result

class ReportEvidence(unittest.TestCase):
    def test_known_denominator(self):
        validate_operations([row()], 1)
        with self.assertRaisesRegex(ValueError, "normalization"):
            validate_operations([row(ns_per_unit="50")], 1)

    def test_missing_and_duplicate_blocks_are_rejected(self):
        with self.assertRaisesRegex(ValueError, "Missing"):
            validate_operations([row()], 2)
        with self.assertRaisesRegex(ValueError, "Duplicate"):
            validate_operations([row(), row()], 1)
        validate_operations([row(), row(round="1")], 2)

    def test_nonfinite_and_zero_results_are_rejected(self):
        for bad in [row(ns_per_unit="nan"), row(iterations="0"), row(elapsed_ns="0")]:
            with self.assertRaises(ValueError):
                validate_operations([bad], 1)

    def test_bootstrap_of_constant_data_is_exact(self):
        self.assertEqual(interval([7, 7, 7]), (7, 7, 7))
        with self.assertRaises(ValueError):
            interval([])

    def test_environment_rounds_are_the_effective_runtime_setting(self):
        metadata = {"profile": "pilot", "arguments": {"rounds": None},
                    "environment": {"STUDY_ROUNDS": "3"}}
        self.assertEqual(effective_rounds(metadata), 3)
        metadata["environment"]["STUDY_ROUNDS"] = None
        self.assertEqual(effective_rounds(metadata), 7)

if __name__ == "__main__":
    unittest.main()
