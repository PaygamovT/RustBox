//! `phone_sim --agent host:port [--key K] [--fingerprint FP] [--seconds N]`
//!
//! Streams `/api/stream` from an agent and prints each event compactly. With `--fingerprint` the
//! connection is HTTPS pinned to that SHA-256 fingerprint (Wi-Fi mode); otherwise plain HTTP (USB).
//! Without `--key` on a plain connection it first performs the USB handshake (`GET /api/pair`).

use std::net::{SocketAddr, ToSocketAddrs};
use std::time::Duration;

use rustbox_protocol::SseEvent;
use rustbox_sim::{SimConfig, SimPhone, Target};

fn usage() -> ! {
    eprintln!("usage: phone_sim --agent host:port [--key K] [--fingerprint FP] [--seconds N]");
    std::process::exit(2);
}

fn compact(e: &SseEvent) -> String {
    match e {
        SseEvent::Hello(i) => format!(
            "hello  v{} {} pc={} rev={} usb={} lan={}",
            i.version, i.os, i.pc, i.config_rev, i.usb_port, i.lan_port
        ),
        SseEvent::Stats(s) => format!(
            "stats  ev={} cpu={:.1}% ram={:.1}% disks={} down={}B/s up={}B/s ping={}",
            s.ev,
            s.cpu.total,
            s.ram.percent,
            s.disks.len(),
            s.net.down_bps,
            s.net.up_bps,
            s.ping.ms.map_or("-".to_string(), |m| format!("{m:.1}ms")),
        ),
        SseEvent::Config(c) => format!(
            "config rev={} pages={} widgets={} lan={}",
            c.config_rev,
            c.pages.len(),
            c.pages.iter().map(|p| p.widgets.len()).sum::<usize>(),
            c.lan.enabled
        ),
        SseEvent::Page(p) => format!("page   {}", p.page),
        SseEvent::Feed(f) => format!("feed   {} rev={} ok={}", f.id, f.rev, f.ok),
        SseEvent::WidgetData(w) => format!("wdata  {}/{} rev={}", w.page, w.widget, w.rev),
    }
}

#[tokio::main]
async fn main() {
    let (mut agent, mut key, mut fp, mut secs) =
        (None::<String>, None::<String>, None::<String>, None::<u64>);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut val = || args.next().unwrap_or_else(|| usage());
        match a.as_str() {
            "--agent" => agent = Some(val()),
            "--key" => key = Some(val()),
            "--fingerprint" => fp = Some(val()),
            "--seconds" => secs = Some(val().parse().unwrap_or_else(|_| usage())),
            _ => usage(),
        }
    }
    let agent = agent.unwrap_or_else(|| usage());
    let addr: SocketAddr = agent
        .to_socket_addrs()
        .ok()
        .and_then(|mut i| i.next())
        .unwrap_or_else(|| {
            eprintln!("cannot resolve {agent}");
            std::process::exit(2)
        });
    let target = match &fp {
        Some(f) => Target::Pinned {
            addr,
            fingerprint: f.clone(),
        },
        None => Target::Plain(addr),
    };
    let phone = SimPhone::new(target, SimConfig::default());
    phone.set_key(key.clone());
    if key.is_none() && fp.is_none() {
        match phone.pair_usb().await {
            Ok(d) => println!(
                "paired: pc={} key={}.. fp={}",
                d.pc,
                &d.key[..8],
                d.fingerprint
            ),
            Err(e) => eprintln!("pair_usb failed ({e}); continuing without key"),
        }
    }
    let mut stream = phone.stream();
    let mut state_rx = phone.conn_state();
    let end = secs.map(|s| tokio::time::Instant::now() + Duration::from_secs(s));
    let t0 = std::time::Instant::now();
    loop {
        let wait = async {
            tokio::select! {
                e = stream.next() => Some(Some(e)),
                _ = state_rx.changed() => Some(None),
            }
        };
        let r = match end {
            Some(end) => match tokio::time::timeout_at(end, wait).await {
                Ok(r) => r,
                Err(_) => break,
            },
            None => wait.await,
        };
        let ts = format!("[{:7.2}s]", t0.elapsed().as_secs_f64());
        match r {
            Some(Some(Some(e))) => println!("{ts} {}", compact(&e)),
            Some(Some(None)) => break,
            Some(None) => println!("{ts} conn   {:?}", *state_rx.borrow_and_update()),
            None => break,
        }
    }
    let polled = phone.polled().len();
    println!(
        "done: {} events, {} connects, {} drops, {} polled states",
        phone.events().len(),
        phone.connect_count(),
        phone.drop_count(),
        polled
    );
}
