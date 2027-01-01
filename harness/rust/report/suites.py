"""Validate each suite's raw data and derive its summary CSVs.

Every `*_summaries` function returns {file name: exact file content}. build.py
writes them, or compares them with the files already present.
"""
import csv
import json
import math
import statistics
from collections import defaultdict

import numpy as np

from common import csv_text, grouped, interval, metadata, read

# ---------------------------------------------------------------- primary
OP_KEYS = ["operation", "implementation", "shape", "gp", "max_power", "samples", "bank", "reports", "unit"]

def validate_operations(rows, rounds):
    if not rows or rounds < 1:
        raise ValueError("Empty operation data or invalid block count")
    identities = defaultdict(set)
    for r in rows:
        key = tuple(r[k] for k in OP_KEYS)
        block = int(r["round"])
        if block in identities[key]:
            raise ValueError(f"Duplicate block for {key}")
        identities[key].add(block)
        denominator = int(r["iterations"]) * int(r["units"])
        if denominator <= 0 or int(r["elapsed_ns"]) <= 0:
            raise ValueError("Nonpositive measurement or denominator")
        expected = int(r["elapsed_ns"]) / denominator
        if not np.isclose(expected, float(r["ns_per_unit"]), atol=1e-6, rtol=1e-8):
            raise ValueError("Timing normalization mismatch")
    if any(v != set(range(rounds)) for v in identities.values()):
        raise ValueError("Missing operation blocks")

def effective_rounds(metadata):
    value = (metadata.get("effective", {}).get("rounds")
             or metadata.get("environment", {}).get("STUDY_ROUNDS")
             or metadata["arguments"].get("rounds")
             or (21 if metadata["profile"] == "long" else 7))
    return int(value)

def primary_summaries(root):
    meta = metadata(root)
    operations = read(root/'operations.csv')
    rounds = effective_rounds(meta)
    validate_operations(operations, rounds)
    validate_query_matrix(operations, read(root/'query-memory.csv'))
    summary = grouped(operations, OP_KEYS, 'ns_per_unit')
    result = {'summary.csv': csv_text(OP_KEYS+['median', 'bootstrap95_low', 'bootstrap95_high', 'blocks'],
                                      [[*k, *v, rounds] for k, v in sorted(summary.items())])}
    if (root/'architecture.csv').exists():
        arch = read(root/'architecture.csv')
        if not all(r['count_verified'] == 'true' for r in arch):
            raise ValueError('Architecture trial lost or invented observations')
        keys = ['gp', 'strategy', 'writers', 'readers', 'bank', 'shape']
        rows = []
        for metric in ['writes_per_s', 'reads_per_s', 'read_p50_ns', 'read_p99_ns']:
            rows += [[*k, metric, *v] for k, v in sorted(grouped(arch, keys, metric).items())]
        result['architecture-summary.csv'] = csv_text(keys+['metric', 'median', 'bootstrap95_low', 'bootstrap95_high'], rows)
    return result

QUERY_SHAPES = ['empty', 'occupied1', 'occupied8', 'occupied4096', 'lognormal']
QUERY_APIS = ['map', 'scalar', 'buffer']

def implementations(width):
    return [f'cumulative{width}_map', f'cumulative{width}_scalar', f'cumulative{width}_buffer']

def validate_query_matrix(operations, memory):
    wanted, wanted_memory = set(), set()
    for width in [64, 32]:
        for shape in QUERY_SHAPES:
            for implementation in implementations(width):
                for count in [1, 5]:
                    wanted_memory.add((implementation, shape, str(count)))
                    for bank in ([1] if shape == 'empty' else [1, 2048]):
                        wanted.add((f'query_buckets{count}', implementation, shape, str(bank)))
    actual = {(r['operation'], r['implementation'], r['shape'], r['bank']) for r in operations if r['operation'].startswith('query_buckets')}
    actual_memory = {(r['implementation'], r['shape'], r['queries']) for r in memory}
    if actual != wanted or actual_memory != wanted_memory or len(memory) != len(wanted_memory):
        raise ValueError('Incomplete or duplicate current-query matrix')
    for r in memory:
        numbers = [int(r[k]) for k in ['query_alloc_calls', 'query_peak_heap_bytes', 'query_requested_bytes']]
        if int(r['query_retained_heap_bytes']) != 0:
            raise ValueError('Query left retained allocations')
        if r['shape'] == 'empty' or not r['implementation'].endswith('_map'):
            if numbers != [0, 0, 0]:
                raise ValueError('Allocation-free query claim contradicted by census')
        elif not all(n > 0 for n in numbers):
            raise ValueError('Missing positive allocation control for map API')

# ---------------------------------------------------------------- retention
KINDS=['sparse64','sparse32','cumulative64','cumulative32']
MODES=['build','build_compact','compact_only']

