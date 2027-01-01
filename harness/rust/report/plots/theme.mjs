// Chart theme shared by every figure in the study. Hues follow the Rezolus
// viewer's chart palette (Tailwind-family blue, orange, teal, pink, amber,
// green) at the 600/700 steps for a light surface. Color encodes the design
// family and never the rank: h2histogram recorders are blue, its snapshots
// teal and green, HdrHistogram is orange with the packed candidate in amber,
// DDSketch is pink, the OpenTelemetry SDK purple and OpenHistogram red.
// Variants of one implementation are lighter tints,
// batch-API rows are hatched, and line series carry distinct markers.
//
// In token mode every color is emitted as a CSS custom property so the SVG
// follows the host page's light and dark themes when inlined.

export const HEX = {
  blue: '#2563eb', orange: '#ea580c', teal: '#0d9488', pink: '#db2777', amber: '#a16207',
  green: '#16a34a', purple: '#7c3aed', red: '#dc2626', grey: '#6b7280',
};
export const DARK = {
  blue: '#3b82f6', orange: '#f97316', teal: '#14b8a6', pink: '#ec4899', amber: '#ca8a04',
  green: '#22c55e', purple: '#8b5cf6', red: '#ef4444', grey: '#8b949e',
};
export const FURNITURE = { ink: '#171D22', ink2: '#50565c', ink3: '#626970', grid: '#c6cbd0', surface: '#ffffff' };
export const TOKENS = { ink: 'var(--ink)', ink2: 'var(--ink-2)', ink3: 'var(--ink-3)', grid: 'var(--grid)', surface: 'var(--surface)' };

export function tint(hex, amount = .38) {
  const ch = [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16));
  return '#' + ch.map(v => Math.round(v + (255 - v) * amount).toString(16).padStart(2, '0')).join('');
}

export function palette(tokens) {
  const c = {}, t = {};
  for (const k of Object.keys(HEX)) {
    c[k] = tokens ? `var(--c-${k})` : HEX[k];
    t[k] = tokens ? `var(--c-${k}-t)` : tint(HEX[k]);
  }
  return { c, t, f: tokens ? TOKENS : FURNITURE, tokens };
}

// implementation -> [hue, tinted?]
export const FAMILY = {
  iop_dense64: ['blue', 0], iop_dense32: ['blue', 1],
  hdr_release: ['orange', 0], hdr_pr_dense: ['orange', 1], hdr_packed: ['amber', 0],
  hdr_release_batch: ['orange', 0], hdr_pr_batch: ['orange', 1],
  iop_sparse64: ['teal', 0], iop_cumulative64: ['green', 0], iop_cumulative32: ['green', 1],
  local_iop: ['blue', 0], atomic_shared: ['teal', 0], atomic_sharded: ['teal', 1],
  mutex_iop: ['green', 0], mutex_hdr: ['orange', 0], mutex_packed: ['amber', 0],
  immutable_cumulative32: ['green', 0],
  dds_dense: ['pink', 0], dds_sparse: ['pink', 1],
  mutex_dds_dense: ['pink', 0], mutex_dds_sparse: ['pink', 1],
  immutable_dds_dense: ['pink', 0], immutable_dds_sparse: ['pink', 1],
  otel_matched: ['purple', 0], otel_adaptive: ['purple', 1],
  otel_matched_export: ['purple', 0], otel_adaptive_export: ['purple', 1],
  otel_matched_series: ['purple', 0], otel_adaptive_series: ['purple', 1],
  shared_otel: ['purple', 0], immutable_otel_export: ['purple', 0],
  openhistogram: ['red', 0], openhistogram_fast: ['red', 1],
  mutex_oh: ['red', 0], immutable_oh: ['red', 0],
  cumulative64_map: ['blue', 0], cumulative64_scalar: ['teal', 0], cumulative64_buffer: ['green', 0],
  cumulative32_map: ['blue', 1], cumulative32_scalar: ['teal', 1], cumulative32_buffer: ['green', 1],
  left_fold: ['blue', 0], balanced: ['teal', 0], dense_adapter: ['orange', 0], query_only: ['amber', 0],
  direct_downsample: ['blue', 0], dense_downsample: ['orange', 0], input_baseline: ['grey', 0],
  retain: ['blue', 0], compact: ['teal', 0],
  native_checked: ['blue', 0], reduced_checked: ['teal', 0], owned_checked: ['grey', 0], carry_checked: ['pink', 0],
  blocked_checked: ['amber', 0], bulk_checked: ['orange', 0], trimmed_checked: ['green', 0], trim_prepare: ['green', 0],
};
export function colorOf(p, key) {
  const [hue, tinted] = FAMILY[key] || ['grey', 0];
  return tinted ? p.t[hue] : p.c[hue];
}
export const HATCHED = key => /_batch$/.test(key);

