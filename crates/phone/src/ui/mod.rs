//! macroquad shell shared by the Android activity and the desktop preview.

mod pairscreen;
mod shapes;
mod text;
mod widgets;

use std::path::PathBuf;
use std::sync::Arc;

use macroquad::prelude::*;
use macroquad::window::Conf;
use rustbox_protocol::{Config, PairData, Theme, DEFAULT_PHONE_PORT};

use crate::core::demo::{demo_config, demo_state};
use crate::core::layout::{dot_hit, layout_page, page_dots, Insets, Orientation, Rect};
use crate::core::manager::{self, ConnState, Handle, ManagerConfig, PairProgress, Snapshot};
use crate::core::model::{build_model, ClockTime, Histories, Palette};
use crate::core::paging::{Gesture, GestureConfig, GestureEvent, Pager};
use crate::core::pairform::PairForm;
use crate::core::storage::{FileStorage, MemStorage, Storage};
use shapes::{color, rounded_rect};
use text::{Fonts, Weight};
use widgets::{draw_widget, Ctx};

/// Android package name (must match `android/AndroidManifest.xml`).
pub const ANDROID_PACKAGE: &str = "com.rustbox.phone";

/// Everything the shell needs to start.
#[derive(Debug, Clone, Default)]
pub struct AppOptions {
    /// Dev mode: talk plain HTTP to this agent instead of the USB endpoint.
    pub agent: Option<(String, u16)>,
    /// Dev mode: use this key (nothing is stored).
    pub key: Option<String>,
    pub data_dir: Option<PathBuf>,
    /// Synthetic data, no agent needed.
    pub demo: bool,
    /// Save a PNG after this many seconds and exit.
    pub screenshot: Option<(PathBuf, f64)>,
    /// Initial window size (desktop only).
    pub window_size: Option<(i32, i32)>,
    pub android: bool,
}

pub fn window_conf(opts: &AppOptions) -> Conf {
    let (w, h) = opts.window_size.unwrap_or((780, 360));
    Conf {
        window_title: "RustBox".into(),
        window_width: w,
        window_height: h,
        high_dpi: true,
        fullscreen: opts.android,
        sample_count: if opts.android { 1 } else { 4 },
        ..Default::default()
    }
}

/// Safe-area margins (cutout / gesture bar), tuned for fullscreen Android.
fn insets_for(android: bool, orientation: Orientation) -> Insets {
    match (android, orientation) {
        (false, _) => Insets::default(),
        (true, Orientation::Landscape) => Insets {
            left: 28.0,
            right: 28.0,
            top: 4.0,
            bottom: 4.0,
        },
        (true, Orientation::Portrait) => Insets {
            left: 4.0,
            right: 4.0,
            top: 28.0,
            bottom: 14.0,
        },
    }
}

fn default_data_dir(android: bool) -> PathBuf {
    if android {
        return PathBuf::from(format!("/data/data/{ANDROID_PACKAGE}/files"));
    }
    std::env::var_os("APPDATA")
        .map(|d| PathBuf::from(d).join("RustBoxPhone"))
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config").join("rustbox-phone"))
        })
        .unwrap_or_else(std::env::temp_dir)
}

fn start_manager(opts: &AppOptions) -> Handle {
    let mut cfg = ManagerConfig {
        device_name: if opts.android {
            "Android phone".into()
        } else {
            "RustBox desktop preview".into()
        },
        plain_port: DEFAULT_PHONE_PORT,
        ..ManagerConfig::default()
    };
    let storage: Arc<dyn Storage> = match &opts.key {
        Some(key) => {
            if let Some((host, port)) = &opts.agent {
                cfg.plain_host = host.clone();
                cfg.plain_port = *port;
            }
            Arc::new(MemStorage::new(Some(PairData {
                pc: "dev agent".into(),
                key: key.clone(),
                ..PairData::default()
            })))
        }
        None => {
            if let Some((host, port)) = &opts.agent {
                cfg.plain_host = host.clone();
                cfg.plain_port = *port;
            }
            let dir = opts
                .data_dir
                .clone()
                .unwrap_or_else(|| default_data_dir(opts.android));
            Arc::new(FileStorage::new(dir))
        }
    };
    manager::start_thread(storage, cfg)
}