def validate_retention(timing,census,rss,metadata):
    occ=metadata['occupancies']; rounds=metadata['arguments']['rounds']; rss_rounds=metadata['arguments']['rss_rounds']
    expected={(str(b),k,str(n),m) for b in range(rounds) for k in KINDS for n in occ for m in MODES}
    actual={(r['round'],r['kind'],r['occupied'],r['mode']) for r in timing}
    if actual!=expected or len(timing)!=len(expected): raise ValueError('Incomplete/duplicate timing matrix')
    for r in timing:
        if int(r['iterations'])<=0 or int(r['elapsed_ns'])<=0 or not np.isclose(float(r['ns_per_snapshot']),int(r['elapsed_ns'])/int(r['iterations']),rtol=1e-10):
            raise ValueError('Invalid timing denominator')
    expected={(k,str(n),str(c)) for k in KINDS for n in occ for c in [False,True]}
    actual={(r['kind'],r['occupied'],r['compact']) for r in census}
    if actual!=expected or len(census)!=len(expected): raise ValueError('Incomplete/duplicate census')
    for r in census:
        if int(r['retained_requested'])!=int(r['index_capacity_bytes'])+int(r['count_capacity_bytes']): raise ValueError('Capacity accounting mismatch')
        if not (0<=int(r['retained_requested'])<=int(r['built_requested'])<=int(r['build_peak_requested'])): raise ValueError('Requested-memory census inconsistent')
        if int(r['retained_usable'])<int(r['retained_requested']): raise ValueError('Usable bytes smaller than requested')
    expected={(str(b),k,str(n),m) for b in range(rss_rounds) for k in KINDS for n in occ for m in ['retain','compact_each','compact_after_bank']}
    actual={(r['round'],r['kind'],r['occupied'],r['mode']) for r in rss}
    if actual!=expected or len(rss)!=len(expected): raise ValueError('Incomplete/duplicate RSS matrix')
    for r in rss:
        if int(r['bank'])!=metadata['arguments']['bank'] or int(r['rss_delta'])!=int(r['rss_retained'])-int(r['rss_before']): raise ValueError('RSS accounting mismatch')

def retention_summaries(root):
    meta = metadata(root)
    timing = read(root/'timing.csv')
    validate_retention(timing, read(root/'census.csv'), read(root/'rss.csv'), meta)
    rows = []
    for kind in KINDS:
        for n in meta['occupancies']:
            for mode in MODES:
                samples = [float(r['ns_per_snapshot']) for r in timing if r['kind'] == kind and int(r['occupied']) == n and r['mode'] == mode]
                rows.append([kind, n, mode, *interval(samples)])
    return {'timing-summary.csv': csv_text(['kind', 'occupied', 'mode', 'median_ns', 'bootstrap95_low', 'bootstrap95_high'], rows)}

# ---------------------------------------------------------------- analytics
WIDTHS=['u64','u32']
ANALYTICS_SHAPES=['shared8','shared2048','shifted2048']
ANALYTICS_METHODS=['left_fold','balanced','dense_adapter']

def validate_analytics(timing,census,metadata):
    expected=set()
    cells=set()
    for w in WIDTHS:
        for s in ANALYTICS_SHAPES:
            for n in [2,8,64]:
                for m in ANALYTICS_METHODS:
                    cells.add((w,s,str(n),m))
                    for reports in [0,1,100]: expected.add((w,s,str(n),m,str(reports)))
                for reports in [1,100]: expected.add((w,s,str(n),'query_only',str(reports)))
            for m in ['direct_downsample','dense_downsample']:
                cells.add((w,s,'1',m));expected.add((w,s,'1',m,'0'))
    fields=['width','shape','windows','method','reports']
    keys={tuple(r[f] for f in fields)+(r['round'],) for r in timing}
    full={k+(str(b),) for k in expected for b in range(metadata['arguments']['rounds'])}
    if keys!=full or len(timing)!=len(full): raise ValueError('Incomplete or duplicate timing matrix')
    for r in timing:
        if int(r['iterations'])<=0 or int(r['elapsed_ns'])<=0 or not np.isclose(float(r['ns_per_operation']),int(r['elapsed_ns'])/int(r['iterations']),rtol=1e-9): raise ValueError('Invalid timing denominator')
    if {tuple(r[f] for f in fields[:4]) for r in census}!=cells or len(census)!=len(cells): raise ValueError('Incomplete or duplicate census')
    for r in census:
        if int(r['query_calls'])!=0: raise ValueError('Query unexpectedly allocated')
        if int(r['input_requested'])+int(r['output_requested'])>int(r['peak_requested']): raise ValueError('Peak below retained storage')
        for prefix in ['input','output','peak']:
            if int(r[prefix+'_usable'])<int(r[prefix+'_requested']): raise ValueError('Usable below requested')
    for w in WIDTHS:
        for s in ANALYTICS_SHAPES:
            for n in [2,8,64]:
                outputs={(r['output_occupied'],r['total_count']) for r in timing if (r['width'],r['shape'],r['windows'])==(w,s,str(n))}
                if len(outputs)!=1: raise ValueError('Result contracts differ')

