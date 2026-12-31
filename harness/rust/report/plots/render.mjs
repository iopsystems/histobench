#!/usr/bin/env node
// Render every static figure of the study from its summary CSVs with Apache
// ECharts in pure Node (server-side SVG; no browser). Usage:
//
//   node report/plots/render.mjs <results> [--tokens] [--suite primary,retention,...] [--out DIR]
//
// Figures land in <results>/figures, <results>/retention/figures, ... with the names
// the markdown and HTML renderers reference. --tokens emits CSS custom
// properties instead of hex colors, for inlining into a themed page.
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import { palette, colorOf, HATCHED, LABELS, ORDER, MARK, SYMBOLS, FONT_MONO, FONT_SANS, decal } from './theme.mjs';

// ECharts sniffs `navigator`/`window` to decide it is in a browser; Node 21+ defines navigator.
delete globalThis.navigator; delete globalThis.window;
const require = createRequire(import.meta.url);
const ECHARTS_FILE = path.join(path.dirname(fileURLToPath(import.meta.url)), '../../vendor/charts/echarts-5.4.3.min.js');
const echarts = require(ECHARTS_FILE);

const args = process.argv.slice(2);
const flag = (name, dflt) => { const i = args.indexOf(name); return i < 0 ? dflt : (args[i + 1] && !args[i + 1].startsWith('--') ? args[i + 1] : true); };
const positional = args.filter((a, i) => !a.startsWith('--') && !(i > 0 && ['--out', '--suite'].includes(args[i - 1])));
const KIT = path.resolve(positional[0] || '.');
const TOKENS = args.includes('--tokens');
const OUT = flag('--out', null);
const SUITES = String(flag('--suite', 'primary,retention,analytics,merge,native,reporting')).split(',');
const P = palette(TOKENS);
const sha = file => crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex');

// ---------------------------------------------------------------- data helpers
function csv(file) {
  const text = fs.readFileSync(file, 'utf8');
  const rows = []; let row = [], field = '', q = false;
  for (let i = 0; i < text.length; i++) {
    const ch = text[i];
    if (q) { if (ch === '"') { if (text[i + 1] === '"') { field += '"'; i++; } else q = false; } else field += ch; }
    else if (ch === '"') q = true;
    else if (ch === ',') { row.push(field); field = ''; }
    else if (ch === '\n' || ch === '\r') { if (ch === '\r' && text[i + 1] === '\n') i++; row.push(field); field = ''; if (row.length > 1 || row[0] !== '') rows.push(row); row = []; }
    else field += ch;
  }
  if (field !== '' || row.length) { row.push(field); rows.push(row); }
  const [head, ...body] = rows;
  return body.map(r => Object.fromEntries(head.map((h, i) => [h, r[i]])));
}
const where = (rows, cond) => rows.filter(r => Object.entries(cond).every(([k, v]) => r[k] === String(v)));
const one = (rows, cond) => { const f = where(rows, cond); if (f.length !== 1) throw new Error(`expected one row for ${JSON.stringify(cond)}, got ${f.length}`); return f[0]; };
const num = v => Number(v);
const median = a => { const s = [...a].sort((x, y) => x - y); const m = s.length >> 1; return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2; };
const sup = { 7: '⁷', 10: '¹⁰' };

// ---------------------------------------------------------------- figure helpers
function layout({ width, height, rows, cols, top = 64, bottom = 64, left = 64, right = 20, hgap = 64, vgap = 76, labelWidth = 0 }) {
  const w = (width - left - right - hgap * (cols - 1)) / cols, h = (height - top - bottom - vgap * (rows - 1)) / rows;
  const panels = [];
  for (let r = 0; r < rows; r++) for (let c = 0; c < cols; c++) {
    const x = left + c * (w + hgap) + labelWidth, y = top + r * (h + vgap);
    panels.push({ left: x, top: y, width: w - labelWidth, height: h, right: x + w - labelWidth, bottom: y + h });
  }
  return panels;
}
const text = (s, x, y, extra = {}) => ({ type: 'text', left: x, top: y, silent: true, style: { text: s, fontFamily: FONT_MONO, fontSize: 10, fill: P.f.ink3, ...extra.style }, ...extra });

class Figure {
  constructor(name, { width, height, title, guide = 'Lower is better' }) {
    Object.assign(this, { name, width, height, title, guide });
    this.grid = []; this.xAxis = []; this.yAxis = []; this.series = []; this.titles = []; this.graphic = []; this.legend = null;
    if (title) this.titles.push({ text: title, left: 'center', top: 10, textStyle: { fontFamily: FONT_MONO, fontSize: 12.5, fontWeight: 600, color: P.f.ink2 } });
    this.graphic.push(text('PILOT RUN · synthetic inputs · one host · see methodology before generalizing', 8, height - 16, { style: { fontSize: 8.5, fill: P.f.ink3 } }));
  }
  panel(rect, { title, subtitle, xAxis, yAxis, guide = this.guide }) {
    const i = this.grid.length;
    this.grid.push({ left: rect.left, top: rect.top, width: rect.width, height: rect.height, containLabel: false });
    const axisBase = {
      gridIndex: i, axisLine: { show: false }, axisTick: { show: false },
      axisLabel: { fontFamily: FONT_MONO, fontSize: 9, color: P.f.ink3, hideOverlap: true },
      nameTextStyle: { fontFamily: FONT_MONO, fontSize: 9.5, color: P.f.ink2 },
      splitLine: { show: true, lineStyle: { color: P.f.grid, type: [1, 3], width: .8 } },
    };
    this.xAxis.push({ ...axisBase, nameLocation: 'middle', nameGap: 26, ...xAxis });
    this.yAxis.push({ ...axisBase, nameLocation: 'middle', nameGap: 46, ...yAxis });
    if (title) this.titles.push({ text: title, left: rect.left + rect.width / 2, top: rect.top - (subtitle ? 54 : 38), textAlign: 'center', textStyle: { fontFamily: FONT_MONO, fontSize: 10.5, fontWeight: 600, color: P.f.ink2 } });
    if (subtitle) this.titles.push({ text: subtitle, left: rect.left + rect.width / 2, top: rect.top - 36, textAlign: 'center', textStyle: { fontFamily: FONT_MONO, fontSize: 9.5, fontWeight: 'normal', color: P.f.ink3 } });
    if (guide) this.graphic.push(text(guide, rect.left, rect.top - 18, { style: { fontFamily: FONT_SANS, fontSize: 9.5, fill: P.f.ink3 } }));
    return i;
  }
  add(series) { this.series.push(series); }
  legendAt(names, { bottom = 14, left = 'center', icons } = {}) {
    this.legend = { data: names.map((n, i) => (icons && icons[i] ? { name: n, icon: icons[i] } : n)), bottom, left, width: this.width - 48, itemWidth: 16, itemHeight: 9, itemGap: 22,
      textStyle: { fontFamily: FONT_MONO, fontSize: 9.5, color: P.f.ink2, padding: [0, 0, 0, 2] } };
  }
  option() {
    return { animation: false, backgroundColor: 'transparent', textStyle: { fontFamily: FONT_MONO, color: P.f.ink2 }, title: this.titles, grid: this.grid, xAxis: this.xAxis, yAxis: this.yAxis, series: this.series, graphic: this.graphic, ...(this.legend ? { legend: this.legend } : {}) };
  }
  svg() {
    const chart = echarts.init(null, null, { renderer: 'svg', ssr: true, width: this.width, height: this.height });
    chart.setOption(this.option());
    let out = chart.renderToSVGString();
    chart.dispose();
    return out;
  }
}

