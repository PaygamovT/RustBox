//! Platform test provider: feed `demo` = `{"n": counter, "t": unix ms}`, action `demo.bump`.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use rustbox_protocol::Widget;
use serde_json::{json, Value};

use crate::platform::{ActionHandler, Provider, ProviderCtx, Registry};

#[derive(Default)]
struct Demo {
    n: Arc<AtomicU64>,
}

struct DemoFeed(Arc<AtomicU64>);
struct DemoActions(Arc<AtomicU64>);

impl Provider for DemoFeed {
    fn name(&self) -> &'static str {
        "demo"
    }
    fn interval(&self, _param: Option<&str>) -> Duration {
        Duration::from_secs(1)
    }
    fn sample(&self, ctx: &ProviderCtx, _param: Option<&str>) -> anyhow::Result<Value> {
        Ok(json!({ "n": self.0.load(Ordering::SeqCst), "t": ctx.clock.now_ms() }))
    }
}

impl ActionHandler for DemoActions {
    fn actions(&self) -> &'static [&'static str] {
        &["demo.bump"]
    }
    fn handle(
        &self,
        _ctx: &ProviderCtx,
        _widget: &Widget,
        _action: &str,
        _args: &Value,
    ) -> anyhow::Result<Value> {
        Ok(json!(self.0.fetch_add(1, Ordering::SeqCst) + 1))
    }
}

pub fn register(reg: &mut Registry) {
    let demo = Demo::default();
    reg.register_provider(Box::new(DemoFeed(demo.n.clone())));
    reg.register_action_handler(Box::new(DemoActions(demo.n)));
}