export const LABELS = {
  iop_dense64: 'iop dense u64', iop_dense32: 'iop dense u32',
  hdr_release: 'HDR 7.6.0 dense', hdr_pr_dense: 'HDR PR dense',
  hdr_release_batch: 'HDR 7.6.0 dense, batch API', hdr_pr_batch: 'HDR PR dense, batch API',
  hdr_packed: 'HDR PR packed', iop_sparse64: 'iop sparse u64',
  iop_cumulative64: 'iop cumulative u64', iop_cumulative32: 'iop cumulative u32',
  local_iop: 'Per-writer local iop', atomic_shared: 'Shared iop atomic',
  atomic_sharded: 'Per-writer iop atomics', mutex_iop: 'Shared iop + mutex',
  mutex_hdr: 'Shared HDR + mutex', mutex_packed: 'Shared packed + mutex',
  immutable_cumulative32: 'Immutable cumulative u32',
  dds_dense: 'DDSketch canonical dense', dds_sparse: 'DDSketch canonical sparse',
  mutex_dds_dense: 'Shared DDSketch dense + mutex', mutex_dds_sparse: 'Shared DDSketch sparse + mutex',
  immutable_dds_dense: 'Immutable DDSketch dense', immutable_dds_sparse: 'Immutable DDSketch sparse',
  otel_matched: 'OTel SDK matched', otel_adaptive: 'OTel SDK adaptive 160',
  otel_matched_export: 'OTel matched export', otel_adaptive_export: 'OTel adaptive export',
  otel_matched_series: 'OTel matched (series)', otel_adaptive_series: 'OTel adaptive (series)',
  openhistogram: 'OpenHistogram', openhistogram_fast: 'OpenHistogram fast index',
  shared_otel: 'Shared OTel instrument', mutex_oh: 'Shared OpenHistogram + mutex',
  immutable_otel_export: 'Immutable OTel export', immutable_oh: 'Immutable OpenHistogram',
};
// Display order for bar charts that list implementations.
export const ORDER = Object.keys(LABELS);

// One marker per series, fixed across charts, so line identity never rests on hue alone.
const P = {
  plus: 'path://M-1,-4 L1,-4 L1,-1 L4,-1 L4,1 L1,1 L1,4 L-1,4 L-1,1 L-4,1 L-4,-1 L-1,-1 Z',
  cross: 'path://M-3,-4 L-4,-3 L-1,0 L-4,3 L-3,4 L0,1 L3,4 L4,3 L1,0 L4,-3 L3,-4 L0,-1 Z',
  star: 'path://M0,-4 L1.2,-1.2 L4,-1 L1.9,0.9 L2.5,4 L0,2.3 L-2.5,4 L-1.9,0.9 L-4,-1 L-1.2,-1.2 Z',
  hex: 'path://M0,-4 L3.5,-2 L3.5,2 L0,4 L-3.5,2 L-3.5,-2 Z',
  down: 'path://M-4,-3 L4,-3 L0,4 Z',
};
export const MARK = {
  iop_dense64: 'circle', iop_dense32: 'rect', hdr_release: 'triangle', hdr_pr_dense: P.down, hdr_packed: 'diamond',
  iop_sparse64: P.plus, iop_cumulative64: P.cross, iop_cumulative32: P.star, dds_dense: 'diamond', dds_sparse: P.hex,
  local_iop: 'circle', atomic_shared: 'rect', atomic_sharded: 'triangle', mutex_iop: P.down, mutex_hdr: 'diamond',
  mutex_packed: P.plus, mutex_dds_dense: 'diamond', mutex_dds_sparse: P.hex,
  immutable_cumulative32: P.cross, immutable_dds_dense: 'diamond', immutable_dds_sparse: P.hex,
  otel_matched: 'triangle', otel_adaptive: 'rect', otel_matched_export: 'triangle', otel_adaptive_export: 'rect',
  otel_matched_series: P.star, otel_adaptive_series: P.cross,
  openhistogram: 'circle', openhistogram_fast: P.down,
  shared_otel: 'triangle', mutex_oh: 'circle', immutable_otel_export: 'triangle', immutable_oh: 'circle',
};
export const SYMBOLS = ['circle', 'rect', 'triangle', 'diamond', P.plus, P.cross, P.star, P.hex];

export const FONT_MONO = "'IBM Plex Mono', ui-monospace, Menlo, monospace";
export const FONT_SANS = "'IBM Plex Sans', system-ui, sans-serif";

export function decal(p) {
  return { symbol: 'rect', dashArrayX: [1, 0], dashArrayY: [2, 5], rotation: Math.PI / 4, color: p.tokens ? 'var(--surface)' : 'rgba(255,255,255,.7)' };
}
