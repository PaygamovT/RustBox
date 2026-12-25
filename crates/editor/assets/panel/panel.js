// The page's side of the panel in a browser: the phone's own program, compiled to WebAssembly
// (crates/phone, `panel_web`). It draws into #glcanvas; everything it needs comes in as messages
// (`panel.send`), what it wants to tell goes out as `panel.onmessage`. See core/web.rs and
// core/manager_web.rs for both lists.
'use strict';

const panel = window.panel = {
  onmessage: null,
  /// Resolves once the panel can draw, rejects when this browser cannot run it.
  ready: null,
  send(message) {
    if (!running) return void queue.push(message);
    const bytes = encoder.encode(JSON.stringify(message));
    const at = wasm_exports.allocate_vec_u8(bytes.length);
    new Uint8Array(wasm_memory.buffer, at, bytes.length).set(bytes);
    wasm_exports.rb_in(at, bytes.length);
  },
};

const encoder = new TextEncoder();
const decoder = new TextDecoder();
const queue = [];
let running = false;
let started, failed;
panel.ready = new Promise((yes, no) => { started = yes; failed = no; });
window.panelFailed = (e) => { console.warn('the panel does not run here:', e); failed(e); };

// Twice the points of the window, so that lines and letters come out smooth when it is shown.
const sharpen = () => { const dpr = devicePixelRatio || 1; window.panelDensity = dpr >= 2 ? dpr : 2 * dpr; };
sharpen();
addEventListener('resize', () => { sharpen(); if (running) frameIn(0); });

const string = (at, length) => decoder.decode(new Uint8Array(wasm_memory.buffer, at, length));

// ---- the next frame: the panel draws only when something changed

let timer = 0;
let due = Infinity;
function frameIn(ms) {
  const at = performance.now() + ms;
  if (at >= due) return;
  clearTimeout(timer);
  due = at;
  timer = setTimeout(() => {
    due = Infinity;
    importObject.env.sapp_schedule_update();
  }, ms);
}

// ---- letters of scripts that the panel's own font lacks

const pen = document.createElement('canvas').getContext('2d', { willReadFrequently: true });
function measure(text, px) {
  pen.font = `${px}px system-ui, sans-serif`;
  const m = pen.measureText(text);
  if (!text.trim()) return [m.width, 0, 0, 0, 0];
  const left = Math.floor(-m.actualBoundingBoxLeft) - 1;
  const top = Math.ceil(m.actualBoundingBoxAscent) + 1;
  const right = Math.ceil(m.actualBoundingBoxRight) + 1;
  const bottom = Math.ceil(m.actualBoundingBoxDescent) + 1;
  return [m.width, left, top, Math.min(right - left, 4096), Math.min(top + bottom, 1024)];
}

miniquad_add_plugin({
  name: 'rustbox',
  version: 1,
  register_plugin(imports) {
    Object.assign(imports.env, {
      rb_now: () => Date.now(),
      rb_zone: (ms) => -new Date(ms).getTimezoneOffset(),
      rb_out(at, length) {
        const message = JSON.parse(string(at, length));
        if (message.type === 'error') console.warn('panel:', message.text);
        // later: the panel must not be called while it is drawing
        else queueMicrotask(() => panel.onmessage?.(message));
      },
      rb_frame: frameIn,
      rb_text_box(at, length, px, out) {
        const box = measure(string(at, length), px);
        new Float32Array(wasm_memory.buffer, out, 5).set(box);
      },
      rb_text_ink(at, length, px, out) {
        const text = string(at, length);
        const [, left, top, w, h] = measure(text, px);
        pen.canvas.width = w;
        pen.canvas.height = h;
        pen.font = `${px}px system-ui, sans-serif`;
        pen.fillStyle = '#fff';
        pen.fillText(text, -left, top);
        const rgba = pen.getImageData(0, 0, w, h).data;
        const ink = new Uint8Array(wasm_memory.buffer, out, w * h);
        for (let i = 0; i < ink.length; i++) ink[i] = rgba[i * 4 + 3];
      },
    });
  },
  on_init() {
    // main() runs right after this
    setTimeout(() => {
      running = true;
      for (const message of queue.splice(0)) panel.send(message);
      started(panel);
    });
  },
});
