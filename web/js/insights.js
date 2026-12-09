// insights.js: the analytics screen. Answers three questions, in this order:
// 1. What is worth practising? (return on practice: WPM gained per item at par)
// 2. Where do my hands differ? (keyboard heatmap + measured cost per motion class)
// 3. Is it working? (history of real results vs the model's projection)

import { itemLabel, lineChart } from './results.js';
import { Keyboard } from './keyboard.js';

function el(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
}

function stat(label, value, title) {
  const d = el('div', 'stat');
  d.append(el('small', null, label), el('span', null, value));
  if (title) d.title = title;
  return d;
}

function section(title, ...children) {
  const s = el('section', 'panel');
  s.appendChild(el('h3', null, title));
  s.append(...children);
  return s;
}

function roiTable(items) {
  const t = el('table', 'roi');
  const head = el('tr');
  for (const h of ['item', 'worth', 'you', 'par', 'accuracy', 'samples', '']) head.appendChild(el('th', null, h));
  t.appendChild(head);
  const max = Math.max(0.01, ...items.map((r) => r.wpm_cost));
  for (const r of items) {
    const tr = el('tr');
    const bar = el('td', 'bar-cell');
    const b = el('div', 'bar');
    b.style.width = `${Math.max(2, (r.wpm_cost / max) * 100)}%`;
    bar.append(b, el('span', null, `${r.wpm_cost.toFixed(2)} wpm`));
    tr.append(
      el('td', 'item', itemLabel(r.item)),
      bar,
      el('td', null, `${Math.round(r.ms)} ms`),
      el('td', 'dim', `${Math.round(r.par_ms)}`),
      el('td', r.accuracy < 0.93 ? 'bad' : null, `${(r.accuracy * 100).toFixed(1)}%`),
      el('td', 'dim', String(Math.max(r.samples, r.attempts))),
      el('td', 'due', r.due ? 'review due' : ''),
    );
    t.appendChild(tr);
  }
  return t;
}

export function renderInsights(root, a, meta, state) {
  const parts = [];

  parts.push(
    el('div', 'stats-row'),
  );
  parts[0].append(
    stat('projected', `${a.projected_wpm.toFixed(1)} wpm`, 'Your expected speed on your goal mix, from the skill model'),
    stat('par', `${Math.round(a.base_ms)} ms`, 'Your typical time per easy keystroke'),
    stat('one fix costs', `${Math.round(a.correction_ms)} ms`, 'Measured time to notice, delete and retype an error'),
    stat('targeted', `${Math.round(a.focus_density * 100)}%`, 'Share of each lesson aimed at your weak items (rises when accuracy is high)'),
    stat('reviews due', String(a.due), 'Items whose memory has faded and that lessons will revisit'),
    stat('goal mix', `${Math.round(state.goal.prose * 100)}/${Math.round(state.goal.code * 100)}/${Math.round(state.goal.finance * 100)}`, 'prose / code / finance (change it in the command palette)'),
  );

  parts.push(section('worth the most wpm', a.ranking.length ? roiTable(a.ranking.slice(0, 15)) : el('p', 'dim', 'Type a few lessons first.')));

  // Keyboard heatmap: slowness or accuracy per physical key.
  const kbEl = el('div', 'kb heatmap');
  const kb = new Keyboard(kbEl, meta);
  kb.render(state.layout);
  const toggle = el('div', 'seg');
  const draw = (metric) => {
    const values = new Map();
    const titles = new Map();
    const baseOf = new Map(meta.keys.map((k) => [k.ch, k.base]));
    for (const r of a.keys) {
      if (r.attempts === 0 && r.samples === 0) continue;
      const id = r.item === ' ' ? 'SPACE' : baseOf.get(r.item);
      if (!id) continue;
      const v = metric === 'speed'
        ? Math.max(0, Math.min(1, r.residual / 0.6))
        : Math.max(0, Math.min(1, (0.99 - r.accuracy) / 0.15));
      if (!values.has(id) || values.get(id) < v) values.set(id, v);
      const line = `${r.item}: ${Math.round(r.ms)} ms (par ${Math.round(r.par_ms)}), ${(r.accuracy * 100).toFixed(1)}%`;
      titles.set(id, titles.has(id) ? `${titles.get(id)}\n${line}` : line);
    }
    kb.heat(values, titles);
    for (const b of toggle.children) b.classList.toggle('on', b.dataset.m === metric);
  };
  for (const m of ['speed', 'accuracy']) {
    const b = el('button', null, m);
    b.dataset.m = m;
    b.addEventListener('click', () => draw(m));
    toggle.appendChild(b);
  }
  parts.push(section('your keyboard', toggle, kbEl));
  draw('speed');

  if (a.features.length) {
    const ul = el('ul', 'feature-bars');
    for (const f of a.features) {
      const li = el('li');
      const b = el('div', `fbar ${f.pct_slower > 0 ? 'slow' : 'fast'}`);
      b.style.width = `${Math.min(100, Math.abs(f.pct_slower))}%`;
      li.append(el('span', 'k', f.label), el('div', 'ftrack', null), el('span', 'v', `${f.pct_slower > 0 ? '+' : ''}${f.pct_slower.toFixed(0)}%`));
      li.children[1].appendChild(b);
      ul.appendChild(li);
    }
    parts.push(section('cost per motion vs your par', ul));
  }

  if (a.history.length > 1) {
    const net = a.history.map((h) => h.net);
    const proj = a.history.map((h) => (h.projected == null ? NaN : h.projected));
    parts.push(
      section(
        `history (${a.history.length} lessons)`,
        lineChart(
          [
            { values: net, cls: 'line-raw' },
            { values: proj, cls: 'line-net' },
          ],
          { height: 140, labels: ['lesson wpm', 'projected'] },
        ),
      ),
    );
  }

  if (a.confusions.length) {
    const ul = el('ul', 'chips');
    for (const [pair, n] of a.confusions) {
      const [want, got] = pair.split('>');
      ul.appendChild(el('li', null, `${want} → ${got}  ${n.toFixed(1)}`));
    }
    parts.push(section('you type instead', ul));
  }

  const order = el('ul', 'chips unlock');
  for (const [ch, on] of a.unlock_order) {
    const li = el('li', on ? 'on' : ch === state.next_key ? 'next' : null, ch);
    if (ch === state.next_key) li.title = `${Math.round(state.unlock_progress * 100)}% ready`;
    order.appendChild(li);
  }
  parts.push(section('unlock path', order));

  const exp = el('a', 'dim', 'export history as CSV');
  exp.href = '/api/export.csv';
  exp.download = 'typecoach_sessions.csv';
  parts.push(exp);

  root.replaceChildren(...parts);
}
