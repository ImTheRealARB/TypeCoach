// sound.js: optional key sounds, synthesised with the Web Audio API (no audio files,
// no libraries). Off by default. A short filtered noise burst sounds like a key; a low
// sine blip marks an error so you can hear mistakes without looking.

let ctx = null;
let noise = null;

function audio() {
  if (!ctx) {
    ctx = new AudioContext();
    // 50 ms of white noise, reused for every click.
    noise = ctx.createBuffer(1, Math.floor(ctx.sampleRate * 0.05), ctx.sampleRate);
    const d = noise.getChannelData(0);
    for (let i = 0; i < d.length; i++) d[i] = Math.random() * 2 - 1;
  }
  return ctx;
}

const PROFILES = {
  Soft: { freq: 1800, q: 0.8, gain: 0.08, decay: 0.035 },
  Click: { freq: 3800, q: 1.6, gain: 0.14, decay: 0.022 },
};

export function playKey(profile, error) {
  const p = PROFILES[profile];
  if (!p) return; // "Off"
  const a = audio();
  const t = a.currentTime;
  const g = a.createGain();
  g.connect(a.destination);
  if (error) {
    const o = a.createOscillator();
    o.type = 'sine';
    o.frequency.setValueAtTime(220, t);
    g.gain.setValueAtTime(p.gain * 0.9, t);
    g.gain.exponentialRampToValueAtTime(0.0001, t + 0.09);
    o.connect(g);
    o.start(t);
    o.stop(t + 0.1);
    return;
  }
  const src = a.createBufferSource();
  src.buffer = noise;
  const f = a.createBiquadFilter();
  f.type = 'bandpass';
  f.frequency.value = p.freq * (0.95 + Math.random() * 0.1);
  f.Q.value = p.q;
  g.gain.setValueAtTime(p.gain, t);
  g.gain.exponentialRampToValueAtTime(0.0001, t + p.decay);
  src.connect(f).connect(g);
  src.start(t);
  src.stop(t + p.decay + 0.01);
}
