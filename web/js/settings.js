// settings.js: the settings screen. Every change is saved at once by the server; the same
// options are in the command palette (Ctrl+K) for the keyboard.

import { h } from './dom.js';

const DOMAINS = [['prose', 'Everyday writing'], ['code', 'Code'], ['finance', 'Finance']];

// A row of buttons where exactly one is on.
function choice(options, current, pick, label) {
  return h('div', { class: 'seg', role: 'group', 'aria-label': label },
    options.map(([value, name]) => h('button', { 'aria-pressed': String(value === current), onclick: () => pick(value) }, name)));
}

function toggle(on, flip, label) {
  return h('button', { class: 'switch', role: 'switch', 'aria-checked': String(on), 'aria-label': label, onclick: flip }, h('i'));
}

function row(name, note, control) {
  return h('div', { class: 'setting' }, h('div', {}, h('strong', {}, name), note && h('p', {}, note)), control);
}

// Three sliders that always add up to 100%: moving one takes from (or gives to) the
// others in proportion.
function mixControl(goal, save) {
  const mix = { prose: goal.prose, code: goal.code, finance: goal.finance };
  const box = h('div', { class: 'mix' });
  const outs = {};
  const inputs = {};
  const paint = () => {
    for (const [k] of DOMAINS) {
      inputs[k].value = Math.round(mix[k] * 100);
      inputs[k].style.setProperty('--fill', `${mix[k] * 100}%`);
      outs[k].textContent = `${Math.round(mix[k] * 100)}%`;
    }
  };
  for (const [k, name] of DOMAINS) {
    outs[k] = h('output', {});
    inputs[k] = h('input', {
      type: 'range', min: 0, max: 100, step: 5, 'aria-label': `${name} share`,
      oninput: (e) => {
        const v = Number(e.target.value) / 100;
        const others = DOMAINS.map(([d]) => d).filter((d) => d !== k);
        const sum = others.reduce((t, d) => t + mix[d], 0);
        for (const d of others) mix[d] = sum > 0 ? (mix[d] / sum) * (1 - v) : (1 - v) / others.length;
        mix[k] = v;
        paint();
      },
      onchange: () => save({ ...mix }),
    });
    box.append(h('label', {}, h('span', {}, name), inputs[k], outs[k]));
  }
  paint();
  return box;
}

export function renderSettings(root, meta, state, save) {
  const swatch = ([id, name]) => h('button', {
    class: 'swatch', 'data-theme': id, 'aria-pressed': String(id === state.theme), onclick: () => save({ theme: id }),
    // The sample word is decoration: a screen reader should only hear the theme's name.
  }, h('span', { class: 'preview', 'aria-hidden': 'true' }, h('b', {}, 'ty'), h('i', {}, 'pe')), name);

  root.replaceChildren(
    h('section', {},
      h('h2', {}, 'What you type'),
      row('Text mix', 'Adaptive lessons rotate between these. Your weak spots are ranked by what this text uses.', mixControl(state.goal, (goal) => save({ goal }))),
      row('Lesson length', null, choice([[30, '30s'], [45, '45s'], [60, '1 min'], [90, '1.5 min']], state.lesson_secs, (v) => save({ lesson_secs: v }), 'Lesson length')),
      row('Focus on', 'Narrows what adaptive lessons aim at. The text stays real.', choice(meta.scopes, state.scope, (v) => save({ scope: v }), 'Key group'))),
    h('section', {},
      h('h2', {}, 'While typing'),
      row('Stop on mistakes', 'You must press the right key before moving on.', toggle(state.input_mode === 'Strict', () => save({ input_mode: state.input_mode === 'Strict' ? 'Normal' : 'Strict' }), 'Stop on mistakes')),
      row('Live speed', null, toggle(state.show_live_stats, () => save({ show_live_stats: !state.show_live_stats }), 'Live speed')),
      row('Keyboard with next key', null, toggle(state.show_keyboard, () => save({ show_keyboard: !state.show_keyboard }), 'Show keyboard')),
      row('Keyboard shape', null, choice(meta.layouts.map((l) => [l.id, l.name]), state.layout, (v) => save({ layout: v }), 'Keyboard shape')),
      row('Key sound', null, choice([['Off', 'off'], ['Soft', 'soft'], ['Click', 'click']], state.sound, (v) => save({ sound: v }), 'Key sound'))),
    h('section', {},
      h('h2', {}, 'Theme'),
      h('div', { class: 'swatches' }, meta.themes.map(swatch))),
    h('p', { class: 'quiet' }, 'Your data stays on this computer, in ', h('code', {}, state.data_dir), '. ', h('a', { href: '/api/export.csv', download: 'typecoach_sessions.csv' }, 'Export your history'), ' as a spreadsheet.'),
  );
}
