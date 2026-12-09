// main.js: wires the GUI together.
//
// File map:
//   api.js      - HTTP calls to the Rust server (the only network code)
//   typing.js   - display mirror of the typing rules + fast renderer
//   keyboard.js - physical keyboard presets, next-key cue, heatmap
//   results.js  - result screen (all numbers come from the server)
//   insights.js - analytics screen
//   palette.js  - command palette (all settings)
//   sound.js    - optional Web Audio key sounds
//
// The browser records raw keys with timestamps and sends the log to the server when
// the lesson ends; the server replays it through the Rust engine and returns the
// scores. So the GUI and the TUI can never disagree about a result.

import { api } from './api.js';
import { TypingState, TypingView } from './typing.js';
import { Keyboard } from './keyboard.js';
import { renderResult, itemLabel } from './results.js';
import { renderInsights } from './insights.js';
import { initPalette, openPalette, isOpen } from './palette.js';
import { playKey } from './sound.js';

const $ = (id) => document.getElementById(id);

const app = {
  meta: null,
  state: null, // server StateDto
  plan: null, // current LessonPlan
  typing: null, // TypingState
  log: [], // raw input log: [t_ms, key]
  view: 'typing',
  mode: 'Adaptive', // last chosen non-drill mode
  outcome: null,
  busy: false,
  timer: 0,
};

let view; // TypingView
let kb; // Keyboard

// ---------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------

function showError(err) {
  const b = $('banner');
  b.textContent = `${err.message || err}  (click to dismiss)`;
  b.hidden = false;
  console.error(err);
}

function show(name) {
  app.view = name;
  for (const v of ['typing', 'result', 'insights', 'custom']) $(`view-${v}`).hidden = v !== name;
  document.body.classList.remove('focus');
  drawFooter();
}

function drawFooter() {
  const ctx = app.view === 'result' ? 'result' : app.view === 'typing' ? 'typing' : null;
  const items = app.meta.shortcuts.filter((s) => s.context === 'global' || s.context === ctx);
  $('foot').replaceChildren(
    ...items.map((s) => {
      const span = document.createElement('span');
      const k = document.createElement('kbd');
      k.textContent = s.keys;
      span.append(k, ` ${s.description.toLowerCase()}`);
      return span;
    }),
  );
}

function applyState(state) {
  app.state = state;
  document.documentElement.dataset.theme = state.theme;
  $('projected').textContent = `${state.projected_wpm.toFixed(0)} wpm projected`;
  $('streak').textContent = state.streak > 0 ? `${state.streak}d streak` : '';
  $('keyboard').hidden = !state.show_keyboard;
  if (kb && kb.el.dataset.layout !== state.layout) kb.render(state.layout);
}

function markMode(mode) {
  for (const b of document.querySelectorAll('#modes [data-mode]')) {
    b.classList.toggle('on', b.dataset.mode === mode);
  }
}

// ---------------------------------------------------------------------------
// Lessons
// ---------------------------------------------------------------------------

async function newLesson(req) {
  if (app.busy) return;
  app.busy = true;
  try {
    const plan = await api.lesson(req);
    if (plan.mode !== 'Drill') app.mode = plan.mode;
    startPlan(plan);
  } catch (e) {
    showError(e);
  } finally {
    app.busy = false;
  }
}

function startPlan(plan) {
  stopTimer();
  app.plan = plan;
  app.typing = new TypingState(plan.prompt, plan.input_mode === 'Strict');
  app.log = [];
  show('typing');
  markMode(plan.mode === 'Drill' ? null : plan.mode);
  renderIntent(plan);
  $('hint').textContent = plan.replaced.length
    ? `typed as ASCII: ${plan.replaced.map(([a, b]) => `${a} → ${b}`).join('  ')}`
    : '';
  const timed = plan.time_limit_secs != null;
  $('live').hidden = !(timed || app.state.show_live_stats);
  $('live-timer').textContent = timed ? String(plan.time_limit_secs) : '';
  $('live-wpm').textContent = '';
  $('live-acc').textContent = '';
  view.render(app.typing);
  kb.cue(app.typing.expected());
}

