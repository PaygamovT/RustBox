//! Win32 side of the tray icon: a hidden message-only window, `Shell_NotifyIconW`, a popup menu.

use std::sync::atomic::Ordering;
use std::sync::OnceLock;

use anyhow::{anyhow, Result};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::{autostart, menu, TrayConfig, ID_AUTOSTART, ID_EDITOR, ID_PAIR, ID_QUIT};

const WM_TRAY: u32 = WM_APP + 1;
static CFG: OnceLock<TrayConfig> = OnceLock::new();
static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The app icon at 16x16, drawn in memory (no resource file needed): four panel tiles, the first
/// one a ring gauge (same motif as `assets/icon.svg`).
fn make_icon() -> Result<HICON> {
    let mut px = [0u32; 16 * 16];
    let mut mask = [0xffu8; 16 * 2]; // 1 = transparent (AND mask)
    for y in 0..16usize {
        for x in 0..16usize {
            // two 7 px tiles per axis with a 2 px gap
            let (tx, ty) = (x % 9, y % 9);
            let corner = (tx == 0 || tx == 6) && (ty == 0 || ty == 6);
            if tx > 6 || ty > 6 || corner {
                continue;
            }
            let argb = match (x > 8, y > 8) {
                (false, false) => {
                    let hole = (2..=4).contains(&tx) && ty >= 2;
                    if hole {
                        continue; // open at the bottom like the gauge
                    }
                    0xff2d_d4bf
                }
                (true, false) => 0xff84_cc16,
                (false, true) => 0xffa7_8bfa,
                (true, true) => 0xfff5_9e0b,
            };
            px[y * 16 + x] = argb;
            mask[y * 2 + x / 8] &= !(0x80 >> (x % 8));
        }
    }
    // SAFETY: the bitmaps are created from live local buffers (GDI copies them) and released below.
    unsafe {
        let color = CreateBitmap(16, 16, 1, 32, Some(px.as_ptr().cast()));
        let and = CreateBitmap(16, 16, 1, 1, Some(mask.as_ptr().cast()));
        let info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: and,
            hbmColor: color,
        };
        let icon = CreateIconIndirect(&info);
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(and.into());
        icon.map_err(|e| anyhow!("icon: {e}"))
    }
}

fn nid(hwnd: HWND, icon: HICON, tip: &str) -> NOTIFYICONDATAW {
    let mut d = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        hIcon: icon,
        ..Default::default()
    };
    for (i, c) in tip.encode_utf16().take(d.szTip.len() - 1).enumerate() {
        d.szTip[i] = c;
    }
    d
}

fn open_url(url: &str) {
    let u = wide(url);
    // SAFETY: NUL-terminated wide strings that outlive the call.
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(u.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

fn message(title: &str, text: &str) {
    let (t, x) = (wide(title), wide(text));
    // SAFETY: NUL-terminated wide strings that outlive the call.
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(x.as_ptr()),
            PCWSTR(t.as_ptr()),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

/// Asks the local agent for a pairing code (the same call the editor makes) and shows it.
fn show_pairing(port: u16) {
    let url = format!("http://127.0.0.1:{port}/api/pair/start");
    let r = ureq::post(&url)
        .send_empty()
        .ok()
        .and_then(|mut r| r.body_mut().read_json::<serde_json::Value>().ok());
    let text = match r {
        Some(v) if v["enabled"].as_bool() == Some(true) => format!(
            "Code: {}\nCheck: {}\n\nEnter it on the phone (Wi-Fi pairing). It expires in a few minutes.\nAddresses: {}",
            v["code"].as_str().unwrap_or("?"),
            v["check"].as_str().unwrap_or("?"),
            v["hosts"].as_array().map(|h| h.iter().filter_map(|x| x.as_str()).map(|h| format!("{h}:{}", v["port"])).collect::<Vec<_>>().join(", ")).unwrap_or_default()
        ),
        Some(_) => "Wi-Fi pairing is off. Turn Wi-Fi on in the editor first (or start the agent with --lan).".to_string(),
        None => "The agent did not answer.".to_string(),
    };
    message("RustBox pairing", &text);
}

fn show_menu(hwnd: HWND, cfg: &TrayConfig) {
    let on = autostart::is_enabled(crate::hostos::Os::Windows, &autostart::home());
    let items = menu(cfg.phones.load(Ordering::Relaxed), on, "Windows");
    // SAFETY: standard popup-menu sequence on the tray window; the menu is destroyed afterwards.
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        for i in &items {
            let mut f = MF_STRING;
            if !i.enabled {
                f |= MF_GRAYED;
            }
            if i.checked {
                f |= MF_CHECKED;
            }
            let l = wide(&i.label);
            let _ = AppendMenuW(m, f, i.id as usize, PCWSTR(l.as_ptr()));
        }
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(
            m,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            p.x,
            p.y,
            Some(0),
            hwnd,
            None,
        );
        let _ = DestroyMenu(m);
        let id = cmd.0 as u32;
        match id {
            ID_EDITOR => open_url(&format!("http://127.0.0.1:{}/", cfg.local_port)),
            ID_PAIR => show_pairing(cfg.local_port),
            ID_AUTOSTART => {
                if let Err(e) = autostart::set(!on, cfg.data_dir.as_deref(), false) {
                    message("RustBox", &format!("Could not change autostart: {e}"));
                }
            }
            ID_QUIT => {
                (cfg.on_quit)();
                let _ = DestroyWindow(hwnd);
            }
            _ => {}
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TRAY => {
            if let Some(cfg) = CFG.get() {
                match lp.0 as u32 {
                    WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(hwnd, cfg),
                    WM_LBUTTONDBLCLK => open_url(&format!("http://127.0.0.1:{}/", cfg.local_port)),
                    _ => {}
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            let icon = HICON::default();
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid(hwnd, icon, ""));
            PostQuitMessage(0);
            LRESULT(0)
        }
        m if Some(&m) == TASKBAR_CREATED.get() => {
            // Explorer restarted: put the icon back
            if let Ok(icon) = make_icon() {
                let _ = Shell_NotifyIconW(NIM_ADD, &nid(hwnd, icon, "RustBox"));
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

pub fn hide_console() {
    // SAFETY: both calls only read/modify the window of this process's own console.
    unsafe {
        let h = windows::Win32::System::Console::GetConsoleWindow();
        if !h.0.is_null() {
            let _ = ShowWindow(h, SW_HIDE);
        }
    }
}

pub fn run(cfg: TrayConfig) -> Result<()> {
    let _ = CFG.set(cfg);
    // SAFETY: plain Win32 window/message-loop code on this thread; all pointers are to live locals.
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let class = w!("RustBoxTrayWindow");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: hinst.into(),
            lpszClassName: class,
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(anyhow!("cannot register the tray window class"));
        }
        let _ = TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            w!("RustBox"),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(hinst.into()),
            None,
        )?;
        let icon = make_icon()?;
        if !Shell_NotifyIconW(NIM_ADD, &nid(hwnd, icon, "RustBox")).as_bool() {
            return Err(anyhow!("the shell refused the tray icon"));
        }
        println!("tray    : icon added");
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        let _ = DestroyIcon(icon);
    }
    Ok(())
}
