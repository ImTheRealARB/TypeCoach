// typing.js: what you see while typing.
//
// Two parts:
// 1. TypingState: a *display mirror* of the Rust TypingSession rules (src/session.rs).
//    It decides what each letter looks like and when the lesson ends. It does NOT score:
//    the raw input log goes to the server, which replays it through the Rust engine.
//    If you change a rule here, change it in session.rs too (the server is the truth).
// 2. TypingView: renders words as spans and moves the caret.
//
// Latency design (Phase 4):
// - The keydown handler only records the key (with e.timeStamp, the time the key was
//   pressed, not when JS got to it) and updates TypingState. No DOM work.
// - DOM changes are batched into one requestAnimationFrame per frame, so a fast burst
//   of keys costs one paint.
// - Letter positions are measured once after rendering (and again only when layout
//   really changes: extras, resize, font load), so moving the caret never forces the
//   browser to recompute layout mid-keystroke ("layout thrashing").
// - An ordinary key changes only colours and transforms. Anything that changes a size
//   (font weight, width, text in a flexible box) makes the browser lay the page out again,
//   so keep such changes out of everything that runs per key: here, in Keyboard.cue and
//   in the matching CSS.

const MAX_EXTRAS = 12;
// Lessons up to this many rows are shown whole; longer text scrolls.
const MAX_ROWS = 6;
const TIMED_ROWS = 3;

export class TypingState {
  constructor(prompt, strict) {
    this.words = prompt.split(' ').filter((w) => w.length > 0);
    this.typed = [''];
    this.wrongCommitted = []; // per committed word: true if typed != target
    this.wordIdx = 0;
    this.strict = strict;
    this.finished = this.words.length === 0;
    this.started = false;
    this.keystrokes = 0; // char keystrokes (for live stats)
    this.correctKeystrokes = 0;
  }

  // Returns a set of word indexes whose display changed.
  apply(input) {
    const changed = new Set();
    if (this.finished) return changed;
    const i = this.wordIdx;
    const word = this.words[i];
    const typed = this.typed[i];
    const isLast = i + 1 === this.words.length;

    if (input === '\b' || input === '\u0017') {
      if (!this.started) return changed;
      if (typed.length === 0) {
        if (this.strict || i === 0 || !this.wrongCommitted[i - 1]) return changed;
        this.typed.pop();
        this.wordIdx -= 1;
        changed.add(i);
        changed.add(i - 1);
        if (input === '\b') return changed;
      }
      const j = this.wordIdx;
      this.typed[j] = input === '\u0017' ? '' : this.typed[j].slice(0, -1);
      changed.add(j);
      return changed;
    }

    if (input === ' ') {
      if (typed.length === 0) return changed;
      this.started = true;
      this.keystrokes += 1;
      if (this.strict && typed !== word) return changed; // recorded as an error, not accepted
      if (typed.length >= word.length) this.correctKeystrokes += 1;
      this.wrongCommitted[i] = typed !== word;
      changed.add(i);
      if (isLast) {
        this.finished = true;
      } else {
        this.wordIdx += 1;
        this.typed.push('');
        changed.add(i + 1);
      }
      return changed;
    }

    // A printable character.
    this.started = true;
    const pos = typed.length;
    if (pos < word.length) {
      this.keystrokes += 1;
      const ok = input === word[pos];
      if (ok) this.correctKeystrokes += 1;
      if (this.strict && !ok) return changed;
      this.typed[i] = typed + input;
    } else {
      if (this.strict) {
        this.keystrokes += 1;
        return changed;
      }
      if (pos - word.length >= MAX_EXTRAS) return changed;
      this.keystrokes += 1;
      this.typed[i] = typed + input;
    }
    changed.add(i);
    if (isLast && this.typed[i] === word) this.finished = true;
    return changed;
  }

  // The character the cursor waits for (' ' between words), or null.
  expected() {
    const w = this.words[this.wordIdx];
    if (!w) return null;
    const pos = this.typed[this.wordIdx].length;
    if (pos < w.length) return w[pos];
    return this.wordIdx + 1 < this.words.length ? ' ' : null;
  }
}

export class TypingView {
  constructor(textEl, caretEl, wrapEl) {
    this.textEl = textEl;
    this.caretEl = caretEl;
    this.wrapEl = wrapEl;
    this.wordEls = [];
    this.positions = []; // positions[w][k] = {x, y} of letter k's left edge; last = word end
    this.lineHeight = 0;
    this.width = 0;
    this.rows = 1; // rows visible at once
    this.lines = 1; // rows in the whole text
    this.scrollLine = 0;
    this.caretHeight = 0;
    this.dirty = new Set();
    this.frame = 0;
    this.state = null;
    this.onFrame = null; // hook for the keyboard cue (called once per painted frame)
    // Only a new width moves letters; the height changes because we set it ourselves.
    new ResizeObserver((entries) => {
      const w = entries[0].contentRect.width;
      if (w !== this.width) { this.width = w; this.remeasure(); }
    }).observe(wrapEl);
  }