// The lesson's purpose: focus items as key chips (punctuation is unreadable inside a
// sentence), grouped by why they were chosen. Falls back to the server's sentence.
const KIND_LABEL = { New: 'new', Review: 'review', Bottleneck: 'slowest', Recent: 'drill' };
function renderIntent(plan) {
  const box = $('intent');
  if (!plan.focus.length) {
    box.textContent = plan.intent;
    return;
  }
  const parts = [];
  for (const kind of ['New', 'Review', 'Bottleneck', 'Recent']) {
    const items = plan.focus.filter((f) => f.kind === kind);
    if (!items.length) continue;
    const g = document.createElement('span');
    g.className = 'intent-group';
    g.append(`${KIND_LABEL[kind]} `);
    for (const f of items) {
      const k = document.createElement('kbd');
      k.textContent = itemLabel(f.item);
      if (f.wpm_cost > 0.05) k.title = `worth ${f.wpm_cost.toFixed(2)} wpm`;
      g.appendChild(k);
    }
    parts.push(g);
  }
  box.replaceChildren(...parts);
}

function restart() {
  if (app.plan) startPlan(app.plan);
}

async function retry() {
  if (!app.plan || app.busy) return;
  app.busy = true;
  try {
    startPlan(await api.retry(app.plan.id));
  } catch (e) {
    showError(e);
  } finally {
    app.busy = false;
  }
}

function startTimer() {
  stopTimer();
  const first = app.log[0][0];
  const limit = app.plan.time_limit_secs;
  app.timer = setInterval(() => {
    const elapsed = (performance.now() - first) / 1000;
    if (limit != null) {
      $('live-timer').textContent = String(Math.max(0, Math.ceil(limit - elapsed)));
      if (elapsed >= limit) finish();
    }
    if (app.state.show_live_stats && elapsed > 0.5) {
      const t = app.typing;
      $('live-wpm').textContent = `${Math.round(t.correctKeystrokes / 5 / (elapsed / 60))} wpm`;
      $('live-acc').textContent = t.keystrokes ? `${Math.floor((t.correctKeystrokes / t.keystrokes) * 100)}%` : '';
    }
  }, 200);
}

function stopTimer() {
  if (app.timer) clearInterval(app.timer);
  app.timer = 0;
}

async function finish() {
  if (app.busy || app.view !== 'typing') return;
  stopTimer();
  app.busy = true;
  try {
    const res = await api.complete(app.plan.id, app.log);
    app.outcome = res.outcome;
    applyState(res.state);
    renderResult(res.outcome, { lastMode: app.plan.mode.toLowerCase() });
    show('result');
  } catch (e) {
    showError(e);
  } finally {
    app.busy = false;
  }
}

// ---------------------------------------------------------------------------
// Keyboard input
// ---------------------------------------------------------------------------

function onTypingKey(e) {
  let input = null;
  if (e.key === 'Backspace') input = e.ctrlKey || e.altKey ? '\u0017' : '\b';
  else if (e.key.length === 1 && !e.ctrlKey && !e.metaKey) input = e.key;
  if (input == null) return false;
  e.preventDefault();
  const t = app.typing;
  if (t.finished || app.busy) return true;
  const before = t.keystrokes;
  const expected = t.expected();
  // e.timeStamp is when the key was pressed (high resolution), so a busy main
  // thread does not distort your measured speed.
  app.log.push([Math.round(e.timeStamp * 10) / 10, input]);
  const changed = t.apply(input);
  view.update(changed);
  if (t.started && !app.timer) {
    startTimer();
    document.body.classList.add('focus');
  }
  if (app.state.sound !== 'Off' && t.keystrokes > before) {
    playKey(app.state.sound, input !== expected && input !== ' ');
  }
  if (t.finished) finish();
  return true;
}

// Armed while Tab is held down; `used` turns true once Enter completed the
// Tab+Enter chord. null means Tab is not held.
let tabChord = null;

function onKeyUp(e) {
  if (e.key !== 'Tab' || !tabChord) return;
  const used = tabChord.used;
  tabChord = null;
  if (used || isOpen()) return;
  // A plain Tab tap: restart. On the typing screen the plan is replayed
  // locally; on the result screen we ask the server for the same text again.
  if (app.view === 'typing') restart();
  else if (app.view === 'result') retry();
}

