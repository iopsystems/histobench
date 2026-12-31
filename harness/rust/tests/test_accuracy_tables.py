"""Keep DDS bin-error evidence distinct from a change of quantile rank."""
import sys
from pathlib import Path
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]/'report'))
from tables import accuracy_rows


class AccuracyEvidence(unittest.TestCase):
    def test_rank_difference_does_not_become_native_bound_failure(self):
        rows = [dict(implementation='dds_dense', gp='10', estimate='1.0005', quantile_panicked='false',
                     relative_error_native='0.0005', relative_error_nearest='1000',
                     within_native_bound='true', native_rank='2048', nearest_rank='2047',
                     collapse_detected='false')]
        summary = accuracy_rows(rows)[0]
        self.assertEqual(summary[4], 0)
        self.assertEqual(float(summary[5]), 1000)
        self.assertEqual(summary[6], 1)
        self.assertEqual(summary[7], 0)

    def test_collapsed_audit_is_separate_from_noncollapsing_candidates(self):
        rows = [dict(implementation=impl, gp='7', estimate='1', quantile_panicked='false', relative_error_native=error,
                     relative_error_nearest=error, within_native_bound=within,
                     native_rank='0', nearest_rank='0', collapse_detected=collapsed)
                for impl, error, within, collapsed in [
                    ('dds_dense', '.001', 'true', 'false'),
                    ('dds_sparse', '.001', 'true', 'false'),
                    ('dds_collapsing_2048', '100', 'false', 'true')]]
        summary = {row[0]: row for row in accuracy_rows(rows)}
        self.assertEqual(summary['dds_dense'][4], 0)
        self.assertEqual(summary['dds_sparse'][4], 0)
        self.assertEqual(summary['dds_collapsing_2048'][4], 1)
        self.assertEqual(summary['dds_collapsing_2048'][7], 1)

    def test_missing_quantiles_are_counted_and_not_treated_as_zero_error(self):
        missing = dict(implementation='dds_collapsing_2048', gp='10', estimate='', quantile_panicked='true',
                       relative_error_native='', relative_error_nearest='',
                       within_native_bound='false', native_rank='4095', nearest_rank='4095',
                       collapse_detected='true')
        available = dict(missing, estimate='1.001', quantile_panicked='false', relative_error_native='.001',
                         relative_error_nearest='.001', within_native_bound='true')
        summary = accuracy_rows([missing, available])[0]
        self.assertEqual(summary[2], 2)
        self.assertEqual(float(summary[3]), .001)
        self.assertEqual(summary[4], 1)
        self.assertEqual(summary[8], 1)
        self.assertEqual(summary[9], 1)
        all_missing = accuracy_rows([missing])[0]
        self.assertEqual(all_missing[3], '—')
        self.assertEqual(all_missing[5], '—')
        self.assertEqual(all_missing[8], 1)
        self.assertEqual(all_missing[9], 1)
        absent_without_panic = accuracy_rows([dict(missing, quantile_panicked='false')])[0]
        self.assertEqual(absent_without_panic[8], 1)
        self.assertEqual(absent_without_panic[9], 0)


if __name__ == '__main__':
    unittest.main()
