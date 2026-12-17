//! USB tunnel manager: keeps `adb reverse` active for every authorized device.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;

use super::parse::{parse_devices, parse_reverse_list, DeviceState};
use super::runner::{AdbError, CommandRunner, Result};
use super::Worker;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkStatus {
    Connected,
    Unauthorized,
    Offline,
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceStatus {
    pub serial: String,
    pub model: Option<String>,
    pub is_wifi: bool,
    pub status: LinkStatus,
}

#[derive(Debug, Clone)]
pub struct ReverseConfig {
    pub phone_port: u16,
    pub usb_port: u16,
    pub interval: Duration,
}

impl ReverseConfig {
    pub fn new(phone_port: u16, usb_port: u16) -> Self {
        Self {
            phone_port,
            usb_port,
            interval: Duration::from_secs(3),
        }
    }

    fn remote(&self) -> String {
        format!("tcp:{}", self.phone_port)
    }

    fn local(&self) -> String {
        format!("tcp:{}", self.usb_port)
    }
}

/// One reconciliation pass; keeps the memory needed to re-apply after reconnects.
pub struct Reconciler {
    runner: Arc<dyn CommandRunner>,
    cfg: ReverseConfig,
    seen: HashSet<String>,
}

impl Reconciler {
    pub fn new(runner: Arc<dyn CommandRunner>, cfg: ReverseConfig) -> Self {
        Self {
            runner,
            cfg,
            seen: HashSet::new(),
        }
    }

    /// Lists devices and ensures the reverse mapping on each authorized one.
    pub async fn tick(&mut self) -> Result<Vec<DeviceStatus>> {
        let out = self.runner.run(&["devices", "-l"]).await?;
        if !out.success() {
            return Err(AdbError::Failed(out.message()));
        }
        let devices = parse_devices(&out.stdout);
        let mut result = Vec::with_capacity(devices.len());
        let mut now_seen = HashSet::new();
        for d in devices {
            let status = match &d.state {
                DeviceState::Device => {
                    let first_sight = !self.seen.contains(&d.serial);
                    match self.ensure(&d.serial, first_sight).await {
                        Ok(()) => LinkStatus::Connected,
                        Err(e) => LinkStatus::Error(e.to_string()),
                    }
                }
                DeviceState::Unauthorized => LinkStatus::Unauthorized,
                DeviceState::Offline => LinkStatus::Offline,
                DeviceState::Other(s) => LinkStatus::Error(format!("unexpected state: {s}")),
            };
            now_seen.insert(d.serial.clone());
            result.push(DeviceStatus {
                serial: d.serial,
                model: d.model,
                is_wifi: d.is_wifi,
                status,
            });
        }
        self.seen = now_seen;
        Ok(result)
    }

    async fn ensure(&self, serial: &str, force: bool) -> Result<()> {
        let (remote, local) = (self.cfg.remote(), self.cfg.local());
        let list = self
            .runner
            .run(&["-s", serial, "reverse", "--list"])
            .await?;
        if !list.success() {
            return Err(AdbError::Failed(list.message()));
        }
        let present = parse_reverse_list(&list.stdout)
            .iter()
            .any(|(r, l)| *r == remote && *l == local);
        if present && !force {
            return Ok(());
        }
        let out = self
            .runner
            .run(&["-s", serial, "reverse", &remote, &local])
            .await?;
        if out.success() {
            Ok(())
        } else {
            Err(AdbError::Failed(out.message()))
        }
    }
}

/// Background manager. Dropping without [`stop`](Self::stop) leaves the task running
/// until the runtime shuts down.
pub struct AdbReverse {
    runner: Arc<dyn CommandRunner>,
    rx: watch::Receiver<Vec<DeviceStatus>>,
    worker: Worker,
}

impl AdbReverse {
    /// Spawns the polling task on the current tokio runtime.
    pub fn spawn(runner: Arc<dyn CommandRunner>, cfg: ReverseConfig) -> Self {
        let (tx, rx) = watch::channel(Vec::new());
        let (stop_tx, mut stop_rx) = watch::channel(false);
        let interval = cfg.interval;
        let mut rec = Reconciler::new(runner.clone(), cfg);
        let join = tokio::spawn(async move {
            let mut ticker = tokio::time::interval(interval);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    _ = stop_rx.changed() => break,
                    _ = ticker.tick() => {
                        let new = rec.tick().await.unwrap_or_default();
                        tx.send_if_modified(|cur| {
                            if *cur != new { *cur = new; true } else { false }
                        });
                    }
                }
            }
        });
        Self {
            runner,
            rx,
            worker: Worker::new(stop_tx, join),
        }
    }

    pub fn snapshot(&self) -> Vec<DeviceStatus> {
        self.rx.borrow().clone()
    }

    /// Receiver notified whenever the device status list changes.
    pub fn subscribe(&self) -> watch::Receiver<Vec<DeviceStatus>> {
        self.rx.clone()
    }

    pub async fn install_apk(&self, serial: &str, apk: &std::path::Path) -> Result<()> {
        install_apk(self.runner.as_ref(), serial, apk).await
    }

    pub async fn launch_app(&self, serial: &str, package: &str, activity: &str) -> Result<()> {
        launch_app(self.runner.as_ref(), serial, package, activity).await
    }

    pub async fn wake_screen(&self, serial: &str) -> Result<()> {
        wake_screen(self.runner.as_ref(), serial).await
    }

    /// Stops the task and waits for it to finish.
    pub async fn stop(self) {
        self.worker.stop().await;
    }
}

