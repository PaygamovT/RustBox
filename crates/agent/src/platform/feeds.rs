//! Demand-driven feed sampling (`docs/PROTOCOL.md` section 8).
//!
//! A feed is sampled only while it is in the active set (from the config) AND demand exists
//! (at least one SSE client / editor preview). Every feed has its own task, so a slow provider
//! never delays another one.
//!
//! Some feeds may also be asked for while no widget shows them ([`super::Provider::on_request`]):
//! a page of the panel that opens on a tap polls them with `GET /api/feed/<id>`. Each request
//! samples at most once, nothing runs in between and nobody else receives the result.

use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rustbox_protocol::{active_feed_ids, split_feed_id, Config, FeedEvent, FeedInfo, GLOBAL_FEEDS};
use serde_json::Value;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use super::{ProviderCtx, Registry};
use crate::server::Clock;

/// Receives every new feed event (the server broadcasts it as SSE `feed`).
pub type EventSink = Arc<dyn Fn(FeedEvent) + Send + Sync>;

#[derive(Debug, Clone, Copy)]
pub struct FeedHubOptions {
    /// Lower bound for provider intervals (protocol: 1 s; tests use less).
    pub min_interval: Duration,
    /// Per-sample timeout (protocol: 10 s).
    pub timeout: Duration,
}

impl Default for FeedHubOptions {
    fn default() -> Self {
        FeedHubOptions {
            min_interval: Duration::from_secs(1),
            timeout: Duration::from_secs(10),
        }
    }
}

struct Entry {
    provider: String,
    interval: Duration,
    has_provider: bool,
    event: Option<FeedEvent>,
    last_t: Option<i64>,
    task: Option<CancellationToken>,
    poke: Arc<Notify>,
    in_flight: Arc<AtomicBool>,
}

#[derive(Default)]
struct Inner {
    active: BTreeSet<String>,
    demand: bool,
    entries: HashMap<String, Entry>,
    /// Highest rev ever used per feed id, so rev stays monotonic when a feed leaves and re-enters.
    revs: HashMap<String, u64>,
}

pub struct FeedHub {
    registry: Arc<Registry>,
    ctx: Arc<ProviderCtx>,
    clock: Arc<dyn Clock>,
    sink: EventSink,
    opts: FeedHubOptions,
    cancel: CancellationToken,
    /// Also serve [`GLOBAL_FEEDS`] (set by the real agent, not by unit tests).
    globals: AtomicBool,
    inner: Mutex<Inner>,
}

struct ClearOnDrop(Arc<AtomicBool>);
impl Drop for ClearOnDrop {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

const MAX_ERROR_CHARS: usize = 300;
/// So many answers for feeds outside the active set are kept.
const MAX_ASKED: usize = 64;

impl FeedHub {
    pub fn new(
        registry: Arc<Registry>,
        ctx: Arc<ProviderCtx>,
        sink: EventSink,
        opts: FeedHubOptions,
        cancel: CancellationToken,
    ) -> Arc<FeedHub> {
        Arc::new(FeedHub {
            clock: ctx.clock.clone(),
            registry,
            ctx,
            sink,
            opts,
            cancel,
            globals: AtomicBool::new(false),
            inner: Mutex::new(Inner::default()),
        })
    }

    /// Always serve the global feeds (`attention`) in addition to the widgets' feeds.
    pub fn enable_globals(&self) {
        self.globals.store(true, Ordering::SeqCst);
    }

    /// Recompute the active set from `config`: feeds that left stop (and are forgotten), feeds
    /// that entered start at once if there is demand.
    pub fn set_config(self: &Arc<Self>, config: &Config) {
        let mut active = active_feed_ids(config);
        if self.globals.load(Ordering::SeqCst) {
            active.extend(GLOBAL_FEEDS.iter().map(|g| g.to_string()));
        }
        let mut pending = Vec::new();
        {
            let mut g = self.inner.lock().unwrap();
            g.active = active;
            self.reconcile(&mut g, &mut pending);
        }
        self.emit(pending);
    }