// Error whiskers as a custom series over an existing axis pair. points: [{cat, value, lo, hi, offset}] (offset px along the category axis).
function whiskers(fig, gi, points, { horizontal, labels = false }) {
  fig.add({
    type: 'custom', xAxisIndex: gi, yAxisIndex: gi, silent: true, z: 5,
    encode: horizontal ? { x: [1, 2, 3], y: 0 } : { x: 0, y: [1, 2, 3] },
    data: points.map(p => [p.cat, p.value, p.lo, p.hi, p.offset || 0]),
    renderItem(params, api) {
      const cat = api.value(0), value = api.value(1), lo = api.value(2), hi = api.value(3), off = api.value(4);
      const stroke = { stroke: P.f.ink3, lineWidth: .9, opacity: .9 };
      const children = [];
      if (horizontal && labels) {
        const e = api.coord([Math.max(hi, value), cat]);
        children.push({ type: 'text', style: { text: value.toFixed(2), x: e[0] + 6, y: e[1] + off, textVerticalAlign: 'middle', fontFamily: FONT_MONO, fontSize: 8.5, fill: P.f.ink2 } });
      }
      if (!(hi > lo)) return children.length ? { type: 'group', children } : null;
      if (horizontal) {
        const a = api.coord([lo, cat]), b = api.coord([hi, cat]); const y = a[1] + off;
        return { type: 'group', children: [...children,
          { type: 'line', shape: { x1: a[0], y1: y, x2: b[0], y2: y }, style: stroke },
          { type: 'line', shape: { x1: a[0], y1: y - 3, x2: a[0], y2: y + 3 }, style: stroke },
          { type: 'line', shape: { x1: b[0], y1: y - 3, x2: b[0], y2: y + 3 }, style: stroke }] };
      }
      const a = api.coord([cat, lo]), b = api.coord([cat, hi]); const x = a[0] + off;
      return { type: 'group', children: [
        { type: 'line', shape: { x1: x, y1: a[1], x2: x, y2: b[1] }, style: stroke },
        { type: 'line', shape: { x1: x - 3, y1: a[1], x2: x + 3, y2: a[1] }, style: stroke },
        { type: 'line', shape: { x1: x - 3, y1: b[1], x2: x + 3, y2: b[1] }, style: stroke }] };
    },
  });
}

// Horizontal bars, one per category, colored per item. items: [{label, key, value, lo, hi}]
function barh(fig, rect, { title, subtitle, items, xName, guide, log = false, labels = false }) {
  const gi = fig.panel(rect, { title, subtitle, guide,
    xAxis: { type: log ? 'log' : 'value', name: xName, min: log ? undefined : 0 },
    yAxis: { type: 'category', inverse: true, data: items.map(i => i.label), splitLine: { show: false }, axisLabel: { fontFamily: FONT_MONO, fontSize: 9, color: P.f.ink2 } } });
  if (log) {
    // ECharts anchors log-axis bars at an arbitrary baseline; draw them from a decade floor instead.
    const floor = Math.pow(10, Math.floor(Math.log10(Math.min(...items.map(i => Math.min(i.value, i.lo || i.value)).filter(v => v > 0)))));
    fig.xAxis[gi].min = floor;
    const band = rect.height / Math.max(items.length, 1), bh = band * .56;
    fig.add({ type: 'custom', xAxisIndex: gi, yAxisIndex: gi, silent: true, encode: { x: 1, y: 0 },
      data: items.map((it, k) => [k, it.value, k]),
      renderItem(params, api) {
        const k = api.value(0), v = api.value(1), it = items[api.value(2)];
        const a = api.coord([floor, k]), b = api.coord([v, k]);
        return { type: 'rect', shape: { x: a[0], y: a[1] - bh / 2, width: Math.max(b[0] - a[0], 1), height: bh }, style: { fill: colorOf(P, it.key) } };
      } });
  } else {
    fig.add({ type: 'bar', xAxisIndex: gi, yAxisIndex: gi, barWidth: '56%', silent: true,
      data: items.map(i => ({ value: i.value, itemStyle: { color: colorOf(P, i.key), ...(HATCHED(i.key) ? { decal: decal(P) } : {}) } })) });
  }
  whiskers(fig, gi, items.map((it, k) => ({ cat: k, value: it.value, lo: it.lo, hi: it.hi })), { horizontal: true, labels });
  if (labels) fig.xAxis[gi].max = v => v.max * 1.3;
  return gi;
}

