//! macroquad shell shared by the Android activity and the desktop preview.

#[cfg(target_os = "android")]
pub(crate) mod android_apps;
#[cfg(target_os = "android")]
mod android_engine;
#[cfg(target_os = "android")]
mod android_voice;
pub mod attention;
#[cfg(not(target_arch = "wasm32"))]
mod connect;
pub mod empty;
mod glyphs;
pub mod icons;
pub mod image;
pub mod pace;
mod pairscreen;
pub mod screen;
pub mod shapes;
pub mod sheet;
mod shots;
pub mod style;
pub mod text;

use std::path::PathBuf;
use std::sync::Arc;

use crate::ui::screen::{mouse_position, screen_height, screen_width};
use macroquad::prelude::*;
use macroquad::window::Conf;
use rustbox_protocol::{Config, Theme};

use crate::core::chime::Tune;
use crate::core::demo::{demo_config, demo_counter_config, demo_feed, demo_state};
use crate::core::engine::{Engine, Ready};
use crate::core::i18n::{t, t_args};
use crate::core::layout::{dot_hit, layout_page, page_dots, Insets, Orientation, Rect};
use crate::core::manager::{ConnState, Handle, PairProgress, Snapshot};
use crate::core::model::{ClockTime, Histories, Palette};
use crate::core::paging::{Gesture, GestureConfig, GestureEvent, Pager};
use crate::core::pairform::PairForm;
use crate::core::toast::Toasts;
use crate::widgets::{Press, SwipeDir, TapOutcome, WidgetHost, WidgetRegistry, WidgetView};
use shapes::{color, rounded_rect};
use text::{Fonts, Weight};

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
    /// With `demo`: one page showing clock, stat, demo-counter and an unsupported type.
    pub demo_counter: bool,
    /// With `demo`: show exactly these built-in templates (by id) as pages.
    pub demo_pages: Vec<String>,
    /// Start with the "All pages" overview open (screenshots).
    pub overview: bool,
    /// Screenshots: jump to this page after the first frame (shows the page-name pill).
    pub start_page: Option<usize>,
    /// Screenshots: tap this point (logical pixels) after so many seconds: `(seconds, x, y)`.
    pub tap: Option<(f64, f32, f32)>,
    /// Screenshots: show this toast.
    pub demo_toast: Option<String>,
    /// Screenshots (demo): a pending permission prompt.
    pub demo_prompt: bool,
    /// Screenshots (demo): the full-page text panel with sample HTML.
    pub demo_panel: bool,
    /// Screenshots: language / font / card style used until the agent's theme arrives (demo mode:
    /// for good).
    pub lang: Option<String>,
    pub font: Option<String>,
    pub card_style: Option<String>,
    /// Save a PNG after this many seconds and exit.
    pub screenshot: Option<(PathBuf, f64)>,
    /// Initial window size (desktop only).
    pub window_size: Option<(i32, i32)>,
    pub android: bool,
    /// In a browser: the page around the panel has the data (`core/web.rs`), the screen is laid
    /// out like a phone's.
    pub web: bool,
}

const DEMO_PANEL_HTML: &str = "<h1>RustBox 0.2</h1><p>A page snapshot: <b>scripts</b>, styles, images and forms are dropped, what is left is text.</p>\
<h2>What is new</h2><ul><li>Permission prompts from Claude Code and friends</li><li>Plugins with approval</li><li>This text panel</li></ul>\
<h3>Limits</h3><p>No JavaScript, no CSS, no pictures and links cannot be followed: the phone app has no web view.</p><table><tr><td>Feature</td><td>State</td></tr><tr><td>Hooks</td><td>works</td></tr></table>\
<p>Drag to scroll, tap Close to leave.</p>";

pub fn window_conf(opts: &AppOptions) -> macroquad::conf::Conf {
    let (w, h) = opts.window_size.unwrap_or((780, 360));
    let mut conf = Conf {
        window_title: "RustBox".into(),
        window_width: w,
        window_height: h,
        high_dpi: true,
        fullscreen: opts.android,
        sample_count: if opts.android { 1 } else { 4 },
        ..Default::default()
    };
    // the panel is drawn on demand on the phone, see `pace`
    conf.platform.blocking_event_loop = opts.android || opts.web;
    macroquad::conf::Conf {
        miniquad_conf: conf,
        update_on: Some(macroquad::conf::UpdateTrigger {
            key_down: true,
            mouse_down: true,
            mouse_up: true,
            mouse_motion: true,
            mouse_wheel: true,
            specific_key: None,
            touch: true,
        }),
        // every draw call keeps buffers of this size; ours are small and there are many of them
        draw_call_vertex_capacity: 3000,
        draw_call_index_capacity: 5000,
        ..Default::default()
    }
}

/// Landscape side margin on Android (dp). The window is immersive, so only the camera cutout
/// has to be cleared; its side depends on the rotation, hence both sides get the margin.
/// macroquad/miniquad 0.4 expose no safe-area insets; tune here if a device needs more.
pub const ANDROID_LANDSCAPE_SIDE_MARGIN: f32 = 32.0;