/// Demo clock origin (keeps `ev` positive and lets history be prefilled).
const DEMO_T0: f64 = 100_000.0;

struct App {
    opts: AppOptions,
    fonts: Fonts,
    handle: Option<Handle>,
    snap: Snapshot,
    seen_rev: u64,
    config: Config,
    hist: Histories,
    pager: Pager,
    page_pos: f32,
    gesture: Gesture,
    gcfg: GestureConfig,
    form: PairForm,
    force_pair: bool,
    seen_page_seq: u64,
    banner: Option<(String, f64)>,
    last_demo_ev: u64,
}

impl App {
    fn new(opts: AppOptions) -> Self {
        let handle = (!opts.demo).then(|| start_manager(&opts));
        let config = if opts.demo {
            demo_config()
        } else {
            Config::default()
        };
        let pager = Pager::new(config.pages.len());
        let mut hist = Histories::default();
        if opts.demo {
            for i in (1..60).rev() {
                hist.push_state(&demo_state(DEMO_T0 - i as f64));
            }
        }
        App {
            fonts: Fonts::load(),
            snap: handle
                .as_ref()
                .map(Handle::snapshot)
                .unwrap_or_else(|| Snapshot {
                    rev: 0,
                    conn: ConnState::Usb,
                    streaming: true,
                    paired: true,
                    pc: "DEMO-PC".into(),
                    info: None,
                    state: None,
                    config: None,
                    page_request: None,
                    pair: PairProgress::Idle,
                    last_error: String::new(),
                }),
            handle,
            seen_rev: u64::MAX,
            config,
            hist,
            pager,
            page_pos: 0.0,
            gesture: Gesture::default(),
            gcfg: GestureConfig::default(),
            form: PairForm::default(),
            force_pair: false,
            seen_page_seq: 0,
            banner: None,
            last_demo_ev: u64::MAX,
            opts,
        }
    }

    /// Pull fresh data from the connection manager (or the demo generator).
    fn sync(&mut self) {
        if self.opts.demo {
            let st = demo_state(DEMO_T0 + get_time());
            if st.ev != self.last_demo_ev {
                self.last_demo_ev = st.ev;
                self.hist.push_state(&st);
            }
            self.snap.state = Some(st);
            return;
        }
        let Some(h) = &self.handle else { return };
        if h.rev() == self.seen_rev {
            return;
        }
        let snap = h.snapshot();
        self.seen_rev = snap.rev;
        if let Some(st) = &snap.state {
            self.hist.push_state(st);
        }
        if let Some(cfg) = &snap.config {
            if *cfg != self.config {
                self.config = cfg.clone();
                self.pager.set_count(self.config.pages.len());
            }
        }
        if let Some(req) = &snap.page_request {
            if req.seq != self.seen_page_seq {
                self.seen_page_seq = req.seq;
                self.pager.goto_id(&self.config.pages, &req.page);
            }
        }
        if let (PairProgress::Done { pc, check }, PairProgress::Working) =
            (&snap.pair, &self.snap.pair)
        {
            self.banner = Some((
                format!("Paired with {pc} - check {check}"),
                get_time() + 10.0,
            ));
            self.force_pair = false;
        }
        if matches!(snap.pair, PairProgress::Done { .. }) && self.snap.pair == PairProgress::Idle {
            self.force_pair = false;
        }
        self.snap = snap;
    }

    fn show_pair_screen(&self) -> bool {
        !self.opts.demo && (!self.snap.paired || self.force_pair)
    }

    fn frame(&mut self) {
        self.sync();
        let (w, h) = (screen_width(), screen_height());
        let theme = &self.config.theme;
        let pal = Palette::from_theme(theme);
        clear_background(color(pal.bg));
        if self.show_pair_screen() {
            pairscreen::frame(self, w, h, pal);
        } else {
            self.panel_frame(w, h, pal, theme.clone());
        }
    }

