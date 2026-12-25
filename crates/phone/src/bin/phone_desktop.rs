//! Desktop preview of the phone panel.
//!
//! ```text
//! phone_desktop [--agent host:port] [--key KEY] [--demo | --demo-counter] [--portrait]
//!               [--size WxH] [--data-dir DIR]
//!               [--screenshot out.png] [--after-secs N] [--tap SECS,X,Y]
//! ```

use std::path::PathBuf;

use rustbox_phone::ui::{self, AppOptions};

fn usage() -> ! {
    eprintln!(
        "usage: phone_desktop [--agent host:port] [--key KEY] [--demo | --demo-counter] [--portrait]\n\
         \x20                    [--size WxH] [--data-dir DIR] [--screenshot out.png] [--after-secs N]\n\
         \x20                    [--lang CODE] [--font system|jetbrains|sharetech|vt323] [--card-style glass|flat|outline]"
    );
    std::process::exit(2)
}

fn parse_args(args: impl Iterator<Item = String>) -> Result<AppOptions, String> {
    let mut opts = AppOptions::default();
    let mut shot: Option<PathBuf> = None;
    let mut after = 3.0;
    let mut portrait = false;
    let mut args = args;
    while let Some(a) = args.next() {
        let mut value = |name: &str| args.next().ok_or(format!("{name} needs a value"));
        match a.as_str() {
            "--agent" => {
                let v = value("--agent")?;
                let (h, p) = v.rsplit_once(':').ok_or("--agent must be host:port")?;
                let p: u16 = p.parse().map_err(|_| "bad port in --agent")?;
                opts.agent = Some((h.to_string(), p));
            }
            "--key" => opts.key = Some(value("--key")?),
            "--data-dir" => opts.data_dir = Some(PathBuf::from(value("--data-dir")?)),
            "--screenshot" => shot = Some(PathBuf::from(value("--screenshot")?)),
            "--after-secs" => {
                after = value("--after-secs")?
                    .parse()
                    .map_err(|_| "bad --after-secs")?
            }
            "--size" => {
                let v = value("--size")?;
                let (w, h) = v.split_once('x').ok_or("--size must be WxH")?;
                opts.window_size = Some((
                    w.parse().map_err(|_| "bad width")?,
                    h.parse().map_err(|_| "bad height")?,
                ));
            }
            "--demo" => opts.demo = true,
            "--demo-counter" => {
                opts.demo = true;
                opts.demo_counter = true;
            }
            "--pages" => {
                opts.demo = true;
                opts.demo_pages = value("--pages")?.split(',').map(str::to_string).collect();
            }
            "--tap" => {
                let v = value("--tap")?;
                let n: Vec<f64> = v.split(',').filter_map(|p| p.parse().ok()).collect();
                let [at, x, y] = n[..] else {
                    return Err("--tap must be seconds,x,y".into());
                };
                opts.tap = Some((at, x as f32, y as f32));
            }
            "--overview" => opts.overview = true,
            "--start-page" => opts.start_page = value("--start-page")?.parse().ok(),
            "--demo-prompt" => {
                opts.demo = true;
                opts.demo_prompt = true;
            }
            "--demo-panel" => {
                opts.demo = true;
                opts.demo_panel = true;
            }
            "--toast" => opts.demo_toast = Some(value("--toast")?),
            "--lang" => opts.lang = Some(value("--lang")?),
            "--font" => opts.font = Some(value("--font")?),
            "--card-style" => opts.card_style = Some(value("--card-style")?),
            "--portrait" => portrait = true,
            "-h" | "--help" => usage(),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    if portrait && opts.window_size.is_none() {
        opts.window_size = Some((360, 780));
    }
    opts.screenshot = shot.map(|p| (p, after));
    Ok(opts)
}

fn main() {
    let opts = match parse_args(std::env::args().skip(1)) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{e}");
            usage();
        }
    };
    macroquad::Window::from_config(ui::window_conf(&opts), ui::run(opts));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> Result<AppOptions, String> {
        parse_args(s.split_whitespace().map(String::from))
    }

    #[test]
    fn full_command_line() {
        let o = parse(
            "--agent 127.0.0.1:8767 --key abc --screenshot out.png --after-secs 2.5 --portrait",
        )
        .unwrap();
        assert_eq!(o.agent, Some(("127.0.0.1".into(), 8767)));
        assert_eq!(o.key.as_deref(), Some("abc"));
        assert_eq!(o.window_size, Some((360, 780)));
        let (p, s) = o.screenshot.unwrap();
        assert_eq!((p, s), (PathBuf::from("out.png"), 2.5));
    }

    #[test]
    fn errors() {
        assert!(parse("--agent nope").is_err());
        assert!(parse("--key").is_err());
        assert!(parse("--wat").is_err());
        assert!(parse("--size 10").is_err());
        assert!(parse("--tap 1,2").is_err());
        assert_eq!(parse("--tap 2,30,40").unwrap().tap, Some((2.0, 30.0, 40.0)));
    }
}
