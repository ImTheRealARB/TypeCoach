// main.js: wires the GUI together.
//
// File map:
//   api.js      - HTTP calls to the Rust server (the only network code)
//   typing.js   - display mirror of the typing rules + fast renderer
//   keyboard.js - physical keyboard presets, next-key cue, heatmap
//   results.js  - result screen (all numbers come from the server)
//   insights.js - analytics screen
//   settings.js - settings screen
//   charts.js   - the line chart and the practice calendar
//   dom.js      - element builder, labels, the tooltip
//   palette.js  - command palette (every action and setting by name)
//   sound.js    - optional Web Audio key sounds
//
// The browser records raw keys with timestamps and sends the log to the server when
// the lesson ends; the server replays it through the Rust engine and returns the
// scores. So the GUI and the TUI can never disagree about a result.

import { api } from './api.js';
import { TypingState, TypingView } from './typing.js';
import { Keyboard } from './keyboard.js';
import { renderResult } from './results.js';
import { renderInsights } from './insights.js';
import { renderSettings } from './settings.js';
import { h, itemLabel, itemName, keycap, initTooltip, hideTip } from './dom.js';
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

const VIEWS = ['typing', 'result', 'insights', 'settings', 'custom'];

function show(name) {
  app.view = name;
  for (const v of VIEWS) $(`view-${v}`).hidden = v !== name;
  for (const b of document.querySelectorAll('[data-view]')) b.setAttribute('aria-current', String(b.dataset.view === name));
  markMode();
  document.body.classList.remove('focus');
  document.body.dataset.view = name;
  hideTip();
  window.scrollTo(0, 0);
  drawFooter();
}

function drawFooter() {
  const ctx = app.view === 'typing' || app.view === 'result' ? app.view : 'screen';
  const seen = new Set();
  // The result screen's buttons already show their own keys, so the footer skips those.
  const items = app.meta.shortcuts
    .filter((s) => s.context === 'global' || (s.context === ctx && ctx !== 'result'))
    .filter((s) => !seen.has(s.description) && seen.add(s.description));
  $('foot').replaceChildren(...items.map((s) => h('span', {}, h('kbd', {}, s.keys), ` ${s.description}`)));
}

function applyState(state) {
  app.state = state;
  document.documentElement.dataset.theme = state.theme;
  const now = state.summary.wpm;
  $('speed').textContent = now == null ? '' : `${Math.round(now)} wpm`;
  $('speed').dataset.tip = 'Your real speed: the median of your last 10 lessons';
  $('keyboard').hidden = !state.show_keyboard;
  if (kb && kb.el.dataset.layout !== state.layout) kb.render(state.layout);
}

// Highlights the mode of the lesson on screen (none on insights or settings).
function markMode() {
  const lesson = app.view === 'typing' || app.view === 'result';
  for (const b of document.querySelectorAll('#modes [data-mode]')) {
    b.setAttribute('aria-current', String(lesson && b.dataset.mode === app.mode && app.plan?.mode === app.mode));
  }
  if (lesson && app.plan?.mode === 'Custom') document.querySelector('[data-view="custom"]').setAttribute('aria-current', 'true');
}

// ---------------------------------------------------------------------------
// Lessons
// ---------------------------------------------------------------------------

async function newLesson(req) {
  if (app.busy) return;
  app.busy = true;
  try {
    const plan = await api.lesson(req);
    // "Next lesson" repeats the last mode. A drill or your own text is a detour from it.
    if (!['Drill', 'Custom'].includes(plan.mode)) app.mode = plan.mode;
    app.pack = plan.pack ? plan.pack[0] : null; // a long text you are part-way through
    startPlan(plan);
  } catch (e) {
    showError(e);
  } finally {
    app.busy = false;
  }
}

// What Space, Enter and Tab+Enter ask for: the next passage of your own long text while
// you are in one, otherwise another lesson in the last mode.
function nextLesson() {
  newLesson(app.pack == null ? { mode: app.mode } : { mode: 'Custom', pack: app.pack });
}

