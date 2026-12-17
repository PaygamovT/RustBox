//! `jellyfin` (now playing, continue watching, latest, small posters) and `camera`
//! (a still picture from a snapshot or MJPEG URL, re-encoded small).

use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use serde_json::{json, Map, Value};

use super::net::{base64, parts, require_secret, url_encode, Net, Target};
use crate::platform::{Provider, ProviderCtx, Registry};

const MAX_POSTER: u64 = 80 * 1024;
const MAX_FRAME_IN: usize = 2 * 1024 * 1024;

#[derive(Default)]
struct Posters(Mutex<HashMap<String, String>>);

struct Jellyfin {
    net: Net,
    posters: Posters,
}

impl Jellyfin {
    fn poster(&self, base: &str, key: &str, id: &str) -> Option<String> {
        if let Some(p) = self.posters.0.lock().unwrap().get(id) {
            return Some(p.clone());
        }
        let url = format!("{base}/Items/{}/Images/Primary?maxHeight=200&quality=70", url_encode(id));
        let bytes = self.net.get(&url, &[("X-Emby-Token", key)], MAX_POSTER).ok()?;
        let b = base64(&bytes);
        let mut m = self.posters.0.lock().unwrap();
        if m.len() >= 64 {
            m.clear();
        }
        m.insert(id.to_string(), b.clone());
        Some(b)
    }
}

fn item(v: &Value) -> Value {
    let ticks = |k: &str| v[k].as_f64().unwrap_or(0.0);
    let runtime = ticks("RunTimeTicks");
    let pos = v["UserData"]["PlaybackPositionTicks"].as_f64().unwrap_or(0.0);
    json!({
        "id": v["Id"].as_str().unwrap_or(""),
        "name": v["Name"].as_str().unwrap_or(""),
        "series": v["SeriesName"].as_str(),
        "year": v["ProductionYear"],
        "type": v["Type"].as_str().unwrap_or(""),
        "progress": if runtime > 0.0 { (pos / runtime).clamp(0.0, 1.0) } else { 0.0 },
        "has_poster": v["ImageTags"]["Primary"].is_string(),
    })
}

impl Provider for Jellyfin {
    fn name(&self) -> &'static str {
        "jellyfin"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(15)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let p = parts(param, 3)?;
        let t = Target::parse(p[0])?;
        let base = t.clean_url().trim_end_matches('/').to_string();
        let key = require_secret(&ctx.secrets, p[1])?;
        let limit: usize = p[2].trim().parse::<usize>().unwrap_or(8).clamp(1, 12);
        let h = [("X-Emby-Token", key.as_str())];
        let sessions = self.net.get_json(&format!("{base}/Sessions"), &h)?;
        let playing: Vec<Value> = sessions
            .as_array()
            .into_iter()
            .flatten()
            .filter(|s| s["NowPlayingItem"].is_object())
            .take(4)
            .map(|s| {
                let mut i = item(&s["NowPlayingItem"]);
                i["user"] = json!(s["UserName"].as_str().unwrap_or(""));
                i["device"] = json!(s["DeviceName"].as_str().unwrap_or(""));
                i["paused"] = json!(s["PlayState"]["IsPaused"].as_bool().unwrap_or(false));
                let rt = s["NowPlayingItem"]["RunTimeTicks"].as_f64().unwrap_or(0.0);
                let pos = s["PlayState"]["PositionTicks"].as_f64().unwrap_or(0.0);
                i["progress"] = json!(if rt > 0.0 { (pos / rt).clamp(0.0, 1.0) } else { 0.0 });
                i
            })
            .collect();
        let users = self.net.get_json(&format!("{base}/Users"), &h)?;
        let uid = users
            .as_array()
            .into_iter()
            .flatten()
            .find(|u| !u["Policy"]["IsDisabled"].as_bool().unwrap_or(false))
            .and_then(|u| u["Id"].as_str().map(str::to_string))
            .ok_or_else(|| anyhow!("no user on the server"))?;
        let resume = self.net.get_json(&format!("{base}/Users/{uid}/Items/Resume?Limit={limit}&MediaTypes=Video&Fields=ProductionYear"), &h)?;
        let resume: Vec<Value> = resume["Items"].as_array().into_iter().flatten().take(limit).map(item).collect();
        let latest = self.net.get_json(&format!("{base}/Users/{uid}/Items/Latest?Limit={limit}&Fields=ProductionYear"), &h)?;
        let latest: Vec<Value> = latest.as_array().into_iter().flatten().take(limit).map(item).collect();
        let mut posters = Map::new();
        for i in playing.iter().chain(&resume).chain(&latest) {
            let id = i["id"].as_str().unwrap_or("");
            if i["has_poster"] == true && !id.is_empty() && !posters.contains_key(id) && posters.len() < 24 {
                if let Some(b) = self.poster(&base, &key, id) {
                    posters.insert(id.to_string(), Value::String(b));
                }
            }
        }
        Ok(json!({ "playing": playing, "resume": resume, "latest": latest, "posters": posters }))
    }
}