  // breaks: word indexes after which a new row starts. code: mark row ends with a return
  // sign (Enter works there as well as Space).
  render(state, { breaks = [], code = false, timed = false } = {}) {
    this.state = state;
    this.maxRows = timed ? TIMED_ROWS : MAX_ROWS;
    const rowEnds = new Set(breaks);
    this.wrapEl.classList.toggle('code', code);
    const frag = document.createDocumentFragment();
    this.wordEls = state.words.map((w, i) => {
      const el = document.createElement('span');
      el.className = 'word';
      el.textContent = '';
      for (const ch of w) {
        const l = document.createElement('span');
        l.className = 'l';
        l.textContent = ch;
        el.appendChild(l);
      }
      frag.appendChild(el);
      if (rowEnds.has(i)) {
        if (code) el.classList.add('row-end');
        const br = document.createElement('span');
        br.className = 'br';
        frag.appendChild(br);
      }
      return el;
    });
    this.textEl.replaceChildren(frag);
    this.scrollLine = 0;
    this.textEl.style.transform = 'translateY(0)';
    this.wrapEl.classList.remove('typing');
    this.remeasure();
  }

  // Reads layout once for every letter. Called after render, on resize and when extras
  // change a word's width (rare), never on ordinary keystrokes.
  remeasure() {
    if (!this.state) return;
    const base = this.textEl.getBoundingClientRect();
    this.positions = this.wordEls.map((el) => this.measureWord(el, base));
    // Each word box is exactly one line tall (CSS: flex-wrap, no row gap), so its height
    // is the line pitch used for scrolling.
    this.lineHeight = this.wordEls.length ? this.wordEls[0].getBoundingClientRect().height : 40;
    const last = this.positions[this.positions.length - 1];
    this.lines = last ? Math.round(last[0].y / this.lineHeight) + 1 : 1;
    this.rows = Math.min(this.lines, this.maxRows);
    this.wrapEl.style.height = `${this.rows * this.lineHeight}px`;
    this.paintCaret();
  }

  measureWord(el, base) {
    const letters = el.children;
    const pts = [];
    for (const l of letters) {
      const r = l.getBoundingClientRect();
      pts.push({ x: r.left - base.left, y: r.top - base.top, h: r.height });
    }
    const last = (letters.length ? letters[letters.length - 1] : el).getBoundingClientRect();
    pts.push({ x: last.right - base.left, y: last.top - base.top, h: last.height });
    return pts;
  }

  // Marks words for repaint and schedules a single frame.
  update(changed) {
    for (const i of changed) this.dirty.add(i);
    if (!this.frame) this.frame = requestAnimationFrame(() => this.flush());
  }

  flush() {
    this.frame = 0;
    const s = this.state;
    let needMeasure = false;
    for (const i of this.dirty) {
      const el = this.wordEls[i];
      if (!el) continue;
      const target = s.words[i];
      const typed = s.typed[i] || '';
      // Letters: correct / wrong / untyped.
      for (let k = 0; k < target.length; k++) {
        const l = el.children[k];
        const cls = k >= typed.length ? 'l' : typed[k] === target[k] ? 'l ok' : 'l bad';
        if (l.className !== cls) l.className = cls;
      }
      // Extras (typed past the end of the word) are real spans, so they shift layout.
      const extras = typed.length > target.length ? typed.slice(target.length) : '';
      const have = el.children.length - target.length;
      if (have !== extras.length) {
        while (el.children.length > target.length) el.removeChild(el.lastChild);
        for (const ch of extras) {
          const x = document.createElement('span');
          x.className = 'l extra';
          x.textContent = ch;
          el.appendChild(x);
        }
        needMeasure = true;
      }
      const committedWrong = i < s.wordIdx && s.wrongCommitted[i];
      el.classList.toggle('wrong', !!committedWrong);
    }
    this.dirty.clear();
    this.wrapEl.classList.toggle('typing', s.started);
    if (needMeasure) this.remeasure();
    else this.paintCaret();
    if (this.onFrame) this.onFrame();
  }

  paintCaret() {
    const s = this.state;
    if (!s || !this.positions.length) return;
    const w = Math.min(s.wordIdx, this.positions.length - 1);
    const pts = this.positions[w];
    const k = Math.min((s.typed[w] || '').length, pts.length - 1);
    const p = pts[k];
    // Text that does not fit scrolls by whole lines and keeps the caret on the second one,
    // so you always see what comes next. It stops at the end instead of showing blank rows.
    const line = Math.round(p.y / this.lineHeight);
    const scroll = Math.max(0, Math.min(line - 1, this.lines - this.rows));
    if (scroll !== this.scrollLine) {
      this.scrollLine = scroll;
      this.textEl.style.transform = `translateY(${-scroll * this.lineHeight}px)`;
    }
    const y = p.y - this.scrollLine * this.lineHeight;
    this.caretEl.style.transform = `translate(${p.x}px, ${y}px)`;
    // All letters of a lesson are equally tall, so this write happens once per lesson.
    if (p.h !== this.caretHeight) {
      this.caretHeight = p.h;
      this.caretEl.style.height = `${p.h}px`;
    }
  }
}
