//! Internet radio: plays the stations configured in the widget (`Name|http(s)://stream`) on the PC.
//! A request can only start a station that is in the widget's current options; one station at a time.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use rustbox_protocol::Widget;
use serde_json::{json, Value};

use super::audio::{Playback, Source};
use super::soundboard::Starter;
use super::{opt_f64, opt_lines, opt_str, require_kind, unsupported, Throttle, SUPPORTED};
use crate::platform::{ActionHandler, Provider, ProviderCtx, Registry};
use crate::providers::web_accounts::net::Target;

#[derive(Debug, Clone, PartialEq)]
pub struct Station {
    pub name: String,
    pub url: String,
}

/// `Name|url` lines; a bare url is named after its host. Only http(s) urls count.
pub fn parse_stations(lines: &[String]) -> Vec<Station> {
    lines
        .iter()
        .filter_map(|l| {
            let (name, url) = l.split_once('|').map_or(("", l.as_str()), |(n, u)| (n.trim(), u.trim()));
            let t = Target::parse(url).ok()?;
            let name = if name.is_empty() { t.host.clone() } else { name.to_string() };
            Some(Station { name, url: url.to_string() })
        })
        .collect()
}

pub struct Radio {
    current: Mutex<Option<(String, Playback)>>,
    gap: Throttle,
    start: Box<Starter>,
}

impl Radio {
    pub fn new(start: Box<Starter>) -> Radio {
        Radio { current: Mutex::new(None), gap: Throttle::default(), start }
    }

    pub fn feed(&self) -> Value {
        if !SUPPORTED {
            return unsupported();
        }
        let g = self.current.lock().unwrap_or_else(|e| e.into_inner());
        match g.as_ref() {
            None => json!({ "supported": true, "playing": null, "status": "stopped", "error": null }),
            Some((name, p)) => {
                let st = p.state();
                json!({ "supported": true, "playing": name, "status": st.status, "error": st.error })
            }
        }
    }

    pub fn play(&self, w: &Widget, name: &str) -> Result<()> {
        self.gap.check("radio", Duration::from_millis(500))?;
        let stations = parse_stations(&opt_lines(w, "stations"));
        let ids = opt_lines(w, "ids");
        let st = stations
            .iter()
            .find(|s| s.name == name && (ids.is_empty() || ids.iter().any(|i| i.eq_ignore_ascii_case(&s.name))))
            .ok_or_else(|| anyhow!("that station is not configured"))?;
        let vol = (opt_f64(w, "volume", 70.0).clamp(0.0, 100.0) / 100.0) as f32;
        let p = (self.start)(Source::Url(st.url.clone()), opt_str(w, "device"), vol);
        if let Some((_, old)) = self.current.lock().unwrap_or_else(|e| e.into_inner()).replace((st.name.clone(), p)) {
            old.stop();
        }
        Ok(())
    }

    pub fn stop(&self) {
        if let Some((_, p)) = self.current.lock().unwrap_or_else(|e| e.into_inner()).take() {
            p.stop();
        }
    }
}

struct Feed(Arc<Radio>);
impl Provider for Feed {
    fn name(&self) -> &'static str {
        "radio"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(1)
    }
    fn sample(&self, _: &ProviderCtx, _: Option<&str>) -> Result<Value> {
        Ok(self.0.feed())
    }
}

struct Actions(Arc<Radio>);
impl ActionHandler for Actions {
    fn actions(&self) -> &'static [&'static str] {
        &["radio.play", "radio.stop"]
    }
    fn handle(&self, _: &ProviderCtx, w: &Widget, action: &str, args: &Value) -> Result<Value> {
        require_kind(w, &["radio"])?;
        if !SUPPORTED {
            bail!("radio playback is only supported on Windows");
        }
        match action {
            "radio.play" => self.0.play(w, args["name"].as_str().unwrap_or(""))?,
            _ => self.0.stop(),
        }
        Ok(Value::Null)
    }
}

pub fn register(reg: &mut Registry) {
    let r = Arc::new(Radio::new(Box::new(|s, dev, vol| Playback::start(s, dev, vol))));
    reg.register_provider(Box::new(Feed(r.clone())));
    reg.register_action_handler(Box::new(Actions(r)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::web_accounts::testutil::widget;

    #[test]
    fn parses_station_lines() {
        let s = parse_stations(&[
            "Jazz|http://radio.example/jazz.mp3".into(),
            "https://x.example:8000/live".into(),
            "bad|ftp://x".into(),
            "|".into(),
            "No url".into(),
        ]);
        assert_eq!(
            s,
            vec![
                Station { name: "Jazz".into(), url: "http://radio.example/jazz.mp3".into() },
                Station { name: "x.example".into(), url: "https://x.example:8000/live".into() }
            ]
        );
    }

    #[test]
    fn plays_only_configured_stations_and_honours_the_filter() {
        let calls = Arc::new(Mutex::new(Vec::<(String, f32)>::new()));
        let c2 = calls.clone();
        let r = Radio::new(Box::new(move |s, _, vol| {
            let Source::Url(u) = s else { panic!("url expected") };
            c2.lock().unwrap().push((u, vol));
            Playback::idle()
        }));
        let w = widget(
            "radio",
            json!({ "stations": ["Jazz|http://radio.example/j", "Rock|http://radio.example/r"], "ids": ["rock"], "volume": 30 }),
        );
        assert!(r.play(&w, "Jazz").is_err(), "filtered out");
        std::thread::sleep(Duration::from_millis(550));
        assert!(r.play(&w, "http://evil.example/x").is_err(), "urls cannot be passed directly");
        std::thread::sleep(Duration::from_millis(550));
        r.play(&w, "Rock").unwrap();
        assert_eq!(calls.lock().unwrap().as_slice(), [("http://radio.example/r".into(), 0.3)]);
        assert_eq!(r.feed()["playing"], if SUPPORTED { json!("Rock") } else { Value::Null });
        r.stop();
        if SUPPORTED {
            assert_eq!(r.feed()["status"], "stopped");
        }
    }
}
