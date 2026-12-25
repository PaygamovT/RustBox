// Time for the film, one picture after another: every page and frame gets it before its own scripts
// (tools/render-film.mjs). Clocks, timers and animation frames stand still until `step` is called,
// and chance is the same in every run. So the film is smooth however long a picture takes.
(() => {
  const root = window.top === window
    ? (window.__film = { now: 0, start: 0, seed: 7, id: 0, timers: new Map(), frames: [] })
    : window.top.__film;
  if (!root) return;
  const RealDate = Date;
  root.start ||= new RealDate(2027, 2, 9, 10, 8, 20).getTime();
  const wall = () => Math.floor(root.start + root.now);
  window.Date = class extends RealDate {
    constructor(...a) { super(...(a.length ? a : [wall()])); }
    static now() { return wall(); }
  };
  performance.now = () => root.now;
  Math.random = () => { // mulberry32
    root.seed = (root.seed + 0x6D2B79F5) | 0;
    let t = Math.imul(root.seed ^ (root.seed >>> 15), 1 | root.seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  const add = (fn, ms, every, a) => { root.timers.set(++root.id, { at: root.now + Math.max(0, +ms || 0), every, fn, a }); return root.id; };
  window.setTimeout = (fn, ms, ...a) => add(fn, ms, 0, a);
  window.setInterval = (fn, ms, ...a) => add(fn, ms, Math.max(1, +ms || 1), a);
  window.clearTimeout = window.clearInterval = (id) => { root.timers.delete(id); };
  window.requestAnimationFrame = (fn) => { root.frames.push([++root.id, fn]); return root.id; };
  window.cancelAnimationFrame = (id) => { root.frames = root.frames.filter((f) => f[0] !== id); };
  if (window.top !== window) return;
  /** Let `ms` pass: timers in their order, then one animation frame. */
  root.step = (ms) => {
    const end = root.now + ms;
    for (;;) {
      let next = null;
      for (const [id, t] of root.timers) if (t.at <= end && (!next || t.at < next[1].at)) next = [id, t];
      if (!next) break;
      const [id, t] = next;
      root.now = Math.max(root.now, t.at);
      if (t.every) t.at += t.every; else root.timers.delete(id);
      t.fn(...t.a);
    }
    root.now = end;
    for (const [, fn] of root.frames.splice(0)) fn(root.now);
  };
})();