// ---------------------------------------------------------------- camera

struct Camera {
    net: Net,
}

/// First complete JPEG (SOI..EOI) inside `buf`.
pub fn find_jpeg(buf: &[u8]) -> Option<&[u8]> {
    let s = buf.windows(3).position(|w| w == [0xFF, 0xD8, 0xFF])?;
    let e = buf[s + 2..].windows(2).position(|w| w == [0xFF, 0xD9])? + s + 2 + 2;
    Some(&buf[s..e])
}

fn shrink(jpeg: &[u8]) -> Result<(Vec<u8>, u32, u32)> {
    let img = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg).map_err(|_| anyhow!("the picture is not a valid JPEG"))?;
    let img = if img.width() > 640 || img.height() > 480 { img.thumbnail(640, 480) } else { img };
    let (w, h) = (img.width(), img.height());
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(Cursor::new(&mut out), 60)
        .encode_image(&img.to_rgb8())
        .map_err(|_| anyhow!("cannot encode the picture"))?;
    Ok((out, w, h))
}

impl Provider for Camera {
    fn name(&self) -> &'static str {
        "camera"
    }
    fn interval(&self, param: Option<&str>) -> Duration {
        let secs = param.and_then(|p| p.split('|').next()).and_then(|s| s.trim().parse::<u64>().ok()).unwrap_or(1);
        Duration::from_secs(secs.clamp(1, 60))
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let p = parts(param, 2)?;
        let url = match p[1].trim().strip_prefix("secret:") {
            Some(name) => require_secret(&ctx.secrets, name)?,
            None => p[1].trim().to_string(),
        };
        let resp = self.net.open(&url, &[("Accept", "image/jpeg, multipart/x-mixed-replace, */*")])?;
        let ctype = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
        let mut resp = resp;
        let mut reader = resp.body_mut().as_reader().take(MAX_FRAME_IN as u64);
        let mut buf = Vec::new();
        let frame: Vec<u8> = if ctype.contains("multipart") {
            let mut chunk = [0u8; 8192];
            loop {
                let n = reader.read(&mut chunk).map_err(|_| anyhow!("the stream was interrupted"))?;
                if n == 0 {
                    bail!("no picture in the stream");
                }
                buf.extend_from_slice(&chunk[..n]);
                if let Some(j) = find_jpeg(&buf) {
                    break j.to_vec();
                }
            }
        } else {
            reader.read_to_end(&mut buf).map_err(|_| anyhow!("cannot read the picture"))?;
            if buf.len() >= MAX_FRAME_IN {
                bail!("the picture is too large");
            }
            if ctype.starts_with("image/") && !ctype.contains("jpeg") {
                bail!("only JPEG pictures are supported");
            }
            buf
        };
        let (small, w, h) = shrink(&frame)?;
        Ok(json!({ "jpeg": base64(&small), "w": w, "h": h, "t": ctx.clock.now_ms() }))
    }
}

pub fn register(reg: &mut Registry) {
    let net = Net::default();
    reg.register_provider(Box::new(Jellyfin { net: net.clone(), posters: Posters::default() }));
    reg.register_provider(Box::new(Camera { net }));
}

#[cfg(test)]
mod tests {
    use super::super::testutil::*;
    use super::*;
    use crate::platform::{MemSecretStore, SecretStore};
    use std::sync::Arc;

    fn setup() -> (Registry, crate::platform::ProviderCtx, tempfile::TempDir, Arc<MemSecretStore>) {
        let dir = tempfile::tempdir().unwrap();
        let secrets = Arc::new(MemSecretStore::new());
        let c = ctx(dir.path(), secrets.clone());
        let mut reg = Registry::new();
        register(&mut reg);
        (reg, c, dir, secrets)
    }