// Grouped bars (vertical or horizontal). groups: [{name, color, values:[{value,lo,hi}]}] aligned with categories.
function groupedBars(fig, rect, { title, categories, groups, xName, yName, horizontal = false, log = false, guide, barWidth, gap = .25, legend = true, labels = false }) {
  const n = groups.length;
  const catAxis = { type: 'category', data: categories, splitLine: { show: false }, axisLabel: { fontFamily: FONT_MONO, fontSize: 9, color: P.f.ink2, interval: 0 } };
  const valAxis = { type: log ? 'log' : 'value', min: log ? undefined : 0 };
  const gi = fig.panel(rect, { title, guide,
    xAxis: horizontal ? { ...valAxis, name: xName } : { ...catAxis, name: xName },
    yAxis: horizontal ? { ...catAxis, inverse: true, name: yName } : { ...valAxis, name: yName } });
  const band = (horizontal ? rect.height : rect.width) / categories.length;
  const bw = barWidth || Math.min(28, (band * .72) / (n + (n - 1) * gap));
  if (log) {
    const all = groups.flatMap(g => g.values.map(v => v.value)).filter(v => v > 0);
    const floor = Math.pow(10, Math.floor(Math.log10(Math.min(...all))));
    (horizontal ? fig.xAxis : fig.yAxis)[gi].min = floor;
  }
  groups.forEach((g, k) => {
    const offset = (k - (n - 1) / 2) * bw * (1 + gap);
    if (log) {
      const floor = (horizontal ? fig.xAxis : fig.yAxis)[gi].min;
      fig.add({ type: 'custom', name: g.name, xAxisIndex: gi, yAxisIndex: gi, silent: true, itemStyle: { color: g.color }, color: g.color,
        encode: horizontal ? { x: 1, y: 0 } : { x: 0, y: 1 }, data: g.values.map((v, c) => [c, v.value]),
        renderItem(params, api) {
          const c = api.value(0), v = api.value(1);
          const a = horizontal ? api.coord([floor, c]) : api.coord([c, floor]), b = horizontal ? api.coord([v, c]) : api.coord([c, v]);
          const shape = horizontal ? { x: a[0], y: a[1] + offset - bw / 2, width: b[0] - a[0], height: bw } : { x: a[0] + offset - bw / 2, y: b[1], width: bw, height: a[1] - b[1] };
          return { type: 'rect', shape, style: { fill: g.color } };
        } });
      whiskers(fig, gi, g.values.map((v, c) => ({ cat: c, value: v.value, lo: v.lo, hi: v.hi, offset })), { horizontal });
      return;
    }
    fig.add({ type: 'bar', name: g.name, xAxisIndex: gi, yAxisIndex: gi, barWidth: bw, barGap: `${gap * 100}%`, silent: true,
      itemStyle: { color: g.color, ...(g.hatched ? { decal: decal(P) } : {}) },
      ...(labels ? { label: { show: true, position: horizontal ? 'right' : 'top', fontFamily: FONT_MONO, fontSize: 8.5, color: P.f.ink2, formatter: ({ value }) => (Array.isArray(value) ? value[1] : value).toFixed(2) } } : {}),
      data: g.values.map(v => v.value) });
    whiskers(fig, gi, g.values.map((v, c) => ({ cat: c, value: v.value, lo: v.lo, hi: v.hi, offset })), { horizontal });
  });
  if (legend) fig.legendAt(groups.map(g => g.name));
  return gi;
}

// Line series over a category or log x axis. series: [{name, key?, color, symbol, dashed?, points:[{x,y,lo,hi}]}]
function lines(fig, rect, { title, series, xName, yName, xType = 'category', xCategories, yLog = false, guide, yMin, yMax, xLog = false }) {
  const cats = xCategories || [...new Set(series.flatMap(s => s.points.map(p => p.x)))].sort((a, b) => a - b);
  const gi = fig.panel(rect, { title, guide,
    xAxis: xType === 'category' ? { type: 'category', data: cats.map(String), boundaryGap: true, name: xName, axisLabel: { fontFamily: FONT_MONO, fontSize: 9, color: P.f.ink3, interval: 0 } } : { type: xLog ? 'log' : 'value', name: xName },
    yAxis: { type: yLog ? 'log' : 'value', name: yName, min: yMin, max: yMax } });
  for (const s of series) {
    fig.add({ type: 'line', name: s.name, xAxisIndex: gi, yAxisIndex: gi, silent: true, symbol: s.symbol || 'circle', symbolSize: 7, showAllSymbol: true,
      lineStyle: { width: 1.6, color: s.color, type: s.dashed ? [5, 4] : 'solid' }, itemStyle: { color: s.color, borderColor: P.f.surface, borderWidth: 1.2 },
      data: s.points.map(p => (xType === 'category' ? [String(p.x), p.y] : [p.x, p.y])) });
    if (s.points.some(p => p.hi > p.lo)) whiskers(fig, gi, s.points.map(p => ({ cat: xType === 'category' ? cats.indexOf(p.x) : p.x, value: p.y, lo: p.lo, hi: p.hi })), { horizontal: false });
  }
  return gi;
}
const refLine = (fig, gi, value, { horizontal = true, color, dashed = true, name } = {}) => fig.add({ type: 'line', xAxisIndex: gi, yAxisIndex: gi, silent: true, symbol: 'none', name, data: [], itemStyle: { color: color || P.f.ink3 }, lineStyle: { color: color || P.f.ink3, type: dashed ? [5, 4] : 'solid' },
  markLine: { silent: true, symbol: 'none', label: { show: false }, lineStyle: { color: color || P.f.ink3, width: 1, type: dashed ? [5, 4] : 'solid' }, data: [horizontal ? { yAxis: value } : { xAxis: value }] } });

// ---------------------------------------------------------------- output
const written = {};
function emit(dir, fig) {
  const figures = path.join(OUT ? path.resolve(OUT, path.relative(KIT, dir)) : dir, 'figures'); fs.mkdirSync(figures, { recursive: true });
  const file = path.join(figures, `${fig.name}.svg`);
  fs.writeFileSync(file, fig.svg());
  (written[dir] ||= []).push(file);
}
function record(dir, inputs) {
  const figures = path.join(OUT ? path.resolve(OUT, path.relative(KIT, dir)) : dir, 'figures');
  const gen = { renderer: 'plots/render.mjs', echarts: echarts.version, node: process.version, tokens: TOKENS,
    script_sha256: sha(new URL(import.meta.url).pathname), theme_sha256: sha(path.join(path.dirname(new URL(import.meta.url).pathname), 'theme.mjs')), echarts_sha256: sha(ECHARTS_FILE),
    input_sha256: Object.fromEntries(inputs.map(f => [path.relative(dir, f), sha(f)])),
    output_sha256: Object.fromEntries((written[dir] || []).map(f => [path.relative(path.dirname(figures), f), sha(f)])) };
  fs.writeFileSync(path.join(figures, 'generation.json'), JSON.stringify(gen, null, 2) + '\n');
}

