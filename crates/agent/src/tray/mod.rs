//! Notification-area (tray) icon: status, open the editor, show a pairing code, autostart toggle, quit.
//!
//! Windows only (plain Win32 through the `windows` crate that is already a dependency, no GUI
//! toolkit). On other systems [`spawn`] returns `None` and the agent runs as a console program, as
//! it does with `--no-tray`. The menu itself is described by [`menu`], a pure function with tests.

use std::path::PathBuf;
use std::sync::atomic::AtomicUsize;
use std::sync::Arc;

pub mod autostart;
#[cfg(windows)]
mod win;

pub const ID_STATUS: u32 = 1;
pub const ID_EDITOR: u32 = 2;
pub const ID_PAIR: u32 = 3;
pub const ID_AUTOSTART: u32 = 4;
pub const ID_QUIT: u32 = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub id: u32,
    pub label: String,
    pub enabled: bool,
    pub checked: bool,
}

/// The menu for `phones` connected panels and the current autostart state.
pub fn menu(phones: usize, autostart_on: bool, os_name: &str) -> Vec<Item> {
    let status = match phones {
        0 => "RustBox: no phone connected".to_string(),
        1 => "RustBox: 1 phone connected".to_string(),
        n => format!("RustBox: {n} phones connected"),
    };
    let item = |id, label: &str, enabled, checked| Item {
        id,
        label: label.to_string(),
        enabled,
        checked,
    };
    vec![
        Item {
            id: ID_STATUS,
            label: status,
            enabled: false,
            checked: false,
        },
        item(ID_EDITOR, "Open editor", true, false),
        item(ID_PAIR, "Show pairing code", true, false),
        item(
            ID_AUTOSTART,
            &format!("Start with {os_name}"),
            true,
            autostart_on,
        ),
        item(ID_QUIT, "Quit RustBox", true, false),
    ]
}

/// What the tray needs from the running agent.
pub struct TrayConfig {
    pub local_port: u16,
    pub data_dir: Option<PathBuf>,
    /// Connected phone panels (updated by the agent, read when the menu opens).
    pub phones: Arc<AtomicUsize>,
    /// Called once when "Quit" is chosen.
    pub on_quit: Box<dyn Fn() + Send + Sync>,
}

/// Hides the console window (autostart with `--background`); a no-op elsewhere.
pub fn hide_console() {
    #[cfg(windows)]
    win::hide_console();
}

/// Starts the tray on its own thread. `None` when this system has no tray support here.
pub fn spawn(cfg: TrayConfig) -> Option<std::thread::JoinHandle<()>> {
    #[cfg(windows)]
    {
        std::thread::Builder::new()
            .name("tray".into())
            .spawn(move || {
                if let Err(e) = win::run(cfg) {
                    eprintln!("tray    : not available ({e})");
                }
            })
            .ok()
    }
    #[cfg(not(windows))]
    {
        let _ = cfg;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_shape() {
        let m = menu(0, false, "Windows");
        assert_eq!(
            m.iter().map(|i| i.id).collect::<Vec<_>>(),
            [ID_STATUS, ID_EDITOR, ID_PAIR, ID_AUTOSTART, ID_QUIT]
        );
        assert!(!m[0].enabled && m[1].enabled);
        assert_eq!(m[0].label, "RustBox: no phone connected");
        assert_eq!(
            menu(1, true, "Windows")[0].label,
            "RustBox: 1 phone connected"
        );
        assert_eq!(
            menu(3, true, "Windows")[0].label,
            "RustBox: 3 phones connected"
        );
        let a = &menu(2, true, "Windows")[3];
        assert!(a.checked);
        assert_eq!(a.label, "Start with Windows");
    }
}