    #[test]
    fn jellyfin_sections_and_posters() {
        let poster = jpeg(20, 30);
        let base = serve(move |r| {
            if r.header("x-emby-token") != Some("apikey") {
                return status(401);
            }
            let p = r.path.split('?').next().unwrap();
            match p {
                "/Sessions" => json(json!([
                    {"UserName": "ann", "DeviceName": "TV", "PlayState": {"PositionTicks": 50, "IsPaused": true}, "NowPlayingItem": {"Id": "m1", "Name": "Movie", "RunTimeTicks": 100, "Type": "Movie", "ImageTags": {"Primary": "t"}}},
                    {"UserName": "idle"}
                ])),
                "/Users" => json(json!([{"Id": "u0", "Policy": {"IsDisabled": true}}, {"Id": "u1", "Policy": {}}])),
                "/Users/u1/Items/Resume" => json(json!({"Items": [{"Id": "e1", "Name": "Ep 3", "SeriesName": "Show", "Type": "Episode", "RunTimeTicks": 200, "UserData": {"PlaybackPositionTicks": 50}, "ImageTags": {}}]})),
                "/Users/u1/Items/Latest" => json(json!([{"Id": "m1", "Name": "Movie", "ProductionYear": 2024, "Type": "Movie", "ImageTags": {"Primary": "t"}}])),
                "/Items/m1/Images/Primary" => Resp { status: 200, content_type: "image/jpeg", body: poster.clone() },
                _ => status(404),
            }
        });
        let (reg, c, _d, s) = setup();
        s.set("jf", Some("apikey".into())).unwrap();
        let v = reg.provider("jellyfin").unwrap().sample(&c, Some(&format!("{base}|jf|8"))).unwrap();
        assert_eq!(v["playing"].as_array().unwrap().len(), 1);
        assert_eq!((v["playing"][0]["progress"].as_f64(), v["playing"][0]["paused"].as_bool()), (Some(0.5), Some(true)));
        assert_eq!(v["resume"][0]["progress"], 0.25);
        assert_eq!(v["latest"][0]["year"], 2024);
        assert_eq!(v["posters"].as_object().unwrap().len(), 1, "one poster shared by two sections");
        assert!(v["posters"]["m1"].as_str().unwrap().starts_with("/9j/"));
        assert!(reg.provider("jellyfin").unwrap().sample(&c, Some(&format!("{base}|nokey|8"))).is_err());
    }

    #[test]
    fn camera_snapshot_and_mjpeg() {
        let frame = jpeg(800, 600);
        let f2 = frame.clone();
        let snap = serve(move |_| Resp { status: 200, content_type: "image/jpeg", body: f2.clone() });
        let mut stream = b"--frame\r\nContent-Type: image/jpeg\r\n\r\n".to_vec();
        stream.extend_from_slice(&frame);
        stream.extend_from_slice(b"\r\n--frame\r\n");
        let mjpeg = serve(move |_| Resp { status: 200, content_type: "multipart/x-mixed-replace; boundary=frame", body: stream.clone() });
        let notjpeg = serve(|_| Resp { status: 200, content_type: "text/html", body: b"<html>".to_vec() });
        let (reg, c, _d, s) = setup();
        let p = reg.provider("camera").unwrap();
        assert_eq!(p.interval(Some("5|x")), Duration::from_secs(5));
        assert_eq!(p.interval(Some("0|x")), Duration::from_secs(1));
        for url in [&snap, &mjpeg] {
            let v = p.sample(&c, Some(&format!("1|{url}/cam"))).unwrap();
            assert_eq!((v["w"].as_u64(), v["h"].as_u64()), (Some(640), Some(480)));
            assert!(v["jpeg"].as_str().unwrap().starts_with("/9j/"));
        }
        assert!(p.sample(&c, Some(&format!("1|{notjpeg}/"))).is_err());
        // the address (with credentials) can live in a secret
        s.set("cam", Some(format!("{snap}/stream"))).unwrap();
        assert!(p.sample(&c, Some("1|secret:cam")).is_ok());
        assert!(p.sample(&c, Some("1|secret:none")).unwrap_err().to_string().contains("not set"));
        // metadata endpoints are refused before any connection
        assert!(p.sample(&c, Some("1|http://169.254.169.254/latest")).unwrap_err().to_string().contains("not allowed"));
    }

    #[test]
    fn jpeg_search() {
        let j = jpeg(8, 8);
        let mut buf = b"junk--".to_vec();
        buf.extend_from_slice(&j);
        buf.extend_from_slice(b"tail");
        assert_eq!(find_jpeg(&buf).unwrap(), &j[..]);
        assert!(find_jpeg(&buf[..buf.len() - 20]).is_none());
    }
}
