# Providers

One file per feature group: `src/providers/<group>.rs`. It must expose
`pub fn register(reg: &mut Registry)`. `build.rs` finds every `*.rs` here (except `mod.rs`) and generates
the `mod` lines and `register_all`, so you never edit a shared file. Pair it with a
`crates/protocol/catalogue/<group>.json` that declares the widgets, their `feeds` templates
(`"weather:{location}"`) and `actions` (`"weather.refresh"`).

Rules:

- `sample` and `handle` are blocking and run on a blocking thread with a 10 s timeout; return `Err` for
  transient failures (the hub keeps the last good data and reports `ok:false`).
- `interval` is clamped to >= 1 s. Do not cache inside the provider what the hub already caches.
- Read secrets with `ctx.secrets.get(name)`; never put a secret value in an error or a feed. Errors are
  additionally scrubbed of stored secret values, but do not rely on it.
- Use `ctx.http` (rustls/ring, 8 s timeout) for web calls; no extra TLS stack, no openssl/aws-lc.
- Action names are `namespace.verb` and must also be listed in the widget's `actions` in the catalogue.
- Tests must not touch the network.

Example (`src/providers/uptime.rs`, feed `uptime`, action `uptime.reset`):

```rust
use std::sync::{atomic::{AtomicU64, Ordering}, Arc};
use std::time::Duration;
use rustbox_protocol::Widget;
use serde_json::{json, Value};
use crate::platform::{ActionHandler, Provider, ProviderCtx, Registry};

struct Feed(Arc<AtomicU64>);
struct Actions(Arc<AtomicU64>);

impl Provider for Feed {
    fn name(&self) -> &'static str { "uptime" }
    fn interval(&self, _param: Option<&str>) -> Duration { Duration::from_secs(5) }
    fn sample(&self, ctx: &ProviderCtx, _param: Option<&str>) -> anyhow::Result<Value> {
        Ok(json!({ "since_reset_ms": ctx.clock.now_ms() - self.0.load(Ordering::SeqCst) }))
    }
}
impl ActionHandler for Actions {
    fn actions(&self) -> &'static [&'static str] { &["uptime.reset"] }
    fn handle(&self, ctx: &ProviderCtx, _w: &Widget, _a: &str, _args: &Value) -> anyhow::Result<Value> {
        self.0.store(ctx.clock.now_ms(), Ordering::SeqCst);
        Ok(Value::Null)
    }
}
pub fn register(reg: &mut Registry) {
    let t = Arc::new(AtomicU64::new(0));
    reg.register_provider(Box::new(Feed(t.clone())));
    reg.register_action_handler(Box::new(Actions(t)));
}
```

Feed ids are `<name>` or `<name>:<param>`; `param` is whatever the widget option filled into the template.
After a successful action the widget's feeds are resampled immediately.