    /// Declare whether anything is listening (SSE clients / editor preview).
    pub fn set_demand(self: &Arc<Self>, demand: bool) {
        let mut pending = Vec::new();
        {
            let mut g = self.inner.lock().unwrap();
            if g.demand == demand {
                return;
            }
            g.demand = demand;
            self.reconcile(&mut g, &mut pending);
        }
        self.emit(pending);
    }

    fn emit(&self, events: Vec<FeedEvent>) {
        for e in events {
            (self.sink)(e);
        }
    }

    fn reconcile(self: &Arc<Self>, g: &mut Inner, out: &mut Vec<FeedEvent>) {
        let gone: Vec<String> = g
            .entries
            .keys()
            .filter(|k| !g.active.contains(*k))
            .cloned()
            .collect();
        for id in gone {
            if let Some(e) = g.entries.remove(&id) {
                if let Some(t) = e.task {
                    t.cancel();
                }
            }
        }
        let ids: Vec<String> = g.active.iter().cloned().collect();
        for id in ids {
            if !g.entries.contains_key(&id) {
                let mut entry = self.new_entry(&id);
                if !entry.has_provider {
                    let rev = g.revs.get(&id).copied().unwrap_or(0) + 1;
                    g.revs.insert(id.clone(), rev);
                    let now = self.clock.now_ms() as i64;
                    let ev = FeedEvent {
                        id: id.clone(),
                        rev,
                        t: now,
                        ok: false,
                        error: Some("no provider".into()),
                        data: Value::Null,
                    };
                    entry.last_t = Some(now);
                    entry.event = Some(ev.clone());
                    out.push(ev);
                }
                g.entries.insert(id.clone(), entry);
            }
            let want_task = g.demand && g.entries[&id].has_provider;
            let e = g.entries.get_mut(&id).unwrap();
            match (&e.task, want_task) {
                (None, true) => {
                    let token = self.cancel.child_token();
                    e.task = Some(token.clone());
                    let (poke, in_flight) = (e.poke.clone(), e.in_flight.clone());
                    tokio::spawn(self.clone().run_feed(id.clone(), token, poke, in_flight));
                }
                (Some(t), false) => {
                    t.cancel();
                    e.task = None;
                }
                _ => {}
            }
        }
    }

    fn new_entry(&self, id: &str) -> Entry {
        let (name, param) = split_feed_id(id);
        let provider = self.registry.provider(name);
        let interval = provider
            .as_ref()
            .map(|p| p.interval(param))
            .unwrap_or(Duration::from_secs(30))
            .max(self.opts.min_interval);
        Entry {
            provider: name.to_string(),
            interval,
            has_provider: provider.is_some(),
            event: None,
            last_t: None,
            task: None,
            poke: Arc::new(Notify::new()),
            in_flight: Arc::new(AtomicBool::new(false)),
        }
    }

    async fn run_feed(
        self: Arc<Self>,
        id: String,
        cancel: CancellationToken,
        poke: Arc<Notify>,
        in_flight: Arc<AtomicBool>,
    ) {
        loop {
            self.sample_once(&id, &in_flight).await;
            let interval = match self.inner.lock().unwrap().entries.get(&id) {
                Some(e) => e.interval,
                None => return,
            };
            tokio::select! {
                _ = cancel.cancelled() => return,
                _ = tokio::time::sleep(interval) => {}
                _ = poke.notified() => {}
            }
        }
    }

    /// One sample through `spawn_blocking` with the timeout; applies the result.
    async fn sample_once(&self, id: &str, in_flight: &Arc<AtomicBool>) {
        let (name, param) = split_feed_id(id);
        let Some(provider) = self.registry.provider(name) else {
            return;
        };
        if in_flight.swap(true, Ordering::SeqCst) {
            return; // a previous (timed out) sample is still running on its thread
        }
        let (ctx, param_owned) = (self.ctx.clone(), param.map(str::to_string));
        let flag = ClearOnDrop(in_flight.clone());
        let job = tokio::task::spawn_blocking(move || {
            let _flag = flag;
            provider.sample(&ctx, param_owned.as_deref())
        });
        let res: Result<Value, String> = match tokio::time::timeout(self.opts.timeout, job).await {
            Ok(Ok(Ok(v))) => Ok(v),
            Ok(Ok(Err(e))) => Err(format!("{e:#}")),
            Ok(Err(_)) => Err("provider panicked".into()),
            Err(_) => Err(format!(
                "timed out after {} s",
                self.opts.timeout.as_secs_f32()
            )),
        };
        self.apply(id, res);
    }

