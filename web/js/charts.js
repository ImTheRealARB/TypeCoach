// charts.js: the few chart shapes TypeCoach needs, drawn as SVG at the real pixel width
// (so dots stay round and text stays sharp) and redrawn when the width changes.
//
// House rules: one y axis per chart, thin marks, quiet grid lines, and a hover layer that
// answers "what is this point?" without hunting for it.

import { h, showTip, hideTip } from './dom.js';

const NS = 'http://www.w3.org/2000/svg';
function s(tag, attrs) {
  const e = document.createElementNS(NS, tag);
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
  return e;
}

// Round numbers for the y axis: 3 or 4 lines at 5, 10, 20, 25, 50...
function ticks(lo, hi) {
  const step = [1, 2, 5, 10, 20, 25, 50, 100].find((x) => (hi - lo) / x <= 4) || 200;
  const out = [];
  for (let v = Math.ceil(lo / step) * step; v <= hi; v += step) out.push(v);
  return out;
}

// points: [{ y, tip, line?, bad? }], evenly spaced along x.
//   y    -> a dot (null leaves a gap)      line -> value of the main line at that point
//   bad  -> marks the point as an error    tip  -> text shown on hover
// minSpan: the y axis covers at least this much, so tiny wobbles do not look dramatic.
// endLabel: prints the line's last value beside it, so "where am I now" needs no hover.
// seconds: the points are seconds, so the x axis gets a time every 5, 10 or 20 of them.
export function timeline(points, { height = 160, unit = '', label = '', dots = true, reference = null, minSpan = 4, endLabel = false, seconds = false } = {}) {
  const box = h('div', { class: 'chart', role: 'img', 'aria-label': label });
  let drawn = 0;
  const draw = (W) => {
    if (!W || W === drawn) return;
    drawn = W;
    // The reference line is named in the right margin, where no data can cross the text.
    const [left, right, top, bottom] = [34, reference ? 62 : endLabel ? 46 : 10, 10, seconds ? 24 : 10];
    const values = points.flatMap((p) => [dots ? p.y : null, p.line, reference?.value]).filter((v) => v != null);
    let [lo, hi] = [Math.min(...values), Math.max(...values)];
    const pad = Math.max((minSpan - (hi - lo)) / 2, (hi - lo) * 0.12);
    [lo, hi] = [Math.max(0, lo - pad), hi + pad];
    const x = (i) => left + (points.length < 2 ? 0.5 : i / (points.length - 1)) * (W - left - right);
    const y = (v) => top + (1 - (v - lo) / (hi - lo)) * (height - top - bottom);
    const svg = s('svg', { width: W, height, viewBox: `0 0 ${W} ${height}` });
    for (const t of ticks(lo, hi)) {
      svg.append(s('line', { class: 'grid', x1: left, x2: W - right, y1: y(t), y2: y(t) }));
      const text = s('text', { class: 'tick', x: left - 8, y: y(t) + 4, 'text-anchor': 'end' });
      text.textContent = `${t}${unit}`;
      svg.append(text);
    }
    if (seconds) {
      const step = [5, 10, 20, 30].find((x) => points.length / x <= 8) || 60;
      for (let sec = step; sec <= points.length; sec += step) {
        const text = s('text', { class: 'tick', x: x(sec - 1), y: height - 4, 'text-anchor': 'middle' });
        text.textContent = `${sec}s`;
        svg.append(text);
      }
    }
    if (reference) {
      svg.append(s('line', { class: 'reference', x1: left, x2: W - right, y1: y(reference.value), y2: y(reference.value) }));
      const text = s('text', { class: 'tick', x: W - right + 8, y: y(reference.value) + 4 });
      text.textContent = reference.label;
      svg.append(text);
    }
    if (dots) points.forEach((p, i) => { if (p.y != null) svg.append(s('circle', { class: 'dot', cx: x(i), cy: y(p.y), r: 3 })); });
    // The line breaks wherever a value is missing instead of inventing one.
    let path = '';
    points.forEach((p, i) => {
      if (p.line == null) return;
      path += `${i > 0 && points[i - 1].line != null ? 'L' : 'M'}${x(i).toFixed(1)} ${y(p.line).toFixed(1)}`;
    });
    if (path) svg.append(s('path', { class: 'line', d: path }));
    const end = points[points.length - 1]?.line;
    if (endLabel && end != null) {
      const text = s('text', { class: 'end', x: W - right + 9, y: y(end) + 5 });
      text.textContent = `${Math.round(end)}${unit}`;
      svg.append(text);
    }
    points.forEach((p, i) => { if (p.bad) svg.append(s('circle', { class: 'bad', cx: x(i), cy: y(p.line ?? p.y), r: 4 })); });

    // Hover: the nearest point by x, anywhere in the chart, so there is nothing to aim at.
    const cross = s('line', { class: 'cross', y1: top, y2: height - bottom, visibility: 'hidden' });
    const mark = s('circle', { class: 'mark', r: 5, visibility: 'hidden' });
    svg.append(cross, mark);
    svg.addEventListener('pointermove', (e) => {
      const r = svg.getBoundingClientRect();
      const f = (e.clientX - r.left - left) / Math.max(1, W - left - right);
      const i = Math.max(0, Math.min(points.length - 1, Math.round(f * (points.length - 1))));
      const p = points[i];
      const v = dots ? p.y ?? p.line : p.line;
      if (v == null) return;
      cross.setAttribute('x1', x(i));
      cross.setAttribute('x2', x(i));
      mark.setAttribute('cx', x(i));
      mark.setAttribute('cy', y(v));
      for (const m of [cross, mark]) m.setAttribute('visibility', 'visible');
      showTip(p.tip, { left: r.left + x(i), width: 0, top: r.top + y(v) - 6, bottom: r.top + y(v) + 6 });
    });
    svg.addEventListener('pointerleave', () => {
      for (const m of [cross, mark]) m.setAttribute('visibility', 'hidden');
      hideTip();
    });
    box.replaceChildren(svg);
  };
  new ResizeObserver((es) => draw(Math.floor(es[0].contentRect.width))).observe(box);
  return box;
}

