// results.js: the result screen. Every number was computed by the Rust engine when it
// replayed your input log; this file only draws it.
//
// Reading order: how fast was I (compared with my usual)? where in the text did it go
// wrong? what is worth another 20 seconds?

import { h, itemLabel, itemName, keycap, delta, plural } from './dom.js';
import { timeline } from './charts.js';

// "3 WPM above your usual 71", or nothing for the first lessons.
function versus(now, usual, unit, digits) {
  const d = delta(now, usual, unit, digits);
  if (!d) return null;
  const cls = d.d === 0 ? '' : d.d > 0 ? 'up' : 'down';
  return h('span', { class: `versus ${cls}` }, `${d.text} your usual ${usual.toFixed(digits)}`);
}

// Pace over the lesson. One second holds only a handful of keys, so each point averages
// the seconds around it; the raw per-second numbers jump in steps of 12 WPM.
function paceChart(chart, average) {
  const raw = chart.raw_wpm;
  const points = raw.map((_, i) => {
    const near = raw.slice(Math.max(0, i - 1), i + 2);
    const v = near.reduce((a, b) => a + b, 0) / near.length;
    const errors = chart.errors[i] || 0;
    return {
      line: v,
      bad: errors > 0,
      tip: `${i + 1}s: ${Math.round(v)} wpm${errors ? `\n${plural(errors, 'wrong key')}` : ''}`,
    };
  });
  return timeline(points, { height: 134, dots: false, minSpan: 60, seconds: true, label: 'Typing pace over the lesson', reference: { value: average, label: 'average' } });
}

// The lesson text again, tinted where you hesitated and marked where you slipped.
function replayText(words, breaks) {
  const rowEnds = new Set(breaks);
  const box = h('p', { class: 'replay' });
  words.forEach((w, i) => {
    const slower = Math.round((Math.exp(w.heat) - 1) * 100);
    const pace = slower >= 5 ? `${slower}% slower than your par` : slower <= -5 ? `${-slower}% faster than your par` : 'at your par';
    box.append(
      h('span', {
        class: `rw${w.correct ? '' : ' wrong'}`,
        style: { '--heat': Math.max(0, Math.min(1, (w.heat - 0.1) / 0.6)).toFixed(2) },
        'data-tip': w.correct ? pace : `you typed "${w.typed}"`,
      }, w.target),
      ' ',
    );
    if (rowEnds.has(i)) box.append(h('br'));
  });
  return box;
}

function mistakes(a) {
  const e = a.errors;
  const left = [[e.substitutions, 'wrong key'], [e.omissions, 'skipped letter'], [e.insertions, 'extra letter'], [e.transpositions, 'swapped pair']]
    .filter(([n]) => n > 0)
    .map(([n, name]) => plural(n, name));
  if (!left.length && !e.corrected) return h('p', { class: 'quiet' }, 'No mistakes.');
  const parts = [];
  if (e.corrected) parts.push(`You fixed ${plural(e.corrected, 'typo')} on the way`);
  if (left.length) parts.push(`${e.corrected ? 'left' : 'You left'} ${left.join(', ')}`);
  const box = h('div', {}, h('p', {}, `${parts.join(' and ')}.`));
  // "x for n" already says that n was missed, so only name the keys that line leaves out.
  const said = new Set(a.confusions.slice(0, 3).map(([pair]) => pair.split('>')[0]));
  const missed = a.missed.filter((m) => !said.has(m.item));
  if (missed.length) {
    box.append(h('p', { class: 'row' }, 'Missed ', ...missed.map((m) => keycap(m.item, `missed ${plural(m.count, 'time')}`))));
  }
  if (a.confusions.length) {
    box.append(h('p', { class: 'row' }, 'Typed ', ...a.confusions.slice(0, 3).flatMap(([pair], i) => {
      const [want, got] = pair.split('>');
      return [i ? ', ' : '', h('kbd', { class: 'item' }, itemLabel(got)), ' for ', h('kbd', { class: 'item' }, itemLabel(want))];
    })));
  }
  return box;
}