function startPlan(plan) {
  stopTimer();
  app.plan = plan;
  app.typing = new TypingState(plan.prompt, plan.input_mode === 'Strict');
  app.log = [];
  show('typing');
  renderIntent(plan);
  setHint(plan.replaced.length ? `Typed as plain characters: ${plan.replaced.map(([a, b]) => `${a} as ${b}`).join(', ')}` : '');
  app.timed = plan.time_limit_secs != null;
  $('live-timer').textContent = app.timed ? `${plan.time_limit_secs}s` : '';
  $('live-wpm').textContent = '';
  $('live-acc').textContent = '';
  view.render(app.typing, { breaks: plan.breaks, code: plan.domain === 'Code', timed: app.timed });
  drawProgress();
  kb.cue(app.typing.expected());
}

// Writes text only when it changed: every write makes the browser lay the line out again.
function setText(id, text) {
  if ($(id).textContent !== text) $(id).textContent = text;
}

function setHint(text) {
  setText('hint', text);
}

function drawProgress() {
  const t = app.typing;
  // A timed test has its countdown instead.
  const done = app.timed ? 0 : t.wordIdx / Math.max(1, t.words.length);
  if (done === app.done) return; // the bar moves per word, not per key
  app.done = done;
  $('progress').firstElementChild.style.transform = `scaleX(${done})`;
}

// Why this text: the items it was chosen for, grouped by reason.
const REASON = { New: 'new', Review: 'due for review', Bottleneck: 'your slowest', Unproven: 'practising', Recent: 'drilling' };
// "Your slowest" needs evidence: with no measured cost yet, the key is only being tried out.
const reasonOf = (f) => (f.kind === 'Bottleneck' && f.wpm_cost < 0.02 ? 'Unproven' : f.kind);
function renderIntent(plan) {
  const groups = Object.entries(REASON)
    .map(([kind, name]) => [name, plan.focus.filter((f) => reasonOf(f) === kind)])
    .filter(([, items]) => items.length)
    .map(([name, items]) => h('span', { class: 'group' }, name, ...items.map((f) => {
      const often = f.lift >= 1.5 ? `, ${f.lift < 10 ? f.lift.toFixed(1) : Math.round(f.lift)} times as often as usual` : '';
      return keycap(f.item, `${itemName(f.item)}\n${f.hits} in this text${often}`);
    })));
  // Plain text for tests and your own text, where nothing is targeted.
  $('intent').replaceChildren(...(groups.length ? groups : [plan.intent]));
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
      setText('live-timer', `${Math.max(0, Math.ceil(limit - elapsed))}s`);
      if (elapsed >= limit) finish();
    }
    if (app.state.show_live_stats && elapsed > 0.5) {
      const t = app.typing;
      setText('live-wpm', `${Math.round(t.correctKeystrokes / 5 / (elapsed / 60))} wpm`);
      setText('live-acc', t.keystrokes ? `${Math.floor((t.correctKeystrokes / t.keystrokes) * 100)}%` : '');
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
    renderResult($('view-result'), res, app.plan);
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
  // At the end of a code line your hand reaches for Enter: count it as the space.
  else if (e.key === 'Enter' && app.typing.expected() === ' ' && app.plan.breaks.includes(app.typing.wordIdx)) input = ' ';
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
  drawProgress();
  setHint(e.getModifierState('CapsLock') ? 'Caps Lock is on' : '');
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
  if (e.key === 'Escape') {
    e.preventDefault();
    if (app.view === 'typing' || app.view === 'result') openCommands();
    else back();
    return;
  }
  if (e.ctrlKey && e.key.toLowerCase() === 'k') {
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
      nextLesson();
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
      nextLesson();
    } else if (k === 'd' && app.outcome && app.outcome.autopsy.drill.length) {
      newLesson({ mode: 'Drill', focus: app.outcome.autopsy.drill });
    } else if (k === 'r') {
      retry();
    }
    return;
  }
}

// ---------------------------------------------------------------------------
// Screens
// ---------------------------------------------------------------------------