/// Safe-area margins (cutout / navigation bar), tuned for fullscreen Android.
fn insets_for(android: bool, orientation: Orientation) -> Insets {
    match (android, orientation) {
        (false, _) => Insets::default(),
        (true, Orientation::Landscape) => Insets {
            left: ANDROID_LANDSCAPE_SIDE_MARGIN,
            right: ANDROID_LANDSCAPE_SIDE_MARGIN,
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

/// Does the page draw handles over the widgets (the editor)? Then nothing hides, rings or moves by
/// itself.
#[cfg(target_arch = "wasm32")]
fn editing() -> bool {
    crate::core::manager::look().edit
}

#[cfg(not(target_arch = "wasm32"))]
fn editing() -> bool {
    false
}

#[cfg(not(target_arch = "wasm32"))]
use connect::start_manager;

#[cfg(target_arch = "wasm32")]
fn start_manager(_: &AppOptions, _: &Option<Arc<Engine>>) -> Handle {
    Handle
}

/// Demo clock origin (keeps `ev` positive and lets history be prefilled).
const DEMO_T0: f64 = 100_000.0;

/// Seconds between two rounds of an alarm, and for how long it goes on (ms).
const BELL_EVERY: f64 = 3.0;
const BELL_FOR_MS: i64 = 180_000;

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
    /// Previous pages while a shortcut-only subpage is open.
    subpage_back: Vec<String>,
    last_activity: f64,
    gesture: Gesture,
    gcfg: GestureConfig,
    form: PairForm,
    force_pair: bool,
    seen_page_seq: u64,
    banner: Option<(String, f64)>,
    last_demo_ev: u64,
    /// Pages with hidden widgets, by id, without them.
    shown: std::collections::HashMap<String, rustbox_protocol::Page>,
    /// What rings: when it began and when to ring next, by page and widget.
    bells: std::collections::HashMap<(String, String), (i64, f64)>,
    bells_at: f64,
    /// The speaker is needed for a sound of the panel until then.
    ring_until: f64,
    #[cfg(target_arch = "wasm32")]
    told_layout: Option<serde_json::Value>,
    host: WidgetHost,
    toasts: Toasts,
    /// Demo mode: local counter behind the fake `demo` feed.
    demo_n: i64,
    /// "All pages" overview is open.
    overview: bool,
    /// Permission prompts, notification toasts and the text panel.
    attn: attention::Attn,
    /// Font choice and language the fonts were loaded for.
    font_key: (String, String),
    /// When the fonts were loaded.
    fonts_at: f64,
    /// Wallpaper texture and the revision it was decoded from.
    wallpaper: Option<(String, Texture2D)>,
    /// Page id last reported to the agent.
    reported_page: String,
    /// Phone audio switches Android was told about, and whether auto start was looked at.
    voice_applied: u8,
    voice_auto: bool,
    /// Updates of the app itself: confirmed that this version works, and when it was last touched.
    engine: Option<Arc<Engine>>,
    confirmed: bool,
    touched: f64,
    /// Pages as pictures, while a finger moves them.
    shots: shots::Shots,
    /// Pages prepared ahead since the last change of the pages or fonts.
    warmed: usize,
    switched: Option<Ready>,
}

/// Per-frame geometry the tap handlers need.
struct FrameGeom {
    size: (f32, f32),
    insets: Insets,
    gap: f32,
    dots_h: f32,
    pal: Palette,
    theme: Theme,
}

impl App {
    /// Page `i` as it is laid out now: see [`App::sync_shown`].
    fn page_now(&self, i: usize) -> &rustbox_protocol::Page {
        let page = &self.config.pages[i];
        self.shown.get(&page.id).unwrap_or(page)
    }

    /// Leave out the widgets that have nothing to show and are set to hide then.
    fn sync_shown(&mut self, theme: &Theme, pal: Palette) {
        if editing() {
            self.shown.clear();
            return;
        }
        for page in &self.config.pages {
            let hidden: Vec<bool> = page
                .widgets
                .iter()
                .map(|widget| {
                    self.host.hidden(&WidgetView {
                        page: &page.id,
                        widget,
                        state: self.snap.state.as_ref(),
                        feeds: &self.snap.feeds,
                        data: None,
                        theme,
                        pal,
                        history: &self.hist,
                        now: ClockTime::now(),
                        time: get_time(),
                    })
                })
                .collect();
            if hidden.contains(&true) {
                self.shown.insert(
                    page.id.clone(),
                    crate::core::layout::give_away(page, &hidden),
                );
            } else {
                self.shown.remove(&page.id);
            }
        }
    }

    fn new(opts: AppOptions) -> Self {
        let engine = if opts.android {
            Engine::from_shell().map(Arc::new)
        } else {
            None
        };
        let handle = (!opts.demo).then(|| start_manager(&opts, &engine));
        let config = if !opts.demo_pages.is_empty() {
            let all = rustbox_protocol::builtin_templates();
            Config {
                pages: opts
                    .demo_pages
                    .iter()
                    .filter_map(|id| all.iter().find(|t| t.id == *id))
                    .map(|t| t.to_page(&t.id))
                    .collect(),
                ..Config::default()
            }
        } else if opts.demo_counter {
            demo_counter_config()
        } else if opts.demo {
            demo_config()
        } else {
            Config::default()
        };
        let mut config = config;
        if let Some(l) = &opts.lang {
            config.theme.lang = l.clone();
        }
        if let Some(f) = &opts.font {
            config.theme.font = f.clone();
        }
        if let Some(c) = &opts.card_style {
            config.theme.card_style = c.clone();
        }
        let config = config.panel_config();
        let mut pager = Pager::new(config.pages.len());
        pager.goto(config.home_index());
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
                    feeds: Default::default(),
                    widget_data: Default::default(),
                    wallpaper: None,
                    update: None,
                }),
            handle,
            seen_rev: u64::MAX,
            config,
            hist,
            pager,
            page_pos: pager.current() as f32,
            subpage_back: Vec::new(),
            last_activity: get_time(),
            gesture: Gesture::default(),
            gcfg: GestureConfig::default(),
            form: PairForm::default(),
            force_pair: false,
            seen_page_seq: 0,
            banner: None,
            last_demo_ev: u64::MAX,
            bells: Default::default(),
            bells_at: 0.0,
            ring_until: 0.0,
            #[cfg(target_arch = "wasm32")]
            told_layout: None,
            shown: Default::default(),
            host: WidgetHost::new(WidgetRegistry::with_all()),
            toasts: Toasts::default(),
            demo_n: 0,
            overview: opts.overview,
            attn: attention::Attn::default(),
            font_key: ("system".into(), "en".into()),
            fonts_at: 0.0,
            wallpaper: None,
            reported_page: String::new(),
            voice_applied: 0,
            voice_auto: false,
            engine,
            confirmed: false,
            touched: 0.0,
            shots: Default::default(),
            warmed: 0,
            switched: None,
            opts,
        }
    }

    /// Apply `theme.lang` / `theme.font`: switch the language and reload fonts when they change.
    fn sync_look(&mut self) {
        let lang = self.opts.lang.as_deref().unwrap_or(&self.config.theme.lang);
        #[cfg(target_arch = "wasm32")]
        let phone = crate::core::manager::look().lang;
        #[cfg(target_arch = "wasm32")]
        let lang = if lang == "auto" { &phone } else { lang };
        let lang = screen::language(lang).to_string();
        crate::core::i18n::set_lang(&lang);
        let key = (self.config.theme.font.clone(), lang);
        // letters in ever new sizes add up over the days: start again while nobody uses the panel
        // (in a browser at once, the small font there loads in no time)
        let now = get_time();
        let web = cfg!(target_arch = "wasm32");
        let (idle, age) = if web { (0.0, 10.0) } else { (30.0, 600.0) };
        let worn = self.fonts.full() && now - self.touched >= idle && now - self.fonts_at > age;
        if key != self.font_key || worn {
            self.fonts = Fonts::load_with(&key.0, &key.1);
            self.fonts_at = now;
            self.font_key = key;
            self.warmed = 0;
        }
        // wallpaper texture follows the downloaded bytes
        let want = self.snap.wallpaper.as_ref().map(|w| w.rev.clone());
        if want.as_deref() != self.wallpaper.as_ref().map(|(r, _)| r.as_str()) {
            self.wallpaper = self.snap.wallpaper.as_ref().and_then(|w| {
                let d = image::decode_image(&w.bytes).ok()?;
                let tex = Texture2D::from_rgba8(d.width as u16, d.height as u16, &d.rgba);
                tex.set_filter(FilterMode::Linear);
                Some((w.rev.clone(), tex))
            });
        }
    }

    /// Palette of the page shown now (its own accent / tint, wallpaper flag).
    fn palette(&self, page: Option<&rustbox_protocol::Page>) -> Palette {
        let mut pal = match page {
            Some(p) => Palette::for_page(&self.config.theme, p),
            None => Palette::from_theme(&self.config.theme),
        };
        pal.wallpaper = self.wallpaper.is_some();
        pal
    }

    /// Wallpaper cover-fitted to the screen, darkened by `theme.wallpaper_dim`.
    fn draw_wallpaper(&self, w: f32, h: f32, pal: &Palette) {
        let Some((_, tex)) = &self.wallpaper else {
            return;
        };
        let (tw, th) = (tex.width(), tex.height());
        let scale = (w / tw).max(h / th);
        let (dw, dh) = (tw * scale, th * scale);
        draw_texture_ex(
            tex,
            (w - dw) / 2.0,
            (h - dh) / 2.0,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(dw, dh)),
                ..Default::default()
            },
        );
        let dim = self.config.theme.wallpaper_dim.min(100) as f32 / 100.0;
        draw_rectangle(0.0, 0.0, w, h, shapes::with_alpha(pal.bg, dim));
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
            let feed = demo_feed(self.demo_n, 1_760_000_000_000);
            self.snap.feeds.insert("demo".into(), feed);
            if self.opts.demo_prompt {
                self.snap.feeds.insert(
                    attention::FEED.into(),
                    attention::demo_feed(1_760_000_000_000),
                );
            }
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
            let panel = cfg.panel_config();
            if panel != self.config {
                let previous = self
                    .config
                    .pages
                    .get(self.pager.current())
                    .map(|p| p.id.clone());
                let home = panel.home_index();
                let target = if self.snap.config.is_some() {
                    previous
                        .and_then(|id| panel.pages.iter().position(|p| p.id == id))
                        .unwrap_or(home)
                } else {
                    home
                };
                self.config = panel;
                self.warmed = 0;
                self.pager.set_count(self.config.pages.len());
                self.pager.goto(target);
                self.page_pos = self.pager.current() as f32;
                self.subpage_back
                    .retain(|id| self.config.pages.iter().any(|p| &p.id == id));
                if !self.is_subpage() {
                    self.subpage_back.clear();
                }
                self.last_activity = get_time();
                self.host.retain(&self.config);
                // initial load of every widget's data document (later changes arrive by SSE)
                for page in &self.config.pages {
                    for w in &page.widgets {
                        h.fetch_widget_data(&page.id, &w.id);
                    }
                }
            }
        }
        if let Some(req) = &snap.page_request {
            if req.seq != self.seen_page_seq {
                self.seen_page_seq = req.seq;
                self.goto_page_id(&req.page);
                if editing() {
                    self.page_pos = self.pager.current() as f32;
                }
            }
        }
        if let (PairProgress::Done { pc, check }, PairProgress::Working) =
            (&snap.pair, &self.snap.pair)
        {
            self.banner = Some((
                t_args("p.banner.paired", &[("pc", pc), ("check", check)]),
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
        !self.opts.demo && !self.opts.web && (!self.snap.paired || self.force_pair)
    }

    fn is_subpage(&self) -> bool {
        self.pager.current() >= self.config.main_page_count() && self.pager.count() > 0
    }

    fn goto_page_id(&mut self, id: &str) {
        if let Some(index) = self.config.pages.iter().position(|p| p.id == id) {
            self.goto_page(index);
        }
    }

    fn goto_page(&mut self, index: usize) {
        let previous = self.pager.current();
        let main = self.config.main_page_count();
        if index >= self.pager.count() || index == previous {
            return;
        }
        if index >= main {
            if let Some(page) = self.config.pages.get(previous) {
                self.subpage_back.push(page.id.clone());
            }
        } else {
            self.subpage_back.clear();
        }
        self.pager.goto(index);
        if index >= main || previous >= main {
            self.page_pos = index as f32;
        }
        self.overview = false;
        self.last_activity = get_time();
    }

    fn back_from_subpage(&mut self) {
        let mut target = None;
        while let Some(id) = self.subpage_back.pop() {
            if let Some(index) = self.config.pages.iter().position(|p| p.id == id) {
                target = Some(index);
                break;
            }
        }
        let target = target.unwrap_or_else(|| self.config.home_index());
        self.pager.goto(target);
        self.page_pos = self.pager.current() as f32;
        self.last_activity = get_time();
    }

    fn step_page(&mut self, delta: i32) {
        if self.is_subpage() {
            return;
        }
        let count = self.config.main_page_count();
        if count < 2 {
            return;
        }
        let next = self.pager.current() as i64 + i64::from(delta);
        if next >= 0 && next < count as i64 {
            self.goto_page(next as usize);
        } else if self.config.display.ring_pages {
            self.goto_page(next.rem_euclid(count as i64) as usize);
            self.page_pos = self.pager.current() as f32;
        }
    }

    fn frame(&mut self) {
        if is_mouse_button_down(MouseButton::Left) || is_mouse_button_released(MouseButton::Left) {
            self.touched = get_time();
        }
        self.sync();
        self.sync_bells();
        self.sync_voice();
        self.sync_engine();
        if self.opts.demo || self.snap.config.is_some() {
            if let Some(p) = self.opts.start_page.take() {
                self.goto_page(p);
                self.page_pos = self.pager.current() as f32; // no slide in the picture
            }
            if let Some(t) = self.opts.demo_toast.take() {
                self.toasts.push(t, get_time());
            }
            if std::mem::take(&mut self.opts.demo_panel) {
                self.attn.open_panel("Release notes", DEMO_PANEL_HTML);
            }
        }
        screen::begin_frame();
        let (w, h) = (screen_width(), screen_height());
        self.sync_look();
        let theme = self.config.theme.clone();
        let cur = self.config.pages.get(self.pager.current());
        let pal = self.palette(cur);
        clear_background(color(pal.bg));
        self.draw_wallpaper(w, h, &pal);
        style::backdrop(w, h, &pal);
        if self.show_pair_screen() {
            pace::want(20.0); // typing, searching, answers
            pairscreen::frame(self, w, h, pal);
        } else {
            self.panel_frame(w, h, pal, theme);
        }
    }

    fn panel_frame(&mut self, w: f32, h: f32, pal: Palette, theme: Theme) {
        let screen = (w, h);
        let orientation = Orientation::from_size(w, h);
        let insets = insets_for(self.opts.android || self.opts.web, orientation);
        let dots_h = if h > w { 42.0 } else { 32.0 };
        let gap = theme.gap as f32;
        let page_count = self.config.pages.len();
        self.pager.set_count(page_count);
        self.sync_shown(&theme, pal);
        crate::widgets::layout::set_page_context(&self.config.pages, self.pager.current());
        if let (Some(h), Some(p)) = (&self.handle, self.config.pages.get(self.pager.current())) {
            if p.id != self.reported_page {
                self.reported_page = p.id.clone();
                h.report_page(&p.id);
            }
            // the editor draws its preview in this size and language
            h.report_look(screen, crate::core::i18n::lang());
        }
        let geom = FrameGeom {
            size: (w, h),
            insets,
            gap,
            dots_h,
            pal,
            theme: theme.clone(),
        };

        #[cfg(target_arch = "wasm32")]
        self.tell_layout(&geom);

        // --- input (paused while a widget's text editor is open: it takes the touches)
        if crate::widgets::weather_personal::textinput::is_open() {
            pace::want(30.0); // characters arrive without a touch
        }
        let modal = crate::widgets::weather_personal::textinput::is_open()
            || crate::widgets::weather_personal::detail::is_open()
            || crate::widgets::system::load::is_open()
            || crate::widgets::media_input::capture::active()
            || self.attn.modal();
        let now_ms = (get_time() * 1000.0) as f32;
        let (mx, my) = mouse_position();
        let strip = layout_page(
            &self.config.pages.first().cloned().unwrap_or_default(),
            self.config.grid,
            gap,
            (w, h),
            insets,
            dots_h,
        )
        .dots;
        if modal
            || is_mouse_button_down(MouseButton::Left)
            || is_mouse_button_pressed(MouseButton::Left)
        {
            self.last_activity = get_time();
        }
        if modal {
        } else if is_mouse_button_pressed(MouseButton::Left) {
            self.gesture.on_down(mx, my, now_ms);
        } else if is_mouse_button_down(MouseButton::Left) {
            self.gesture.on_move(mx, my);
            if let Some((x, y)) = self.gesture.poll_long_press(now_ms, &self.gcfg) {
                if self.overview || strip.contains(x, y) {
                    // long press on the pager (or anywhere in the overview) toggles "All pages"
                    if self.is_subpage() {
                        self.back_from_subpage();
                    } else {
                        self.overview = !self.overview && self.config.main_page_count() > 1;
                    }
                } else {
                    self.press_widget(Press::Long, x, y, &geom);
                }
            }
        }
        // actions queued by dragging widgets (volume slider, trackpad)
        for req in crate::widgets::media_input::capture::take_actions() {
            self.dispatch(TapOutcome {
                action: Some(req),
                ..Default::default()
            });
        }
        if !modal && is_mouse_button_released(MouseButton::Left) {
            let ev = self.gesture.on_up(mx, my, now_ms, w, &self.gcfg);
            if self.overview {
                if let Some(GestureEvent::Tap { x, y }) = ev {
                    self.overview_tap(x, y, (w, h), insets, gap, dots_h);
                }
            } else {
                match ev {
                    Some(GestureEvent::Swipe(s)) => {
                        self.step_page(match s {
                            crate::core::paging::Swipe::Left => 1,
                            crate::core::paging::Swipe::Right => -1,
                        });
                    }
                    Some(GestureEvent::Tap { x, y }) => self.on_tap(x, y, strip, &geom),
                    Some(GestureEvent::VSwipe { x, y, up }) => {
                        let dir = if up { SwipeDir::Up } else { SwipeDir::Down };
                        self.press_widget(Press::Swipe(dir), x, y, &geom);
                    }
                    _ => {}
                }
            }
        }
        if let Some((at, x, y)) = self.opts.tap {
            // screenshots: a tap without a mouse, once the data had time to arrive
            if get_time() >= at {
                self.opts.tap = None;
                self.on_tap(x, y, strip, &geom);
            }
        }
        if !modal && is_key_pressed(KeyCode::Escape) {
            if self.is_subpage() {
                self.back_from_subpage();
            } else {
                self.overview = false;
            }
        }
        if !modal && !self.overview {
            if is_key_pressed(KeyCode::Right) || is_key_pressed(KeyCode::PageDown) {
                self.step_page(1);
            } else if is_key_pressed(KeyCode::Left) || is_key_pressed(KeyCode::PageUp) {
                self.step_page(-1);
            } else if is_key_pressed(KeyCode::Tab) && !self.is_subpage() {
                self.overview = true;
                self.last_activity = get_time();
            }
        }
        let idle_limit = self
            .config
            .pages
            .get(self.pager.current())
            .and_then(|p| p.idle_sec)
            .unwrap_or(self.config.display.idle_return_sec);
        let home = self.config.home_index();
        if !modal
            && !editing()
            && idle_limit > 0
            && get_time() - self.last_activity >= f64::from(idle_limit)
            && (self.pager.current() != home || self.overview)
        {
            self.goto_page(home);
            self.overview = false;
        }

        // --- animate page position toward target (with live drag)
        let drag = if self.overview || self.is_subpage() {
            0.0
        } else {
            // without the slop, or the page would jump when the drag is recognised
            let d = self.gesture.drag_offset(&self.gcfg);
            let d = d - d.clamp(-self.gcfg.tap_slop, self.gcfg.tap_slop);
            let next = self.pager.current() as i64 - d.signum() as i64;
            if d != 0.0 && !(0..self.config.main_page_count() as i64).contains(&next) {
                d * 0.25 // nothing there: only give a little
            } else {
                d
            }
        };
        let target = self.pager.current() as f32 - drag / w.max(1.0);
        // the page stays under the finger; without one it glides (the time since a much older
        // frame would skip the whole movement)
        let k = if drag != 0.0 {
            1.0
        } else {
            1.0 - (-get_frame_time().min(0.05) * 18.0).exp()
        };
        self.page_pos += (target - self.page_pos) * k;
        if (target - self.page_pos).abs() < 0.001 {
            self.page_pos = target;
        } else {
            pace::want(60.0);
        }

        // --- pages
        let time = get_time();
        let mut frame_toasts = Vec::new();
        let visible: Vec<usize> = (0..self.config.pages.len())
            .filter(|i| !self.overview && ((*i as f32 - self.page_pos) * w).abs() < w)
            .collect();
        let moving = self.page_pos.fract() != 0.0;
        // a finger that just landed may start a swipe: have the pictures ready
        let pressed = is_mouse_button_pressed(MouseButton::Left);
        let down = !modal && is_mouse_button_down(MouseButton::Left);
        if pressed && !moving {
            self.shots.expire(self.pager.current());
        }
        if !self.overview && !self.is_subpage() {
            let current = self.pager.current();
            let count = self.config.main_page_count();
            let mut wanted: Vec<usize> = if moving { visible.clone() } else { Vec::new() };
            wanted.retain(|i| !self.shots.has(*i));
            // not in the frame of the touch itself: widgets would take it for theirs
            if wanted.is_empty() && down && !pressed && !moving {
                wanted = [
                    Some(current),
                    current.checked_add(1),
                    current.checked_sub(1),
                ]
                .into_iter()
                .flatten()
                .filter(|i| *i < count && !self.shots.has(*i))
                .take(1)
                .collect();
            }
            // the first drawing of a page is slow (its characters and pictures are prepared):
            // do that ahead, page by page, while nobody is using the panel
            if wanted.is_empty()
                && self.warmed < count
                && !modal
                && !down
                && !moving
                && time - self.touched > 2.0
            {
                wanted.push(self.warmed);
                self.warmed += 1;
                pace::want(5.0);
            }
            for page in wanted {
                self.fonts.take_rearranged();
                // new characters spoil the first picture
                for _ in 0..2 {
                    self.shots.begin(page, current);
                    clear_background(color(pal.bg));
                    self.draw_wallpaper(w, h, &pal);
                    style::backdrop(w, h, &pal);
                    self.draw_page(page, 0.0, &geom, &mut frame_toasts);
                    shots::end();
                    if !self.fonts.take_rearranged() {
                        break;
                    }
                }
            }
        }
        for i in visible {
            let off = (i as f32 - self.page_pos) * w;
            if moving && self.shots.has(i) {
                let layout = layout_page(
                    self.page_now(i),
                    self.config.grid,
                    gap,
                    (w, h),
                    insets,
                    dots_h,
                );
                self.shots
                    .draw(i, off, layout.widgets.iter().map(|p| p.rect));
            } else {
                self.draw_page(i, off, &geom, &mut frame_toasts);
            }
        }
        if !moving && !down && get_time() - self.touched > 5.0 {
            self.shots.clear();
        }
        let fonts = &self.fonts;
        for t in frame_toasts {
            self.toasts.push(t, time);
        }
        if let Some(h) = &self.handle {
            for t in h.take_toasts() {
                self.toasts.push(t, time);
            }
            if crate::core::engine::package_wanted() {
                self.switched = None; // also when the user said no to it before
                h.fetch_package();
            }
        }
        if self.config.pages.is_empty() {
            fonts.draw_fit(
                t("p.nopages"),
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
        if self.overview {
            self.draw_overview(w, h, insets, gap, dots_h, pal);
        } else {
            self.footer(strip, pal);
        }
        crate::widgets::weather_personal::detail::frame(
            &self.fonts,
            pal,
            geom.theme.radius as f32,
            &self.snap.feeds,
            (w, h),
            insets,
        );
        let wanted = crate::widgets::system::load::frame(
            &self.fonts,
            pal,
            geom.theme.radius as f32,
            crate::widgets::system::load::Pc {
                state: self.snap.state.as_ref(),
                feeds: &self.snap.feeds,
                hist: &self.hist,
            },
            (w, h),
            insets,
        );
        if let (true, Some(h)) = (wanted, &self.handle) {
            h.ask_feed(crate::widgets::system::load::FEED);
        }
        self.draw_banner(w, pal);
        self.draw_toasts(w, h, pal);
        for t in self.attn.update(self.snap.feeds.get(attention::FEED)) {
            self.toasts.push(t, time);
        }
        if let Some(a) = self.attn.frame(&self.fonts, pal, w, h) {
            if let Some(h) = &self.handle {
                h.post(
                    &format!("/api/prompt/{}", a.id),
                    serde_json::json!({ "decision": a.decision }),
                    "prompt",
                );
            }
        }
        // the full-screen text editor of widgets (note, checklist, ...) covers everything else
        if let Some((page, widget, data)) =
            crate::widgets::weather_personal::textinput::frame(&self.fonts, pal, w, h)
        {
            if let Some(h) = &self.handle {
                // a widget inside a stack (`<stack>.<n>`) keeps its data in the stack's document
                let (page, widget, data) = match widget.rsplit_once('.') {
                    Some((stack, _)) => {
                        let mut doc = self
                            .snap
                            .widget_data
                            .get(&(page.clone(), stack.to_string()))
                            .and_then(|d| d.data.as_object().cloned())
                            .unwrap_or_default();
                        doc.insert(widget.clone(), data);
                        (page, stack.to_string(), serde_json::Value::Object(doc))
                    }
                    None => (page, widget, data),
                };
                // some editors (tasks) ask the agent for a change instead of storing a document
                match data["$action"].as_str() {
                    Some(action) => h.action(rustbox_protocol::ActionRequest {
                        page,
                        widget,
                        action: action.to_string(),
                        args: data["args"].clone(),
                    }),
                    None if !data.is_null() => h.put_widget_data(&page, &widget, data),
                    None => {}
                }
            }
        }
    }

    /// Draw the widgets of page `i`, moved by `off`.
    fn draw_page(&mut self, i: usize, off: f32, g: &FrameGeom, toasts: &mut Vec<String>) {
        let pal = self.palette(self.config.pages.get(i));
        let page = &self.config.pages[i];
        let page = self.shown.get(&page.id).unwrap_or(page);
        let layout = layout_page(page, self.config.grid, g.gap, g.size, g.insets, g.dots_h);
        for pw in &layout.widgets {
            let widget = &page.widgets[pw.index];
            let view = WidgetView {
                page: &page.id,
                widget,
                state: self.snap.state.as_ref(),
                feeds: &self.snap.feeds,
                data: self
                    .snap
                    .widget_data
                    .get(&(page.id.clone(), widget.id.clone())),
                theme: &g.theme,
                pal,
                history: &self.hist,
                now: ClockTime::now(),
                time: get_time(),
            };
            let r = Rect::new(pw.rect.x + off, pw.rect.y, pw.rect.w, pw.rect.h);
            self.host.draw(&self.fonts, toasts, r, &view);
        }
    }

    /// Hit-test the current page and deliver a tap / long press to the widget under it.
    fn press_widget(&mut self, press: Press, x: f32, y: f32, g: &FrameGeom) {
        // Mid-swipe the rectangles are shifted: ignore until the page has settled.
        if (self.page_pos - self.pager.current() as f32).abs() > 0.02 {
            return;
        }
        let Some(page) = self.config.pages.get(self.pager.current()) else {
            return;
        };
        let page = self.shown.get(&page.id).unwrap_or(page);
        let layout = layout_page(page, self.config.grid, g.gap, g.size, g.insets, g.dots_h);
        let Some(index) = layout.hit_test(x, y) else {
            return;
        };
        let Some(placed) = layout.widgets.iter().find(|p| p.index == index) else {
            return;
        };
        let widget = &page.widgets[index];
        let view = WidgetView {
            page: &page.id,
            widget,
            state: self.snap.state.as_ref(),
            feeds: &self.snap.feeds,
            data: self
                .snap
                .widget_data
                .get(&(page.id.clone(), widget.id.clone())),
            theme: &g.theme,
            pal: g.pal,
            history: &self.hist,
            now: ClockTime::now(),
            time: get_time(),
        };
        let out = self.host.press(press, placed.rect, vec2(x, y), &view);
        self.dispatch(out);
    }

    fn dispatch(&mut self, out: TapOutcome) {
        let now = get_time();
        if let Some(id) = &out.goto_page {
            self.goto_page_id(id);
        }
        for t in out.toasts {
            self.toasts.push(t, now);
        }
        if let Some((title, html)) = &out.panel {
            self.attn.open_panel(title, html);
        }
        if out.prompts {
            self.attn.show_prompts();
        }
        if let Some(req) = out.action {
            match &self.handle {
                Some(h) => h.action(req),
                None if req.action == "demo.bump" => self.demo_n += 1,
                None => {}
            }
        }
        if let (Some((page, widget, data)), Some(h)) = (out.data_write, &self.handle) {
            h.put_widget_data(&page, &widget, data);
        }
    }

    fn draw_toasts(&mut self, w: f32, h: f32, pal: Palette) {
        let now = get_time();
        let n = self.toasts.active(now).len();
        if n > 0 {
            pace::want(20.0); // fading in and out
        }
        for i in 0..n {
            let (text, until) = {
                let t = &self.toasts.active(now)[n - 1 - i];
                (t.text.clone(), t.until)
            };
            let a = style::fade(
                crate::core::toast::TOAST_SECS - (until - now),
                crate::core::toast::TOAST_SECS,
            );
            style::pill(
                &self.fonts,
                &pal,
                &crate::core::phrases::tr(&text),
                w / 2.0,
                h - 52.0 - i as f32 * 38.0,
                w * 0.9,
                14.0,
                pal.accent,
                a,
            );
        }
    }

    /// Grid cells of the overview: `(cell rect, scale)` per page, thumbnails keep the screen aspect.
    fn overview_cells(&self, w: f32, h: f32, insets: Insets) -> (Vec<Rect>, f32) {
        let n = self.config.main_page_count().max(1);
        let area = Rect::new(
            insets.left + 8.0,
            insets.top + 40.0,
            w - insets.left - insets.right - 16.0,
            h - insets.top - insets.bottom - 48.0,
        );
        let g = 8.0;
        let label_h = 14.0;
        let mut best = (1usize, 0.0f32);
        for cols in 1..=n.min(10) {
            let rows = n.div_ceil(cols);
            let cw = (area.w - g * (cols as f32 - 1.0)) / cols as f32;
            let ch = (area.h - g * (rows as f32 - 1.0)) / rows as f32 - label_h;
            let sc = (cw / w).min(ch / h);
            if sc > best.1 {
                best = (cols, sc);
            }
        }
        let (cols, sc) = best;
        let (tw, th) = (w * sc, h * sc + label_h);
        let rows = n.div_ceil(cols);
        let total_w = tw * cols as f32 + g * (cols as f32 - 1.0);
        let total_h = th * rows as f32 + g * (rows as f32 - 1.0);
        let x0 = area.x + (area.w - total_w) / 2.0;
        let y0 = area.y + (area.h - total_h) / 2.0;
        let cells = (0..n)
            .map(|i| {
                Rect::new(
                    x0 + (i % cols) as f32 * (tw + g),
                    y0 + (i / cols) as f32 * (th + g),
                    tw,
                    th,
                )
            })
            .collect();
        (cells, sc)
    }

    fn overview_tap(
        &mut self,
        x: f32,
        y: f32,
        size: (f32, f32),
        insets: Insets,
        _gap: f32,
        _dots_h: f32,
    ) {
        let (cells, _) = self.overview_cells(size.0, size.1, insets);
        if let Some(i) = cells.iter().position(|c| c.contains(x, y)) {
            self.goto_page(i);
            self.page_pos = i as f32;
            self.overview = false;
        } else if y <= insets.top + 40.0 {
            self.overview = false;
        }
    }

    fn draw_overview(&self, w: f32, h: f32, insets: Insets, gap: f32, dots_h: f32, pal: Palette) {
        draw_rectangle(0.0, 0.0, w, h, shapes::with_alpha(pal.bg, 0.97));
        style::backdrop(w, h, &pal);
        let hy = insets.top + 24.0;
        self.fonts.draw(
            t("p.overview.title"),
            insets.left + 12.0,
            hy,
            18.0,
            Weight::Bold,
            color(pal.fg),
        );
        let tx =
            insets.left + 12.0 + self.fonts.width(t("p.overview.title"), 18.0, Weight::Bold) + 12.0;
        self.fonts.draw_fit(
            t("p.overview.hint"),
            tx,
            hy,
            12.0,
            (w - tx - insets.right - 44.0).max(20.0),
            0.0,
            Weight::Regular,
            color(pal.muted()),
        );
        icons::draw(
            "cross",
            w - insets.right - 20.0,
            hy - 6.0,
            21.0,
            color(pal.fg),
        );
        let (cells, sc) = self.overview_cells(w, h, insets);
        let r_card = 4.0;
        for (i, (c, page)) in cells.iter().zip(&self.config.pages).enumerate() {
            let thumb = Rect::new(c.x, c.y, c.w, c.h - 14.0);
            let active = i == self.pager.current();
            style::card(thumb, 5.0, &pal);
            let layout = layout_page(page, self.config.grid, gap, (w, h), insets, dots_h);
            let tint = shapes::with_alpha(pal.fg, 0.08);
            for pw in &layout.widgets {
                let r = Rect::new(
                    thumb.x + pw.rect.x * sc,
                    thumb.y + pw.rect.y * sc,
                    pw.rect.w * sc,
                    pw.rect.h * sc,
                );
                rounded_rect(r, r_card * sc.max(0.3), tint);
                let kind = &page.widgets[pw.index].kind;
                let icon = rustbox_protocol::widget_def(kind)
                    .and_then(|d| icons::from_glyph(&d.icon))
                    .unwrap_or("layout");
                let size = (r.w.min(r.h) * 0.7).min(22.0);
                if size >= 7.0 {
                    icons::draw(
                        icon,
                        r.x + r.w / 2.0,
                        r.y + r.h / 2.0,
                        size,
                        icons::tint(icon).unwrap_or(color(pal.accent)),
                    );
                }
            }
            if active {
                style::border(thumb, 5.0, 2.0, color(pal.accent));
            }
            let name = if page.title.is_empty() {
                &page.id
            } else {
                &page.title
            };
            self.fonts.draw_fit(
                name,
                c.x + c.w / 2.0,
                c.bottom() - 2.0,
                11.0,
                c.w,
                0.5,
                Weight::Regular,
                color(if active { pal.fg } else { pal.muted() }),
            );
        }
    }

    fn on_tap(&mut self, x: f32, y: f32, strip: Rect, g: &FrameGeom) {
        if self.is_subpage() && strip.contains(x, y) && x >= strip.x + strip.w * 0.7 {
            self.back_from_subpage();
            return;
        }
        let count = if self.is_subpage() {
            0
        } else {
            self.config.main_page_count()
        };
        let dots = page_dots(count, self.pager.current(), strip);
        if let Some(i) = dot_hit(&dots, strip, x, y) {
            self.goto_page(i);
            return;
        }
        if strip.contains(x, y) && x >= strip.x + strip.w * 0.7 && count > 1 {
            self.overview = true;
            return;
        }
        // tapping the status chip opens the pairing screen
        let chip = Rect::new(strip.x, strip.y, strip.w * 0.3, strip.h);
        if chip.contains(x, y) && self.handle.is_some() {
            self.force_pair = true;
            return;
        }
        self.press_widget(Press::Tap, x, y, g);
    }

    /// Confirm that this version of the app works, and switch to a newer one once nobody is using
    /// the panel.
    fn sync_engine(&mut self) {
        let Some(engine) = self.engine.clone() else {
            return;
        };
        let now = get_time();
        if !self.confirmed && now > 4.0 {
            self.confirmed = true;
            if engine.confirm() {
                self.toasts.push(t("p.update.done").to_string(), now);
            }
        }
        let busy = crate::core::voice::voice().wanted()
            || self.attn.modal()
            || crate::widgets::weather_personal::textinput::is_open()
            || now - self.touched < 6.0;
        if busy || !self.confirmed {
            return;
        }
        // the snapshot is copied again and again: act on every update once
        let Some(ready) = self
            .snap
            .update
            .clone()
            .filter(|r| self.switched.as_ref() != Some(r))
        else {
            return;
        };
        self.switched = Some(ready.clone());
        #[cfg(target_os = "android")]
        match ready {
            Ready::Restart => android_engine::restart(),
            Ready::Install(path) => android_engine::install(&path),
        }
        #[cfg(not(target_os = "android"))]
        let _ = ready;
    }

    /// Timers, alarms and reminders on all pages: ring, vibrate, and bring the page of one that
    /// insists to the front (its widget is dismissed with a tap).
    fn sync_bells(&mut self) {
        let time = get_time();
        if time < self.bells_at || editing() {
            return;
        }
        self.bells_at = time + 0.5;
        let theme = self.config.theme.clone();
        let pal = Palette::from_theme(&theme);
        let mut calls = Vec::new();
        for (i, page) in self.config.pages.iter().enumerate() {
            for widget in &page.widgets {
                let key = (page.id.clone(), widget.id.clone());
                let bell = self.host.bell(&WidgetView {
                    page: &page.id,
                    widget,
                    state: self.snap.state.as_ref(),
                    feeds: &self.snap.feeds,
                    data: self.snap.widget_data.get(&key),
                    theme: &theme,
                    pal,
                    history: &self.hist,
                    now: ClockTime::now(),
                    time,
                });
                calls.extend(bell.map(|b| (i, key, b)));
            }
        }
        self.bells
            .retain(|k, _| calls.iter().any(|(_, key, _)| key == k));
        for (page, key, bell) in calls {
            let known = self
                .bells
                .get(&key)
                .filter(|(since, _)| *since == bell.since);
            let again = known.is_some_and(|(_, at)| bell.insist && time >= *at);
            let age = crate::core::clock::now_ms() - bell.since;
            if known.is_some() && !again {
                continue;
            }
            let first = known.is_none();
            self.bells.insert(key, (bell.since, time + BELL_EVERY));
            if !(0..BELL_FOR_MS).contains(&age) {
                continue; // long over, for example when the app was closed meanwhile
            }
            if bell.insist {
                self.last_activity = time;
            }
            if first && page != self.pager.current() {
                if bell.insist {
                    self.goto_page(page);
                } else {
                    self.toasts.push(bell.text, time);
                }
            }
            let tune = if bell.insist { Tune::Alarm } else { Tune::Bell };
            if let Some(volume) = bell.sound {
                self.ring(tune, volume);
            }
            if bell.vibrate {
                #[cfg(target_os = "android")]
                android_engine::vibrate(if bell.insist { 600 } else { 250 });
            }
        }
    }

    /// Play a sound of the panel through the phone's speaker.
    fn ring(&mut self, tune: Tune, volume: f32) {
        crate::core::voice::voice().chime(tune, volume);
        // some more: the speaker thread stays on between two rounds of an alarm
        self.ring_until = get_time() + f64::from(tune.seconds()) + 1.2;
    }

    /// Turn on what the config wants at start and pass switch changes on to Android.
    fn sync_voice(&mut self) {
        if let Some((tune, volume)) = crate::widgets::take_sound() {
            self.ring(tune, volume);
        }
        let v = crate::core::voice::voice();
        if !self.voice_auto && self.snap.config.is_some() {
            self.voice_auto = true;
            let auto = crate::widgets::phone_audio::auto_flags(&self.config);
            if auto != 0 {
                v.set_flags(v.flags() | auto);
            }
        }
        // a sound of the panel needs the speaker, whether or not the PC's sound is on
        let ringing = get_time() < self.ring_until;
        let flags = v.flags()
            | if ringing {
                rustbox_protocol::voice::flag::SPEAKER
            } else {
                0
            };
        if flags != self.voice_applied {
            self.voice_applied = flags;
            #[cfg(target_os = "android")]
            android_voice::apply(flags);
        }
    }

    fn footer(&self, strip: Rect, pal: Palette) {
        let count = if self.is_subpage() {
            0
        } else {
            self.config.main_page_count()
        };
        let dots = page_dots(count, self.pager.current(), strip);
        style::pager_dots(&dots, &pal);
        let (label, col) = match (self.snap.conn, self.snap.streaming) {
            (ConnState::Usb, true) => (t("p.conn.usb"), [0x4c, 0xd9, 0x7a]),
            (ConnState::Wifi, true) => (t("p.conn.wifi"), [0x4c, 0xd9, 0x7a]),
            (ConnState::Usb, false) => (t("p.conn.usb_poll"), [0xff, 0xb0, 0x3b]),
            (ConnState::Wifi, false) => (t("p.conn.wifi_poll"), [0xff, 0xb0, 0x3b]),
            (ConnState::Connecting, _) => (t("p.conn.connecting"), [0xff, 0xb0, 0x3b]),
            (ConnState::Offline, _) => (t("p.conn.offline"), [0xff, 0x5c, 0x5c]),
        };
        let cy = strip.y + strip.h / 2.0;
        let side = strip.w * 0.3;
        let mic = crate::core::voice::voice().has(rustbox_protocol::voice::flag::MIC);
        let (status, col) = if mic {
            let on = if crate::core::i18n::is_ru() {
                "МИКРОФОН ВКЛ."
            } else {
                "MIC ON"
            };
            (format!("{on} · {label}"), [0xff, 0x65, 0x71])
        } else if strip.w > 560.0 && !self.snap.pc.is_empty() {
            (format!("{label}   ·   {}", self.snap.pc), col)
        } else {
            (label.to_owned(), col)
        };
        shapes::circle(strip.x + 11.0, cy, 3.5, color(col));
        self.fonts.draw_aligned(
            &status,
            strip.x + 21.0,
            cy + 4.0,
            side - 24.0,
            12.0,
            text::Align::Left,
            Weight::Regular,
            color(if mic { col } else { pal.muted() }),
        );
        if let Some(page) = self.config.pages.get(self.pager.current()) {
            let name = if page.title.is_empty() {
                &page.id
            } else {
                &page.title
            };
            let menu = self.is_subpage() || count > 1;
            let end = strip.right() - if menu { 32.0 } else { 8.0 };
            self.fonts.draw_aligned(
                name,
                strip.right() - side + 4.0,
                cy + 4.0,
                side - (strip.right() - end) - 4.0,
                12.0,
                text::Align::Right,
                Weight::Bold,
                color(pal.fg),
            );
            if menu {
                if self.is_subpage() {
                    self.fonts.draw_fit(
                        "‹",
                        strip.right() - 16.0,
                        cy + 7.0,
                        24.0,
                        20.0,
                        0.5,
                        Weight::Bold,
                        color(pal.accent),
                    );
                } else {
                    icons::draw("app", strip.right() - 16.0, cy, 18.0, color(pal.accent));
                }
            }
        }
    }

    fn connecting_overlay(&self, w: f32, h: f32, pal: Palette) {
        let r = Rect::new(w * 0.2, h * 0.38, w * 0.6, h * 0.24);
        rounded_rect(r, 12.0, shapes::with_alpha(pal.bg, 0.92));
        let msg = match self.snap.conn {
            ConnState::Offline => t("p.conn.offline_wait"),
            _ => t("p.conn.connecting_wait"),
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

    /// Where the grid of the shown page is, for the handles the editor draws over it.
    #[cfg(target_arch = "wasm32")]
    fn tell_layout(&mut self, g: &FrameGeom) {
        let Some(page) = self.config.pages.get(self.pager.current()) else {
            return;
        };
        let c = layout_page(page, self.config.grid, g.gap, g.size, g.insets, g.dots_h).content;
        let text = serde_json::json!({
            "type": "layout",
            "page": page.id,
            "size": [g.size.0, g.size.1],
            "content": [c.x, c.y, c.w, c.h],
            "gap": g.gap,
        });
        if self.told_layout.replace(text.clone()) != Some(text.clone()) {
            crate::core::web::send(&text);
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
    #[cfg(target_os = "android")]
    screen::set_ui_scale(screen::device_density());
    // desktop preview at a phone's real pixel size, e.g. 2.75
    #[cfg(not(target_os = "android"))]
    if let Some(s) = std::env::var("RUSTBOX_UI_SCALE")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        screen::set_ui_scale(s);
    }
    let mut app = App::new(opts);
    #[cfg(any(target_os = "android", target_arch = "wasm32"))]
    pace::start();
    loop {
        #[cfg(target_arch = "wasm32")]
        screen::set_ui_scale(
            macroquad::prelude::screen_width() / crate::core::manager::look().width.max(100.0),
        );
        app.frame();
        app.maybe_screenshot();
        pace::frame_done(get_time() - app.touched);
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
            ConnState::Connecting => t("p.link.connecting"),
            ConnState::Usb => t("p.link.usb"),
            ConnState::Wifi => t("p.link.wifi"),
            ConnState::Offline => t("p.link.offline"),
        }
    }
}