// A calendar of practice days: one column per week, Monday on top, darker = more minutes.
export function calendar(days, weeks = 26) {
  const byDate = new Map(days.map((d) => [d.date, d]));
  const iso = (d) => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
  const today = new Date();
  const monday = new Date(today.getFullYear(), today.getMonth(), today.getDate() - ((today.getDay() + 6) % 7));
  const grid = h('div', { class: 'calendar', role: 'img', 'aria-label': `Practice on ${days.length} days` });
  let month = -1;
  for (let w = weeks - 1; w >= 0; w--) {
    const col = h('div', { class: 'week' });
    const start = new Date(monday.getFullYear(), monday.getMonth(), monday.getDate() - w * 7);
    // Name a month at its first column, unless the next column already starts another one.
    const next = new Date(start.getFullYear(), start.getMonth(), start.getDate() + 7);
    const named = start.getMonth() !== month && (w === 0 || next.getMonth() === start.getMonth());
    const name = named ? start.toLocaleDateString('en', { month: 'short' }) : '';
    month = start.getMonth();
    col.append(h('span', { class: 'month' }, name));
    for (let i = 0; i < 7; i++) {
      const day = new Date(start.getFullYear(), start.getMonth(), start.getDate() + i);
      if (day > today) break;
      const d = byDate.get(iso(day));
      const mins = d ? d.secs / 60 : 0;
      const level = !d ? 0 : mins < 3 ? 1 : mins < 8 ? 2 : mins < 15 ? 3 : 4;
      const when = day.toLocaleDateString('en', { weekday: 'short', day: 'numeric', month: 'short' });
      col.append(h('i', { class: `day l${level}`, 'data-tip': d ? `${when}\n${Math.max(1, Math.round(mins))} min, ${d.lessons} lessons` : `${when}\nno practice` }));
    }
    grid.append(col);
  }
  return grid;
}
