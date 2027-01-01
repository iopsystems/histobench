import sys
from pathlib import Path
import unittest
sys.path.insert(0, str(Path(__file__).resolve().parents[1]/'report'))
from suites import validate_query_matrix

def fixtures():
    operations, memory = [], []
    for width in [64, 32]:
        for shape in ["empty", "occupied1", "occupied8", "occupied4096", "lognormal"]:
            for api in [f"cumulative{width}_map", f"cumulative{width}_scalar", f"cumulative{width}_buffer"]:
                for count in [1, 5]:
                    memory.append(dict(implementation=api, shape=shape, queries=str(count),
                        query_alloc_calls="0" if shape == "empty" or not api.endswith("map") else "2",
                        query_peak_heap_bytes="0" if shape == "empty" or not api.endswith("map") else "100",
                        query_requested_bytes="0" if shape == "empty" or not api.endswith("map") else "100",
                        query_retained_heap_bytes="0"))
                    for bank in ([1] if shape == "empty" else [1, 2048]):
                        operations.append(dict(operation=f"query_buckets{count}", implementation=api, shape=shape, bank=str(bank)))
    return operations, memory

class MergedQueryEvidence(unittest.TestCase):
    def test_complete_comparison_required(self):
        operations, memory = fixtures()
        validate_query_matrix(operations, memory)
        with self.assertRaises(ValueError):
            validate_query_matrix(operations[:-1], memory)
        with self.assertRaises(ValueError):
            validate_query_matrix(operations, memory[:-1])
        with self.assertRaises(ValueError):
            validate_query_matrix(operations, memory + memory[:1])

    def test_allocation_claim_needs_zero_counts_and_positive_control(self):
        operations, memory = fixtures()
        next(m for m in memory if m['implementation'].endswith('buffer'))['query_alloc_calls']='1'
        with self.assertRaises(ValueError):
            validate_query_matrix(operations, memory)
        operations, memory = fixtures()
        next(m for m in memory if m['shape']=='occupied1' and m['implementation'].endswith('map'))['query_alloc_calls']='0'
        with self.assertRaises(ValueError):
            validate_query_matrix(operations, memory)

if __name__ == '__main__': unittest.main()