// Leaves insights, settings or custom text. An unfinished lesson starts over (its clock
// kept running); after a finished one, a new lesson begins.
function back() {
  if (app.typing && !app.typing.finished) restart();
  else newLesson({ mode: app.mode });
}

function openSettings() {
  stopTimer();
  show('settings');
  drawSettings();
}

function drawSettings() {
  // Redrawing replaces the button you just pressed, so put the keyboard focus back.
  const label = document.activeElement?.closest('#view-settings')
    ? document.activeElement.getAttribute('aria-label') || document.activeElement.textContent : null;
  renderSettings($('view-settings'), app.meta, app.state, (patch) => setting(patch));
  if (label) {
    [...$('view-settings').querySelectorAll('button, input')]
      .find((b) => (b.getAttribute('aria-label') || b.textContent) === label)?.focus();
  }
}

async function openInsights() {
  try {
    const a = await api.analytics();
    stopTimer();
    show('insights');
    renderInsights($('view-insights'), a, app.meta, app.state, (focus) => newLesson({ mode: 'Drill', focus }));
  } catch (e) {
    showError(e);
  }
}

function openCustom() {
  stopTimer();
  show('custom');
  const packs = $('packs');
  const remove = async (index) => {
    try {
      applyState(await api.deletePack(index));
      app.pack = null; // pack numbers shift after a delete, so stop pointing at one
      openCustom();
    } catch (err) {
      showError(err);
    }
  };
  packs.replaceChildren(
    ...(app.state.packs.length ? [h('h2', {}, 'Saved texts')] : []),
    ...app.state.packs.map((p) => {
      const pct = Math.round((p.position / Math.max(1, p.length)) * 100);
      return h('div', { class: 'pack' },
        h('span', { class: 'name' }, `${p.name}...`),
        h('div', { class: 'track' }, h('div', { style: { width: `${pct}%` } })),
        h('span', { class: 'num' }, `${pct}%`),
        h('button', { class: 'small', 'aria-label': `Continue ${p.name}`, onclick: () => newLesson({ mode: 'Custom', pack: p.index }) }, 'Continue'),
        h('button', { class: 'small quiet', 'aria-label': `Delete ${p.name}`, onclick: () => remove(p.index) }, 'Delete'));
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

// Settings that change what a lesson contains or how it is scored.
const LESSON_SETTINGS = ['scope', 'goal', 'lesson_secs', 'input_mode'];

async function setting(patch) {
  try {
    applyState(await api.settings(patch));
    if (Object.keys(patch).some((k) => LESSON_SETTINGS.includes(k))) {
      app.typing = null; // the lesson in the background no longer fits
      if (app.view === 'typing') newLesson({ mode: app.mode });
    }
    if (app.view === 'settings') drawSettings();
  } catch (e) {
    applyState(app.state); // not saved, so show what is (a previewed theme goes back)
    showError(e);
  }
}

function openCommands() {
  const s = app.state;
  const cmds = [];
  const add = (group, label, run, current = false, more = {}) => cmds.push({ group, label, run, current, ...more });
  if (app.plan) {
    // The server hands a finished text out again; an unfinished one is still here.
    const again = app.typing && !app.typing.finished ? restart : retry;
    add('lesson', 'new lesson', nextLesson, false, { keys: 'Tab+Enter' });
    add('lesson', 'same text again', again, false, { keys: 'Tab' });
  }
  add('open', 'insights', openInsights, false, { keys: 'Ctrl+I' });
  add('open', 'settings', openSettings);
  const modes = [
    ['Adaptive', 'adaptive'], ['Prose', 'prose'], ['Code', 'code'], ['Finance', 'finance'],
    ['Timed15', 'test 15s'], ['Timed30', 'test 30s'], ['Timed60', 'test 60s'],
  ];
  for (const [m, l] of modes) add('mode', l, () => newLesson({ mode: m }), app.mode === m);
  add('mode', 'your own text', openCustom);
  if (app.outcome && app.outcome.autopsy.drill.length) {
    add('mode', `drill: ${app.outcome.autopsy.drill.map(itemLabel).join(' ')}`, () => newLesson({ mode: 'Drill', focus: app.outcome.autopsy.drill }));
  }
  for (const [sc, l] of app.meta.scopes) add('keys', l, () => setting({ scope: sc }), s.scope === sc);
  for (const [t, l] of app.meta.themes) {
    // Moving through the themes shows each one on the page behind; Esc puts yours back.
    add('theme', l, () => setting({ theme: t }), s.theme === t, { preview: () => { document.documentElement.dataset.theme = t; } });
  }
  for (const l of app.meta.layouts) add('keyboard', l.name, () => setting({ layout: l.id }), s.layout === l.id);
  add('keyboard', s.show_keyboard ? 'hide keyboard' : 'show keyboard', () => setting({ show_keyboard: !s.show_keyboard }));
  for (const n of [30, 45, 60, 90]) add('length', `${n} seconds`, () => setting({ lesson_secs: n }), s.lesson_secs === n);
  add('typing', s.input_mode === 'Strict' ? 'stop on mistakes: turn off' : 'stop on mistakes: turn on', () =>
    setting({ input_mode: s.input_mode === 'Strict' ? 'Normal' : 'Strict' }));
  add('typing', s.show_live_stats ? 'hide live speed' : 'show live speed', () => setting({ show_live_stats: !s.show_live_stats }));
  for (const snd of ['Off', 'Soft', 'Click']) add('sound', snd.toLowerCase(), () => setting({ sound: snd }), s.sound === snd);
  const goals = [
    ['50% prose, 30% code, 20% finance', { prose: 0.5, code: 0.3, finance: 0.2 }],
    ['only prose', { prose: 1, code: 0, finance: 0 }],
    ['mostly code', { prose: 0.3, code: 0.6, finance: 0.1 }],
    ['mostly finance', { prose: 0.4, code: 0.1, finance: 0.5 }],
  ];
  for (const [l, g] of goals) {
    const cur = Math.abs(s.goal.prose - g.prose) < 0.01 && Math.abs(s.goal.code - g.code) < 0.01;
    add('text mix', l, () => setting({ goal: g }), cur);
  }
  add('open', 'export history (CSV)', () => { window.location.href = '/api/export.csv'; });
  const unpreview = () => { document.documentElement.dataset.theme = app.state.theme; };
  openPalette(cmds, unpreview);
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
    initTooltip();
    window.addEventListener('keydown', onKey);
    window.addEventListener('keyup', onKeyUp);
    // If the window loses focus mid-chord we never see Tab's keyup; disarm so
    // the next unrelated Tab release doesn't act on a stale chord.
    window.addEventListener('blur', () => {
      tabChord = null;
      document.body.classList.add('away'); // shows "Click to keep typing"
    });
    window.addEventListener('focus', () => document.body.classList.remove('away'));
    // Real movement only: Chrome also fires this event when the page moves under the mouse.
    document.body.addEventListener('mousemove', (e) => {
      if (e.movementX || e.movementY) document.body.classList.remove('focus');
    });
    $('banner').addEventListener('click', () => { $('banner').hidden = true; });
    document.addEventListener('click', (e) => {
      const b = e.target.closest('button');
      if (!b) return;
      if (b.dataset.mode) newLesson({ mode: b.dataset.mode });
      const a = b.dataset.action;
      if (a === 'home') newLesson({ mode: app.mode });
      else if (a === 'next') nextLesson();
      else if (a === 'drill' && app.outcome) newLesson({ mode: 'Drill', focus: app.outcome.autopsy.drill });
      else if (a === 'retry') retry();
      else if (a === 'insights') openInsights();
      else if (a === 'settings') openSettings();
      else if (a === 'back') back();
      else if (a === 'custom') openCustom();
      else if (a === 'custom-start') startCustom();
      // Keep Space and Enter for typing instead of re-clicking the button.
      if (app.view === 'typing' || app.view === 'result') b.blur();
    });
    await newLesson({ mode: 'Adaptive' });
  } catch (e) {
    showError(e);
  }
}

init();
