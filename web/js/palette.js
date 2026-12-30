// palette.js: the command palette (Ctrl+K or Esc). Every action and setting lives here,
// with its shortcut beside it, so this list is also the help screen. Type to filter,
// arrows to move, Enter to run.
//
// A command is { group, label, run, current?, keys?, preview? }:
//   current -> gets a tick     keys -> its shortcut, shown on the right
//   preview -> called when you move onto it (themes show themselves on the page behind)

import { h } from './dom.js';

const box = () => document.getElementById('palette');
const input = () => document.getElementById('palette-input');
const listEl = () => document.getElementById('palette-list');

let commands = [];
let shown = [];
let rows = []; // the <li> of each shown command
let active = 0;
let undoPreview = null;

export function isOpen() {
  return !box().hidden;
}

// undo: puts the page back after a preview that was not chosen.
export function openPalette(cmds, undo) {
  commands = cmds;
  undoPreview = undo;
  box().hidden = false;
  input().value = '';
  filter('');
  input().focus();
}

function hide() {
  box().hidden = true;
  // The browser takes the focus off a hidden input only at its next frame. Without this,
  // keys typed right after closing would still go to the input and be lost.
  input().blur();
}

export function closePalette() {
  if (box().hidden) return;
  hide();
  undoPreview();
}

function filter(q) {
  const terms = q.toLowerCase().split(/\s+/).filter(Boolean);
  shown = commands.filter((c) => terms.every((t) => `${c.group} ${c.label}`.toLowerCase().includes(t)));
  undoPreview(); // the command that was being previewed may have left the list
  draw();
  // "theme" lists all five: start on the one in use, so nothing changes until you move.
  const current = shown.findIndex((c) => c.current);
  const oneGroup = shown.every((c) => c.group === shown[0].group);
  select(oneGroup && current > 0 ? current : 0, false);
}

// Builds the list once per search. Moving through it only touches two rows (see select).
function draw() {
  rows = shown.map((c, i) => h('li', {
    id: `cmd-${i}`,
    role: 'option',
    class: `${c.current ? 'current' : ''}${i > 0 && shown[i - 1].group !== c.group ? ' first' : ''}`,
    onmousemove: () => { if (i !== active) select(i); },
    onmousedown: (e) => { e.preventDefault(); run(c); }, // keep the focus in the input
  },
  // A group is named once, on its first row.
  h('small', {}, i === 0 || shown[i - 1].group !== c.group ? c.group : ''), c.label, c.keys && h('kbd', {}, c.keys)));
  listEl().replaceChildren(...(rows.length ? rows : [h('li', { class: 'none', role: 'option', 'aria-disabled': 'true' }, 'No command matches. Try a shorter word.')]));
}

function select(i, preview = true) {
  if (!rows.length) {
    input().removeAttribute('aria-activedescendant');
    return;
  }
  rows[active]?.classList.remove('active');
  rows[active]?.setAttribute('aria-selected', 'false');
  active = i;
  rows[i].classList.add('active');
  rows[i].setAttribute('aria-selected', 'true');
  // The focus stays in the input; this tells a screen reader which row Enter would run.
  input().setAttribute('aria-activedescendant', rows[i].id);
  rows[i].scrollIntoView({ block: 'nearest' });
  if (!preview) return;
  if (shown[i].preview) shown[i].preview();
  else undoPreview();
}

function run(c) {
  // A previewed theme stays up while the server saves it; undoing it first would flash.
  if (c.preview) {
    hide();
    c.preview(); // clicked without moving over it first
  } else closePalette();
  c.run();
}

export function initPalette() {
  input().addEventListener('input', (e) => filter(e.target.value));
  input().addEventListener('keydown', (e) => {
    const n = rows.length;
    const move = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    // The ends are joined: Up on the first row goes to the last.
    if (move) { if (n) select((active + move + n) % n); }
    else if (e.key === 'Enter') { if (shown[active]) run(shown[active]); }
    else if (e.key === 'Escape') closePalette();
    else if (e.key !== 'Tab') { e.stopPropagation(); return; } // ordinary typing
    e.preventDefault(); // Tab too: there is nowhere else to go inside the palette
    e.stopPropagation();
  });
  box().addEventListener('mousedown', (e) => {
    if (e.target === box()) closePalette();
  });
}
