use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use rustbox_protocol::Widget;
use serde_json::Value;

use super::{HttpClient, SecretStore, WidgetDataStore};
use crate::server::Clock;

/// Produces the data of one feed (`<name>` or `<name>:<param>`). Samples run on a blocking
/// thread with a 10 s timeout; return `Err` for transient failures (the last good data is kept).
/// Never put secret values into error text.
pub trait Provider: Send + Sync {
    /// Feed id prefix, e.g. `"weather"`.
    fn name(&self) -> &'static str;
    /// Refresh interval for this feed; the hub enforces a minimum of 1 s.
    fn interval(&self, param: Option<&str>) -> Duration;
    /// A panel may ask for this feed while no widget shows it: for a page that opens on a tap.
    /// Only for feeds without a parameter.
    fn on_request(&self) -> bool {
        false
    }
    /// Blocking sample.
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> anyhow::Result<Value>;
}

/// Handles actions sent by `POST /api/action`, registered by exact name (`namespace.verb`).
/// Runs on a blocking thread with a 10 s timeout.
pub trait ActionHandler: Send + Sync {
    fn actions(&self) -> &'static [&'static str];
    fn handle(
        &self,
        ctx: &ProviderCtx,
        widget: &Widget,
        action: &str,
        args: &Value,
    ) -> anyhow::Result<Value>;
}

/// Everything a provider or handler may use.
pub struct ProviderCtx {
    pub secrets: Arc<dyn SecretStore>,
    pub data_dir: PathBuf,
    pub widget_data: Arc<WidgetDataStore>,
    pub http: HttpClient,
    pub clock: Arc<dyn Clock>,
}

/// Providers and action handlers by name. Built once at startup by `providers::register_all`.
#[derive(Default)]
pub struct Registry {
    providers: HashMap<&'static str, Arc<dyn Provider>>,
    actions: HashMap<&'static str, Arc<dyn ActionHandler>>,
}

impl Registry {
    pub fn new() -> Registry {
        Registry::default()
    }

    /// Panics on a duplicate name (a programming error that the unit tests catch).
    pub fn register_provider(&mut self, p: Box<dyn Provider>) {
        let name = p.name();
        assert!(
            self.providers.insert(name, Arc::from(p)).is_none(),
            "duplicate provider '{name}'"
        );
    }

    /// Panics when an action name is already registered.
    pub fn register_action_handler(&mut self, h: Box<dyn ActionHandler>) {
        let h: Arc<dyn ActionHandler> = Arc::from(h);
        for a in h.actions() {
            assert!(
                self.actions.insert(a, h.clone()).is_none(),
                "duplicate action handler '{a}'"
            );
        }
    }

    pub fn provider(&self, name: &str) -> Option<Arc<dyn Provider>> {
        self.providers.get(name).cloned()
    }

    pub fn action_handler(&self, action: &str) -> Option<Arc<dyn ActionHandler>> {
        self.actions.get(action).cloned()
    }

    pub fn provider_names(&self) -> Vec<&'static str> {
        let mut v: Vec<_> = self.providers.keys().copied().collect();
        v.sort_unstable();
        v
    }

    pub fn action_names(&self) -> Vec<&'static str> {
        let mut v: Vec<_> = self.actions.keys().copied().collect();
        v.sort_unstable();
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct P(&'static str);
    impl Provider for P {
        fn name(&self) -> &'static str {
            self.0
        }
        fn interval(&self, _: Option<&str>) -> Duration {
            Duration::from_secs(1)
        }
        fn sample(&self, _: &ProviderCtx, _: Option<&str>) -> anyhow::Result<Value> {
            Ok(Value::Null)
        }
    }
    struct A(&'static [&'static str]);
    impl ActionHandler for A {
        fn actions(&self) -> &'static [&'static str] {
            self.0
        }
        fn handle(&self, _: &ProviderCtx, _: &Widget, _: &str, _: &Value) -> anyhow::Result<Value> {
            Ok(Value::Null)
        }
    }

    #[test]
    fn register_and_lookup() {
        let mut r = Registry::new();
        r.register_provider(Box::new(P("b")));
        r.register_provider(Box::new(P("a")));
        r.register_action_handler(Box::new(A(&["x.one", "x.two"])));
        assert_eq!(r.provider_names(), ["a", "b"]);
        assert_eq!(r.action_names(), ["x.one", "x.two"]);
        assert!(r.provider("a").is_some() && r.provider("zz").is_none());
        assert!(r.action_handler("x.two").is_some() && r.action_handler("x").is_none());
    }

    #[test]
    #[should_panic(expected = "duplicate provider")]
    fn duplicate_provider_panics() {
        let mut r = Registry::new();
        r.register_provider(Box::new(P("a")));
        r.register_provider(Box::new(P("a")));
    }

    #[test]
    #[should_panic(expected = "duplicate action handler")]
    fn duplicate_action_panics() {
        let mut r = Registry::new();
        r.register_action_handler(Box::new(A(&["x.one"])));
        r.register_action_handler(Box::new(A(&["x.one"])));
    }

    #[test]
    fn generated_registration_is_consistent() {
        let mut r = Registry::new();
        crate::providers::register_all(&mut r);
        assert!(r.provider("demo").is_some());
        assert!(r.action_handler("demo.bump").is_some());
    }
}