    fn panel_frame(&mut self, w: f32, h: f32, pal: Palette, theme: Theme) {
        let orientation = Orientation::from_size(w, h);
        let insets = insets_for(self.opts.android, orientation);
        let dots_h = 24.0;
        let gap = theme.gap as f32;
        let page_count = self.config.pages.len();
        self.pager.set_count(page_count);

        // --- input
        let now_ms = (get_time() * 1000.0) as f32;
        let (mx, my) = mouse_position();
        if is_mouse_button_pressed(MouseButton::Left) {
            self.gesture.on_down(mx, my, now_ms);
        } else if is_mouse_button_down(MouseButton::Left) {
            self.gesture.on_move(mx, my);
        }
        let strip = layout_page(
            &self.config.pages.first().cloned().unwrap_or_default(),
            self.config.grid,
            gap,
            (w, h),
            insets,
            dots_h,
        )
        .dots;
        if is_mouse_button_released(MouseButton::Left) {
            match self.gesture.on_up(mx, my, now_ms, w, &self.gcfg) {
                Some(GestureEvent::Swipe(s)) => {
                    self.pager.apply_swipe(s);
                }
                Some(GestureEvent::Tap { x, y }) => self.on_tap(x, y, strip),
                _ => {}
            }
        }
        if is_key_pressed(KeyCode::Right) || is_key_pressed(KeyCode::PageDown) {
            self.pager.step(1);
        }
        if is_key_pressed(KeyCode::Left) || is_key_pressed(KeyCode::PageUp) {
            self.pager.step(-1);
        }

        // --- animate page position toward target (with live drag)
        let drag = self.gesture.drag_offset(&self.gcfg);
        let target = self.pager.current() as f32 - drag / w.max(1.0);
        let k = (get_frame_time() * 14.0).min(1.0);
        self.page_pos += (target - self.page_pos) * k;
        if (target - self.page_pos).abs() < 0.001 {
            self.page_pos = target;
        }

        // --- pages
        let fonts = &self.fonts;
        let ctx = Ctx {
            fonts,
            pal,
            radius: theme.radius as f32,
        };
        let clock = ClockTime::now();
        for (i, page) in self.config.pages.iter().enumerate() {
            let off = (i as f32 - self.page_pos) * w;
            if off.abs() >= w {
                continue;
            }
            let layout = layout_page(page, self.config.grid, gap, (w, h), insets, dots_h);
            for pw in &layout.widgets {
                let widget = &page.widgets[pw.index];
                let model = build_model(widget, self.snap.state.as_ref(), &self.hist, clock);
                let r = Rect::new(pw.rect.x + off, pw.rect.y, pw.rect.w, pw.rect.h);
                draw_widget(&ctx, r, &model);
            }
        }
        if self.config.pages.is_empty() {
            fonts.draw_fit(
                "No pages configured",
                w / 2.0,
                h / 2.0,
                20.0,
                w * 0.8,
                0.5,
                Weight::Regular,
                color(pal.muted()),
            );
        }
        if self.snap.config.is_none() && !self.opts.demo {
            self.connecting_overlay(w, h, pal);
        }
        self.footer(strip, pal);
        self.draw_banner(w, pal);
    }

    fn on_tap(&mut self, x: f32, y: f32, strip: Rect) {
        let dots = page_dots(self.pager.count(), self.pager.current(), strip);
        if let Some(i) = dot_hit(&dots, strip, x, y) {
            self.pager.goto(i);
            return;
        }
        // tapping the status chip opens the pairing screen
        let chip = Rect::new(strip.x, strip.y, strip.w * 0.3, strip.h);
        if chip.contains(x, y) && self.handle.is_some() {
            self.force_pair = true;
        }
    }