    fn apply(&self, id: &str, res: Result<Value, String>) {
        let now = self.clock.now_ms() as i64;
        let event = {
            let mut g = self.inner.lock().unwrap();
            let Some(prev) = g.entries.get(id).map(|e| e.event.clone()) else {
                return; // left the active set while sampling
            };
            let (ok, error, data) = match res {
                Ok(v) => (true, None, v),
                Err(e) => {
                    let mut text = self.ctx.secrets.redact(&e);
                    if text.chars().count() > MAX_ERROR_CHARS {
                        text = text.chars().take(MAX_ERROR_CHARS).collect::<String>() + "...";
                    }
                    let kept = prev.as_ref().map(|p| p.data.clone()).unwrap_or(Value::Null);
                    (false, Some(text), kept)
                }
            };
            let changed = prev
                .as_ref()
                .is_none_or(|p| p.ok != ok || p.error != error || p.data != data);
            let mut ev = None;
            if changed {
                let rev = g.revs.get(id).copied().unwrap_or(0) + 1;
                g.revs.insert(id.to_string(), rev);
                ev = Some(FeedEvent {
                    id: id.to_string(),
                    rev,
                    t: now,
                    ok,
                    error,
                    data,
                });
            }
            let e = g.entries.get_mut(id).unwrap();
            e.last_t = Some(now);
            if let Some(ev) = &ev {
                e.event = Some(ev.clone());
            }
            // one that was only asked for is the answer to that request, not news for everyone
            ev.filter(|_| g.active.contains(id))
        };
        if let Some(ev) = event {
            (self.sink)(ev);
        }
    }

    /// Resample these feeds now (e.g. after an action changed their data). No-op when idle.
    pub fn poke(&self, ids: &[String]) {
        let g = self.inner.lock().unwrap();
        for id in ids {
            if let Some(e) = g.entries.get(id) {
                e.poke.notify_one();
            }
        }
    }

    pub fn is_active(&self, id: &str) -> bool {
        self.inner.lock().unwrap().active.contains(id)
    }

    /// Cached latest event of every active feed (sent right after `config` on SSE connect).
    pub fn cached_active(&self) -> Vec<FeedEvent> {
        let g = self.inner.lock().unwrap();
        let mut v: Vec<FeedEvent> = g
            .entries
            .iter()
            .filter(|(id, _)| g.active.contains(*id))
            .filter_map(|(_, e)| e.event.clone())
            .collect();
        v.sort_by(|a, b| a.id.cmp(&b.id));
        v
    }

    /// Latest event of an active feed, or of one that may be asked for (`None` = neither). Without
    /// a running sampler a missing or stale cache is refreshed once on demand, so polling works.
    pub async fn get(self: &Arc<Self>, id: &str) -> Option<FeedEvent> {
        // without a parameter there is one such feed, so requests cannot fill the memory
        let allowed = self.registry.provider(id).is_some_and(|p| p.on_request());
        self.look_up(id, allowed).await
    }

    /// The same for a widget that is not saved yet: the editor shows it with real data. Any feed.
    pub async fn get_draft(self: &Arc<Self>, id: &str) -> Option<FeedEvent> {
        let (name, _) = split_feed_id(id);
        self.look_up(id, self.registry.provider(name).is_some())
            .await
    }