def analytics_summaries(root):
    meta = metadata(root)
    timing = read(root/'timing.csv')
    validate_analytics(timing, read(root/'census.csv'), meta)
    keys = ['width', 'shape', 'windows', 'method', 'reports']
    stats = grouped(timing, keys, 'ns_per_operation')
    return {'timing-summary.csv': csv_text(keys+['median_ns', 'bootstrap95_low', 'bootstrap95_high'], [[*k, *v] for k, v in sorted(stats.items())])}

# ---------------------------------------------------------------- checked-merge kernels
MERGE_KEYS = ['width', 'gp', 'shape', 'windows', 'method', 'phase']

def merge_summaries(root):
    meta = metadata(root)
    groups = defaultdict(list)
    for r in read(root/'timing.csv'):
        if abs(float(r['ns_per_operation'])-int(r['elapsed_ns'])/int(r['iterations'])) >= 1e-5:
            raise ValueError('Timing normalization mismatch')
        groups[tuple(r[k] for k in MERGE_KEYS)].append(r)
    rows = []
    for key, samples in sorted(groups.items()):
        if sorted(int(r['round']) for r in samples) != list(range(meta['arguments']['rounds'])):
            raise ValueError(f'Missing or duplicate blocks for {key}')
        rows.append([*key, *interval([r['ns_per_operation'] for r in samples])])
    return {'summary.csv': csv_text(MERGE_KEYS+['median_ns', 'bootstrap95_low', 'bootstrap95_high'], rows)}

# ---------------------------------------------------------------- owned merge (checked_sum)
OWNED_KEYS = ['width', 'gp', 'max_power', 'windows', 'shape', 'report', 'method']
OWNED_METHODS = ['fused', 'owned', 'pairwise_clone', 'pairwise_zero', 'owned_pairwise']

def owned_merge_summaries(root):
    meta = metadata(root)
    if not meta['library_matches_pin']:
        raise ValueError('Owned-merge suite did not measure the pinned library')
    expected = {(str(w), str(g), str(m), str(n), shape, report, method)
                for w in [32, 64] for g, m in [(0, 1), (0, 7), (7, 30), (10, 30)] for n in [2, 8, 64]
                for shape in ['clustered', 'full'] for report in ['false', 'true'] for method in OWNED_METHODS}
    groups = defaultdict(dict)
    for r in read(root/'timing.csv'):
        key, block, ns = tuple(r[k] for k in OWNED_KEYS), int(r['block']), float(r['ns_per_set'])
        if block in groups[key]:
            raise ValueError(f'Duplicate block for {key}')
        if not (math.isfinite(ns) and ns > 0 and abs(ns-int(r['elapsed_ns'])/int(r['iterations'])) <= .000501):
            raise ValueError('Invalid timing or inconsistent normalization')
        groups[key][block] = ns
    if set(groups) != expected or any(set(v) != set(range(meta['blocks'])) for v in groups.values()):
        raise ValueError('Missing or unexpected owned-merge cases')
    medians, rows = {}, []
    for key, blocks in sorted(groups.items()):
        values = list(blocks.values())
        medians[key] = statistics.median(values)
        rows.append([*key, medians[key], min(values), max(values)])
    ratios = [[*k[:-1], base, value/medians[(*k[:-1], base)]]
              for k, value in medians.items() if k[-1] == 'fused' for base in ['owned', 'pairwise_clone']]
    return {'summary.csv': csv_text(OWNED_KEYS+['median_ns', 'min_ns', 'max_ns'], rows),
            'comparison.csv': csv_text(OWNED_KEYS[:-1]+['baseline', 'ratio'], ratios)}

# ---------------------------------------------------------------- reporting APIs (Criterion)
def reporting_summaries(root):
    """Medians and intervals come from Criterion; each median is recomputed from its samples."""
    if metadata(root)['cases'] != 88:
        raise ValueError('Unexpected reporting API matrix')
    rows = []
    for path in sorted((root/'raw').rglob('estimates.json'), key=lambda p: json.loads((p.parent/'benchmark.json').read_text())['directory_name'].split('/')):
        bench = json.loads((path.parent/'benchmark.json').read_text())
        width, gp, shape = bench['group_id'].split('/')[1:]
        sample = json.loads((path.parent/'sample.json').read_text())
        estimate = json.loads(path.read_text())['median']
        point, ci = estimate['point_estimate'], estimate['confidence_interval']
        if len(sample['times']) != 20 or not math.isclose(statistics.median(t/i for t, i in zip(sample['times'], sample['iters'])), point, rel_tol=1e-9):
            raise ValueError(f'Criterion median does not follow from its samples: {path}')
        rows.append([width, int(gp[2:]), shape, bench['function_id'], bench.get('value_str') or 'lifecycle', point, ci['lower_bound'], ci['upper_bound']])
    if len(rows) != 88:
        raise ValueError(f'Expected 88 reporting API cases, got {len(rows)}')
    return {'summary.csv': csv_text(['width', 'gp', 'shape', 'method', 'query', 'median_ns', 'ci95_low_ns', 'ci95_high_ns'], rows)}

SUITES = {'': primary_summaries, 'retention': retention_summaries, 'analytics': analytics_summaries,
          'merge': merge_summaries, 'owned-merge': owned_merge_summaries, 'reporting-apis': reporting_summaries}