// ---------------------------------------------------------------- primary suite
// Three precision profiles. gp4 is the coarse 10% ceiling, the only one
// OpenHistogram's fixed decimal geometry can meet; gp7 and gp10 are the
// original two. OTel matched uses scale = gp. Adaptive OTel has no configured
// error bound and is not a candidate (see the report's rejected appendix).
const SIG = { 4: 1, 7: 2, 10: 3 };
const SUPS = { 4: '⁴', 7: '⁷', 10: '¹⁰' };
const profile = gp => `HDR ${SIG[gp]} · DDS α=2⁻${SUPS[gp]} · OTel scale ${gp}${gp === 4 ? ' · +OpenHistogram' : ''}`;
function primary(dir) {
  const summary = csv(path.join(dir, 'summary.csv')), memory = csv(path.join(dir, 'memory.csv'));
  const stat = (cond) => where(summary, cond).map(r => ({ ...r, value: num(r.median), lo: num(r.bootstrap95_low), hi: num(r.bootstrap95_high) }));
  const kib = r => (num(r.object_bytes) + num(r.retained_heap_bytes)) / 1024;
  const impls = (rows) => ORDER.filter(i => rows.some(r => r.implementation === i));
  const present = series => series.filter(s => s.points.length);
  const GPS = [4, 7, 10];

  const bars = (operation, name, title, unit, divisor = 1) => {
    const counts = GPS.map(gp => impls(stat({ operation, shape: 'lognormal', gp })).length);
    const height = 150 + 19 * Math.max(...counts);
    const fig = new Figure(name, { width: 1296, height, title });
    const rects = layout({ width: 1296, height, rows: 1, cols: 3, top: 92, bottom: 56, left: 208, right: 24, hgap: 220 });
    GPS.forEach((gp, c) => {
      const rows = stat({ operation, shape: 'lognormal', gp });
      const items = impls(rows).map(i => { const r = rows.find(r => r.implementation === i); return { label: LABELS[i], key: i, value: r.value / divisor, lo: r.lo / divisor, hi: r.hi / divisor }; });
      barh(fig, rects[c], { title: `gp=${gp}`, subtitle: profile(gp), items, xName: `${unit} (lower is better)`, log: true });
    });
    emit(dir, fig);
  };
  bars('record_fresh', '01-recording', 'Update: recording into an empty, allocated histogram', 'ns / observation');
  bars('query5', '02-analytics-queries', 'Report: query five quantiles', 'µs / report', 1000);
  bars('snapshot_build', '03-conversion', 'Report: build and retire a retained snapshot or export', 'µs / snapshot', 1000);

  { // 04 speed vs memory scatter, coarse and fine profiles
    const fig = new Figure('04-speed-memory', { width: 864, height: 800, title: 'Phase tradeoffs: speed against retained memory', guide: 'Lower left is better' });
    const rects = layout({ width: 864, height: 800, rows: 2, cols: 2, top: 92, bottom: 150, left: 64, right: 24, hgap: 72, vgap: 110 });
    const names = [];
    [4, 10].forEach((gp, r) => {
      const mem = where(memory, { shape: 'lognormal', gp });
      [['record_fresh', 'Update: record cost', 'ns / observation'], ['query5', 'Report: query cost', 'ns / five-quantile report']].forEach(([op, title], c) => {
        const rows = stat({ operation: op, shape: 'lognormal', gp });
        const gi = fig.panel(rects[r * 2 + c], { title: `${title} · gp${gp}`, xAxis: { type: 'log', name: 'Retained KiB / histogram (object + allocated capacity)' }, yAxis: { type: 'log', name: c ? 'ns / five-quantile report' : 'ns / observation' } });
        for (const i of impls(rows)) {
          const m = mem.find(x => x.implementation === i); if (!m) continue;
          if (!names.includes(LABELS[i])) names.push(LABELS[i]);
          fig.add({ type: 'scatter', name: LABELS[i], xAxisIndex: gi, yAxisIndex: gi, silent: true, symbol: MARK[i] || 'circle', symbolSize: 10, itemStyle: { color: colorOf(P, i), borderColor: P.f.surface, borderWidth: 1 }, data: [[kib(m), rows.find(x => x.implementation === i).value]] });
        }
      });
    });
    fig.legendAt(names, { bottom: 12 });
    emit(dir, fig);
  }
  { // 05 memory against occupancy
    const fig = new Figure('05-memory-occupancy', { width: 864, height: 780, title: 'Retained memory against input occupancy' });
    const rects = layout({ width: 864, height: 780, rows: 2, cols: 2, top: 92, bottom: 130, left: 64, right: 24, hgap: 72, vgap: 110 });
    const keys = ['iop_dense64', 'iop_dense32', 'hdr_packed', 'iop_sparse64', 'iop_cumulative32', 'dds_dense', 'dds_sparse', 'otel_matched', 'openhistogram', 'openhistogram_fast'];
    const used = [];
    [4, 10].forEach((gp, r) => [1, 65536].forEach((count, c) => {
      const series = present(keys.map(i => ({ name: LABELS[i], color: colorOf(P, i), symbol: MARK[i], points: where(memory, { gp, shape: 'occupancy', count_per_bucket: count, implementation: i }).filter(x => num(x.nnz) > 0).sort((a, b) => num(a.nnz) - num(b.nnz)).map(x => ({ x: num(x.nnz), y: kib(x) })) })));
      series.forEach(s => used.includes(s.name) || used.push(s.name));
      lines(fig, rects[r * 2 + c], { title: `gp${gp} · ${count.toLocaleString('en-US')} observation${count === 1 ? '' : 's'} per populated bucket`, series, xType: 'value', xLog: true, yLog: true, xName: 'Input occupancy (h2/HDR buckets)', yName: 'Retained KiB / histogram' });
    }));
    fig.legendAt(used, { bottom: 10 });
    emit(dir, fig);
  }
  { // 06 memory peak
    const fig = new Figure('06-memory-peak', { width: 864, height: 760, title: 'Small-system budget: retained memory and transient construction cost, ten occupied buckets' });
    const rects = layout({ width: 864, height: 760, rows: 2, cols: 1, top: 92, bottom: 110, left: 120, right: 24, vgap: 150 });
    [4, 10].forEach((gp, r) => {
      const rows = where(memory, { gp, shape: 'occupancy', nnz: 10, count_per_bucket: 1 });
      const gi = groupedBars(fig, rects[r], { title: `gp${gp}`, categories: rows.map(x => LABELS[x.implementation]), log: true, yName: 'KiB', legend: r === 0,
        groups: [{ name: 'Retained object + heap', color: P.c.blue, values: rows.map(x => ({ value: kib(x) })) }, { name: 'Object + construction heap peak', color: P.t.blue, values: rows.map(x => ({ value: (num(x.object_bytes) + num(x.peak_heap_bytes)) / 1024 })) }] });
      fig.xAxis[gi].axisLabel = { ...fig.xAxis[gi].axisLabel, rotate: 24, interval: 0, fontSize: 8.5 };
    });
    emit(dir, fig);
  }
  { // 07 cardinality
    const fig = new Figure('07-cardinality', { width: 864, height: 780, title: 'Update bank experiment: 32,768 observations' });
    const rects = layout({ width: 864, height: 780, rows: 2, cols: 2, top: 92, bottom: 130, left: 64, right: 24, hgap: 72, vgap: 110 });
    const keys = ['iop_dense64', 'iop_dense32', 'hdr_release', 'hdr_packed', 'dds_dense', 'dds_sparse', 'otel_matched', 'otel_matched_series', 'openhistogram', 'openhistogram_fast'];
    const used = [];
    [4, 10].forEach((gp, r) => ['uniform', 'hot90'].forEach((route, c) => {
      const series = present(keys.map(i => ({ name: LABELS[i], color: colorOf(P, i), symbol: MARK[i], points: stat({ operation: 'bank_record', gp, shape: route, implementation: i }).sort((a, b) => num(a.bank) - num(b.bank)).map(x => ({ x: num(x.bank), y: x.value, lo: x.lo, hi: x.hi })) })));
      series.forEach(s => used.includes(s.name) || used.push(s.name));
      lines(fig, rects[r * 2 + c], { title: `gp${gp} · ${route === 'uniform' ? 'Uniform routing' : '90% routed to one hot histogram'}`, series, xName: 'Histograms in bank', yName: 'ns / recorded observation', yLog: true });
    }));
    fig.legendAt(used, { bottom: 10 });
    emit(dir, fig);
  }
  { // 08 amortization
    const fig = new Figure('08-amortization', { width: 864, height: 520, title: 'Accounting view: production + conversion + repeated analytics' });
    const rects = layout({ width: 864, height: 520, rows: 1, cols: 2, top: 92, bottom: 150, left: 72, right: 24, hgap: 80 });
    const keys = ['iop_dense64', 'hdr_release', 'hdr_packed', 'iop_cumulative32', 'iop_sparse64', 'dds_dense', 'dds_sparse', 'otel_matched', 'openhistogram', 'openhistogram_fast'];
    const used = [];
    [4, 10].forEach((gp, c) => {
      const series = present(keys.map(i => ({ name: LABELS[i], color: colorOf(P, i), symbol: MARK[i], points: stat({ operation: 'fresh_window', shape: 'lognormal', gp, implementation: i }).sort((a, b) => num(a.reports) - num(b.reports)).map(x => ({ x: num(x.reports), y: x.value / 1000, lo: x.lo / 1000, hi: x.hi / 1000 })) })));
      series.forEach(s => used.includes(s.name) || used.push(s.name));
      lines(fig, rects[c], { title: `gp${gp}`, series, yLog: true, xName: 'Five-quantile reports per completed window', yName: 'µs / complete fresh window' });
    });
    fig.legendAt(used, { bottom: 10 });
    emit(dir, fig);
  }
  { // 09 merge eight windows
    const counts = GPS.map(gp => impls(stat({ operation: 'analytics_merge8', shape: 'lognormal', gp })).length);
    const height = 260 + 2 * 19 * Math.max(...counts);
    const fig = new Figure('09-merge', { width: 1296, height, title: 'Analytics: native merging of eight completed windows' });
    const rects = layout({ width: 1296, height, rows: 2, cols: 3, top: 108, bottom: 56, left: 208, right: 24, hgap: 220, vgap: 108 });
    [['analytics_merge8', 'Merge only'], ['analytics_merge8_report', 'Merge + native five-quantile report']].forEach(([operation, title], r) => GPS.forEach((gp, c) => {
      const rows = stat({ operation, shape: 'lognormal', gp });
      if (!rows.length) throw new Error(`Missing native merge cases: ${operation}, gp${gp}`);
      const items = impls(rows).map(i => { const row = rows.find(x => x.implementation === i); return { label: LABELS[i], key: i, value: row.value / 1000, lo: row.lo / 1000, hi: row.hi / 1000 }; });
      barh(fig, rects[r * 3 + c], { title: `${title} · gp${gp}`, subtitle: profile(gp), items, xName: 'µs / operation', log: true });
    }));
    emit(dir, fig);
  }
  const archFile = path.join(dir, 'architecture-summary.csv');
  if (fs.existsSync(archFile)) {
    const arch = csv(archFile).map(r => ({ ...r, value: num(r.median), lo: num(r.bootstrap95_low), hi: num(r.bootstrap95_high) }));
    { // 10 write architecture
      const fig = new Figure('10-write-architecture', { width: 864, height: 780, title: 'Writer architectures, one histogram, no readers', guide: 'Higher is better' });
      const rects = layout({ width: 864, height: 780, rows: 2, cols: 2, top: 92, bottom: 130, left: 64, right: 24, hgap: 72, vgap: 110 });
      const keys = ['local_iop', 'atomic_shared', 'atomic_sharded', 'mutex_iop', 'mutex_hdr', 'mutex_packed', 'mutex_dds_dense', 'mutex_dds_sparse', 'shared_otel', 'mutex_oh'];
      const used = [];
      [4, 7].forEach((gp, r) => ['constant', 'lognormal'].forEach((shape, c) => {
        const series = present(keys.map(k => ({ name: LABELS[k], color: colorOf(P, k), symbol: MARK[k], points: where(arch, { gp, strategy: k, readers: 0, bank: 1, shape, metric: 'writes_per_s' }).sort((a, b) => num(a.writers) - num(b.writers)).map(x => ({ x: num(x.writers), y: x.value / 1e6, lo: x.lo / 1e6, hi: x.hi / 1e6 })) })));
        series.forEach(s => used.includes(s.name) || used.push(s.name));
        lines(fig, rects[r * 2 + c], { title: `gp${gp} · ${shape === 'constant' ? 'Single hot bucket' : 'Lognormal observations'}`, series, xName: 'Concurrent writer threads', yName: 'Million updates/s (aggregate)', yLog: true });
      }));
      fig.legendAt(used, { bottom: 10 });
      emit(dir, fig);
    }
    { // 11 read architecture
      const fig = new Figure('11-read-architecture', { width: 864, height: 520, title: 'Analytics read sharing: immutable representations, lognormal', guide: 'Higher is better' });
      const rects = layout({ width: 864, height: 520, rows: 1, cols: 2, top: 92, bottom: 170, left: 72, right: 24, hgap: 80 });
      const names = [];
      [4, 7].forEach((gp, c) => {
        const series = [];
        for (const k of ['immutable_cumulative32', 'immutable_dds_dense', 'immutable_dds_sparse', 'immutable_otel_export', 'immutable_oh']) for (const [bank, dashed] of [[1, false], [64, true]]) {
          const pts = where(arch, { gp, strategy: k, bank, writers: 0, shape: 'lognormal', metric: 'reads_per_s' }).sort((a, b) => num(a.readers) - num(b.readers));
          if (!pts.length) continue;
          const name = `${LABELS[k].replace('Immutable ', '')} · bank ${bank}`; if (!names.includes(name)) names.push(name);
          series.push({ name, color: colorOf(P, k), symbol: MARK[k], dashed, points: pts.map(x => ({ x: num(x.readers), y: x.value / 1e6, lo: x.lo / 1e6, hi: x.hi / 1e6 })) });
        }
        lines(fig, rects[c], { title: `gp${gp}`, series, xName: 'Concurrent reader threads', yName: 'Million five-quantile reports/s', yLog: true });
      });
      fig.legendAt(names, { bottom: 10 });
      emit(dir, fig);
    }
  }
  { // 12/13 query APIs, 14 allocations
    const qmem = csv(path.join(dir, 'query-memory.csv'));
    const SHAPES = ['empty', 'occupied1', 'occupied8', 'occupied4096', 'lognormal'], NAMES = ['Map + metadata', 'Scalar bucket', 'Caller buffer'], APIS = ['map', 'scalar', 'buffer'];
    for (const [bank, name, title] of [[1, '12-query-hot', 'Hot snapshot'], [2048, '13-query-rotation', 'Rotate 2,048 snapshots']]) {
      const shapes = bank === 1 ? SHAPES : SHAPES.slice(1);
      const fig = new Figure(name, { width: 936, height: 700, title: `Current query APIs: ${title} · equivalent bucket outputs` });
      const rects = layout({ width: 936, height: 700, rows: 2, cols: 2, top: 100, bottom: 100, left: 72, right: 24, hgap: 80, vgap: 96 });
      [64, 32].forEach((width, r) => [1, 5].forEach((count, c) => {
        const groups = APIS.map((api, k) => { const key = `cumulative${width}_${api}`; return { name: NAMES[k], color: colorOf(P, key), values: shapes.map(s => { const row = one(summary, { operation: `query_buckets${count}`, bank, implementation: key, shape: s }); return { value: num(row.median), lo: num(row.bootstrap95_low), hi: num(row.bootstrap95_high) }; }) }; });
        groupedBars(fig, rects[r * 2 + c], { title: `u${width} · ${count} requested quantile(s)`, categories: shapes.map(s => s.replace('occupied', '')), groups, log: true, xName: 'Occupied buckets, or 4,096-observation lognormal stream', yName: 'ns / report (log scale)', legend: r === 0 && c === 0 });
      }));
      emit(dir, fig);
    }
    const fig = new Figure('14-query-allocations', { width: 864, height: 400, title: 'Query allocation census, u64 counters, lognormal snapshot' });
    const rects = layout({ width: 864, height: 400, rows: 1, cols: 2, top: 92, bottom: 96, left: 72, right: 24, hgap: 80 });
    [['query_peak_heap_bytes', 'Peak live query heap bytes'], ['query_alloc_calls', 'Allocation calls per report']].forEach(([key, title], c) => {
      const groups = [1, 5].map((count, k) => ({ name: `${count} requested quantile(s)`, color: k ? P.t.blue : P.c.blue, values: APIS.map(api => ({ value: num(one(qmem, { implementation: `cumulative64_${api}`, shape: 'lognormal', queries: count })[key]) })) }));
      groupedBars(fig, rects[c], { title, categories: NAMES, groups, legend: c === 0 });
    });
    emit(dir, fig);
  }
  record(dir, ['summary.csv', 'memory.csv', 'query-memory.csv', 'metadata.json', ...(fs.existsSync(archFile) ? ['architecture-summary.csv'] : [])].map(f => path.join(dir, f)));
}