    async fn look_up(self: &Arc<Self>, id: &str, allowed: bool) -> Option<FeedEvent> {
        let (stale, in_flight) = {
            let mut guard = self.inner.lock().unwrap();
            let g = &mut *guard;
            if !g.entries.contains_key(id) {
                if !allowed {
                    return None;
                }
                if g.entries.len() >= g.active.len() + MAX_ASKED {
                    g.entries.retain(|id, _| g.active.contains(id));
                }
                g.entries.insert(id.to_string(), self.new_entry(id));
            }
            let e = g.entries.get(id)?;
            let now = self.clock.now_ms() as i64;
            // whoever polls once per interval gets a new sample each time, a little early or not
            let stale = e.has_provider
                && e.task.is_none()
                && match e.last_t {
                    None => true,
                    Some(t) => now - t >= e.interval.as_millis() as i64 * 9 / 10,
                };
            (stale, e.in_flight.clone())
        };
        if stale {
            self.sample_once(id, &in_flight).await;
        }
        self.inner.lock().unwrap().entries.get(id)?.event.clone()
    }

    /// Diagnostics for `GET /api/feeds`.
    pub fn list(&self) -> Vec<FeedInfo> {
        let g = self.inner.lock().unwrap();
        let mut v: Vec<FeedInfo> = g
            .entries
            .iter()
            .map(|(id, e)| FeedInfo {
                id: id.clone(),
                provider: e.provider.clone(),
                interval_ms: e.interval.as_millis() as u64,
                last_t: e.last_t,
                ok: e.event.as_ref().is_some_and(|ev| ev.ok),
                error: e.event.as_ref().and_then(|ev| ev.error.clone()),
            })
            .collect();
        v.sort_by(|a, b| a.id.cmp(&b.id));
        v
    }

