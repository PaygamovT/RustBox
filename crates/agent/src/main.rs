//! RustBox desktop agent binary.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use clap::Parser;
use rustbox_agent::adb::{find_adb, AdbReverse, RealRunner, ReverseConfig};
use rustbox_agent::server::{start, AgentOptions};
use rustbox_agent::stats::SystemStats;
use rustbox_agent::store::default_data_dir;
use rustbox_protocol::{
    DEFAULT_LAN_PORT, DEFAULT_LOCAL_PORT, DEFAULT_PHONE_PORT, DEFAULT_USB_PORT,
};

/// RustBox desktop agent: serves PC statistics to the phone panel.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// Directory for config.json, agent.json and the LAN certificate.
    #[arg(long)]
    data_dir: Option<PathBuf>,
    /// Loopback port for the editor and pairing start.
    #[arg(long, default_value_t = DEFAULT_LOCAL_PORT)]
    local_port: u16,
    /// Loopback port the phone reaches through `adb reverse`.
    #[arg(long, default_value_t = DEFAULT_USB_PORT)]
    usb_port: u16,
    /// HTTPS port for the Wi-Fi/LAN listener.
    #[arg(long, default_value_t = DEFAULT_LAN_PORT)]
    lan_port: u16,
    /// Enable the LAN listener regardless of config.json.
    #[arg(long)]
    lan: bool,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let data_dir = cli.data_dir.unwrap_or_else(default_data_dir);
    let mut opts = AgentOptions::new(&data_dir);
    opts.local_port = cli.local_port;
    opts.usb_port = cli.usb_port;
    opts.lan_port = cli.lan_port;
    opts.lan_enabled = cli.lan;
    opts.extra_local_router = Some(rustbox_editor::router());
    let agent = start(opts, Arc::new(SystemStats::new())).await?;
    let usb_port = agent.usb_addr.port();
    let adb = find_adb(None).map(|path| {
        println!(
            "adb      : {} (reverse tcp:{DEFAULT_PHONE_PORT} -> {usb_port})",
            path.display()
        );
        AdbReverse::spawn(
            Arc::new(RealRunner::new(path)),
            ReverseConfig::new(DEFAULT_PHONE_PORT, usb_port),
        )
    });
    if adb.is_none() {
        println!("adb      : not found (USB tunnel disabled)");
    }
    println!("data dir : {}", data_dir.display());
    println!("local    : http://{}", agent.local_addr);
    println!("usb      : http://{}", agent.usb_addr);
    match agent.current_lan_addr() {
        Some(a) => println!("lan      : https://{a} (fingerprint {})", agent.fingerprint),
        None => println!("lan      : off"),
    }
    tokio::signal::ctrl_c().await?;
    println!("shutting down");
    if let Some(adb) = adb {
        adb.stop().await;
    }
    agent.shutdown().await;
    Ok(())
}