function onKey(e) {
  if (isOpen()) return; // the palette handles its own keys
  const inField = e.target instanceof HTMLTextAreaElement || e.target instanceof HTMLInputElement;
  if ((e.ctrlKey && e.key.toLowerCase() === 'k') || (e.key === 'Escape' && !inField)) {
    e.preventDefault();
    openCommands();
    return;
  }
  if (e.ctrlKey && e.key.toLowerCase() === 'i') {
    e.preventDefault();
    openInsights();
    return;
  }
  if (inField) {
    if (e.key === 'Enter' && e.ctrlKey && app.view === 'custom') startCustom();
    return;
  }
  // Tab chord (typing and result screens):
  //   tap Tab (press and release)  -> restart the same lesson
  //   hold Tab and press Enter     -> new lesson
  // We can't know on Tab *press* which one the user means, so the press only
  // arms the chord; the action fires on Enter (new lesson) or on Tab release
  // (restart, if Enter never came). See onKeyUp below.
  if (app.view === 'typing' || app.view === 'result') {
    if (e.key === 'Tab') {
      e.preventDefault(); // stop the browser moving focus to the next button
      // e.repeat: holding a key fires repeated keydowns; only the first arms the chord.
      if (!e.repeat) tabChord = { used: false };
      return;
    }
    if (e.key === 'Enter' && tabChord) {
      e.preventDefault();
      tabChord.used = true; // so the Tab release doesn't also restart
      newLesson({ mode: app.mode });
      return;
    }
  }
  if (app.view === 'typing') {
    onTypingKey(e);
    return;
  }
  if (app.view === 'result') {
    const k = e.key.toLowerCase();
    if (k === ' ' || k === 'enter') {
      e.preventDefault();
      newLesson({ mode: app.mode });
    } else if (k === 'd' && app.outcome && app.outcome.autopsy.drill.length) {
      newLesson({ mode: 'Drill', focus: app.outcome.autopsy.drill });
    } else if (k === 'r') {
      retry();
    }
    return;
  }
  if (app.view === 'insights' && (e.key === 'Tab' || e.key === 'Enter')) {
    e.preventDefault();
    newLesson({ mode: app.mode });
  }
}

// ---------------------------------------------------------------------------
// Screens
// ---------------------------------------------------------------------------

async function openInsights() {
  try {
    const a = await api.analytics();
    stopTimer();
    show('insights');
    renderInsights($('insights'), a, app.meta, app.state);
  } catch (e) {
    showError(e);
  }
}

function openCustom() {
  stopTimer();
  show('custom');
  const packs = $('packs');
  packs.replaceChildren(
    ...app.state.packs.map((p) => {
      const row = document.createElement('div');
      row.className = 'pack';
      const pct = Math.round((p.position / Math.max(1, p.length)) * 100);
      const go = document.createElement('button');
      go.textContent = `continue "${p.name}" (${pct}%)`;
      go.addEventListener('click', () => newLesson({ mode: 'Custom', pack: p.index }));
      const del = document.createElement('button');
      del.textContent = 'delete';
      del.className = 'dim';
      del.addEventListener('click', async () => {
        try {
          applyState(await api.deletePack(p.index));
          openCustom();
        } catch (err) {
          showError(err);
        }
      });
      row.append(go, del);
      return row;
    }),
  );
  $('custom-text').focus();
}

function startCustom() {
  const text = $('custom-text').value;
  if (!text.trim()) {
    showError(new Error('Paste some text first.'));
    return;
  }
  newLesson({ mode: 'Custom', custom_text: text });
}

async function setting(patch, relesson) {
  try {
    applyState(await api.settings(patch));
    if (relesson && app.view === 'typing') newLesson({ mode: app.mode });
  } catch (e) {
    showError(e);
  }
}

