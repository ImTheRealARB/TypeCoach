// palette.js: the command palette (Ctrl+K or Esc). All settings live here, so the
// typing screen stays clean. Type to filter, arrows to move, Enter to run.

const box = () => document.getElementById('palette');
const input = () => document.getElementById('palette-input');
const listEl = () => document.getElementById('palette-list');

let commands = [];
let shown = [];
let active = 0;
let onClose = null;

export function isOpen() {
  return !box().hidden;
}

export function openPalette(cmds, close) {
  commands = cmds;
  onClose = close;
  box().hidden = false;
  input().value = '';
  filter('');
  input().focus();
}

export function closePalette() {
  if (box().hidden) return;
  box().hidden = true;
  if (onClose) onClose();
}

function filter(q) {
  const terms = q.toLowerCase().split(/\s+/).filter(Boolean);
  shown = commands.filter((c) => terms.every((t) => `${c.group} ${c.label}`.toLowerCase().includes(t)));
  active = 0;
  draw();
}

function draw() {
  const ul = listEl();
  ul.replaceChildren(
    ...shown.slice(0, 60).map((c, i) => {
      const li = document.createElement('li');
      li.className = (i === active ? 'active' : '') + (c.current ? ' current' : '');
      li.setAttribute('role', 'option');
      li.setAttribute('aria-selected', String(i === active));
      const g = document.createElement('small');
      g.textContent = c.group;
      li.append(g, document.createTextNode(c.label));
      li.addEventListener('mousedown', (e) => {
        e.preventDefault();
        run(c);
      });
      return li;
    }),
  );
  const a = ul.children[active];
  if (a) a.scrollIntoView({ block: 'nearest' });
}

function run(c) {
  closePalette();
  c.run();
}

export function initPalette() {
  input().addEventListener('input', (e) => filter(e.target.value));
  input().addEventListener('keydown', (e) => {
    if (e.key === 'ArrowDown') {
      active = Math.min(shown.length - 1, active + 1);
      draw();
      e.preventDefault();
    } else if (e.key === 'ArrowUp') {
      active = Math.max(0, active - 1);
      draw();
      e.preventDefault();
    } else if (e.key === 'Enter') {
      if (shown[active]) run(shown[active]);
      e.preventDefault();
    } else if (e.key === 'Escape') {
      closePalette();
      e.preventDefault();
    }
    e.stopPropagation();
  });
  box().addEventListener('mousedown', (e) => {
    if (e.target === box()) closePalette();
  });
}