    fn footer(&self, strip: Rect, pal: Palette) {
        let dots = page_dots(self.pager.count(), self.pager.current(), strip);
        for d in &dots {
            let c = if d.active { pal.fg } else { pal.muted() };
            draw_circle(d.cx, d.cy, d.radius, color(c));
        }
        let (label, col) = match (self.snap.conn, self.snap.streaming) {
            (ConnState::Usb, true) => ("USB", [0x4c, 0xd9, 0x7a]),
            (ConnState::Wifi, true) => ("Wi-Fi", [0x4c, 0xd9, 0x7a]),
            (ConnState::Usb, false) => ("USB (polling)", [0xff, 0xb0, 0x3b]),
            (ConnState::Wifi, false) => ("Wi-Fi (polling)", [0xff, 0xb0, 0x3b]),
            (ConnState::Connecting, _) => ("Connecting", [0xff, 0xb0, 0x3b]),
            (ConnState::Offline, _) => ("Offline", [0xff, 0x5c, 0x5c]),
        };
        let cy = strip.y + strip.h / 2.0;
        draw_circle(strip.x + 12.0, cy, 4.0, color(col));
        self.fonts.draw_fit(
            label,
            strip.x + 22.0,
            cy + 4.5,
            12.0,
            strip.w * 0.28,
            0.0,
            Weight::Regular,
            color(pal.muted()),
        );
        if !self.snap.pc.is_empty() {
            self.fonts.draw_fit(
                &self.snap.pc,
                strip.right() - 8.0,
                cy + 4.5,
                12.0,
                strip.w * 0.28,
                1.0,
                Weight::Regular,
                color(pal.muted()),
            );
        }
    }

    fn connecting_overlay(&self, w: f32, h: f32, pal: Palette) {
        let r = Rect::new(w * 0.2, h * 0.38, w * 0.6, h * 0.24);
        rounded_rect(r, 12.0, shapes::with_alpha(pal.bg, 0.92));
        let msg = match self.snap.conn {
            ConnState::Offline => "Offline - waiting for the agent",
            _ => "Connecting...",
        };
        self.fonts.draw_fit(
            msg,
            w / 2.0,
            h / 2.0 + 6.0,
            20.0,
            r.w - 20.0,
            0.5,
            Weight::Bold,
            color(pal.fg),
        );
        if !self.snap.last_error.is_empty() {
            self.fonts.draw_fit(
                &self.snap.last_error,
                w / 2.0,
                h / 2.0 + 28.0,
                12.0,
                r.w - 20.0,
                0.5,
                Weight::Regular,
                color(pal.muted()),
            );
        }
    }

    fn draw_banner(&mut self, w: f32, pal: Palette) {
        let Some((msg, until)) = &self.banner else {
            return;
        };
        if get_time() > *until {
            self.banner = None;
            return;
        }
        let r = Rect::new(w * 0.1, 8.0, w * 0.8, 34.0);
        rounded_rect(r, 10.0, color(pal.accent));
        self.fonts.draw_fit(
            msg,
            w / 2.0,
            r.y + 23.0,
            16.0,
            r.w - 16.0,
            0.5,
            Weight::Bold,
            color(pal.bg),
        );
    }

    fn maybe_screenshot(&self) {
        if let Some((path, after)) = &self.opts.screenshot {
            if get_time() >= *after {
                let img = get_screen_data();
                img.export_png(&path.to_string_lossy());
                std::process::exit(0);
            }
        }
    }
}

/// Run the app until the window closes.
pub async fn run(opts: AppOptions) {
    let mut app = App::new(opts);
    loop {
        app.frame();
        app.maybe_screenshot();
        next_frame().await;
    }
}

/// Android entry point called by miniquad's `MainActivity` (see `android/`).
#[cfg(target_os = "android")]
#[no_mangle]
pub extern "C" fn quad_main() {
    let opts = AppOptions {
        android: true,
        ..AppOptions::default()
    };
    macroquad::Window::from_config(window_conf(&opts), run(opts));
}

impl Snapshot {
    /// Short human description of the link state (pairing screen footer).
    pub(crate) fn conn_label(&self) -> &'static str {
        match self.conn {
            ConnState::Connecting => "connecting",
            ConnState::Usb => "USB",
            ConnState::Wifi => "Wi-Fi",
            ConnState::Offline => "offline",
        }
    }
}
