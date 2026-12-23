//! What every feed costs on this computer: `cargo test --release -p rustbox-agent --test cost --
//! --ignored --nocapture [feed ids in RUSTBOX_FEEDS, comma separated]`.
#![cfg(windows)]

use std::sync::Arc;
use std::time::Instant;

use rustbox_agent::platform::{HttpClient, MemSecretStore, ProviderCtx, Registry, WidgetDataStore};
use rustbox_agent::server::SystemClock;

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcess() -> isize;
    fn QueryProcessCycleTime(process: isize, cycles: *mut u64) -> i32;
}

/// CPU cycles used by all threads of this process.
fn cycles() -> f64 {
    let mut c = 0;
    // SAFETY: the pseudo handle is always valid; the result goes to a local.
    unsafe { QueryProcessCycleTime(GetCurrentProcess(), &mut c) };
    c as f64
}

#[test]
#[ignore = "a measurement, not a check"]
fn cost_of_feeds() {
    // cycles per millisecond of a busy core
    let (t, c) = (Instant::now(), cycles());
    while t.elapsed().as_millis() < 200 {
        std::hint::spin_loop();
    }
    let per_ms = (cycles() - c) / t.elapsed().as_secs_f64() / 1000.0;

    let mut reg = Registry::new();
    rustbox_agent::providers::register_all(&mut reg);
    let dir = std::env::temp_dir().join(format!("rustbox-cost-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ctx = ProviderCtx {
        secrets: Arc::new(MemSecretStore::default()),
        data_dir: dir.clone(),
        widget_data: Arc::new(WidgetDataStore::open(&dir).unwrap()),
        http: HttpClient::default(),
        clock: Arc::new(SystemClock),
    };
    let ids = std::env::var("RUSTBOX_FEEDS").unwrap_or_else(|_| {
        "attention,audio-brightness,audio-devices,audio-sessions,media,media-art,sys-x,volume"
            .into()
    });
    println!(
        "{:<20} {:>9} {:>9} {:>9}",
        "feed", "CPU ms", "wall ms", "% of core"
    );
    for id in ids.split(',') {
        let (name, param) = rustbox_protocol::split_feed_id(id);
        let Some(p) = reg.provider(name) else {
            println!("{id}: no such feed");
            continue;
        };
        let _ = p.sample(&ctx, param); // the first one opens devices and caches
        const N: u32 = 8;
        let (mut cpu, mut wall) = (0.0, 0.0);
        for _ in 0..N {
            std::thread::sleep(std::time::Duration::from_millis(150));
            let (t, c) = (Instant::now(), cycles());
            let _ = p.sample(&ctx, param);
            wall += t.elapsed().as_secs_f64() * 1000.0;
            cpu += (cycles() - c) / per_ms;
        }
        let (cpu, wall) = (cpu / f64::from(N), wall / f64::from(N));
        let every = p.interval(param).as_secs_f64().max(1.0) * 1000.0;
        println!(
            "{id:<20} {cpu:>9.2} {wall:>9.2} {:>9.2}",
            cpu / every * 100.0
        );
    }
    // the PC statistics behind the `stats` event, once a second
    let mut stats = rustbox_agent::stats::Sampler::new();
    stats.sample();
    let (mut cpu, mut wall) = (0.0, 0.0);
    for _ in 0..8 {
        std::thread::sleep(std::time::Duration::from_millis(150));
        let (t, c) = (Instant::now(), cycles());
        stats.sample();
        wall += t.elapsed().as_secs_f64() * 125.0;
        cpu += (cycles() - c) / per_ms / 8.0;
    }
    println!(
        "{:<20} {cpu:>9.2} {wall:>9.2} {:>9.2}",
        "(stats)",
        cpu / 10.0
    );
    let _ = std::fs::remove_dir_all(&dir);
}
