// dom.js: tiny helpers shared by every screen, plus the one tooltip.

// h('button', { class: 'x', onclick: fn, 'data-tip': 'why' }, 'text', childNode)
// Text is always added as text, never as HTML, so nothing from a lesson can run as code.
export function h(tag, attrs = {}, ...children) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v == null || v === false) continue;
    if (k.startsWith('on')) e.addEventListener(k.slice(2), v);
    else if (k === 'style') for (const [p, x] of Object.entries(v)) e.style.setProperty(p, x);
    else e.setAttribute(k, v === true ? '' : v);
  }
  e.append(...children.flat().filter((c) => c != null && c !== false));
  return e;
}

// A focus item for humans: " t" = word start t, "e " = e then space.
export function itemLabel(item) {
  return item.replace(/^ /, '␣').replace(/ $/, '␣');
}

// The same in words, for tooltips and screen readers.
export function itemName(item) {
  if (item.length === 2 && item[0] === ' ') return `starting a word with ${item[1]}`;
  if (item.length === 2 && item[1] === ' ') return `${item[0]} then space`;
  if (item.length === 2) return `${item[0]} then ${item[1]}`;
  return item;
}

export function keycap(item, tip) {
  return h('kbd', { class: 'item', 'data-tip': tip, 'aria-label': itemName(item) }, itemLabel(item));
}

export function plural(n, one, many = `${one}s`) {
  return `${n} ${n === 1 ? one : many}`;
}

// "+4 wpm" with a direction class; '' when there is nothing to compare with.
export function delta(now, before, unit, digits = 0) {
  if (now == null || before == null) return null;
  const d = Number((now - before).toFixed(digits));
  const word = d === 0 ? 'same as' : `${Math.abs(d).toFixed(digits)}${unit} ${d > 0 ? 'above' : 'below'}`;
  return { d, text: word };
}

// One tooltip for the whole page. Any element with data-tip gets it, on hover and on
// keyboard focus. "\n" in the text starts a new line.
export function initTooltip() {
  const tip = document.getElementById('tip');
  let target = null;
  const hide = () => { target = null; tip.hidden = true; };
  const show = (e) => {
    const t = e.target instanceof Element ? e.target.closest('[data-tip]') : null;
    if (t === target) return;
    if (!t || !t.dataset.tip) { hide(); return; }
    target = t;
    showTip(t.dataset.tip, t.getBoundingClientRect());
  };
  document.addEventListener('pointerover', show);
  document.addEventListener('focusin', (e) => { if (e.target.matches?.(':focus-visible')) show(e); });
  document.addEventListener('focusout', hide);
  document.addEventListener('pointerdown', hide);
  window.addEventListener('scroll', hide, true);
}

// Places the tooltip above `rect` (below if there is no room), inside the window.
export function showTip(text, rect) {
  const tip = document.getElementById('tip');
  tip.textContent = text;
  tip.hidden = false;
  const t = tip.getBoundingClientRect();
  const x = Math.max(8, Math.min(innerWidth - t.width - 8, rect.left + rect.width / 2 - t.width / 2));
  const y = rect.top - t.height - 8 > 0 ? rect.top - t.height - 8 : rect.bottom + 8;
  tip.style.transform = `translate(${Math.round(x)}px, ${Math.round(y)}px)`;
}

export function hideTip() {
  document.getElementById('tip').hidden = true;
}
