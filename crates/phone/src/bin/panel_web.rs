//! The panel in a browser: the editor's preview and the demo page show exactly what a phone shows,
//! because it is the same program. The page talks to it through `core/web.rs`.

#[cfg(target_arch = "wasm32")]
fn main() {
    let opts = rustbox_phone::ui::AppOptions {
        web: true,
        ..Default::default()
    };
    macroquad::Window::from_config(
        rustbox_phone::ui::window_conf(&opts),
        rustbox_phone::ui::run(opts),
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    eprintln!("only for browsers: cargo build --target wasm32-unknown-unknown --bin panel_web");
}
