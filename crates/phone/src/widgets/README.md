# Phone widgets

Every widget type (`"clock"`, `"weather"`, ...) is a `WidgetImpl` registered by name.
**You never edit a shared file**: `build.rs` scans `src/widgets/*.rs`, declares each file as a
module and calls its `register`. Put helpers for your group in a sub-directory
(`src/widgets/<group>/helpers.rs`, referenced from your file with `mod`/`#[path]`), because every
top-level `*.rs` here is treated as a group file.

## Adding a group: `src/widgets/world.rs`

```rust
use macroquad::prelude::Vec2;
use super::{Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};
use crate::core::layout::Rect;
use crate::ui::text::Weight;

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("quote", || Box::new(Quote));            // one factory per widget type
}

struct Quote;                                              // keep animation/scroll state in fields
impl WidgetImpl for Quote {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);                            // padded rect; the card is already drawn
        let text = w.first_feed_data().and_then(|d| d["text"].as_str()).unwrap_or("...");
        cx.fonts.draw_fit(text, r.x, r.y + 20.0, 18.0, r.w, 0.0, Weight::Regular, cx.fg());
    }
    fn on_tap(&mut self, _cx: &mut TapCtx, _rect: Rect, _pos: Vec2) -> Option<Action> {
        Some(Action::new("quote.next"))                    // POST /api/action, failures become toasts
    }
}
```

## What you get

* `WidgetView` (`w`): `widget.options` via `opt_str/opt_bool/opt_f64`, `state` (PC stats), `feeds`
  (`first_feed()`, `first_feed_data()`, `feed(id)`; ids from `feed_ids()`), `data` (widget user
  data), `theme`, `pal`, `history`, `now` (phone clock), `time` (seconds since start).
* `DrawCtx` (`cx`): `fonts`, `pal`, `radius`, colours `fg()/muted()/track()/accent()`, `inner(rect)`,
  `images` (texture cache: `insert_bytes(key, png_or_jpeg)`, `draw(key, rect, fit, tint)`), `toast(msg)`.
* Drawing toolkit: `ui::shapes` (`rounded_rect`, `circle`, `ring`, `arc`, `line`, `polyline`,
  `sparkline`, `progress_bar`, `arrow`, `clip_begin/clip_end`) and `ui::text` (`draw`, `draw_fit`,
  `draw_aligned` with alignment + ellipsis, `wrap`, `ellipsize`, `draw_icon`, `Align`, `Weight`).
* Drawing is clipped to the widget rectangle by the host.
* `TapCtx`: `put_data(json)` writes the widget's data document (`PUT /api/widget-data`), `toast(msg)`.
  Return an `Action` from `on_tap` / `on_long_press`; it must be listed in the widget's
  `WidgetDef.actions` (catalogue JSON) or the agent rejects it.
* Types without a registered implementation draw a "`<type>`: not supported" card.

Test pure logic without a GL context (see `tests/mod.rs`): build a `WidgetHost`, call `press`.
