//! Runs the agent WITHOUT the adb tunnel (so it never touches a real phone's `adb reverse`) for
//! manual checks of the widget feeds: `system_agent <data_dir> [local_port] [usb_port]`.
//! Prints the usb address and a fresh phone key for `phone_desktop --agent ADDR --key KEY`.

use std::path::PathBuf;
use std::sync::Arc;

use rustbox_agent::server::{start, AgentOptions};
use rustbox_agent::stats::SystemStats;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut a = std::env::args().skip(1);
    let dir = PathBuf::from(a.next().expect("data dir"));
    let local: u16 = a.next().map_or(18865, |v| v.parse().unwrap());
    let usb: u16 = a.next().map_or(18866, |v| v.parse().unwrap());
    let mut o = AgentOptions::new(&dir);
    o.local_port = local;
    o.usb_port = usb;
    o.extra_local_router = Some(rustbox_editor::router());
    let agent = start(o, Arc::new(SystemStats::new())).await?;
    let addr = agent.usb_addr;
    let key: serde_json::Value = tokio::task::spawn_blocking(move || {
        ureq::get(&format!("http://{addr}/api/pair"))
            .call()?
            .body_mut()
            .read_json()
    })
    .await??;
    println!("local http://{}", agent.local_addr);
    println!("usb   {addr}");
    println!("key   {}", key["key"].as_str().unwrap_or(""));
    tokio::signal::ctrl_c().await?;
    agent.shutdown().await;
    Ok(())
}
