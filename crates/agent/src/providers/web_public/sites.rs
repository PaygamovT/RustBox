//! `websites` (uptime check), `html` (page source) and `image` feeds.

use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};

use super::safe::{check_url, SafeHttp};
use super::split_list;
use crate::platform::{Provider, ProviderCtx, Registry};
use crate::providers::weather_personal::{base64, shrink_to_jpeg};

const MAX_SITES: usize = 12;
const IMAGE_BYTES: u64 = 8_000_000;
const HTML_BYTES: u64 = 64 * 1024;

pub fn register(reg: &mut Registry) {
    reg.register_provider(Box::new(Websites { http: SafeHttp::new(Duration::from_secs(6)) }));
    reg.register_provider(Box::new(Html { http: SafeHttp::new(Duration::from_secs(8)) }));
    reg.register_provider(Box::new(Image { http: SafeHttp::new(Duration::from_secs(8)) }));
}

// ---------------------------------------------------------------- websites

struct Websites {
    http: SafeHttp,
}

/// `Name=https://host` or a bare URL (a bare `host` gets `https://`).
fn site_spec(token: &str) -> (String, String) {
    let (name, url) = match token.split_once('=') {
        Some((n, u)) if !n.is_empty() && !u.is_empty() && !n.contains(['/', ':', '.', '?']) => {
            (Some(n.replace('_', " ")), u)
        }
        _ => (None, token),
    };
    let url = if url.contains("://") { url.to_string() } else { format!("https://{url}") };
    let name = name.unwrap_or_else(|| url.split("://").nth(1).unwrap_or(&url).trim_end_matches('/').to_string());
    (name, url)
}

fn check_site(http: &SafeHttp, name: &str, url: &str) -> Value {
    let started = Instant::now();
    let res = check_url(url).and_then(|_| http.get(url, &[("Accept", "*/*")], 4096));
    let ms = started.elapsed().as_millis() as u64;
    match res {
        // 2xx/3xx/401/403 mean "something answers"; 4xx/5xx otherwise are failures
        Ok(r) => json!({ "name": name, "url": url, "up": r.status < 400 || r.status == 401 || r.status == 403,
                         "status": r.status, "ms": ms, "error": Value::Null }),
        Err(e) => json!({ "name": name, "url": url, "up": false, "status": Value::Null, "ms": Value::Null, "error": short(&e.to_string()) }),
    }
}

fn short(s: &str) -> String {
    s.chars().take(90).collect()
}

impl Provider for Websites {
    fn name(&self) -> &'static str {
        "websites"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(60)
    }
    fn sample(&self, _: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let specs: Vec<_> = split_list(param.ok_or_else(|| anyhow!("no sites"))?)
            .iter()
            .take(MAX_SITES)
            .map(|t| site_spec(t))
            .collect();
        if specs.is_empty() {
            bail!("no sites");
        }
        let sites: Vec<Value> = std::thread::scope(|s| {
            let hs: Vec<_> = specs
                .iter()
                .map(|(n, u)| s.spawn(move || check_site(&self.http, n, u)))
                .collect();
            hs.into_iter()
                .zip(&specs)
                .map(|(h, (n, u))| h.join().unwrap_or_else(|_| json!({ "name": n, "url": u, "up": false, "error": "check failed" })))
                .collect()
        });
        Ok(json!({ "sites": sites }))
    }
}

// ---------------------------------------------------------------- html

struct Html {
    http: SafeHttp,
}

/// `<title>` of a page (first 4 KiB are enough).
fn page_title(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let Some(a) = lower.find("<title") else { return String::new() };
    let Some(b) = lower[a..].find('>').map(|b| a + b + 1) else { return String::new() };
    let end = lower[b..].find("</title").map_or(html.len().min(b + 200), |e| b + e);
    html[b..end].split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Provider for Html {
    fn name(&self) -> &'static str {
        "html"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(10 * 60)
    }
    fn sample(&self, _: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let url = param.ok_or_else(|| anyhow!("no address"))?.trim();
        let r = self.http.get(url, &[("Accept", "text/html, */*")], HTML_BYTES)?;
        if !(200..300).contains(&r.status) {
            bail!("HTTP {}", r.status);
        }
        let html = r.text();
        Ok(json!({ "url": url, "title": page_title(&html), "html": html, "truncated": r.truncated }))
    }
}

// ---------------------------------------------------------------- image

struct Image {
    http: SafeHttp,
}

/// Small stable hash so the phone knows when the picture changed.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100000001b3))
}