/// `adb -s <serial> install -r <apk>`.
pub async fn install_apk(
    runner: &dyn CommandRunner,
    serial: &str,
    apk: &std::path::Path,
) -> Result<()> {
    let path = apk.to_string_lossy();
    let out = runner
        .run_long(&["-s", serial, "install", "-r", &path])
        .await?;
    if out.success() && out.stdout.contains("Success") {
        Ok(())
    } else {
        Err(AdbError::Failed(out.message()))
    }
}

/// `adb -s <serial> shell am start -n <package>/<activity>`.
pub async fn launch_app(
    runner: &dyn CommandRunner,
    serial: &str,
    package: &str,
    activity: &str,
) -> Result<()> {
    let component = format!("{package}/{activity}");
    let out = runner
        .run(&["-s", serial, "shell", "am", "start", "-n", &component])
        .await?;
    // `am start` exits 0 even on "Error: Activity class ... does not exist".
    if out.success() && !out.stdout.contains("Error") && !out.stderr.contains("Error") {
        Ok(())
    } else {
        Err(AdbError::Failed(out.message()))
    }
}

/// Wakes the screen via `KEYCODE_WAKEUP`.
pub async fn wake_screen(runner: &dyn CommandRunner, serial: &str) -> Result<()> {
    let out = runner
        .run(&["-s", serial, "shell", "input", "keyevent", "KEYCODE_WAKEUP"])
        .await?;
    if out.success() {
        Ok(())
    } else {
        Err(AdbError::Failed(out.message()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adb::runner::{FakeRunner, Output};
    use std::sync::Mutex;

    /// Simulated phone world: devices output and per-serial reverse tables.
    #[derive(Default)]
    struct World {
        devices: String,
        reverses: Vec<(String, String)>, // (serial, "tcp:a tcp:b")
        fail_reverse: Option<String>,
    }

    fn runner(world: Arc<Mutex<World>>) -> Arc<FakeRunner> {
        Arc::new(FakeRunner::new(move |args| {
            let mut w = world.lock().unwrap();
            let a: Vec<&str> = args.iter().map(String::as_str).collect();
            match a.as_slice() {
                ["devices", "-l"] => Ok(Output::ok(format!(
                    "List of devices attached\n{}",
                    w.devices
                ))),
                ["-s", s, "reverse", "--list"] => Ok(Output::ok(
                    w.reverses
                        .iter()
                        .filter(|(x, _)| x == s)
                        .map(|(_, m)| format!("host-19 {m}\n"))
                        .collect::<String>(),
                )),
                ["-s", s, "reverse", r, l] => {
                    if let Some(e) = &w.fail_reverse {
                        return Ok(Output::fail(e.clone()));
                    }
                    let m = format!("{r} {l}");
                    if !w.reverses.contains(&(s.to_string(), m.clone())) {
                        w.reverses.push((s.to_string(), m));
                    }
                    Ok(Output::ok("8767\n"))
                }
                _ => Ok(Output::fail("unexpected")),
            }
        }))
    }

    fn status(serial: &str, st: LinkStatus) -> DeviceStatus {
        DeviceStatus {
            serial: serial.into(),
            model: None,
            is_wifi: false,
            status: st,
        }
    }

    #[tokio::test]
    async fn applies_then_idempotent() {
        let w = Arc::new(Mutex::new(World {
            devices: "A device\n".into(),
            ..Default::default()
        }));
        let r = runner(w.clone());
        let mut rec = Reconciler::new(r.clone(), ReverseConfig::new(8767, 9000));
        assert_eq!(
            rec.tick().await.unwrap(),
            vec![status("A", LinkStatus::Connected)]
        );
        assert_eq!(r.count(&["reverse", "tcp:8767", "tcp:9000"]), 1);
        rec.tick().await.unwrap();
        assert_eq!(r.count(&["reverse", "tcp:8767", "tcp:9000"]), 1);
    }

    #[tokio::test]
    async fn reapplies_after_disappear_and_return() {
        let w = Arc::new(Mutex::new(World {
            devices: "A device\n".into(),
            ..Default::default()
        }));
        let r = runner(w.clone());
        let mut rec = Reconciler::new(r.clone(), ReverseConfig::new(8767, 8767));
        rec.tick().await.unwrap();
        // unplugged: device gone, reverse table wiped
        {
            let mut g = w.lock().unwrap();
            g.devices.clear();
            g.reverses.clear();
        }
        assert!(rec.tick().await.unwrap().is_empty());
        w.lock().unwrap().devices = "A device\n".into();
        rec.tick().await.unwrap();
        assert_eq!(r.count(&["reverse", "tcp:8767", "tcp:8767"]), 2);
        assert_eq!(w.lock().unwrap().reverses.len(), 1);
    }

    #[tokio::test]
    async fn reapplies_even_if_table_survived_a_reconnect() {
        let w = Arc::new(Mutex::new(World {
            devices: "A device\n".into(),
            ..Default::default()
        }));
        let r = runner(w.clone());
        let mut rec = Reconciler::new(r.clone(), ReverseConfig::new(1, 2));
        rec.tick().await.unwrap();
        w.lock().unwrap().devices.clear();
        rec.tick().await.unwrap();
        w.lock().unwrap().devices = "A device\n".into();
        rec.tick().await.unwrap();
        assert_eq!(r.count(&["reverse", "tcp:1", "tcp:2"]), 2);
    }

    #[tokio::test]
    async fn reapplies_when_mapping_removed_while_connected() {
        let w = Arc::new(Mutex::new(World {
            devices: "A device\n".into(),
            ..Default::default()
        }));
        let r = runner(w.clone());
        let mut rec = Reconciler::new(r.clone(), ReverseConfig::new(1, 2));
        rec.tick().await.unwrap();
        w.lock().unwrap().reverses.clear();
        rec.tick().await.unwrap();
        assert_eq!(r.count(&["reverse", "tcp:1", "tcp:2"]), 2);
    }

    #[tokio::test]
    async fn unauthorized_offline_and_other_get_no_reverse() {
        let w = Arc::new(Mutex::new(World {
            devices: "U unauthorized\nO offline\nR recovery\nG device model:Foo_Bar\n".into(),
            ..Default::default()
        }));
        let r = runner(w);
        let mut rec = Reconciler::new(r.clone(), ReverseConfig::new(1, 2));
        let s = rec.tick().await.unwrap();
        assert_eq!(s[0].status, LinkStatus::Unauthorized);
        assert_eq!(s[1].status, LinkStatus::Offline);
        assert!(matches!(s[2].status, LinkStatus::Error(_)));
        assert_eq!(s[3].status, LinkStatus::Connected);
        assert_eq!(s[3].model.as_deref(), Some("Foo Bar"));
        assert_eq!(r.count(&["-s", "U"]), 0);
        assert_eq!(r.count(&["-s", "G", "reverse", "tcp:1", "tcp:2"]), 1);
    }

    #[tokio::test]
    async fn reverse_failure_is_reported_and_retried() {
        let w = Arc::new(Mutex::new(World {
            devices: "A device\n".into(),
            fail_reverse: Some("error: closed".into()),
            ..Default::default()
        }));
        let r = runner(w.clone());
        let mut rec = Reconciler::new(r.clone(), ReverseConfig::new(1, 2));
        assert_eq!(
            rec.tick().await.unwrap(),
            vec![status("A", LinkStatus::Error("error: closed".into()))]
        );
        w.lock().unwrap().fail_reverse = None;
        assert_eq!(
            rec.tick().await.unwrap(),
            vec![status("A", LinkStatus::Connected)]
        );
    }

    #[tokio::test]
    async fn devices_failure_is_error() {
        let r = Arc::new(FakeRunner::new(|_| Ok(Output::fail("boom"))));
        let mut rec = Reconciler::new(r, ReverseConfig::new(1, 2));
        assert!(rec.tick().await.is_err());
    }

    #[tokio::test]
    async fn background_task_publishes_and_stops() {
        let w = Arc::new(Mutex::new(World {
            devices: "A device\n".into(),
            ..Default::default()
        }));
        let r = runner(w);
        let mut cfg = ReverseConfig::new(1, 2);
        cfg.interval = Duration::from_millis(10);
        let mgr = AdbReverse::spawn(r, cfg);
        let mut rx = mgr.subscribe();
        tokio::time::timeout(Duration::from_secs(2), rx.wait_for(|v| !v.is_empty()))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(mgr.snapshot()[0].status, LinkStatus::Connected);
        tokio::time::timeout(Duration::from_secs(2), mgr.stop())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn helpers() {
        let r = FakeRunner::new(|a| {
            let a: Vec<&str> = a.iter().map(String::as_str).collect();
            Ok(match a.as_slice() {
                ["-s", "A", "install", "-r", _] => {
                    Output::ok("Performing Streamed Install\nSuccess\n")
                }
                ["-s", "B", "install", "-r", _] => Output::ok("Failure [INSTALL_FAILED]"),
                ["-s", "A", "shell", "am", "start", "-n", "p/.Main"] => {
                    Output::ok("Starting: Intent")
                }
                ["-s", "A", "shell", "am", "start", "-n", _] => {
                    Output::ok("Error: Activity class does not exist.")
                }
                ["-s", "A", "shell", "input", "keyevent", "KEYCODE_WAKEUP"] => Output::ok(""),
                _ => Output::fail("no"),
            })
        });
        let apk = std::path::Path::new("x.apk");
        assert!(install_apk(&r, "A", apk).await.is_ok());
        assert!(install_apk(&r, "B", apk).await.is_err());
        assert!(launch_app(&r, "A", "p", ".Main").await.is_ok());
        assert!(launch_app(&r, "A", "p", ".Nope").await.is_err());
        assert!(wake_screen(&r, "A").await.is_ok());
        assert!(wake_screen(&r, "Z").await.is_err());
    }

    #[tokio::test]
    #[ignore = "needs a real adb on this machine"]
    async fn real_adb_lists_devices() {
        let Some(adb) = crate::adb::find_adb(None) else {
            eprintln!("adb not found, skipping");
            return;
        };
        let r = crate::adb::RealRunner::new(adb);
        let out = r.run(&["devices", "-l"]).await.unwrap();
        assert!(out.success(), "{}", out.message());
        let _ = parse_devices(&out.stdout);
    }
}