function openCommands() {
  const s = app.state;
  const cmds = [];
  const add = (group, label, run, current = false) => cmds.push({ group, label, run, current });
  const modes = [
    ['Adaptive', 'adaptive'], ['Code', 'code'], ['Finance', 'finance'],
    ['Timed15', 'test 15s'], ['Timed30', 'test 30s'], ['Timed60', 'test 60s'],
  ];
  for (const [m, l] of modes) add('mode', l, () => newLesson({ mode: m }), app.mode === m);
  add('mode', 'custom text', openCustom);
  if (app.outcome && app.outcome.autopsy.drill.length) {
    add('mode', `drill: ${app.outcome.autopsy.drill.map(itemLabel).join(' ')}`, () => newLesson({ mode: 'Drill', focus: app.outcome.autopsy.drill }));
  }
  for (const [sc, l] of app.meta.scopes) add('keys', l, () => setting({ scope: sc }, true), s.scope === sc);
  for (const [t, l] of app.meta.themes) add('theme', l, () => setting({ theme: t }), s.theme === t);
  for (const l of app.meta.layouts) add('keyboard', l.name, () => setting({ layout: l.id }), s.layout === l.id);
  add('keyboard', s.show_keyboard ? 'hide keyboard' : 'show keyboard', () => setting({ show_keyboard: !s.show_keyboard }));
  add('typing', s.input_mode === 'Strict' ? 'strict mode: on (turn off)' : 'strict mode: off (turn on)', () =>
    setting({ input_mode: s.input_mode === 'Strict' ? 'Normal' : 'Strict' }, true));
  add('typing', s.show_live_stats ? 'hide live wpm' : 'show live wpm', () => setting({ show_live_stats: !s.show_live_stats }));
  for (const snd of ['Off', 'Soft', 'Click']) add('sound', snd.toLowerCase(), () => setting({ sound: snd }), s.sound === snd);
  const goals = [
    ['balanced 50/30/20', { prose: 0.5, code: 0.3, finance: 0.2 }],
    ['prose only', { prose: 1, code: 0, finance: 0 }],
    ['code heavy 30/60/10', { prose: 0.3, code: 0.6, finance: 0.1 }],
    ['finance heavy 40/10/50', { prose: 0.4, code: 0.1, finance: 0.5 }],
  ];
  for (const [l, g] of goals) {
    const cur = Math.abs(s.goal.prose - g.prose) < 0.01 && Math.abs(s.goal.code - g.code) < 0.01;
    add('goal', l, () => setting({ goal: g }, true), cur);
  }
  add('view', 'insights', openInsights);
  add('view', 'export history (CSV)', () => { window.location.href = '/api/export.csv'; });
  openPalette(cmds, () => {});
}

// ---------------------------------------------------------------------------
// Start-up
// ---------------------------------------------------------------------------

async function init() {
  try {
    const [meta, state] = await Promise.all([api.meta(), api.state()]);
    app.meta = meta;
    kb = new Keyboard($('keyboard'), meta);
    applyState(state);
    kb.render(state.layout);
    view = new TypingView($('text'), $('caret'), $('text-wrap'));
    view.onFrame = () => kb.cue(app.typing && app.typing.expected());
    // Web fonts change letter widths: measure again once they are ready.
    document.fonts.ready.then(() => view.remeasure());
    initPalette();
    window.addEventListener('keydown', onKey);
    window.addEventListener('keyup', onKeyUp);
    // If the window loses focus mid-chord we never see Tab's keyup; disarm so
    // the next unrelated Tab release doesn't act on a stale chord.
    window.addEventListener('blur', () => { tabChord = null; });
    document.body.addEventListener('mousemove', () => document.body.classList.remove('focus'));
    $('banner').addEventListener('click', () => { $('banner').hidden = true; });
    document.addEventListener('click', (e) => {
      const b = e.target.closest('button');
      if (!b) return;
      if (b.dataset.mode) newLesson({ mode: b.dataset.mode });
      const a = b.dataset.action;
      if (a === 'home' || a === 'next') newLesson({ mode: app.mode });
      else if (a === 'drill' && app.outcome) newLesson({ mode: 'Drill', focus: app.outcome.autopsy.drill });
      else if (a === 'retry') retry();
      else if (a === 'insights') openInsights();
      else if (a === 'palette') openCommands();
      else if (a === 'custom') openCustom();
      else if (a === 'custom-start') startCustom();
      b.blur(); // keep Space/Enter for typing, not for re-clicking the button
    });
    await newLesson({ mode: 'Adaptive' });
  } catch (e) {
    showError(e);
  }
}

init();
