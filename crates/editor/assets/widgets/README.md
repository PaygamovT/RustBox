# Widget preview modules

Every `*.js` file in this directory is embedded into the editor by `build.rs` and listed in the
generated `/editor/widgets/index.json`; `app.js` imports each one before the first render. A widget
group therefore adds its live previews by **dropping one file here** (`<group>.js`), with no edit to
shared Rust or JS code. (`README.md` is not served.)

`registerPreview(type, fn)`: `fn(widget, ctx)` returns an HTML string (re-run on every stats/feed
event). Unknown types without a preview show a neutral placeholder.

`ctx`: `state` (latest `State` or null), `history` (last 60 states), `feeds` (map id -> `FeedEvent`),
`feed(id)` (one `FeedEvent` or null), `feedIds` (the widget's resolved feed ids), `def` (its catalogue
entry), `esc(text)`. Options are in `widget.options`. Sizing: the card is a CSS container, so `cqw`/`cqh`
units scale text (see `.pv-big` in `style.css`).

Example `weather.js` for a widget fed by `weather:{location}`:

```js
import { registerPreview } from '/editor/render.js';

registerPreview('weather', (w, ctx) => {
  const f = ctx.feed(ctx.feedIds[0]);               // feed "weather:Paris"
  if (!f) return '<div class="pv-center pv-sub">waiting for weather...</div>';
  if (!f.ok) return `<div class="pv-center pv-sub bad">${ctx.esc(f.error || 'error')}</div>`;
  const { temp_c, summary } = f.data;
  const unit = w.options.unit === 'f' ? 'F' : 'C';
  const t = unit === 'F' ? temp_c * 9 / 5 + 32 : temp_c;
  return `<div class="pv-center">
    <div class="pv-label">${ctx.esc(w.options.location || '')}</div>
    <div class="pv-big">${Math.round(t)}<span class="pv-unit">&deg;${unit}</span></div>
    <div class="pv-sub">${ctx.esc(summary ?? '')}</div></div>`;
});
```

A module that throws while rendering is caught and replaced by a placeholder; a module that fails to
import is logged to the console and skipped. File names: letters, digits, `_`, `-`, `.`.
