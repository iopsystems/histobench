"""The study's tables and figure slots, in the order Update, Report, Analytics.

Tables hold measurements, audit results and API capabilities. They hold no ratings
and no recommendations. Notes state only what a table or figure measured.
"""
import json
import math
import statistics

from common import Document, interval, metadata, one, read, select

NAMES = {
    'iop_dense64': 'histogram dense u64', 'iop_dense32': 'histogram dense u32',
    'hdr_release': 'HDR 7.6.0 dense', 'hdr_release_batch': 'HDR 7.6.0 dense, batch API',
    'hdr_pr_dense': 'HDR candidate dense', 'hdr_pr_batch': 'HDR candidate dense, batch API',
    'hdr_packed': 'HDR candidate packed', 'iop_sparse64': 'histogram sparse u64',
    'iop_cumulative64': 'histogram cumulative u64', 'iop_cumulative32': 'histogram cumulative u32',
    'dds_dense': 'DDSketch canonical dense', 'dds_sparse': 'DDSketch canonical sparse',
    'otel_matched': 'OTel SDK matched', 'otel_matched_export': 'OTel matched export',
    'openhistogram': 'OpenHistogram', 'openhistogram_fast': 'OpenHistogram fast index',
}
OVERVIEW = ['iop_dense64', 'iop_dense32', 'hdr_release', 'hdr_pr_dense', 'hdr_packed', 'iop_sparse64', 'iop_cumulative64', 'iop_cumulative32',
            'dds_dense', 'dds_sparse', 'otel_matched', 'otel_matched_export', 'openhistogram', 'openhistogram_fast']
# Batch query adapters read the same recorder, so they share its memory row.
MEMORY_ROW = {'hdr_release_batch': 'hdr_release', 'hdr_pr_batch': 'hdr_pr_dense'}
# Audited, never timed: no configuration fixes their error bound (see DESIGN.md).
REJECTED = {'otel_adaptive', 'dds_collapsing_2048'}
FINE = 'gp10, HDR 3 digits, DDSketch alpha 2^-10, OTel scale 10'
COARSE = 'gp4, HDR 1 digit, DDSketch alpha 2^-4, OTel scale 4'
STREAM = '4,096 lognormal observations, maximum value 2^30-1'

def accuracy_rows(rows):
    """Keep native quantization error separate from the alternate rank contract."""
    grouped = {}
    for row in rows:
        grouped.setdefault((row['implementation'], int(row['gp'])), []).append(row)
    result = []
    for (impl, gp), cells in sorted(grouped.items()):
        available = [r for r in cells if r['estimate'] != '']
        def maximum_error(field):
            return f"{max(float(r[field]) for r in available):.6g}" if available else '—'
        result.append([impl, gp, len(cells),
                       maximum_error('relative_error_native'),
                       sum(r['estimate'] == '' or r['within_native_bound'] != 'true' for r in cells),
                       maximum_error('relative_error_nearest'),
                       sum(r['native_rank'] != r['nearest_rank'] for r in cells),
                       sum(r['collapse_detected'] == 'true' for r in cells),
                       len(cells) - len(available),
                       sum(r['quantile_panicked'] == 'true' for r in cells)])
    return result

def kib(row, *fields):
    return f"{sum(int(row[f]) for f in fields)/1024:.2f}"

def flags(meta):
    """Compiler flags as the run recorded them; a run that recorded none doesn't count as default."""
    environment = meta.get('environment') or {}
    if 'RUSTFLAGS' not in environment: return 'not recorded'
    # When this variable exists, even empty, Cargo ignores RUSTFLAGS. It separates flags with 0x1f.
    encoded = environment.get('CARGO_ENCODED_RUSTFLAGS')
    return (environment['RUSTFLAGS'] if encoded is None else encoded.replace('\x1f', ' ')) or 'default'

def mixed_cores(meta):
    """Whether `lscpu -e=CPU,CORE,MAXMHZ` listed CPUs with different maximum speeds."""
    return len({line.split()[-1] for line in meta['topology'].splitlines()[1:] if line.split()}) > 1