// ---------------------------------------------------------------- retention (compaction)
function retention(dir) {
  const meta = JSON.parse(fs.readFileSync(path.join(dir, 'metadata.json'), 'utf8'));
  const timing = csv(path.join(dir, 'timing-summary.csv')), census = csv(path.join(dir, 'census.csv')), rss = csv(path.join(dir, 'rss.csv'));
  const KINDS = ['sparse64', 'sparse32', 'cumulative64', 'cumulative32'], occ = meta.occupancies;
  const mem = (kind, n, compact) => one(census, { kind, occupied: n, compact: compact ? 'True' : 'False' });
  const stat = (kind, n, mode) => { const r = one(timing, { kind, occupied: n, mode }); return { value: num(r.median_ns) / 1000, lo: num(r.bootstrap95_low) / 1000, hi: num(r.bootstrap95_high) / 1000 }; };
  { // 01 retained memory
    const fig = new Figure('01-retained-memory', { width: 864, height: 700, title: 'Single-snapshot capacity census, gp10/max30' });
    const rects = layout({ width: 864, height: 700, rows: 2, cols: 2, top: 92, bottom: 96, left: 72, right: 24, hgap: 80, vgap: 96 });
    const names = ['retained requested', 'retained glibc usable', 'compacted requested', 'compacted glibc usable'];
    KINDS.forEach((kind, i) => {
      const series = [];
      for (const [compact, label, color] of [[false, 'retained', P.c.blue], [true, 'compacted', P.c.teal]]) {
        series.push({ name: `${label} requested`, color, symbol: compact ? 'rect' : 'circle', points: occ.map(n => ({ x: n, y: (num(mem(kind, n, compact).object_bytes) + num(mem(kind, n, compact).retained_requested)) / 1024 })) });
        series.push({ name: `${label} glibc usable`, color, symbol: 'none', dashed: true, points: occ.map(n => ({ x: n, y: (num(mem(kind, n, compact).object_bytes) + num(mem(kind, n, compact).retained_usable)) / 1024 })) });
      }
      lines(fig, rects[i], { title: kind, series, xCategories: occ, yLog: true, xName: 'Occupied buckets', yName: 'Object + heap KiB' });
    });
    fig.legendAt(names, { bottom: 10 });
    emit(dir, fig);
  }
  { // 02 time cost
    const fig = new Figure('02-time-cost', { width: 864, height: 400, title: '2,423 occupied buckets, one observation each: snapshot timing' });
    const rects = layout({ width: 864, height: 400, rows: 1, cols: 2, top: 92, bottom: 96, left: 72, right: 24, hgap: 80 });
    [[['build', 'build_compact'], 'Construction + destruction'], [['compact_only'], 'Compaction only (per-call timer included)']].forEach(([modes, title], c) => {
      groupedBars(fig, rects[c], { title, categories: KINDS, yName: 'µs / snapshot', legend: true,
        groups: modes.map(mode => ({ name: mode, color: mode === 'build' ? P.c.blue : P.c.teal, values: KINDS.map(k => stat(k, 2423, mode)) })) });
    });
    fig.legendAt(['build', 'build_compact', 'compact_only'], { bottom: 10 });
    emit(dir, fig);
  }
  { // 03 process rss
    const fig = new Figure('03-process-rss', { width: 720, height: 400, title: `${meta.arguments.bank} snapshots × 2,423 occupied buckets: bank RSS increase` });
    const [rect] = layout({ width: 720, height: 400, rows: 1, cols: 1, top: 72, bottom: 96, left: 72, right: 24 });
    const modes = ['retain', 'compact_each', 'compact_after_bank'], colors = [P.c.blue, P.c.teal, P.t.teal];
    groupedBars(fig, rect, { categories: KINDS, yName: 'Bank RSS increase, KiB', groups: modes.map((mode, j) => ({ name: mode, color: colors[j], values: KINDS.map(k => { const a = where(rss, { kind: k, occupied: 2423, mode }).map(r => num(r.rss_delta) / 1024); return { value: median(a), lo: Math.min(...a), hi: Math.max(...a) }; }) })) });
    emit(dir, fig);
  }
  record(dir, ['timing-summary.csv', 'census.csv', 'rss.csv', 'metadata.json'].map(f => path.join(dir, f)));
}