    /// Ids of feeds that currently have a running sampler task.
    pub fn running(&self) -> Vec<String> {
        let g = self.inner.lock().unwrap();
        let mut v: Vec<String> = g
            .entries
            .iter()
            .filter(|(_, e)| e.task.is_some())
            .map(|(k, _)| k.clone())
            .collect();
        v.sort();
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{HttpClient, MemSecretStore, Provider, SecretStore, WidgetDataStore};
    use crate::server::ManualClock;
    use rustbox_protocol::{Page, Widget};
    use serde_json::json;
    use std::sync::atomic::AtomicUsize;

    /// Counts calls; result is chosen by `mode`.
    struct Fake {
        calls: Arc<AtomicUsize>,
        mode: Arc<Mutex<String>>,
        secret: Option<String>,
    }

    /// May be asked for while no widget shows it.
    struct Asked(Arc<AtomicUsize>);
    impl Provider for Asked {
        fn name(&self) -> &'static str {
            "asked"
        }
        fn interval(&self, _: Option<&str>) -> Duration {
            Duration::from_secs(2)
        }
        fn on_request(&self) -> bool {
            true
        }
        fn sample(&self, _: &ProviderCtx, _: Option<&str>) -> anyhow::Result<Value> {
            Ok(json!(self.0.fetch_add(1, Ordering::SeqCst)))
        }
    }
    impl Provider for Fake {
        fn name(&self) -> &'static str {
            "fake"
        }
        fn interval(&self, _: Option<&str>) -> Duration {
            Duration::from_millis(20)
        }
        fn sample(&self, _: &ProviderCtx, param: Option<&str>) -> anyhow::Result<Value> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let mode = self.mode.lock().unwrap().clone();
            match mode.as_str() {
                "const" => Ok(json!({"p": param})),
                "err" => anyhow::bail!("upstream down"),
                "leak" => anyhow::bail!("bad url ?key={}", self.secret.clone().unwrap()),
                "slow" => {
                    std::thread::sleep(Duration::from_millis(300));
                    Ok(json!(1))
                }
                "panic" => panic!("boom"),
                _ => Ok(json!(self.calls.load(Ordering::SeqCst))),
            }
        }
    }

    struct Rig {
        hub: Arc<FeedHub>,
        calls: Arc<AtomicUsize>,
        mode: Arc<Mutex<String>>,
        events: Arc<Mutex<Vec<FeedEvent>>>,
        secrets: Arc<MemSecretStore>,
        clock: Arc<ManualClock>,
        _dir: tempfile::TempDir,
    }

    fn rig(mode: &str) -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let mode = Arc::new(Mutex::new(mode.to_string()));
        let secrets = Arc::new(MemSecretStore::new());
        secrets.set("k", Some("s3cr3t-value".into())).unwrap();
        let mut reg = Registry::new();
        reg.register_provider(Box::new(Fake {
            calls: calls.clone(),
            mode: mode.clone(),
            secret: Some("s3cr3t-value".into()),
        }));
        reg.register_provider(Box::new(Asked(calls.clone())));
        let clock = Arc::new(ManualClock::new(1_000));
        let ctx = Arc::new(ProviderCtx {
            secrets: secrets.clone(),
            data_dir: dir.path().into(),
            widget_data: Arc::new(WidgetDataStore::open(dir.path()).unwrap()),
            http: HttpClient::default(),
            clock: clock.clone(),
        });
        let events = Arc::new(Mutex::new(Vec::new()));
        let ev2 = events.clone();
        let hub = FeedHub::new(
            Arc::new(reg),
            ctx,
            Arc::new(move |e| ev2.lock().unwrap().push(e)),
            FeedHubOptions {
                min_interval: Duration::from_millis(10),
                timeout: Duration::from_millis(100),
            },
            CancellationToken::new(),
        );
        Rig {
            hub,
            calls,
            mode,
            events,
            secrets,
            clock,
            _dir: dir,
        }
    }

    fn config_with(feeds: &[(&str, &str)]) -> Config {
        // demo-counter has the fixed feed `demo`; the fake provider is reached through a
        // widget type with a template, so build the config by hand where needed.
        let _ = feeds;
        Config::default()
    }

    /// Config whose active set is exactly `ids`, bypassing the catalogue.
    fn force_active(r: &Rig, ids: &[&str]) {
        let mut pending = Vec::new();
        let mut g = r.hub.inner.lock().unwrap();
        g.active = ids.iter().map(|s| s.to_string()).collect();
        r.hub.reconcile(&mut g, &mut pending);
        drop(g);
        r.hub.emit(pending);
    }

    async fn wait_for(mut f: impl FnMut() -> bool) {
        for _ in 0..200 {
            if f() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("condition not reached");
    }

    #[tokio::test]
    async fn a_page_may_ask_for_a_feed_no_widget_shows() {
        let r = rig("const");
        r.hub.set_demand(true);
        force_active(&r, &["fake:a"]);
        assert!(
            r.hub.get("fake:b").await.is_none(),
            "most feeds need a widget"
        );
        assert!(r.hub.get("nope").await.is_none());
        assert!(r.hub.get("asked:x").await.is_none());
        wait_for(|| !r.events.lock().unwrap().is_empty()).await;
        let before = r.calls.load(Ordering::SeqCst);

        let first = r.hub.get("asked").await.unwrap();
        assert!(first.ok && first.rev == 1);
        assert_eq!(
            r.hub.get("asked").await.unwrap(),
            first,
            "the same sample for a while"
        );
        r.clock.advance_ms(1_900);
        let next = r.hub.get("asked").await.unwrap();
        assert_eq!(next.rev, 2);
        assert!(r.calls.load(Ordering::SeqCst) >= before + 2);
        // it does not run by itself, and only the one who asked gets it
        assert_eq!(r.hub.running(), ["fake:a"]);
        assert!(r.events.lock().unwrap().iter().all(|e| e.id == "fake:a"));
        assert!(r.hub.cached_active().iter().all(|e| e.id == "fake:a"));
        // a widget that starts to show it finds a normal feed with a higher rev
        force_active(&r, &["asked"]);
        wait_for(|| {
            r.events
                .lock()
                .unwrap()
                .iter()
                .any(|e| e.id == "asked" && e.rev > 2)
        })
        .await;
    }

    #[tokio::test]
    async fn a_draft_gets_one_sample() {
        let r = rig("const");
        force_active(&r, &["asked"]);
        assert!(r.hub.get("fake:a").await.is_none());
        let e = r.hub.get_draft("fake:a").await.unwrap();
        assert!(e.ok && e.data == json!({"p": "a"}));
        assert!(r.hub.get_draft("nope").await.is_none());
        assert!(r.events.lock().unwrap().is_empty() && r.hub.running().is_empty());
        // typing a name asks for many: old answers are dropped, the active feeds stay
        for i in 0..200 {
            r.hub.get_draft(&format!("fake:{i}")).await.unwrap();
        }
        let g = r.hub.inner.lock().unwrap();
        assert!(g.entries.len() <= 1 + MAX_ASKED && g.entries.contains_key("asked"));
    }

    #[tokio::test]
    async fn no_demand_no_sampling() {
        let r = rig("const");
        force_active(&r, &["fake:a"]);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(r.calls.load(Ordering::SeqCst), 0);
        assert!(r.hub.running().is_empty());
        assert!(r.hub.is_active("fake:a"));
        let _ = config_with(&[]);
    }

    #[tokio::test]
    async fn demand_starts_and_stops_sampling() {
        let r = rig("const");
        force_active(&r, &["fake:a"]);
        r.hub.set_demand(true);
        wait_for(|| r.calls.load(Ordering::SeqCst) >= 2).await;
        assert_eq!(r.hub.running(), ["fake:a"]);
        r.hub.set_demand(false);
        tokio::time::sleep(Duration::from_millis(50)).await;
        let n = r.calls.load(Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(r.calls.load(Ordering::SeqCst), n, "sampler stopped");
        // Cache survives for reconnects.
        assert_eq!(r.hub.cached_active().len(), 1);
    }

    #[tokio::test]
    async fn rev_bumps_only_on_change() {
        let r = rig("const");
        force_active(&r, &["fake:a"]);
        r.hub.set_demand(true);
        wait_for(|| r.calls.load(Ordering::SeqCst) >= 4).await;
        {
            let ev = r.events.lock().unwrap();
            assert_eq!(ev.len(), 1, "identical data is not re-sent");
            assert_eq!((ev[0].rev, ev[0].ok), (1, true));
            assert_eq!(ev[0].data, json!({"p": "a"}));
        }
        *r.mode.lock().unwrap() = "count".into();
        wait_for(|| r.events.lock().unwrap().len() >= 3).await;
        let ev = r.events.lock().unwrap();
        assert!(ev.windows(2).all(|w| w[1].rev == w[0].rev + 1));
    }

    #[tokio::test]
    async fn error_keeps_last_good_data_and_recovers() {
        let r = rig("const");
        force_active(&r, &["fake:a"]);
        r.hub.set_demand(true);
        wait_for(|| !r.events.lock().unwrap().is_empty()).await;
        *r.mode.lock().unwrap() = "err".into();
        wait_for(|| r.events.lock().unwrap().len() >= 2).await;
        {
            let ev = r.events.lock().unwrap();
            let e = &ev[1];
            assert!(!e.ok && e.error.as_deref() == Some("upstream down"));
            assert_eq!(e.data, json!({"p": "a"}), "last good data kept");
            assert_eq!(e.rev, 2);
        }
        tokio::time::sleep(Duration::from_millis(80)).await;
        assert_eq!(
            r.events.lock().unwrap().len(),
            2,
            "same error is not re-sent"
        );
        *r.mode.lock().unwrap() = "const".into();
        wait_for(|| r.events.lock().unwrap().len() >= 3).await;
        let e = r.events.lock().unwrap()[2].clone();
        assert!(e.ok && e.error.is_none() && e.rev == 3);
        let info = r.hub.list();
        assert!(info[0].ok && info[0].last_t.is_some());
    }

    #[tokio::test]
    async fn secrets_are_redacted_from_errors() {
        let r = rig("leak");
        force_active(&r, &["fake"]);
        r.hub.set_demand(true);
        wait_for(|| !r.events.lock().unwrap().is_empty()).await;
        let e = r.events.lock().unwrap()[0].clone();
        let text = e.error.unwrap();
        assert!(text.contains("***") && !text.contains("s3cr3t"), "{text}");
        let _ = r.secrets.names();
    }

    #[tokio::test]
    async fn timeout_and_panic_become_errors_and_slow_does_not_block_others() {
        let r = rig("slow");
        force_active(&r, &["fake:slow", "nope"]);
        r.hub.set_demand(true);
        // Unknown provider is reported at once, without waiting for the slow feed.
        let ev = r.events.lock().unwrap().clone();
        assert!(ev
            .iter()
            .any(|e| e.id == "nope" && e.error.as_deref() == Some("no provider") && !e.ok));
        wait_for(|| r.events.lock().unwrap().iter().any(|e| e.id == "fake:slow")).await;
        let e = r
            .events
            .lock()
            .unwrap()
            .iter()
            .find(|e| e.id == "fake:slow")
            .cloned()
            .unwrap();
        assert!(!e.ok && e.error.unwrap().starts_with("timed out"));
        // While the first blocking call is still stuck, no second one is started.
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!(r.calls.load(Ordering::SeqCst), 1);
        *r.mode.lock().unwrap() = "panic".into();
        wait_for(|| r.calls.load(Ordering::SeqCst) >= 2).await;
        wait_for(|| {
            r.events
                .lock()
                .unwrap()
                .iter()
                .any(|e| e.error.as_deref() == Some("provider panicked"))
        })
        .await;
    }

    #[tokio::test]
    async fn config_change_starts_and_stops_feeds() {
        let r = rig("const");
        r.hub.set_demand(true);
        // Real catalogue: demo-counter -> feed `demo`, for which the test registry has no provider.
        // (No default pages: the default config has stat/chart tiles that have feeds of their own.)
        let mut cfg = Config {
            pages: vec![],
            ..Config::default()
        };
        cfg.pages.push(Page {
            id: "p".into(),
            title: "P".into(),
            widgets: vec![Widget {
                id: "w".into(),
                kind: "demo-counter".into(),
                ..Widget::default()
            }],
            ..Page::default()
        });
        r.hub.set_config(&cfg);
        assert!(r.hub.is_active("demo"));
        assert_eq!(r.hub.list()[0].error.as_deref(), Some("no provider"));
        let rev1 = r.hub.cached_active()[0].rev;
        r.hub.set_config(&Config {
            pages: vec![],
            ..Config::default()
        });
        assert!(!r.hub.is_active("demo"));
        assert!(r.hub.list().is_empty() && r.hub.cached_active().is_empty());
        assert!(r.hub.get("demo").await.is_none());
        r.hub.set_config(&cfg);
        assert!(r.hub.cached_active()[0].rev > rev1, "rev stays monotonic");
        // Leaving feeds stop, entering ones start immediately.
        force_active(&r, &["fake:a"]);
        wait_for(|| r.calls.load(Ordering::SeqCst) >= 1).await;
        assert_eq!(r.hub.running(), ["fake:a"]);
        force_active(&r, &["fake:b"]);
        assert_eq!(r.hub.running(), ["fake:b"]);
        wait_for(|| r.events.lock().unwrap().iter().any(|e| e.id == "fake:b")).await;
    }

    #[tokio::test]
    async fn get_samples_on_demand_without_clients() {
        let r = rig("const");
        force_active(&r, &["fake:z"]);
        assert!(r.hub.get("fake:other").await.is_none());
        let e = r.hub.get("fake:z").await.unwrap();
        assert_eq!(e.data, json!({"p": "z"}));
        assert_eq!(r.calls.load(Ordering::SeqCst), 1);
        // Fresh cache is reused (ManualClock does not move).
        r.hub.get("fake:z").await.unwrap();
        assert_eq!(r.calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn interval_is_clamped() {
        let r = rig("const");
        force_active(&r, &["fake"]);
        assert_eq!(r.hub.list()[0].interval_ms, 20);
        let r2 = rig("const");
        let hub = FeedHub::new(
            r2.hub.registry.clone(),
            r2.hub.ctx.clone(),
            Arc::new(|_| {}),
            FeedHubOptions {
                min_interval: Duration::from_secs(5),
                timeout: Duration::from_secs(1),
            },
            CancellationToken::new(),
        );
        let mut g = hub.inner.lock().unwrap();
        g.active.insert("fake".into());
        let mut p = Vec::new();
        hub.reconcile(&mut g, &mut p);
        assert_eq!(g.entries["fake"].interval, Duration::from_secs(5));
    }
}