impl Provider for Image {
    fn name(&self) -> &'static str {
        "image"
    }
    fn interval(&self, param: Option<&str>) -> Duration {
        let minutes = param.and_then(|p| p.split('|').nth(1)).and_then(|m| m.trim().parse::<f64>().ok()).unwrap_or(0.0);
        if minutes > 0.0 {
            Duration::from_secs_f64((minutes * 60.0).clamp(5.0, 86_400.0))
        } else {
            Duration::from_secs(86_400) // "never": one fetch when the feed starts, then daily
        }
    }
    fn sample(&self, _: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let url = param.and_then(|p| p.split('|').next()).ok_or_else(|| anyhow!("no address"))?.trim();
        let r = self.http.get(url, &[("Accept", "image/png, image/jpeg, */*")], IMAGE_BYTES)?;
        if !(200..300).contains(&r.status) {
            bail!("HTTP {}", r.status);
        }
        if r.truncated {
            bail!("the image is larger than 8 MB");
        }
        let (w, h) = image::load_from_memory(&r.body)
            .map(|i| (i.width(), i.height()))
            .context("not a PNG or JPEG picture")?;
        let jpeg = shrink_to_jpeg(&r.body)?;
        Ok(json!({ "url": url, "w": w, "h": h, "key": format!("{:016x}", fnv(&jpeg)), "jpeg": base64(&jpeg) }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::web_public::testutil::{ctx, serve};

    fn png(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbImage::from_fn(w, h, |x, y| image::Rgb([(x % 256) as u8, (y % 256) as u8, 90]));
        let mut out = Vec::new();
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut std::io::Cursor::new(&mut out), image::ImageOutputFormat::Png)
            .unwrap();
        out
    }

    #[test]
    fn site_specs() {
        assert_eq!(site_spec("https://a.example/x"), ("a.example/x".into(), "https://a.example/x".into()));
        assert_eq!(site_spec("My_NAS=http://192.168.1.2:5000"), ("My NAS".into(), "http://192.168.1.2:5000".into()));
        assert_eq!(site_spec("example.com").1, "https://example.com");
    }

    #[test]
    fn websites_up_down_and_blocked() {
        let base = serve(|p, _| match p {
            "/ok" => (200, "text/html", b"hi".to_vec()),
            "/auth" => (401, "text/plain", b"no".to_vec()),
            "/missing" => (404, "text/plain", b"no".to_vec()),
            _ => (503, "text/plain", b"down".to_vec()),
        });
        let dir = tempfile::tempdir().unwrap();
        let p = Websites { http: SafeHttp::new(Duration::from_secs(5)) };
        let spec = format!("Good={base}/ok Auth={base}/auth {base}/missing Bad={base}/x http://169.254.169.254/latest file:///etc/passwd");
        let d = p.sample(&ctx(dir.path()), Some(&spec)).unwrap();
        let s = d["sites"].as_array().unwrap();
        let up: Vec<bool> = s.iter().map(|x| x["up"].as_bool().unwrap()).collect();
        assert_eq!(up, [true, true, false, false, false, false]);
        assert_eq!((s[0]["status"].as_i64(), s[0]["name"].as_str()), (Some(200), Some("Good")));
        assert!(s[0]["ms"].as_u64().is_some());
        assert_eq!(s[3]["status"].as_i64(), Some(503));
        assert!(s[4]["error"].is_string() && s[4]["status"].is_null());
        assert!(s[5]["error"].is_string());
        assert!(p.sample(&ctx(dir.path()), Some(" ")).is_err());
        // connection refused is "down", not an error of the whole feed
        let d = p.sample(&ctx(dir.path()), Some("http://127.0.0.1:1/")).unwrap();
        assert_eq!(d["sites"][0]["up"], false);
    }

    #[test]
    fn html_source_and_title() {
        let base = serve(|_, _| (200, "text/html", b"<html><head><title> My\n page </title></head><body>x</body></html>".to_vec()));
        let dir = tempfile::tempdir().unwrap();
        let d = Html { http: SafeHttp::new(Duration::from_secs(5)) }.sample(&ctx(dir.path()), Some(&base)).unwrap();
        assert_eq!(d["title"], "My page");
        assert!(d["html"].as_str().unwrap().contains("<body>"));
        assert!(Html { http: SafeHttp::new(Duration::from_secs(5)) }.sample(&ctx(dir.path()), Some("http://169.254.169.254/")).is_err());
    }

    #[test]
    fn image_is_shrunk_and_keyed() {
        let big = png(1600, 900);
        let base = serve(move |p, _| if p == "/p.png" { (200, "image/png", big.clone()) } else { (200, "text/plain", b"not an image".to_vec()) });
        let dir = tempfile::tempdir().unwrap();
        let p = Image { http: SafeHttp::new(Duration::from_secs(5)) };
        let d = p.sample(&ctx(dir.path()), Some(&format!("{base}/p.png|0"))).unwrap();
        assert_eq!((d["w"].as_u64(), d["h"].as_u64()), (Some(1600), Some(900)));
        let jpeg = crate::providers::weather_personal::base64(&[]);
        assert!(jpeg.is_empty() && d["jpeg"].as_str().unwrap().len() > 100);
        assert_eq!(d["key"].as_str().unwrap().len(), 16);
        assert!(p.sample(&ctx(dir.path()), Some(&format!("{base}/x.txt|0"))).is_err());
        assert_eq!(p.interval(Some("u|0")), Duration::from_secs(86_400));
        assert_eq!(p.interval(Some("u|2")), Duration::from_secs(120));
    }
}