// ---------------------------------------------------------------- analytics
function analytics(dir) {
  const timing = csv(path.join(dir, 'timing-summary.csv')), census = csv(path.join(dir, 'census.csv'));
  const WIDTHS = ['u64', 'u32'], SHAPES = ['shared8', 'shared2048', 'shifted2048'], METHODS = ['left_fold', 'balanced', 'dense_adapter'], MLABELS = ['Sequential cumulative', 'Balanced cumulative', 'Dense accumulator'];
  const stat = (w, s, n, m, reports) => { const r = one(timing, { width: w, shape: s, windows: n, method: m, reports }); return { value: num(r.median_ns) / 1000, lo: num(r.bootstrap95_low) / 1000, hi: num(r.bootstrap95_high) / 1000 }; };
  const mem = (w, s, n, m) => one(census, { width: w, shape: s, windows: n, method: m });
  const grid6 = (name, title, build) => {
    const fig = new Figure(name, { width: 1008, height: 640, title });
    const rects = layout({ width: 1008, height: 640, rows: 2, cols: 3, top: 92, bottom: 96, left: 72, right: 24, hgap: 76, vgap: 96 });
    WIDTHS.forEach((w, r) => SHAPES.forEach((s, c) => build(fig, rects[r * 3 + c], w, s)));
    return fig;
  };
  { const fig = grid6('01-merge-time', 'Merge-only cost, output construction and destruction included', (fig, rect, w, s) => lines(fig, rect, { title: `${w}: ${s}`, xName: 'Input windows', yName: 'µs / merged snapshot', yLog: true, xCategories: [2, 8, 64],
      series: METHODS.map((m, k) => ({ name: MLABELS[k], color: colorOf(P, m), symbol: SYMBOLS[k], points: [2, 8, 64].map(n => ({ x: n, ...((v) => ({ y: v.value, lo: v.lo, hi: v.hi }))(stat(w, s, n, m, 0)) })) })) }));
    fig.legendAt(MLABELS, { bottom: 10 }); emit(dir, fig); }
  { const fig = grid6('02-merge-memory', 'Observable peak requested heap during merge', (fig, rect, w, s) => lines(fig, rect, { title: `${w}: ${s}`, xName: 'Input windows', yName: 'Peak requested heap KiB', yLog: true, xCategories: [2, 8, 64],
      series: [...METHODS.map((m, k) => ({ name: MLABELS[k], color: colorOf(P, m), symbol: SYMBOLS[k], points: [2, 8, 64].map(n => ({ x: n, y: num(mem(w, s, n, m).peak_requested) / 1024 })) })),
        { name: 'Retained inputs', color: P.c.grey, symbol: 'none', dashed: true, points: [2, 8, 64].map(n => ({ x: n, y: num(mem(w, s, n, 'left_fold').input_requested) / 1024 })) }] }));
    fig.legendAt([...MLABELS, 'Retained inputs'], { bottom: 10 }); emit(dir, fig); }
  { const fig = new Figure('03-transform-and-read', { width: 864, height: 420, title: 'Eight shifted windows: merge plus reads against a query-only baseline' });
    const rects = layout({ width: 864, height: 420, rows: 1, cols: 2, top: 92, bottom: 100, left: 72, right: 24, hgap: 80 });
    WIDTHS.forEach((w, c) => {
      const gi = groupedBars(fig, rects[c], { title: `${w}: 8 shifted windows`, categories: ['Sequential', 'Balanced', 'Dense adapter'], yName: 'µs / complete operation', legend: c === 0,
        groups: [['0', P.c.blue], ['100', P.c.orange]].map(([reports, color]) => ({ name: `Merge + ${reports} reports`, color, values: METHODS.map(m => stat(w, 'shifted2048', 8, m, reports)) })) });
      refLine(fig, gi, stat(w, 'shifted2048', 8, 'query_only', '100').value, { color: P.c.teal, name: '100 reads of premerged output' });
    });
    fig.legendAt(['Merge + 0 reports', 'Merge + 100 reports', '100 reads of premerged output'], { bottom: 10 });
    emit(dir, fig); }
  { const fig = new Figure('04-downsample', { width: 792, height: 400, title: 'Downsampling gp10 → gp7' });
    const rects = layout({ width: 792, height: 400, rows: 1, cols: 2, top: 92, bottom: 96, left: 72, right: 24, hgap: 80 });
    WIDTHS.forEach((w, c) => groupedBars(fig, rects[c], { title: `${w}: gp10 → gp7`, categories: ['8 occupied', '2048 occupied'], yName: 'µs / downsampled snapshot', legend: c === 0,
      groups: [['direct_downsample', 'Direct cumulative'], ['dense_downsample', 'Dense adapter']].map(([m, name]) => ({ name, color: colorOf(P, m), values: SHAPES.slice(0, 2).map(s => stat(w, s, 1, m, 0)) })) }));
    emit(dir, fig); }
  record(dir, ['timing-summary.csv', 'census.csv', 'metadata.json'].map(f => path.join(dir, f)));
}