function slowest(items) {
  if (!items.length) return h('p', { class: 'quiet' }, 'No move was much slower than your usual pace.');
  const max = Math.max(...items.map((s) => s.pct_slower));
  return h('ul', { class: 'bars' }, items.map((s) => h('li', { 'data-tip': `${itemName(s.item)}: ${Math.round(s.ms)} ms, ${plural(s.count, 'time')}` },
    h('kbd', { class: 'item' }, itemLabel(s.item)),
    h('div', { class: 'track' }, h('div', { style: { width: `${(s.pct_slower / max) * 100}%` } })),
    h('span', {}, `${Math.round(s.pct_slower)}% slower`))));
}

export function renderResult(root, res, plan) {
  const out = res.outcome;
  const m = out.metrics;
  const a = out.autopsy;
  // A drill is hard on purpose and code is slower than prose: only compare like with like.
  const comparable = !['Drill', 'Custom'].includes(plan.mode);
  const same = res.before.by_domain.find(([d, , n]) => d === plan.domain && n >= 3);
  const usualWpm = comparable ? (same ? same[1] : res.before.wpm) : null;
  const usualAcc = comparable ? res.before.accuracy : null;

  const news = [];
  if (out.personal_best && out.previous_best) news.push(`Personal best for ${out.record_label ?? plan.mode.toLowerCase()}, was ${Math.round(out.previous_best)}`);
  if (out.update.unlocked) news.push(['New key to work on: ', h('kbd', { class: 'item' }, out.update.unlocked)]);

  const drill = a.drill.length > 0;
  // The number and its unit sit on one line; the comparison goes under both.
  const big = (value, unit, compare, cls = '') => h('div', { class: `big ${cls}` }, h('p', {}, h('strong', {}, value), ' ', unit), compare);
  root.replaceChildren(
    h('div', { class: 'score' },
      big(String(Math.round(m.net_wpm)), 'wpm', versus(m.net_wpm, usualWpm, '', 0)),
      big(`${Math.floor(m.accuracy_pct)}%`, 'accuracy', versus(m.accuracy_pct, usualAcc, '', 0), 'second'),
      h('dl', { class: 'facts' },
        h('div', { 'data-tip': 'All keys, mistakes included' }, h('dt', {}, 'raw'), h('dd', {}, String(Math.round(m.raw_wpm)))),
        h('div', { 'data-tip': 'Your fastest single word' }, h('dt', {}, 'best word'), h('dd', {}, String(Math.round(m.burst_wpm)))),
        h('div', { 'data-tip': 'How even your pace was (100% = perfectly steady)' }, h('dt', {}, 'steadiness'), h('dd', {}, `${Math.round(m.consistency_pct)}%`)),
        h('div', {}, h('dt', {}, 'time'), h('dd', {}, `${Math.round(m.duration_secs)}s`)))),
    ...news.map((n) => h('p', { class: 'news' }, ...[n].flat())),
    replayText(a.words, plan.breaks),
    paceChart(out.chart, m.raw_wpm),
    h('div', { class: 'cols' },
      h('section', {}, h('h2', {}, 'Mistakes'), mistakes(a)),
      h('section', {}, h('h2', {}, 'Slowest moves'), slowest(a.slowest))),
    h('div', { class: 'actions' },
      h('button', { class: 'primary', 'data-action': 'next' }, 'Next lesson ', h('kbd', {}, 'Space')),
      drill && h('button', { 'data-action': 'drill' }, 'Drill ', ...a.drill.map((i) => h('kbd', { class: 'item' }, itemLabel(i))), h('span', { class: 'extra-words' }, 'for 20s'), h('kbd', {}, 'D')),
      h('button', { 'data-action': 'retry' }, 'Same text again ', h('kbd', {}, 'Tab'))),
  );
}