def build(root):
    captions = json.loads(open(__file__.replace('tables.py', 'captions.json')).read())
    doc = Document()
    figure = lambda *names: [doc.figure(n, captions[n]) for n in names]
    meta = metadata(root)
    deps = meta['dependencies']
    ops, memory, qm = (read(root/n) for n in ['summary.csv', 'memory.csv', 'query-memory.csv'])
    retention, rss = read(root/'retention/census.csv'), read(root/'retention/rss.csv')
    analytics, am = read(root/'analytics/timing-summary.csv'), read(root/'analytics/census.csv')
    reuse = read(root/'reporting-apis/summary.csv')
    merge, merge_census = read(root/'merge/summary.csv'), read(root/'merge/census.csv')
    owned, ratios = read(root/'owned-merge/summary.csv'), read(root/'owned-merge/comparison.csv')

    def cost(op, impl, gp=10):
        found = select(ops, operation=op, implementation=impl, shape='lognormal', gp=gp)
        return float(found[0]['median']) if len(found) == 1 else None
    def held(impl, gp):
        return one(memory, implementation=MEMORY_ROW.get(impl, impl), shape='lognormal', gp=gp)

    # ------------------------------------------------------------ scope
    doc.heading('Histogram study tables', 1, 'top')
    doc.note(f"Generated from the CSV files in this directory by harness/rust/report. Library measured: histogram {deps['histogram']} ({meta['histogram_source_status']}). "
             f"Started {meta['started_utc'][:10]} UTC. One host, synthetic inputs. Times are medians of block estimates unless stated.")
    pins = [('histogram', deps['histogram']), ('hdrhistogram', deps['hdr_release']), ('HDR candidate (unmerged PR 154)', deps['hdr_pr']),
            ('DDSketch (Saluki)', deps['saluki_ddsketch']), ('OpenHistogram (libcircllhist)', deps['openhistogram']), ('OpenTelemetry Rust SDK', deps['opentelemetry_sdk'])]
    doc.table(['Library', 'Revision or version'], pins)
    suite = lambda name: metadata(root/name)
    architectures = len({tuple(r[k] for k in ['gp', 'strategy', 'writers', 'readers', 'bank', 'shape']) for r in read(root/'architecture.csv')})
    doc.table(['Suite', 'Timed cases', 'Blocks', 'Other cells', 'Compiler flags', 'CPU affinity'], [
        ['Primary', len(ops), meta['effective']['rounds'], f'{len(memory)} memory, {len(qm)} query memory', flags(meta), f"CPU {meta['arguments']['cpu']}"],
        ['Primary: architecture', architectures, meta['effective']['rounds'], '—', flags(meta), f"CPUs {meta['arguments']['architecture_cpus']}"],
        ['Retention', len(read(root/'retention/timing-summary.csv')), suite('retention')['arguments']['rounds'], f'{len(retention)} allocation, {len(rss)} RSS trials', flags(suite('retention')), f"CPU {suite('retention')['arguments']['cpu']}"],
        ['Analytics', len(analytics), suite('analytics')['arguments']['rounds'], f'{len(am)} allocation', flags(suite('analytics')), f"CPU {suite('analytics')['arguments']['cpu']}"],
        ['Checked-merge kernels', len(merge), suite('merge')['arguments']['rounds'], f'{len(merge_census)} storage', flags(suite('merge')), f"CPU {suite('merge')['arguments']['cpu']}"],
        ['Owned merge', len(owned), suite('owned-merge')['blocks'], '—', flags(suite('owned-merge')), 'none'],
        ['Reporting APIs', len(reuse), '20 Criterion samples', '—', flags(suite('reporting-apis')), f"CPU {suite('reporting-apis')['cpu']}"],
    ])
    doc.note('Compare times within a suite, not across suites: compiler flags and CPU affinity differ. Owned merge is not pinned to a CPU'
             +(', and the CPUs of this host have different maximum speeds.' if mixed_cores(meta) else '.'))

    # ------------------------------------------------------------ accuracy
    doc.heading('Accuracy', 2, 'accuracy')
    audit, audit_all = read(root/'accuracy.csv'), read(root/'accuracy-all.csv')
    doc.table(['DDS variant', 'gp', 'Queries', 'Max native-rank relative error', 'Native-bound failures', 'Max nearest-rank relative error', 'Different-rank queries', 'Collapsed-query rows', 'Missing estimates', 'Panicked queries'],
              accuracy_rows([r for r in audit if r['implementation'] not in REJECTED]))
    agg = {}
    for r in audit_all:
        if r['implementation'] in REJECTED: continue
        a = agg.setdefault((int(r['gp']), r['implementation']), {'n': 0, 'fail': 0, 'err': 0.0, 'scales': set(), 'budget': set()})
        a['n'] += 1; a['fail'] += r['within_native_bound'] != 'true'; a['err'] = max(a['err'], float(r['relative_error_native']))
        if r['otel_scale']: a['scales'].add(int(r['otel_scale']))
        a['budget'].add(float(r['budget']))
    order = list(NAMES)
    rank = lambda impl: order.index(impl) if impl in order else 99
    spread = lambda v: f'{min(v):.4g}–{max(v):.4g}' if len(v) > 1 else f'{min(v):.4g}'
    doc.table(['gp', 'Candidate', 'Queries', 'Max native-rank relative error', 'Budget', 'OTel scales', 'Failures'],
              [[gp, NAMES.get(impl, impl), a['n'], f"{a['err']:.4g}", spread(a['budget']), ' / '.join(map(str, sorted(a['scales']))) or '—', a['fail']]
               for (gp, impl), a in sorted(agg.items(), key=lambda kv: (kv[0][0], rank(kv[0][1])))])
    doc.heading('Candidates rejected before timing', 3, 'rejected')
    doc.table(['Candidate', 'Audit', 'Queries', 'Outside the bound for the profile', 'Max native-rank relative error', 'OTel scales reached'], rejected_rows(audit, audit_all))

    # ------------------------------------------------------------ overview
    doc.heading('Representative costs', 2, 'representative')
    fmt = lambda value, scale, digits, missing: f'{value/scale:.{digits}f}' if value is not None else missing
    def representative_rows(gp):
        return [[NAMES[i], fmt(cost('record_fresh', i, gp), 1, 2, 'N/A: read-only'), fmt(cost('query5', i, gp), 1000, 3, 'N/A'),
                 kib(m, 'object_bytes', 'retained_heap_bytes'), kib(m, 'peak_heap_bytes')]
                for i in OVERVIEW for m in select(memory, implementation=i, shape='lognormal', gp=gp)]
    for gp, label in [(10, FINE), (4, COARSE)]:
        doc.note(f'{label}. {STREAM}.')
        doc.table(['Representation', 'Record ns/value', '5-quantile report µs', 'Retained KiB', 'Build heap peak KiB'], representative_rows(gp))
    raw = read(root/'operations.csv')
    def paired(op, reference, candidate):
        a, b = ({r['round']: float(r['ns_per_unit']) for r in select(raw, operation=op, implementation=i, shape='lognormal', gp=10)} for i in [reference, candidate])
        if a.keys() != b.keys(): raise ValueError('Blocks do not match')
        median, low, high = interval([a[k]/b[k] for k in sorted(a)])
        return [op, f'{NAMES[reference]} / {NAMES[candidate]}', f'{median:.2f}×', f'{low:.2f}–{high:.2f}×']
    doc.note('Ratios of matched blocks, gp10. Above 1, the second one took less time.')
    doc.table(['Operation', 'Time ratio: numerator / denominator', 'Median paired ratio', 'Bootstrap 95% interval'],
              [paired('record_fresh', 'hdr_packed', 'iop_dense64'), paired('query5', 'hdr_packed', 'iop_cumulative32'), paired('query5', 'iop_sparse64', 'hdr_packed')])

    # ------------------------------------------------------------ update
    doc.heading('Update', 2, 'update')
    def update_rows(gp):
        return [[NAMES[i], f"{cost('record_fresh', i, gp):.2f}", f"{cost('record_existing', i, gp):.2f}", kib(held(i, gp), 'object_bytes', 'retained_heap_bytes')]
                for i in NAMES if cost('record_fresh', i, gp) is not None]
    for gp, label in [(10, FINE), (4, COARSE)]:
        doc.note(f'{label}. {STREAM}.')
        doc.table(['Recorder', 'Fresh ns/update', 'Existing ns/update', 'Retained KiB'], update_rows(gp))
    figure('01-recording', '07-cardinality', '10-write-architecture')

    # ------------------------------------------------------------ report in place
    doc.heading('Report', 2, 'report')
    doc.heading('In place: query the live recorder', 3, 'report-in-place')
    recorders = lambda gp: {i for i in NAMES if cost('record_fresh', i, gp) is not None}
    def inplace_rows(gp):
        return [[NAMES[i], f"{cost('query5', i, gp)/1000:.3f}", kib(held(i, gp), 'object_bytes', 'retained_heap_bytes')]
                for i in NAMES if (i in recorders(gp) or i in MEMORY_ROW) and cost('query5', i, gp) is not None]
    doc.table(['Existing recorder', 'Native 5q µs', 'Recorder KiB'], inplace_rows(10))
    doc.table(['Existing recorder, gp4 profile', 'Native 5q µs', 'Recorder KiB'], inplace_rows(4))
    us = lambda row: f"{float(row['median_ns'])/1000:.3f}"
    doc.table(['Counters', 'Occupancy shape, gp10', 'Map 5q µs', 'Bucket buffer 5q µs'],
              [[w, shape, *[us(one(reuse, width=w, gp=10, shape=shape, method=m, query='batch5')) for m in ['map', 'buckets']]]
               for w in ['u64', 'u32'] for shape in ['low8', 'high8', 'spread8', 'full']])

    # ------------------------------------------------------------ report offline
    doc.heading('Offline: query stable input', 3, 'report-offline')
    def offline_rows(gp):
        rows = []
        for impl, label in NAMES.items():
            if cost('query5', impl, gp) is None: continue
            build_cost = cost('snapshot_build', impl, gp)
            rows.append([label, f"{cost('query5', impl, gp)/1000:.3f}", f'{build_cost/1000:.2f}' if build_cost is not None else '—',
                         kib(held(impl, gp), 'object_bytes', 'retained_heap_bytes')])
        return rows
    doc.table(['Read-only representation', 'Native 5q µs', 'Separate build/drop µs', 'Retained KiB'], offline_rows(10))
    doc.table(['Read-only representation, gp4 profile', 'Native 5q µs', 'Separate build/drop µs', 'Retained KiB'], offline_rows(4))
    figure('02-analytics-queries', '03-conversion')
    rows = []
    for width in [64, 32]:
        for api in ['map', 'scalar', 'buffer']:
            impl = f'cumulative{width}_{api}'
            timing = [one(ops, operation='query_buckets5', implementation=impl, shape='lognormal', bank=bank)['median'] for bank in [1, 2048]]
            m = one(qm, implementation=impl, shape='lognormal', queries=5)
            rows.append([f'u{width}', api, *[f'{float(v):.1f}' for v in timing], int(m['object_bytes'])+int(m['retained_heap_bytes']), m['query_peak_heap_bytes'], m['query_requested_bytes'], m['query_alloc_calls']])
    doc.table(['Counters', 'API', 'Hot 5q ns', 'Rotate 5q ns', 'Snapshot bytes', 'Query peak heap B', 'Requested B', 'Alloc calls'], rows)
    figure('12-query-hot', '13-query-rotation', '14-query-allocations')
    rows, peaks = [], []
    compact = read(root/'retention/timing-summary.csv')
    for kind in ['sparse64', 'sparse32', 'cumulative64', 'cumulative32']:
        a, b = (one(retention, kind=kind, occupied=2423, compact=c) for c in ['False', 'True'])
        before, after = (int(r['object_bytes'])+int(r['retained_requested']) for r in [a, b])
        rows.append([kind, before, after, int(b['object_bytes'])+int(b['retained_usable']), f'{(1-after/before)*100:.1f}%',
                     f"{float(one(compact, kind=kind, occupied=2423, mode='compact_only')['median_ns']):.1f}"])
        # realloc may hold an old and a new buffer at once, which allocator hooks cannot see.
        (oi, oc), (ni, nc) = ([int(r[k]) for k in ['index_capacity_bytes', 'count_capacity_bytes']] for r in [a, b])
        peaks.append([kind, a['build_peak_requested'], b['compact_peak_requested'],
                      max(oi+oc, oi+oc+ni if oi > ni else 0, ni+oc+nc if oc > nc else 0)])
    doc.table(['Snapshot', 'Before requested B', 'Compacted requested B', 'Compacted usable B', 'Requested saving', 'Compact-only ns'], rows)
    doc.table(['Snapshot', 'Build observable peak B', 'Compaction observable peak B', 'Modeled moving-realloc payload peak B'], peaks)
    figure('retention/01-retained-memory', 'retention/02-time-cost', 'retention/03-process-rss', '05-memory-occupancy', '06-memory-peak')
    doc.heading('Snapshot, reset and reuse', 3, 'snapshot')
    doc.table(['Representation', 'Stable reporting input', 'Next interval / storage reuse', 'Combine workers or windows'], CAPABILITIES)
    doc.table(['Counters', 'Operation, gp10', 'Allocate µs', 'Reuse µs'],
              [[w, label, *[us(one(reuse, width=w, gp=10, method=m)) for m in pair]] for w in ['u64', 'u32']
               for label, *pair in [('Load', 'load_new', 'load_into'), ('Drain', 'drain_new', 'drain_into'), ('Checked merge', 'merge_new', 'merge_assign')]])
    figure('08-amortization', '04-speed-memory')

    # ------------------------------------------------------------ analytics
    doc.heading('Analytics', 2, 'analytics')
    figure('09-merge')
    mergeable = ['iop_dense32', 'iop_dense64', 'iop_sparse64', 'hdr_release', 'dds_dense', 'dds_sparse', 'openhistogram', 'openhistogram_fast']
    doc.table(['Lognormal, eight windows', 'Candidate', 'Merge µs', 'Merge + five quantiles µs'],
              [[f'gp{gp}', NAMES[i], *[f"{float(one(ops, operation=op, implementation=i, shape='lognormal', gp=gp)['median'])/1000:.2f}" for op in ['analytics_merge8', 'analytics_merge8_report']]]
               for gp in [4, 7, 10] for i in mergeable if select(ops, operation='analytics_merge8', implementation=i, shape='lognormal', gp=gp)])
    doc.heading('Checked dense merge: experimental kernels', 3, 'checked-dense-merge')
    rows = []
    for width, method, label in [('u32', 'reduced_checked', 'Overflow-flag reduction'), ('u64', 'carry_checked', 'Carry-bit reduction')]:
        r = [float(c['median_ns'])/float(one(merge, width=width, phase='kernel', method='native_checked', gp=c['gp'], shape=c['shape'], windows=c['windows'])['median_ns'])
             for c in select(merge, width=width, phase='kernel', method=method)]
        rows.append([width, label, len(r), f'{statistics.median(r):.3f}', f'{min(r):.3f}–{max(r):.3f}'])
    doc.table(['Counters', 'Experimental validation', 'Cases', 'Median candidate/native ratio', 'Ratio range'], rows)
    case = lambda width, method, phase='fresh_merge', shape='lognormal': float(one(merge, width=width, gp=10, shape=shape, windows=8, phase=phase, method=method)['median_ns'])
    doc.table(['gp10, eight lognormal windows', 'Native µs', 'Overflow-flag µs', 'Carry-bit µs', 'Owned full-size µs', 'Trimmed µs', 'Prepare all trimmed inputs µs'],
              [[w, *[f'{case(w, m)/1000:.2f}' for m in ['native_checked', 'reduced_checked', 'carry_checked', 'owned_checked', 'trimmed_checked']], f"{case(w, 'trim_prepare', 'prepare')/1000:.2f}"] for w in ['u32', 'u64']])
    doc.table(['Counters', 'gp10, eight-window shape', 'Dense inputs KiB', 'Trimmed inputs KiB', 'Trimmed output KiB'],
              [[w, s, *[kib(one(merge_census, width=w, gp=10, shape=s, windows=8), f) for f in ['dense_input_bytes', 'trimmed_input_bytes', 'trimmed_output_bytes']]]
               for w in ['u64', 'u32'] for s in ['constant', 'lognormal', 'log_uniform', 'full']])
    doc.table(['Width', 'Shape', 'Current native', 'Best full-size method', 'Best full-size', 'Prepared trimmed', 'Prepare inputs', 'Estimated uses to amortize'], trimming_rows(merge, case))
    figure(*[f'merge/{phase}-{w}' for phase in ['kernel', 'fresh_merge', 'prepare'] for w in ['u64', 'u32']])

    doc.heading('Cumulative aggregation and repeated reads', 3, 'cumulative-aggregation')
    doc.table(['Counters', 'Eight-window shape', 'Sequential µs', 'Balanced µs', 'Dense adapter µs'],
              [[w, s, *[f"{float(one(analytics, width=w, shape=s, windows=8, method=m, reports=0)['median_ns'])/1000:.2f}" for m in ['left_fold', 'balanced', 'dense_adapter']]]
               for w in ['u64', 'u32'] for s in ['shared8', 'shared2048', 'shifted2048']])
    cell = lambda w, s, m: one(am, width=w, shape=s, windows=8, method=m)
    doc.table(['Width', 'Shape', 'Input bytes', 'Sequential peak B', 'Balanced peak B', 'Dense peak B'],
              [[w, s, cell(w, s, 'left_fold')['input_requested'], *[cell(w, s, m)['peak_requested'] for m in ['left_fold', 'balanced', 'dense_adapter']]]
               for w in ['u64', 'u32'] for s in ['shared8', 'shared2048', 'shifted2048']])
    figure('analytics/01-merge-time', 'analytics/02-merge-memory', 'analytics/03-transform-and-read', 'analytics/04-downsample', '11-read-architecture')

    doc.heading('Owned merge: checked_sum', 3, 'owned-merge')
    doc.note('The CSV files call checked_sum "fused", its name while it was a prototype.')
    pick = lambda w, report, m: float(one(owned, width=w, gp=10, max_power=30, windows=8, shape='clustered', report=report, method=m)['median_ns'])/1000
    doc.table(['Counters', 'Operation', 'checked_sum µs', 'Scalar owned µs', 'Clone-first µs'],
              [['u'+w, 'merge + five quantiles' if r == 'true' else 'merge', *[f'{pick(w, r, m):.2f}' for m in ['fused', 'owned', 'pairwise_clone']]] for w in ['32', '64'] for r in ['false', 'true']])
    rows = []
    for w in ['32', '64']:
        for gp, power, label in [(0, 1, '2 buckets'), (0, 7, '8 buckets'), (7, 30, '3,072 buckets'), (10, 30, '21,504 buckets')]:
            for r in ['false', 'true']:
                spans = [[float(x['ratio']) for x in select(ratios, width=w, gp=gp, max_power=power, report=r, baseline=base)] for base in ['owned', 'pairwise_clone']]
                rows.append(['u'+w, label, 'merge + report' if r == 'true' else 'merge', *[f'{min(v):.3f}–{max(v):.3f}' for v in spans]])
    doc.table(['Counters', 'Geometry', 'Operation', 'checked_sum / scalar range', 'checked_sum / clone-first range'], rows)
    figure(*[f'owned-merge/native-u{w}-{k}' for w in ['32', '64'] for k in ['merge', 'report']])

    # ------------------------------------------------------------ appendix
    doc.heading('Retained size and capacity', 2, 'capacity')
    doc.note('Ten occupied input buckets, one observation each. Capacity counts are plain division; they leave out the application, allocator overhead and construction peaks.')
    rows = []
    for gp in [4, 10]:
        for impl in ['iop_dense64', 'hdr_packed', 'iop_sparse64', 'iop_cumulative32', 'dds_dense', 'dds_sparse', 'otel_matched', 'openhistogram', 'openhistogram_fast']:
            for m in select(memory, implementation=impl, shape='occupancy', gp=gp, nnz=10, count_per_bucket=1)[:1]:
                size = int(m['object_bytes'])+int(m['retained_heap_bytes'])
                rows.append([f'gp{gp}', NAMES[impl], size, *(budget//size for budget in [64*1024, 1024*1024, 16*1024*1024])])
    doc.table(['Profile', 'Representation', 'Bytes/histogram', '64 KiB budget', '1 MiB budget', '16 MiB budget'], rows)
    doc.heading('Checked-merge input storage', 2, 'merge-storage')
    fields = ['width', 'gp', 'shape', 'windows', 'dense_input_bytes', 'trimmed_input_bytes', 'trimmed_output_bytes']
    doc.table(['Width', 'gp', 'Shape', 'Windows', 'Dense inputs B', 'Trimmed inputs B', 'Trimmed output B'], [[r[k] for k in fields] for r in merge_census])
    doc.heading('All reporting API cases', 2, 'reporting-api-cases')
    doc.table(['Width', 'gp', 'Shape', 'Method', 'Query', 'Median µs', '95% interval µs'],
              [[r['width'], r['gp'], r['shape'], r['method'], r['query'], us(r), f"{float(r['ci95_low_ns'])/1000:.3f}–{float(r['ci95_high_ns'])/1000:.3f}"] for r in reuse])
    return doc

def rejected_rows(audit, audit_all):
    result = []
    for impl, name, rows in [('otel_adaptive', 'accuracy-all.csv', audit_all), ('dds_collapsing_2048', 'accuracy.csv', audit)]:
        for gp in sorted({int(r['gp']) for r in rows if r['implementation'] == impl}):
            cells = select(rows, implementation=impl, gp=gp)
            outside = sum(r['estimate'] == '' or float(r['relative_error_native']) > 2.0**-gp for r in cells)
            errors = [float(r['relative_error_native']) for r in cells if r['estimate']]
            scales = sorted({int(r['otel_scale']) for r in cells if r.get('otel_scale')})
            result.append([f'{impl} at gp{gp}', name, len(cells), outside, f'{max(errors):.3g}', ' / '.join(map(str, scales)) or '—'])
    return result

def trimming_rows(merge, case):
    labels = {'native_checked': 'Current checked merge', 'reduced_checked': 'Overflow-flag reduction', 'owned_checked': 'Owned dense sum', 'carry_checked': 'Carry-bit reduction',
              'blocked_checked': 'Blocked bulk', 'bulk_checked': 'Bucket-wise bulk'}
    rows = []
    for w in ['u64', 'u32']:
        for shape in ['constant', 'lognormal', 'log_uniform', 'full']:
            method, best = min(((m, case(w, m, shape=shape)) for m in labels), key=lambda x: x[1])
            trimmed, prepare = case(w, 'trimmed_checked', shape=shape), case(w, 'trim_prepare', 'prepare', shape)
            uses = math.ceil(prepare/(best-trimmed)) if best > trimmed else 'No saving'
            rows.append([w, shape, f"{case(w, 'native_checked', shape=shape)/1000:.2f}", labels[method], *[f'{v/1000:.2f}' for v in [best, trimmed, prepare]], uses])
    return rows

CAPABILITIES = [
    ['histogram dense u32/u64', 'Clone, transfer ownership, or convert to sparse/cumulative', 'reset() preserves counter storage', 'checked_add_assign() reuses destination; checked_sum() creates an owned batch result'],
    ['histogram atomic u32/u64', 'load_into() / drain_into() fill an existing dense destination', 'drain_into() reuses recorder and output storage', 'checked_add_assign() merges dense snapshots in place'],
    ['histogram sparse/cumulative snapshots', 'Separate retained data; owned snapshots support cloning', 'Not mutable recorders; reset generally unnecessary', 'Native checked merge and downsample; outputs allocate'],
    ['HDR dense: release and candidate', 'Clone or transfer ownership; separate Recorder/SyncHistogram architecture available', 'Native reset() preserves counter storage', 'Native in-place add()'],
    ['Pinned HDR packed candidate', 'Ownership transfer works; no native Clone', 'No native reset; construct a replacement recorder', 'No native merge'],
    ['DDSketch canonical dense', 'Clone or transfer ownership', 'Native clear retains Vec capacity; later lower-index prepending may allocate', 'Native in-place merge; caller must match mapping/alpha'],
    ['DDSketch canonical sparse', 'Clone or transfer ownership', 'Native clear releases BTreeMap nodes; later inserts allocate', 'Native in-place merge; caller must match mapping/alpha'],
]