// ---------------------------------------------------------------- checked merge probe
function merge(dir) {
  const summary = csv(path.join(dir, 'summary.csv'));
  const labels = { native_checked: 'Current checked merge', reduced_checked: 'Overflow-flag reduction', owned_checked: 'Owned dense sum', carry_checked: 'Carry-bit reduction', blocked_checked: 'Blocked bulk', bulk_checked: 'Bucket-wise bulk', trimmed_checked: 'Trimmed dense merge', trim_prepare: 'Prepare trimmed inputs' };
  const phases = { kernel: 'Merge kernels (destination setup excluded)', fresh_merge: 'Fresh merge (output allocation/drop included)', prepare: 'Prepare all trimmed inputs (including drop)' };
  for (const phase of Object.keys(phases)) for (const width of ['u64', 'u32']) {
    const fig = new Figure(`${phase}-${width}`, { width: 1224, height: 640, title: `${width} · ${phases[phase]}` });
    const rects = layout({ width: 1224, height: 640, rows: 2, cols: 4, top: 92, bottom: 100, left: 72, right: 24, hgap: 76, vgap: 96 });
    const used = [];
    ['7', '10'].forEach((gp, r) => ['constant', 'lognormal', 'log_uniform', 'full'].forEach((shape, c) => {
      const series = [];
      Object.keys(labels).forEach((method, k) => {
        const sel = where(summary, { phase, width, gp, shape, method }).sort((a, b) => num(a.windows) - num(b.windows));
        if (!sel.length) return;
        if (!used.includes(labels[method])) used.push(labels[method]);
        series.push({ name: labels[method], color: colorOf(P, method), symbol: SYMBOLS[k % SYMBOLS.length], points: sel.map(x => ({ x: num(x.windows), y: num(x.median_ns) / 1000, lo: num(x.bootstrap95_low) / 1000, hi: num(x.bootstrap95_high) / 1000 })) });
      });
      lines(fig, rects[r * 4 + c], { title: `gp${gp} · ${shape}`, series, xCategories: [2, 8, 64], yLog: true, xName: 'Input windows', yName: 'µs / operation' });
    }));
    fig.legendAt(used, { bottom: 10 });
    emit(dir, fig);
  }
  record(dir, ['summary.csv', 'metadata.json'].map(f => path.join(dir, f)));
}

