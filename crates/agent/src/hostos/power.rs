//! Sleep, hibernate, restart and shut down commands per operating system.

use super::{Cmd, Os};

/// The command for `op` (`sleep`, `hibernate`, `restart`, `shutdown`, `abort`), or `None` when the
/// system has no such command. Windows keeps its 10 s grace period (so `abort` can cancel it).
pub fn command(os: Os, op: &str) -> Option<Cmd> {
    match (os, op) {
        (Os::Windows, "sleep") => Some(Cmd::new(
            "rundll32.exe",
            &["powrprof.dll,SetSuspendState", "0,1,0"],
        )),
        (Os::Windows, "hibernate") => Some(Cmd::new("shutdown.exe", &["/h"])),
        (Os::Windows, "restart") => Some(Cmd::new("shutdown.exe", &["/r", "/t", "10"])),
        (Os::Windows, "shutdown") => Some(Cmd::new("shutdown.exe", &["/s", "/t", "10"])),
        (Os::Windows, "abort") => Some(Cmd::new("shutdown.exe", &["/a"])),
        (Os::Linux, "sleep") => Some(Cmd::new("systemctl", &["suspend"])),
        (Os::Linux, "hibernate") => Some(Cmd::new("systemctl", &["hibernate"])),
        (Os::Linux, "restart") => Some(Cmd::new("systemctl", &["reboot"])),
        (Os::Linux, "shutdown") => Some(Cmd::new("systemctl", &["poweroff"])),
        (Os::Mac, "sleep") => Some(Cmd::new("pmset", &["sleepnow"])),
        (Os::Mac, "restart") => Some(Cmd::new(
            "osascript",
            &["-e", "tell application \"System Events\" to restart"],
        )),
        (Os::Mac, "shutdown") => Some(Cmd::new(
            "osascript",
            &["-e", "tell application \"System Events\" to shut down"],
        )),
        _ => None,
    }
}

/// Whether the power buttons can work at all here.
pub fn supported(os: Os) -> bool {
    command(os, "shutdown").is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn per_system() {
        assert_eq!(
            command(Os::Windows, "shutdown").unwrap(),
            Cmd::new("shutdown.exe", &["/s", "/t", "10"])
        );
        assert_eq!(
            command(Os::Linux, "sleep").unwrap(),
            Cmd::new("systemctl", &["suspend"])
        );
        assert_eq!(command(Os::Mac, "sleep").unwrap().program, "pmset");
        assert!(
            command(Os::Linux, "abort").is_none(),
            "systemctl acts at once, nothing to cancel"
        );
        assert!(command(Os::Mac, "hibernate").is_none());
        assert!(command(Os::Linux, "rm").is_none());
        assert!(supported(Os::Linux) && !supported(Os::Other));
    }
}
