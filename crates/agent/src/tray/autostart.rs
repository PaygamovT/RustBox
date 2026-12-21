//! Start-with-the-user-session registration.
//!
//! Nothing is registered unless the person asks: the tray menu entry "Start with Windows", or
//! `rustbox-agent --autostart on`. The plan (what would be written) is a pure function so it can be
//! unit-tested and shown with `--dry-run` on any system:
//!
//! * Windows: value `RustBox` in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` (no admin rights);
//! * Linux: `~/.config/autostart/rustbox-agent.desktop` (XDG autostart);
//! * macOS: `~/Library/LaunchAgents/io.rustbox.agent.plist` (RunAtLoad; picked up at the next login).

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};

use crate::hostos::Os;

pub const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
pub const RUN_VALUE: &str = "RustBox";
pub const PLIST_LABEL: &str = "io.rustbox.agent";

/// One step of enabling or disabling autostart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    /// `reg add`, the command line is the value data.
    RegAdd {
        command_line: String,
    },
    RegDelete,
    WriteFile {
        path: PathBuf,
        content: String,
    },
    RemoveFile {
        path: PathBuf,
    },
}

impl Op {
    pub fn describe(&self) -> String {
        match self {
            Op::RegAdd { command_line } => format!("set {RUN_KEY}\\{RUN_VALUE} = {command_line}"),
            Op::RegDelete => format!("delete {RUN_KEY}\\{RUN_VALUE}"),
            Op::WriteFile { path, content } => {
                format!("write {} ({} bytes)", path.display(), content.len())
            }
            Op::RemoveFile { path } => format!("remove {}", path.display()),
        }
    }
}

/// Arguments the autostarted agent gets: `--background` (no console window; the tray is the UI)
/// and `--data-dir` when it is not the default one.
pub fn launch_args(data_dir: Option<&Path>) -> Vec<String> {
    let mut v = vec!["--background".to_string()];
    if let Some(d) = data_dir {
        v.push("--data-dir".into());
        v.push(d.display().to_string());
    }
    v
}

fn win_quote(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\\\""))
}

/// XDG `Exec=` quoting: double quotes, with `"`, `` ` ``, `$` and `\` escaped.
fn desktop_quote(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            o.push('\\');
        }
        o.push(c);
    }
    o.push('"');
    o
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub fn desktop_entry(exe: &Path, args: &[String]) -> String {
    let mut exec = desktop_quote(&exe.display().to_string());
    for a in args {
        exec.push(' ');
        exec.push_str(&desktop_quote(a));
    }
    format!("[Desktop Entry]\nType=Application\nName=RustBox agent\nComment=PC side of the RustBox phone panel\nExec={exec}\nTerminal=false\nX-GNOME-Autostart-enabled=true\n")
}

pub fn launch_agent_plist(exe: &Path, args: &[String]) -> String {
    let mut items = format!(
        "    <string>{}</string>\n",
        xml_escape(&exe.display().to_string())
    );
    for a in args {
        items.push_str(&format!("    <string>{}</string>\n", xml_escape(a)));
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>Label</key>\n  <string>{PLIST_LABEL}</string>\n  <key>ProgramArguments</key>\n  <array>\n{items}  </array>\n  <key>RunAtLoad</key>\n  <true/>\n  <key>KeepAlive</key>\n  <false/>\n</dict>\n</plist>\n"
    )
}

pub fn entry_path(os: Os, home: &Path) -> Option<PathBuf> {
    match os {
        Os::Linux => Some(home.join(".config/autostart/rustbox-agent.desktop")),
        Os::Mac => Some(home.join(format!("Library/LaunchAgents/{PLIST_LABEL}.plist"))),
        _ => None,
    }
}

/// What enabling (`on`) or disabling autostart does.
pub fn plan(os: Os, on: bool, exe: &Path, args: &[String], home: &Path) -> Result<Vec<Op>> {
    Ok(match (os, on) {
        (Os::Windows, true) => {
            let mut c = win_quote(&exe.display().to_string());
            for a in args {
                c.push(' ');
                c.push_str(&win_quote(a));
            }
            vec![Op::RegAdd { command_line: c }]
        }
        (Os::Windows, false) => vec![Op::RegDelete],
        (Os::Linux, true) => vec![Op::WriteFile {
            path: entry_path(os, home).unwrap_or_default(),
            content: desktop_entry(exe, args),
        }],
        (Os::Mac, true) => vec![Op::WriteFile {
            path: entry_path(os, home).unwrap_or_default(),
            content: launch_agent_plist(exe, args),
        }],
        (Os::Linux | Os::Mac, false) => vec![Op::RemoveFile {
            path: entry_path(os, home).unwrap_or_default(),
        }],
        _ => bail!("autostart is not supported on this system"),
    })
}

fn reg(args: &[&str]) -> Result<std::process::Output> {
    let mut c = Command::new("reg.exe");
    c.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c.output().context("cannot start reg.exe")
}

