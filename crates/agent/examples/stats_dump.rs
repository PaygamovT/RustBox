//! Prints the full `State` as pretty JSON every second (compare with Task Manager).

use std::time::Duration;

use rustbox_agent::stats::SystemStats;

#[tokio::main]
async fn main() {
    let stats = SystemStats::new();
    if let Some(host) = std::env::args().nth(1) {
        stats.set_ping_host(&host);
    }
    loop {
        let state = stats.sample();
        println!("{}", serde_json::to_string_pretty(&state).unwrap());
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}
