// insights.js: the analytics screen. It answers, in this order:
// 1. Am I getting faster?           (your real lessons, not a projection)
// 2. What should I practise?        (keys, moves and words, each with a drill button)
// 3. Where do my hands differ?      (keyboard heatmap, cost per kind of motion)

import { h, itemLabel, itemName, delta, plural } from './dom.js';
import { timeline, calendar } from './charts.js';
import { Keyboard } from './keyboard.js';

const DOMAIN_NAME = { Prose: 'prose', Code: 'code', Finance: 'finance' };

// tools: buttons that act on the whole section; they share the title's row.
function section(title, { note, tools } = {}, ...children) {
  return h('section', {}, h('div', { class: 'head' }, h('h2', {}, title), tools), note && h('p', { class: 'note' }, note), ...children);
}

function median(xs) {
  if (!xs.length) return null;
  const s = [...xs].sort((a, b) => a - b);
  const m = s.length >> 1;
  return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2;
}

// The answer first.
function headline(a, state) {
  const s = a.summary;
  if (s.wpm == null) return h('p', { class: 'headline' }, 'Your speed shows up here after your first adaptive lesson or test.');
  const change = (now, before, unit) => {
    const d = delta(now, before, unit);
    return d && h('span', { class: `versus ${d.d > 0 ? 'up' : d.d < 0 ? 'down' : ''}` }, `${d.text} the 10 before`);
  };
  const hours = state.practice_secs / 3600;
  return h('div', { class: 'score' },
    h('div', { class: 'big' }, h('p', {}, h('strong', {}, String(Math.round(s.wpm))), ' wpm, last 10 lessons'), change(s.wpm, s.prev_wpm, '')),
    h('div', { class: 'big second' }, h('p', {}, h('strong', {}, `${Math.round(s.accuracy)}%`), ' accuracy'), change(s.accuracy, s.prev_accuracy, '')),
    h('dl', { class: 'facts' },
      ...s.by_domain.map(([d, wpm, n]) => h('div', { 'data-tip': `Median of your last ${plural(n, `${DOMAIN_NAME[d]} lesson`)}` }, h('dt', {}, DOMAIN_NAME[d]), h('dd', {}, String(Math.round(wpm))))),
      h('div', { 'data-tip': `${plural(state.lessons, 'lesson')}, ${state.keystrokes.toLocaleString('en')} keys` }, h('dt', {}, 'practised'), h('dd', {}, hours < 1 ? `${Math.round(hours * 60)} min` : `${hours.toFixed(1)} h`)),
      h('div', { 'data-tip': `Longest: ${plural(state.longest_streak, 'day')}` }, h('dt', {}, 'streak'), h('dd', {}, plural(state.streak, 'day')))));
}