// ---------------------------------------------------------------- owned aggregation (checked_sum)
function native(dir) {
  const ratios = csv(path.join(dir, 'comparison.csv')).map(r => ({ ...r, ratio: num(r.ratio) }));
  for (const width of ['32', '64']) for (const report of ['false', 'true']) {
    const fig = new Figure(`native-u${width}-${report === 'true' ? 'report' : 'merge'}`, { width: 792, height: 640, title: `Automatic AVX2 · u${width} · ${report === 'true' ? 'Merge + five quantiles' : 'Merge only'}`, guide: 'Lower is better · below 1 favors checked_sum' });
    const rects = layout({ width: 792, height: 640, rows: 2, cols: 2, top: 92, bottom: 96, left: 72, right: 24, hgap: 80, vgap: 96 });
    const yMax = Math.max(1.1, Math.max(...ratios.filter(r => ['7', '10'].includes(r.gp) && r.width === width && r.report === report).map(r => r.ratio)) * 1.1);
    ['7', '10'].forEach((gp, r) => ['clustered', 'full'].forEach((shape, c) => {
      const series = [['owned', 'vs scalar owned', P.c.blue, 'circle'], ['pairwise_clone', 'vs clone-first', P.c.orange, 'rect']].map(([base, name, color, symbol]) => ({ name, color, symbol, points: where(ratios, { width, gp, shape, report, baseline: base }).sort((a, b) => num(a.windows) - num(b.windows)).map(x => ({ x: num(x.windows), y: x.ratio })) }));
      const gi = lines(fig, rects[r * 2 + c], { title: `gp${gp} · ${shape}`, series, xCategories: [2, 8, 64], xName: 'Input histograms', yName: 'checked_sum / baseline time', yMin: 0, yMax: Math.round(yMax * 100) / 100 });
      refLine(fig, gi, 1, { color: P.c.grey, dashed: false });
    }));
    fig.legendAt(['vs scalar owned', 'vs clone-first'], { bottom: 10 });
    emit(dir, fig);
  }
  record(dir, ['comparison.csv', 'metadata.json'].map(f => path.join(dir, f)));
}

// ---------------------------------------------------------------- reporting APIs
function reporting(dir) {
  const rows = csv(path.join(dir, 'summary.csv')).map(r => ({ ...r, gp: num(r.gp), value: num(r.median_ns) / 1000, lo: num(r.ci95_low_ns) / 1000, hi: num(r.ci95_high_ns) / 1000 }));
  for (const width of ['u64', 'u32']) for (const gp of [7, 10]) {
    const sel = rows.filter(r => r.width === width && r.gp === gp);
    { const fig = new Figure(`queries-${width}-gp${gp}`, { width: 792, height: 330, title: `Dense query cost · ${width} · gp${gp} · median and bootstrap 95% interval` });
      const rects = layout({ width: 792, height: 330, rows: 1, cols: 2, top: 92, bottom: 76, left: 84, right: 24, hgap: 96 });
      ['scalar', 'batch5'].forEach((query, c) => groupedBars(fig, rects[c], { title: query, horizontal: true, categories: ['8 low', '8 high', '8 spread', 'Full'], xName: 'µs / query call', legend: c === 0, gap: .15,
        groups: [['map', 'Map + metadata', P.t.blue], ['buckets', 'Bucket output', P.c.blue]].map(([method, name, color]) => ({ name, color, values: ['low8', 'high8', 'spread8', 'full'].map(shape => { const r = sel.find(r => r.shape === shape && r.query === query && r.method === method); return { value: r.value, lo: r.lo, hi: r.hi }; }) })) }));
      emit(dir, fig); }
    { const fig = new Figure(`lifecycle-${width}-gp${gp}`, { width: 792, height: 250, title: `Reporting storage · ${width} · gp${gp} · native API costs` });
      const rects = layout({ width: 792, height: 250, rows: 1, cols: 3, top: 92, bottom: 48, left: 72, right: 40, hgap: 80 });
      [['Load', ['load_new', 'load_into']], ['Drain', ['drain_new', 'drain_into']], ['Checked merge', ['merge_new', 'merge_assign']]].forEach(([family, methods], c) => {
        const items = methods.map((m, j) => { const r = sel.find(r => r.method === m); return { label: ['Allocate', 'Reuse'][j], key: j ? 'iop_dense64' : 'iop_dense32', value: r.value, lo: r.lo, hi: r.hi }; });
        barh(fig, rects[c], { title: family, items, xName: 'µs / call', labels: true });
      });
      emit(dir, fig); }
  }
  record(dir, ['summary.csv', 'metadata.json'].map(f => path.join(dir, f)));
}

// ---------------------------------------------------------------- main
const jobs = { primary: () => primary(KIT), retention: () => retention(path.join(KIT, 'retention')), analytics: () => analytics(path.join(KIT, 'analytics')), merge: () => merge(path.join(KIT, 'merge')), native: () => native(path.join(KIT, 'owned-merge')), reporting: () => reporting(path.join(KIT, 'reporting-apis')) };
let count = 0;
for (const s of SUITES) {
  if (!jobs[s]) throw new Error(`unknown suite ${s}`);
  const dir = s === 'primary' ? KIT : path.join(KIT, { retention: 'retention', analytics: 'analytics', merge: 'merge', native: 'owned-merge', reporting: 'reporting-apis' }[s]);
  if (!fs.existsSync(dir)) { console.error(`skip ${s}: ${dir} missing`); continue; }
  jobs[s](); count += (written[dir] || []).length;
}
console.log(`rendered ${count} figures with ECharts ${echarts.version}${TOKENS ? ' (CSS tokens)' : ''} into ${OUT || KIT}`);
