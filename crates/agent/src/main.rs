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
    /// Loopback port of MCP over HTTP (used once `mcp-key` made a key).
    #[arg(long, default_value_t = rustbox_agent::server::DEFAULT_MCP_PORT)]
    mcp_port: u16,
    /// Enable the LAN listener regardless of config.json.
    #[arg(long)]
    lan: bool,
    /// Run without the tray icon (console program).
    #[arg(long)]
    no_tray: bool,
    /// Never tunnel over USB: phones connect over Wi-Fi even while a cable charges them.
    #[arg(long)]
    no_usb: bool,
    /// Started at login: hide the console window (the tray icon is the interface).
    #[arg(long)]
    background: bool,
    /// Turn "start at login" on or off, or print its state, then exit.
    #[arg(long, value_name = "on|off|status")]
    autostart: Option<String>,
    /// With --autostart: only print what would be changed.
    #[arg(long)]
    dry_run: bool,
    /// Check the configured release feed once, print the result, then exit.
    #[arg(long)]
    check_update: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(clap::Subcommand)]
enum Command {
    /// MCP server on stdin/stdout for AI agents: tasks and the note shown on the phone.
    Mcp,
    /// Print the key of MCP over HTTP (made on first use); restart the agent afterwards.
    McpKey,
}

/// `--autostart` and `--check-update`: one-shot commands that do not start the agent.
fn one_shot(cli: &Cli, data_dir: &std::path::Path) -> Option<Result<()>> {
    if let Some(mode) = cli.autostart.as_deref() {
        return Some((|| {
            let custom = (data_dir != default_data_dir()).then_some(data_dir);
            match mode {
                "on" | "off" => {
                    for line in
                        rustbox_agent::tray::autostart::set(mode == "on", custom, cli.dry_run)?
                    {
                        println!("{}{line}", if cli.dry_run { "would: " } else { "done: " });
                    }
                    Ok(())
                }
                "status" => {
                    let on = rustbox_agent::tray::autostart::is_enabled(
                        rustbox_agent::hostos::Os::current(),
                        &rustbox_agent::tray::autostart::home(),
                    );
                    println!("autostart: {}", if on { "on" } else { "off" });
                    Ok(())
                }
                other => anyhow::bail!("--autostart takes on, off or status, not '{other}'"),
            }
        })());
    }
    if cli.check_update {
        return Some((|| {
            let Some(url) = rustbox_agent::update::feed_url(
                data_dir,
                std::env::var("RUSTBOX_UPDATE_FEED").ok(),
            ) else {
                println!("update   : no release feed configured (set RUSTBOX_UPDATE_FEED or {}/update.json)", data_dir.display());
                return Ok(());
            };
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as u64);
            let s = rustbox_agent::update::check_once(&url, now);
            if !s.error.is_empty() {
                anyhow::bail!("update check failed: {}", s.error);
            }
            println!(
                "update   : running {}, latest {}{}",
                rustbox_agent::update::CURRENT,
                s.latest,
                if s.available {
                    " (newer, see the release page)"
                } else {
                    ""
                }
            );
            if !s.url.is_empty() {
                println!("           {}", s.url);
            }
            Ok(())
        })());
    }
    None
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    if let Some(Command::Mcp) = cli.command {
        return rustbox_agent::mcp::serve(cli.local_port);
    }
    let data_dir = cli.data_dir.clone().unwrap_or_else(default_data_dir);
    if let Some(Command::McpKey) = cli.command {
        println!(
            "{}",
            rustbox_agent::server::mcp_http::key_or_new(&data_dir)?
        );
        return Ok(());
    }
    if let Some(r) = one_shot(&cli, &data_dir) {
        return r;
    }
    let mut opts = AgentOptions::new(&data_dir);
    opts.local_port = cli.local_port;
    opts.usb_port = cli.usb_port;
    opts.lan_port = cli.lan_port;
    opts.mcp_port = cli.mcp_port;
    opts.lan_enabled = cli.lan;
    opts.extra_local_router = Some(rustbox_editor::router());
    let agent = start(opts, Arc::new(SystemStats::new())).await?;
    let usb_port = agent.usb_addr.port();
    let adb = find_adb(None).filter(|_| !cli.no_usb).map(|path| {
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
        let why = if cli.no_usb {
            "off (--no-usb)"
        } else {
            "not found"
        };
        println!("adb      : {why}, USB tunnel disabled");
    }
    println!("data dir : {}", data_dir.display());
    println!("local    : http://{}", agent.local_addr);
    println!("usb      : http://{}", agent.usb_addr);
    match agent.current_lan_addr() {
        Some(a) => println!("lan      : https://{a} (fingerprint {})", agent.fingerprint),
        None => println!("lan      : off"),
    }
    rustbox_agent::update::spawn_checker(&data_dir);
    let quit = Arc::new(tokio::sync::Notify::new());
    let phones = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let tray = (!cli.no_tray)
        .then(|| {
            let q = quit.clone();
            rustbox_agent::tray::spawn(rustbox_agent::tray::TrayConfig {
                local_port: agent.local_addr.port(),
                data_dir: cli.data_dir.clone(),
                phones: phones.clone(),
                on_quit: Box::new(move || q.notify_one()),
            })
        })
        .flatten();
    match (&tray, cli.no_tray) {
        (Some(_), _) => {
            println!("tray     : on (--no-tray to disable)");
            if cli.background {
                rustbox_agent::tray::hide_console();
            }
        }
        (None, true) => println!("tray     : off (--no-tray)"),
        (None, false) => println!("tray     : not available on this system"),
    }
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(2));
    loop {
        tokio::select! {
            r = tokio::signal::ctrl_c() => { r?; break; }
            _ = quit.notified() => break,
            _ = tick.tick() => phones.store(agent.sse_clients(), std::sync::atomic::Ordering::Relaxed),
        }
    }
    println!("shutting down");
    if let Some(adb) = adb {
        adb.stop().await;
    }
    agent.shutdown().await;
    Ok(())
}