// Speed and accuracy per lesson. Two charts, because they have different scales.
function history(a) {
  const filters = [
    ['all', 'all', (r) => !['drill', 'custom'].includes(r.mode)],
    ['Prose', 'prose', (r) => r.domain === 'Prose' && !r.mode.startsWith('test')],
    ['Code', 'code', (r) => r.domain === 'Code'],
    ['Finance', 'finance', (r) => r.domain === 'Finance'],
    ['test', 'timed tests', (r) => r.mode.startsWith('test')],
  ].filter(([id, , keep]) => id === 'all' || a.history.filter(keep).length >= 2);
  const charts = h('div', {});
  const seg = h('div', { class: 'seg', role: 'group', 'aria-label': 'Lessons shown' });
  const draw = (id) => {
    const rows = a.history.filter(filters.find((f) => f[0] === id)[2]);
    const series = (get, unit) => rows.map((r, i) => {
      const when = new Date(r.t).toLocaleString('en', { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' });
      const kind = r.domain && !r.mode.startsWith('test') ? DOMAIN_NAME[r.domain] : r.mode;
      // The line is the median of the last ten, once there are enough to mean something.
      const line = i >= 4 ? median(rows.slice(Math.max(0, i - 9), i + 1).map(get)) : null;
      const typical = line == null ? '' : `\nmedian of the last ten: ${Math.round(line)}${unit}`;
      return { y: get(r), line, tip: `${Math.round(get(r))}${unit}, ${kind}${typical}\n${when}` };
    });
    charts.replaceChildren(
      h('h3', {}, 'Speed (wpm)'),
      timeline(series((r) => r.net, ' wpm'), { height: 190, label: 'Speed per lesson', endLabel: true }),
      h('h3', {}, 'Accuracy'),
      timeline(series((r) => r.acc, '%'), { height: 100, unit: '%', label: 'Accuracy per lesson', endLabel: true }),
    );
    for (const b of seg.children) b.setAttribute('aria-pressed', String(b.dataset.id === id));
  };
  seg.append(...filters.map(([id, name]) => h('button', { 'data-id': id, onclick: () => draw(id) }, name)));
  draw('all');
  return section('Progress', { tools: filters.length > 1 && seg }, charts);
}

// One per row, so it stays quiet until you point at the row.
function drillButton(item, drill) {
  return h('button', { class: 'small quiet', onclick: () => drill([item]), 'aria-label': `Drill ${itemName(item)}` }, 'Drill');
}

function drillTop(items, drill) {
  return items.length === 4 && h('button', { class: 'small', onclick: () => drill(items), 'data-tip': items.map(itemName).join('\n') }, 'Drill the top four');
}

// Return on practice: what would make you faster if it were as quick as the rest.
function costs(a, drill) {
  const top = a.ranking.filter((r) => r.wpm_cost >= 0.02).sort((x, y) => y.wpm_cost - x.wpm_cost).slice(0, 10);
  if (!top.length) return section('Worth practising', {}, h('p', { class: 'quiet' }, 'Nothing stands out yet.'));
  const max = Math.max(...top.map((r) => r.wpm_cost));
  const why = (r) => {
    const parts = [];
    const slower = Math.round((r.ms / r.par_ms - 1) * 100);
    if (slower >= 5) parts.push(`${slower}% slower`);
    if (r.accuracy < 0.975) parts.push(`${((1 - r.accuracy) * 100).toFixed(0)}% typos`);
    return parts.join(', ') || 'frequent';
  };
  return section('Worth practising', { note: 'What you would gain if each were as quick and clean as your other keys.', tools: drillTop(top.slice(0, 4).map((r) => r.item), drill) },
    h('table', { class: 'rank' }, top.map((r) => h('tr', { 'data-tip': `${itemName(r.item)}\n${Math.round(r.ms)} ms, par ${Math.round(r.par_ms)} ms\n${(r.accuracy * 100).toFixed(1)}% accurate, ${r.attempts} times` },
      h('td', {}, h('kbd', { class: 'item' }, itemLabel(r.item))),
      h('td', { class: 'wide' }, h('div', { class: 'track' }, h('div', { style: { width: `${(r.wpm_cost / max) * 100}%` } })), h('small', {}, why(r))),
      h('td', { class: 'num' }, `+${r.wpm_cost.toFixed(1)} wpm`),
      h('td', {}, drillButton(r.item, drill))))));
}

function words(a, drill) {
  if (!a.words.length) return section('Words that trip you up', {}, h('p', { class: 'quiet' }, 'Shows up once you have typed the same words a few times.'));
  const top = a.words.slice(0, 10);
  const worst = top.slice(0, 4).map((w) => w.word);
  return section('Words that trip you up', { note: 'Compared with the rest of the same lesson.', tools: drillTop(worst, drill) },
    h('table', { class: 'rank words' }, top.map((w) => h('tr', { 'data-tip': `typed ${plural(w.count, 'time')}` },
      h('td', { class: 'word-cell' }, w.word),
      h('td', { class: 'wide' }, h('small', {}, [w.pct_slower >= 5 && `${Math.round(w.pct_slower)}% slower`, w.typos > 0 && `typo in ${w.typos} of ${w.count}`].filter(Boolean).join(', '))),
      h('td', {}, drillButton(w.word, drill))))));
}

function heatmap(a, meta, state) {
  const box = h('div', { class: 'kb heatmap' });
  const kb = new Keyboard(box, meta);
  kb.render(state.layout);
  const baseOf = new Map(meta.keys.map((k) => [k.ch, k.base]));
  // A keycap holds two characters (a and A, 5 and %). They are different skills, so they
  // get separate views instead of a blend that would blame "a" for a slow "A".
  let metric = 'speed';
  let shifted = false;
  const segs = [];
  const picker = (label, options, get, set) => {
    const seg = h('div', { class: 'seg', role: 'group', 'aria-label': label });
    const paint = () => { for (const b of seg.children) b.setAttribute('aria-pressed', String(b.dataset.id === String(get()))); };
    seg.append(...options.map(([v, name]) => h('button', { 'data-id': String(v), onclick: () => { set(v); paint(); draw(); } }, name)));
    paint();
    segs.push(seg);
  };
  const draw = () => {
    const values = new Map();
    const tips = new Map();
    for (const r of a.keys) {
      const id = baseOf.get(r.item);
      if (!id || (id !== r.item) !== shifted || (r.attempts === 0 && r.samples === 0)) continue;
      values.set(id, Math.max(0, Math.min(1, metric === 'speed' ? r.residual / 0.6 : (0.99 - r.accuracy) / 0.12)));
      tips.set(id, `${r.item}\n${Math.round(r.ms)} ms, par ${Math.round(r.par_ms)} ms\n${(r.accuracy * 100).toFixed(1)}% accurate, ${r.attempts} times`);
    }
    box.classList.toggle('shifted', shifted);
    kb.heat(values, tips);
  };
  picker('Heatmap shows', [['speed', 'slowness'], ['accuracy', 'typos']], () => metric, (v) => { metric = v; });
  picker('Characters', [[false, 'plain keys'], [true, 'with Shift']], () => shifted, (v) => { shifted = v; });
  draw();
  // The colour scale itself, so nobody has to read how to read it.
  const scale = h('div', { class: 'scale' }, 'as expected', ...[0, 0.33, 0.66, 1].map((v) => h('i', { style: { '--heat': v } })), 'worse');
  return section('Your keyboard', { tools: h('div', { class: 'segs' }, segs) }, box, scale);
}

// Bars grow from a zero line: right = slower than your average move, left = faster.
function motions(a) {
  if (!a.features.length) return null;
  const rows = [...a.features].sort((x, y) => y.pct_slower - x.pct_slower);
  // The zero line sits where the longest bar on each side just fits.
  const slowest = Math.max(10, ...rows.map((f) => f.pct_slower));
  const fastest = Math.max(10, ...rows.map((f) => -f.pct_slower));
  const zero = (fastest / (fastest + slowest)) * 100;
  return section('Kinds of movement', { note: 'Compared with your average move.' },
    h('ul', { class: 'motions', style: { '--zero': `${zero}%` } }, rows.map((f) => {
      const w = (Math.abs(f.pct_slower) / (fastest + slowest)) * 100;
      const slow = f.pct_slower > 0;
      return h('li', { 'data-tip': `${Math.round(f.samples)} recent samples` },
        h('span', {}, f.label),
        h('div', { class: 'axis' }, h('div', { class: slow ? 'slow' : 'fast', style: { width: `${w}%`, left: `${slow ? zero : zero - w}%` } })),
        h('span', { class: 'num' }, `${Math.abs(Math.round(f.pct_slower))}% ${slow ? 'slower' : 'faster'}`));
    })));
}

function confusions(a) {
  if (!a.confusions.length) return null;
  return section('Mix-ups', {},
    h('div', { class: 'mixups' }, a.confusions.slice(0, 10).map(([pair]) => {
      const [want, got] = pair.split('>');
      return h('span', { 'data-tip': `you typed ${itemName(got)} when the text had ${itemName(want)}` }, h('kbd', { class: 'item' }, itemLabel(got)), ' for ', h('kbd', { class: 'item' }, itemLabel(want)));
    })));
}

function unlocks(a, state) {
  const left = a.unlock_order.filter(([, on]) => !on).length;
  if (!left) return null;
  return section('Keys in rotation', { note: state.next_key && `${itemLabel(state.next_key)} joins next, ${Math.round(state.unlock_progress * 100)}% ready.` },
    h('div', { class: 'unlocks' }, a.unlock_order.map(([ch, on]) => h('kbd', { class: `item${on ? ' on' : ch === state.next_key ? ' next' : ''}` }, ch))));
}

export function renderInsights(root, a, meta, state, drill) {
  if (!state.lessons) {
    // Nothing typed yet: say what this page needs instead of drawing empty charts.
    root.replaceChildren(h('div', { class: 'headline' },
      h('p', {}, 'Finish a lesson and this page shows your speed, your slowest keys and the words that trip you up.'),
      h('div', { class: 'actions' }, h('button', { class: 'primary', 'data-action': 'home' }, 'Start typing'))));
    return;
  }
  root.replaceChildren(
    ...[
      headline(a, state),
      a.history.length > 1 && history(a),
      a.days.length > 0 && h('div', { class: 'cols' }, section('Practice days', {}, calendar(a.days)), unlocks(a, state)),
      h('div', { class: 'cols' }, costs(a, drill), words(a, drill)),
      heatmap(a, meta, state),
      (a.features.length > 0 || a.confusions.length > 0) && h('div', { class: 'cols' }, motions(a), confusions(a)),
      a.days.length === 0 && unlocks(a, state),
    ].filter(Boolean),
  );
}
