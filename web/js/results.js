// results.js: the result screen. Everything shown here was computed by the Rust
// engine when it replayed your input log; this file only draws it.

const $ = (id) => document.getElementById(id);

// A focus item for humans: " t" = word start t, "e " = e then space.
export function itemLabel(item) {
  if (item.length === 2 && item[0] === ' ') return `␣${item[1]}`;
  if (item.length === 2 && item[1] === ' ') return `${item[0]}␣`;
  return item;
}

function el(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
}

// Small SVG line chart: raw and net WPM per second, red ticks on seconds with errors.
export function lineChart(series, { height = 120, labels = [] } = {}) {
  const n = Math.max(...series.map((s) => s.values.length), 2);
  const max = Math.max(10, ...series.flatMap((s) => s.values.filter(Number.isFinite))) * 1.1;
  const W = 600;
  const x = (i) => (i / (n - 1)) * W;
  const y = (v) => height - (v / max) * height;
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', `0 0 ${W} ${height}`);
  svg.setAttribute('preserveAspectRatio', 'none');
  for (const s of series) {
    if (s.kind === 'marks') {
      s.values.forEach((v, i) => {
        if (!v) return;
        const r = document.createElementNS(svg.namespaceURI, 'rect');
        r.setAttribute('x', x(i) - 1.5);
        r.setAttribute('y', height - 8);
        r.setAttribute('width', 3);
        r.setAttribute('height', 8);
        r.setAttribute('class', 'mark-err');
        svg.appendChild(r);
      });
      continue;
    }
    const pts = s.values.map((v, i) => (Number.isFinite(v) ? `${x(i)},${y(v)}` : null)).filter(Boolean);
    const p = document.createElementNS(svg.namespaceURI, 'polyline');
    p.setAttribute('points', pts.join(' '));
    p.setAttribute('class', s.cls);
    p.setAttribute('vector-effect', 'non-scaling-stroke');
    svg.appendChild(p);
  }
  const wrap = el('div', 'chart-wrap');
  wrap.appendChild(svg);
  const axis = el('div', 'chart-axis');
  axis.append(el('span', null, `${Math.round(max)} wpm`), ...labels.map((l) => el('span', null, l)));
  wrap.appendChild(axis);
  return wrap;
}

function list(title, rows) {
  const box = el('div', 'panel');
  box.appendChild(el('h3', null, title));
  const ul = el('ul', 'rows');
  for (const [a, b] of rows) {
    const li = el('li');
    li.append(el('span', 'k', a), el('span', 'v', b));
    ul.appendChild(li);
  }
  box.appendChild(ul);
  return box;
}

export function renderResult(out, state) {
  const m = out.metrics;
  $('r-wpm').textContent = Math.round(m.net_wpm);
  $('r-acc').textContent = `${Math.floor(m.accuracy_pct)}%`;
  const minor = [
    ['raw', Math.round(m.raw_wpm)],
    ['burst', Math.round(m.burst_wpm)],
    ['consistency', `${Math.round(m.consistency_pct)}%`],
    ['time', `${m.duration_secs.toFixed(1)}s`],
    ['keys', `${m.correct_keystrokes}/${m.total_keystrokes}`],
  ];
  $('r-minor').replaceChildren(
    ...minor.map(([k, v]) => {
      const d = el('div');
      d.append(el('small', null, k), el('span', null, String(v)));
      return d;
    }),
  );

  // Personal best / unlock / projection line.
  const notes = [];
  if (out.personal_best) notes.push(`★ personal best for ${state.lastMode}${out.previous_best ? ` (was ${Math.round(out.previous_best)})` : ''}`);
  if (out.update.unlocked) notes.push(`✓ unlocked ${out.update.unlocked}`);
  else if (out.next_key) notes.push(`next key ${out.next_key}: ${Math.round(out.unlock_progress * 100)}% ready`);
  const delta = out.projected_after - out.projected_before;
  notes.push(`projected ${out.projected_after.toFixed(1)} wpm (${delta >= 0 ? '+' : ''}${delta.toFixed(2)})`);
  $('r-pb').hidden = false;
  $('r-pb').textContent = notes.join('   ·   ');

  $('r-chart').replaceChildren(
    lineChart(
      [
        { values: out.chart.raw_wpm, cls: 'line-raw' },
        { values: out.chart.net_wpm, cls: 'line-net' },
        { values: out.chart.errors, kind: 'marks' },
      ],
      { labels: ['raw', 'net'] },
    ),
  );

  // Hesitation strip: each word tinted by how much slower than your par it was.
  const heat = $('r-heat');
  heat.replaceChildren(
    ...out.autopsy.words.map((w) => {
      const s = el('span', `hw${w.correct ? '' : ' wrong'}`, w.target);
      const h = Math.max(0, Math.min(1, w.heat / 0.7));
      s.style.setProperty('--h', h.toFixed(2));
      s.title = w.correct
        ? `${Math.round((Math.exp(w.heat) - 1) * 100)}% vs par`
        : `typed "${w.typed}"`;
      return s;
    }),
  );

  // Autopsy.
  const a = out.autopsy;
  const e = a.errors;
  const parts = [];
  const errRows = [
    ['wrong key', e.substitutions],
    ['skipped', e.omissions],
    ['extra', e.insertions],
    ['swapped', e.transpositions],
    ['fixed', e.corrected],
  ].filter(([, n]) => n > 0);
  if (errRows.length) parts.push(list('errors', errRows.map(([k, n]) => [k, String(n)])));
  if (a.slowest.length) parts.push(list('slowest this lesson', a.slowest.map((s) => [itemLabel(s.item), `+${Math.round(s.pct_slower)}%`])));
  if (a.missed.length) parts.push(list('missed', a.missed.map((s) => [itemLabel(s.item), `×${s.count}`])));
  if (a.confusions.length) parts.push(list('typed instead', a.confusions.map(([p, n]) => [p.replace('>', ' → '), `×${n}`])));
  $('r-autopsy').replaceChildren(...parts);

  // Return on practice: what is worth the most WPM now.
  const roi = out.top_costs.map((r) => [itemLabel(r.item), `${r.wpm_cost.toFixed(2)} wpm`]);
  $('r-roi').replaceChildren(roi.length ? list('worth the most wpm', roi) : el('span'));

  const drill = $('drill-btn');
  drill.hidden = a.drill.length === 0;
  drill.title = a.drill.length ? `20 seconds on ${a.drill.map(itemLabel).join(', ')}` : '';
}
