//! ADB integration: USB reverse tunnels and Wi-Fi auto-connect.
//!
//! Everything talks to adb through the [`CommandRunner`] trait so the logic can be
//! tested with a [`FakeRunner`] and no real adb.

pub mod find;
pub mod parse;
pub mod reverse;
pub mod runner;
pub mod wifi;

pub use find::find_adb;
pub use parse::{parse_devices, parse_reverse_list, Device, DeviceState};
pub use reverse::{
    install_apk, launch_app, wake_screen, AdbReverse, DeviceStatus, LinkStatus, Reconciler,
    ReverseConfig,
};
pub use runner::{AdbError, CommandRunner, FakeRunner, Output, RealRunner};
pub use wifi::{backoff_delay, EndpointState, EndpointStatus, WifiAdb, WifiCore};

use tokio::sync::watch;
use tokio::task::JoinHandle;

/// Handle to a background task that can be shut down gracefully.
pub(crate) struct Worker {
    stop: watch::Sender<bool>,
    join: JoinHandle<()>,
}

impl Worker {
    pub(crate) fn new(stop: watch::Sender<bool>, join: JoinHandle<()>) -> Self {
        Self { stop, join }
    }

    pub(crate) async fn stop(self) {
        let _ = self.stop.send(true);
        let _ = self.join.await;
    }
}