/// Runs the plan, or only returns its description with `dry_run`.
pub fn apply(ops: &[Op], dry_run: bool) -> Result<Vec<String>> {
    let mut said = Vec::new();
    for op in ops {
        said.push(op.describe());
        if dry_run {
            continue;
        }
        match op {
            Op::RegAdd { command_line } => {
                let o = reg(&[
                    "add",
                    RUN_KEY,
                    "/v",
                    RUN_VALUE,
                    "/t",
                    "REG_SZ",
                    "/d",
                    command_line,
                    "/f",
                ])?;
                if !o.status.success() {
                    bail!(
                        "reg add failed: {}",
                        String::from_utf8_lossy(&o.stderr).trim()
                    );
                }
            }
            Op::RegDelete => {
                let o = reg(&["delete", RUN_KEY, "/v", RUN_VALUE, "/f"])?;
                // deleting what is not there is fine
                if !o.status.success() && is_enabled_windows()? {
                    bail!(
                        "reg delete failed: {}",
                        String::from_utf8_lossy(&o.stderr).trim()
                    );
                }
            }
            Op::WriteFile { path, content } => {
                if let Some(d) = path.parent() {
                    std::fs::create_dir_all(d)?;
                }
                std::fs::write(path, content)?;
            }
            Op::RemoveFile { path } => match std::fs::remove_file(path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            },
        }
    }
    Ok(said)
}

fn is_enabled_windows() -> Result<bool> {
    Ok(reg(&["query", RUN_KEY, "/v", RUN_VALUE])?.status.success())
}

pub fn is_enabled(os: Os, home: &Path) -> bool {
    match os {
        Os::Windows => is_enabled_windows().unwrap_or(false),
        _ => entry_path(os, home).is_some_and(|p| p.is_file()),
    }
}

/// The current user's home directory (autostart files live there).
pub fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

/// Enable or disable for the running system with this executable.
pub fn set(on: bool, data_dir: Option<&Path>, dry_run: bool) -> Result<Vec<String>> {
    let exe = std::env::current_exe().context("cannot find this program")?;
    let ops = plan(Os::current(), on, &exe, &launch_args(data_dir), &home())?;
    apply(&ops, dry_run)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exe() -> PathBuf {
        PathBuf::from(r"C:\Program Files\RustBox\rustbox-agent.exe")
    }

    #[test]
    fn windows_plan_quotes_the_command_line() {
        let args = launch_args(Some(Path::new(r"D:\My Data")));
        let p = plan(Os::Windows, true, &exe(), &args, Path::new("C:\\")).unwrap();
        assert_eq!(p, [Op::RegAdd { command_line: r#""C:\Program Files\RustBox\rustbox-agent.exe" "--background" "--data-dir" "D:\My Data""#.into() }]);
        assert_eq!(
            plan(Os::Windows, false, &exe(), &[], Path::new("C:\\")).unwrap(),
            [Op::RegDelete]
        );
        assert!(p[0]
            .describe()
            .contains(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run"));
    }

    #[test]
    fn linux_desktop_entry() {
        let home = Path::new("/home/me");
        let args = launch_args(Some(Path::new("/srv/my data")));
        let p = plan(
            Os::Linux,
            true,
            Path::new("/opt/rustbox/rustbox-agent"),
            &args,
            home,
        )
        .unwrap();
        let Op::WriteFile { path, content } = &p[0] else {
            panic!()
        };
        assert_eq!(path, &home.join(".config/autostart/rustbox-agent.desktop"));
        assert!(content.contains("Exec=\"/opt/rustbox/rustbox-agent\" \"--background\" \"--data-dir\" \"/srv/my data\"\n"));
        assert!(content.starts_with("[Desktop Entry]\nType=Application"));
        assert!(matches!(
            &plan(Os::Linux, false, Path::new("x"), &[], home).unwrap()[0],
            Op::RemoveFile { .. }
        ));
        assert_eq!(desktop_quote("a$b\"c"), r#""a\$b\"c""#);
    }

    #[test]
    fn mac_plist() {
        let p = plan(
            Os::Mac,
            true,
            Path::new("/Applications/RustBox & Co/agent"),
            &[],
            Path::new("/Users/me"),
        )
        .unwrap();
        let Op::WriteFile { path, content } = &p[0] else {
            panic!()
        };
        assert!(path.ends_with("Library/LaunchAgents/io.rustbox.agent.plist"));
        assert!(content.contains("<string>/Applications/RustBox &amp; Co/agent</string>"));
        assert!(content.contains("<key>RunAtLoad</key>\n  <true/>"));
    }

    #[test]
    fn unsupported_system_is_an_error() {
        assert!(plan(Os::Other, true, &exe(), &[], Path::new("/")).is_err());
    }

    #[test]
    fn dry_run_touches_nothing_and_file_ops_work_in_a_temp_home() {
        let t = tempfile::tempdir().unwrap();
        let ops = plan(Os::Linux, true, Path::new("/x/agent"), &[], t.path()).unwrap();
        let said = apply(&ops, true).unwrap();
        assert_eq!(said.len(), 1);
        assert!(!is_enabled(Os::Linux, t.path()));
        apply(&ops, false).unwrap();
        assert!(is_enabled(Os::Linux, t.path()));
        apply(
            &plan(Os::Linux, false, Path::new("/x/agent"), &[], t.path()).unwrap(),
            false,
        )
        .unwrap();
        assert!(!is_enabled(Os::Linux, t.path()));
        // removing twice is fine
        apply(
            &plan(Os::Linux, false, Path::new("/x/agent"), &[], t.path()).unwrap(),
            false,
        )
        .unwrap();
    }
}
