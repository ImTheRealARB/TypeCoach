// keyboard.js: draws a physical keyboard preset (ANSI, laptop, ASUS TUF F15) from the
// server's layout data (src/layout.rs is the single source of truth), then either
// highlights the next key while typing or colours keys as a heatmap in insights.

const FINGER_CLASS = {
  LeftPinky: 'f-lp', LeftRing: 'f-lr', LeftMiddle: 'f-lm', LeftIndex: 'f-li',
  RightIndex: 'f-ri', RightMiddle: 'f-rm', RightRing: 'f-rr', RightPinky: 'f-rp', Thumb: 'f-th',
};
const LEFT = new Set(['LeftPinky', 'LeftRing', 'LeftMiddle', 'LeftIndex']);

export class Keyboard {
  constructor(el, meta) {
    this.el = el;
    this.meta = meta;
    // char -> KeyInfo {ch, base, finger, row, shift}
    this.info = new Map(meta.keys.map((k) => [k.ch, k]));
    this.caps = new Map(); // keycap id -> element
    this.lit = [];
  }

  render(layoutId) {
    const layout = this.meta.layouts.find((l) => l.id === layoutId) || this.meta.layouts[0];
    const fingerOf = new Map(this.meta.keys.map((k) => [k.base, k.finger]));
    const block = (rows) => {
      const b = document.createElement('div');
      b.className = 'kb-block';
      for (const row of rows) {
        const r = document.createElement('div');
        r.className = 'kb-row';
        for (const cap of row) {
          const c = document.createElement('div');
          const finger = fingerOf.get(cap.id);
          c.className = `cap ${finger ? FINGER_CLASS[finger] : 'mod'}${cap.id === 'NUMPAD_GAP' ? ' gap' : ''}`;
          c.style.setProperty('--w', cap.w);
          c.dataset.id = cap.id;
          if (cap.shifted) {
            const s = document.createElement('small');
            s.textContent = cap.shifted;
            c.appendChild(s);
          }
          c.appendChild(document.createTextNode(cap.label));
          r.appendChild(c);
          this.caps.set(cap.id, c);
        }
        b.appendChild(r);
      }
      return b;
    };
    this.caps.clear();
    this.lit = [];
    this.cued = undefined;
    const wrap = document.createDocumentFragment();
    wrap.appendChild(block(layout.rows));
    if (layout.numpad.length) wrap.appendChild(block(layout.numpad));
    this.el.replaceChildren(wrap);
    this.el.dataset.layout = layout.id;
  }

  // Lights the key for `ch` (and the opposite-hand Shift for shifted characters).
  // Runs once per typed key, so .cap.next may change colours only (see typing.js, Latency).
  cue(ch) {
    if (ch === this.cued) return;
    this.cued = ch;
    for (const c of this.lit) c.classList.remove('next');
    this.lit = [];
    if (ch == null) return;
    const k = this.info.get(ch);
    if (!k) return;
    const ids = [ch === ' ' ? 'SPACE' : k.base];
    if (k.shift) ids.push(LEFT.has(k.finger) ? 'RSHIFT' : 'LSHIFT');
    for (const id of ids) {
      const c = this.caps.get(id);
      if (c) {
        c.classList.add('next');
        this.lit.push(c);
      }
    }
  }

  // Heatmap: values maps a base key id to a number in [0, 1] (0 = fine, 1 = worst).
  heat(values, titles) {
    for (const [id, c] of this.caps) {
      const v = values.get(id);
      c.style.removeProperty('--heat');
      c.classList.toggle('heat', v != null);
      if (v != null) c.style.setProperty('--heat', v.toFixed(3));
      if (titles.has(id)) c.dataset.tip = titles.get(id);
      else delete c.dataset.tip;
    }
  }
}
