//! Providers of the "weather and personal" widget group.
//!
//! * `weather:<location>` - Open-Meteo forecast (current, next hours, 7 days) for a city name, `lat,lon` or
//!   a place chosen in the editor (`<label>@<lat>,<lon>`).
//! * `air:<location>` - Open-Meteo air quality (European AQI and pollutants).
//! * `photos:<secs>|<shuffle>|<folder>` - a photo of a folder on this PC as a small JPEG (base64).
//! * `immich:<secs>|<shuffle>|<album>` - the same from an Immich album (`immich_url` / `immich_key` secrets).
//!
//! Temperatures stay in degrees Celsius; the phone converts. No API keys are needed except Immich's.

use std::collections::HashMap;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use rustbox_protocol::{parse_coords, parse_place};
use serde_json::{json, Value};

use crate::platform::{HttpClient, Provider, ProviderCtx, Registry};

/// Base URLs of the public APIs (overridable so tests can use a fake server).
#[derive(Clone)]
pub struct Endpoints {
    pub forecast: String,
    pub geocode: String,
    pub air: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Endpoints {
            forecast: "https://api.open-meteo.com/v1/forecast".into(),
            geocode: "https://geocoding-api.open-meteo.com/v1/search".into(),
            air: "https://air-quality-api.open-meteo.com/v1/air-quality".into(),
        }
    }
}

/// `location` -> (lat, lon, display name), remembered for the process lifetime.
#[derive(Default)]
struct Geo(Mutex<HashMap<String, (f64, f64, String)>>);

impl Geo {
    fn resolve(&self, http: &HttpClient, ep: &Endpoints, location: &str) -> Result<(f64, f64, String)> {
        let key = location.trim().to_lowercase();
        if let Some(hit) = self.0.lock().unwrap().get(&key) {
            return Ok(hit.clone());
        }
        let found = if let Some(p) = parse_place(location) {
            (p.lat, p.lon, p.short().to_string())
        } else if let Some((lat, lon)) = parse_coords(location) {
            (lat, lon, format!("{lat:.2}, {lon:.2}"))
        } else {
            let url = format!(
                "{}?name={}&count=1&language=en&format=json",
                ep.geocode,
                url_encode(location.trim())
            );
            let v = http.get_json(&url, &[]).context("geocoding failed")?;
            let r = v["results"]
                .get(0)
                .ok_or_else(|| anyhow!("place not found: {}", location.trim()))?;
            let name = r["name"].as_str().unwrap_or(location).to_string();
            (
                r["latitude"].as_f64().ok_or_else(|| anyhow!("bad geocoding answer"))?,
                r["longitude"].as_f64().ok_or_else(|| anyhow!("bad geocoding answer"))?,
                name,
            )
        };
        self.0.lock().unwrap().insert(key, found.clone());
        Ok(found)
    }
}

/// Cities whose name begins with `query`, for the editor's location field: `name`, `region` and
/// `country` in the language `lang` (as far as the geocoder knows it) and the coordinates.
pub fn find_places(http: &HttpClient, ep: &Endpoints, query: &str, lang: &str) -> Result<Value> {
    let query = query.trim();
    if query.chars().count() < 2 {
        return Ok(json!([]));
    }
    let url = format!(
        "{}?name={}&count=20&language={}&format=json",
        ep.geocode,
        url_encode(query),
        url_encode(lang)
    );
    let v = http.get_json(&url, &[]).context("the city search cannot be reached")?;
    let mut out: Vec<Value> = Vec::new();
    for r in v["results"].as_array().into_iter().flatten() {
        // populated places only: no mountains, stations or hotels
        let kind = r["feature_code"].as_str().unwrap_or("PPL");
        let (Some(name), Some(lat), Some(lon)) = (r["name"].as_str(), r["latitude"].as_f64(), r["longitude"].as_f64()) else {
            continue;
        };
        if kind.starts_with("PPL") {
            out.push(json!({ "name": name, "region": r["admin1"], "country": r["country"], "lat": lat, "lon": lon }));
        }
    }
    out.truncate(8);
    Ok(Value::Array(out))
}

/// Percent-encode a query value.
fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

struct Weather {
    ep: Endpoints,
    geo: Arc<Geo>,
}

impl Provider for Weather {
    fn name(&self) -> &'static str {
        "weather"
    }
    fn interval(&self, _param: Option<&str>) -> Duration {
        Duration::from_secs(10 * 60)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let location = param.ok_or_else(|| anyhow!("no location"))?;
        let (lat, lon, city) = self.geo.resolve(&ctx.http, &self.ep, location)?;
        let url = format!(
            "{}?latitude={lat}&longitude={lon}\
             &current=temperature_2m,apparent_temperature,relative_humidity_2m,weather_code,is_day,pressure_msl,wind_speed_10m,wind_direction_10m,wind_gusts_10m\
             &hourly=temperature_2m,weather_code,precipitation_probability,is_day,visibility,dew_point_2m,uv_index,pressure_msl\
             &daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max,sunrise,sunset,daylight_duration,uv_index_max\
             &wind_speed_unit=ms&timezone=auto&forecast_days=7&past_days=1",
            self.ep.forecast
        );
        let raw = ctx.http.get_json(&url, &[]).context("forecast request failed")?;
        shape_forecast(&raw, &city, lat, lon)
    }
}

/// Index of the entry of `times` that begins with the first `len` characters of `now`.
fn position(times: &Value, now: &str, len: usize) -> Option<usize> {
    let key = now.get(..len)?;
    times.as_array()?.iter().position(|t| t.as_str().is_some_and(|t| t.starts_with(key)))
}

/// Cut every array of a table (`{column: [..]}`) to `take` rows from `start`.
fn cut(table: &mut Value, start: usize, take: usize) {
    for v in table.as_object_mut().into_iter().flat_map(|t| t.values_mut()) {
        if let Some(a) = v.as_array() {
            *v = Value::Array(a.iter().skip(start).take(take).cloned().collect());
        }
    }
}

/// Keep what the widgets read: the days from today, the 26 hours from now, and of the columns that
/// are only shown for this moment (visibility, dew point, UV, pressure trend) one value in `now`.
pub fn shape_forecast(raw: &Value, city: &str, lat: f64, lon: f64) -> Result<Value> {
    let current = raw.get("current").filter(|c| c.is_object());
    let Some(current) = current else {
        bail!("no forecast in the answer");
    };
    let time = current["time"].as_str().unwrap_or("");
    let (mut hourly, mut daily) = (raw["hourly"].clone(), raw["daily"].clone());
    let hour = position(&hourly["time"], time, 13).unwrap_or(0);
    let pressure = &raw["hourly"]["pressure_msl"];
    let trend = match (pressure[hour].as_f64(), hour.checked_sub(3).and_then(|i| pressure[i].as_f64())) {
        (Some(now), Some(before)) => json!(((now - before) * 10.0).round() / 10.0),
        _ => Value::Null,
    };
    let now = json!({
        "visibility": hourly["visibility"][hour], "dew_point": hourly["dew_point_2m"][hour],
        "uv": hourly["uv_index"][hour], "pressure_trend": trend,
    });
    if let Some(h) = hourly.as_object_mut() {
        for key in ["visibility", "dew_point_2m", "uv_index", "pressure_msl"] {
            h.remove(key);
        }
    }
    cut(&mut hourly, hour, 26);
    let today = position(&daily["time"], time, 10).unwrap_or(0);
    let yesterday = today.checked_sub(1).map(|i| {
        json!({ "max": daily["temperature_2m_max"][i], "min": daily["temperature_2m_min"][i], "weather_code": daily["weather_code"][i] })
    });
    cut(&mut daily, today, usize::MAX);
    Ok(json!({
        "city": city, "lat": lat, "lon": lon,
        "utc_offset_seconds": raw["utc_offset_seconds"].as_i64().unwrap_or(0),
        "current": current, "now": now, "hourly": hourly, "daily": daily, "yesterday": yesterday,
    }))
}

struct Air {
    ep: Endpoints,
    geo: Arc<Geo>,
}

impl Provider for Air {
    fn name(&self) -> &'static str {
        "air"
    }
    fn interval(&self, _param: Option<&str>) -> Duration {
        Duration::from_secs(30 * 60)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let location = param.ok_or_else(|| anyhow!("no location"))?;
        let (lat, lon, city) = self.geo.resolve(&ctx.http, &self.ep, location)?;
        let url = format!(
            "{}?latitude={lat}&longitude={lon}&current=european_aqi,pm2_5,pm10,ozone,nitrogen_dioxide&timezone=auto",
            self.ep.air
        );
        let raw = ctx.http.get_json(&url, &[]).context("air quality request failed")?;
        let c = &raw["current"];
        if !c.is_object() {
            bail!("no air quality in the answer");
        }
        Ok(json!({
            "city": city, "aqi": c["european_aqi"], "pm2_5": c["pm2_5"], "pm10": c["pm10"],
            "ozone": c["ozone"], "no2": c["nitrogen_dioxide"],
        }))
    }
}

// ---------------------------------------------------------------- photos

/// `"30|true|C:/pics"` -> (seconds, shuffle, rest).
fn parse_photo_param(param: &str) -> Result<(u64, bool, String)> {
    let mut it = param.splitn(3, '|');
    let secs = it.next().and_then(|s| s.parse::<f64>().ok()).unwrap_or(30.0);
    let shuffle = it.next() == Some("true");
    let rest = it.next().unwrap_or("").to_string();
    if rest.is_empty() {
        bail!("no folder or album set");
    }
    Ok((secs.clamp(5.0, 3600.0) as u64, shuffle, rest))
}

fn splitmix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// Which of `n` photos is on show at `now_ms`: one slot per `secs`, in order or shuffled.
pub fn pick_index(now_ms: u64, secs: u64, shuffle: bool, n: usize) -> usize {
    let slot = now_ms / (secs * 1000);
    if shuffle {
        (splitmix(slot) % n as u64) as usize
    } else {
        (slot % n as u64) as usize
    }
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding.
pub fn base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    out
}

/// Decode any PNG/JPEG, shrink it to fit 720 px and re-encode as JPEG quality 72.
pub fn shrink_to_jpeg(bytes: &[u8]) -> Result<Vec<u8>> {
    let img = crate::picture::opaque(image::load_from_memory(bytes).context("not a readable image")?);
    let img = if img.width() > 720 || img.height() > 720 {
        img.thumbnail(720, 720)
    } else {
        img
    };
    let mut out = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(Cursor::new(&mut out), 72);
    img.to_rgb8().write_with_encoder(enc).context("cannot encode the photo")?;
    Ok(out)
}

fn photo_event(name: &str, index: usize, count: usize, jpeg: &[u8]) -> Value {
    json!({ "name": name, "index": index, "count": count, "jpeg": base64(jpeg) })
}

struct Photos;

impl Provider for Photos {
    fn name(&self) -> &'static str {
        "photos"
    }
    fn interval(&self, param: Option<&str>) -> Duration {
        Duration::from_secs(param.and_then(|p| parse_photo_param(p).ok()).map_or(30, |p| p.0))
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let (secs, shuffle, folder) = parse_photo_param(param.unwrap_or(""))?;
        let mut files: Vec<PathBuf> = std::fs::read_dir(&folder)
            .with_context(|| "the photo folder cannot be read")?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png"))
            })
            .collect();
        files.sort();
        if files.is_empty() {
            bail!("no photos in the folder");
        }
        let i = pick_index(ctx.clock.now_ms(), secs, shuffle, files.len());
        let bytes = std::fs::read(&files[i]).context("cannot read the photo")?;
        let name = files[i].file_stem().and_then(|s| s.to_str()).unwrap_or("");
        Ok(photo_event(name, i, files.len(), &shrink_to_jpeg(&bytes)?))
    }
}

/// Immich album listing cached for a few minutes: (when, asset ids and names).
type AlbumCache = Mutex<HashMap<String, (Instant, Vec<(String, String)>)>>;

struct Immich {
    cache: AlbumCache,
}

impl Immich {
    fn assets(&self, ctx: &ProviderCtx, base: &str, key: &str, album: &str) -> Result<Vec<(String, String)>> {
        let cache_key = format!("{base}|{album}");
        if let Some((at, list)) = self.cache.lock().unwrap().get(&cache_key) {
            if at.elapsed() < Duration::from_secs(600) {
                return Ok(list.clone());
            }
        }
        let h = [("x-api-key", key), ("Accept", "application/json")];
        let albums = ctx.http.get_json(&format!("{base}/api/albums"), &h).context("Immich server cannot be reached")?;
        let id = albums
            .as_array()
            .and_then(|a| {
                a.iter().find(|x| {
                    x["id"].as_str() == Some(album)
                        || x["albumName"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(album))
                })
            })
            .and_then(|a| a["id"].as_str())
            .ok_or_else(|| anyhow!("no Immich album named {album}"))?
            .to_string();
        let detail = ctx.http.get_json(&format!("{base}/api/albums/{id}"), &h).context("Immich album cannot be read")?;
        let list: Vec<(String, String)> = detail["assets"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter(|x| x["type"].as_str().unwrap_or("IMAGE") == "IMAGE")
                    .filter_map(|x| {
                        let name = x["originalFileName"].as_str().unwrap_or("");
                        let stem = name.rsplit_once('.').map_or(name, |p| p.0);
                        Some((x["id"].as_str()?.to_string(), stem.to_string()))
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.cache.lock().unwrap().insert(cache_key, (Instant::now(), list.clone()));
        Ok(list)
    }
}

impl Provider for Immich {
    fn name(&self) -> &'static str {
        "immich"
    }
    fn interval(&self, param: Option<&str>) -> Duration {
        Duration::from_secs(param.and_then(|p| parse_photo_param(p).ok()).map_or(30, |p| p.0))
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let (secs, shuffle, album) = parse_photo_param(param.unwrap_or(""))?;
        let (Some(base), Some(key)) = (ctx.secrets.get("immich_url"), ctx.secrets.get("immich_key")) else {
            bail!("Immich is not set up: store the secrets immich_url and immich_key");
        };
        let base = base.trim().trim_end_matches('/').to_string();
        if !(base.starts_with("http://") || base.starts_with("https://")) {
            bail!("immich_url must start with http:// or https://");
        }
        let list = self.assets(ctx, &base, key.trim(), &album)?;
        if list.is_empty() {
            bail!("the Immich album has no photos");
        }
        let i = pick_index(ctx.clock.now_ms(), secs, shuffle, list.len());
        let url = format!("{base}/api/assets/{}/thumbnail?size=preview", list[i].0);
        let bytes = ctx
            .http
            .get_bytes(&url, &[("x-api-key", key.trim())], 12 * 1024 * 1024)
            .context("Immich photo cannot be loaded")?;
        Ok(photo_event(&list[i].1, i, list.len(), &shrink_to_jpeg(&bytes)?))
    }
}

/// Register the group with the public endpoints.
pub fn register(reg: &mut Registry) {
    register_with(reg, Endpoints::default());
}

pub fn register_with(reg: &mut Registry, ep: Endpoints) {
    let geo = Arc::new(Geo::default());
    reg.register_provider(Box::new(Weather { ep: ep.clone(), geo: geo.clone() }));
    reg.register_provider(Box::new(Air { ep, geo }));
    reg.register_provider(Box::new(Photos));
    reg.register_provider(Box::new(Immich { cache: Mutex::new(HashMap::new()) }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{MemSecretStore, SecretStore, WidgetDataStore};
    use crate::server::ManualClock;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// Fake HTTP server: `route(path_and_query) -> (content_type, body)`; serves until dropped with the process.
    fn serve(route: impl Fn(&str) -> (&'static str, Vec<u8>) + Send + 'static) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { break };
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                let (ct, body) = route(&path);
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(head.as_bytes());
                let _ = s.write_all(&body);
            }
        });
        format!("http://{addr}")
    }

    fn ctx(dir: &std::path::Path, secrets: Arc<MemSecretStore>) -> ProviderCtx {
        ProviderCtx {
            secrets,
            data_dir: dir.into(),
            widget_data: Arc::new(WidgetDataStore::open(dir).unwrap()),
            http: HttpClient::default(),
            clock: Arc::new(ManualClock::new(95_000)),
        }
    }

    fn png_bytes(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbImage::from_fn(w, h, |x, y| image::Rgb([(x % 256) as u8, (y % 256) as u8, 90]));
        let mut out = Vec::new();
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    fn forecast_json() -> Vec<u8> {
        let times: Vec<String> = (0..48).map(|h| format!("2026-12-18T{:02}:00", h % 24)).collect();
        json!({
            "utc_offset_seconds": 7200,
            "current": { "time": "2026-12-18T10:15", "temperature_2m": -3.2, "apparent_temperature": -7.0,
                         "relative_humidity_2m": 88, "weather_code": 71, "is_day": 1 },
            "hourly": { "time": times, "temperature_2m": vec![0.5; 48], "weather_code": vec![3; 48],
                        "precipitation_probability": vec![10; 48], "is_day": vec![1; 48] },
            "daily": { "time": ["2026-12-18"], "weather_code": [71], "temperature_2m_max": [-1.0],
                       "temperature_2m_min": [-6.0], "sunrise": ["2026-12-18T09:10"], "sunset": ["2026-12-18T15:20"] }
        })
        .to_string()
        .into_bytes()
    }

    #[test]
    fn weather_geocodes_and_trims_the_forecast() {
        let base = serve(|p| {
            if p.starts_with("/geo") {
                assert!(p.contains("name=New%20York"), "{p}");
                ("application/json", br#"{"results":[{"name":"New York","latitude":40.7,"longitude":-74.0}]}"#.to_vec())
            } else {
                assert!(p.contains("latitude=40.7") && p.contains("forecast_days=7"), "{p}");
                ("application/json", forecast_json())
            }
        });
        let ep = Endpoints { forecast: format!("{base}/fc"), geocode: format!("{base}/geo"), air: format!("{base}/air") };
        let mut reg = Registry::new();
        register_with(&mut reg, ep);
        let dir = tempfile::tempdir().unwrap();
        let c = ctx(dir.path(), Arc::new(MemSecretStore::new()));
        let v = reg.provider("weather").unwrap().sample(&c, Some("New York")).unwrap();
        assert_eq!(v["city"], "New York");
        assert_eq!(v["current"]["weather_code"], 71);
        assert_eq!(v["hourly"]["time"].as_array().unwrap().len(), 26);
        assert_eq!(v["hourly"]["time"][0], "2026-12-18T10:00");
        assert_eq!(v["utc_offset_seconds"], 7200);
    }

    #[test]
    fn weather_accepts_coordinates_without_geocoding_and_reports_errors() {
        let base = serve(|p| {
            assert!(!p.starts_with("/geo"), "coordinates need no geocoder");
            ("application/json", br#"{"error":true}"#.to_vec())
        });
        let ep = Endpoints { forecast: format!("{base}/fc"), geocode: format!("{base}/geo"), air: format!("{base}/air") };
        let mut reg = Registry::new();
        register_with(&mut reg, ep);
        let dir = tempfile::tempdir().unwrap();
        let c = ctx(dir.path(), Arc::new(MemSecretStore::new()));
        let err = reg.provider("weather").unwrap().sample(&c, Some("59.4,24.7")).unwrap_err();
        assert!(err.to_string().contains("no forecast"), "{err}");
    }

    #[test]
    fn a_chosen_place_keeps_its_name_and_needs_no_geocoder() {
        let base = serve(|p| {
            assert!(p.contains("latitude=35.1") && p.contains("longitude=129.03"), "{p}");
            ("application/json", forecast_json())
        });
        let ep = Endpoints { forecast: format!("{base}/fc"), geocode: "http://127.0.0.1:1".into(), air: base };
        let mut reg = Registry::new();
        register_with(&mut reg, ep);
        let dir = tempfile::tempdir().unwrap();
        let c = ctx(dir.path(), Arc::new(MemSecretStore::new()));
        let v = reg.provider("weather").unwrap().sample(&c, Some("Пусан, Республика Корея@35.1,129.03")).unwrap();
        assert_eq!((v["city"].as_str(), v["lat"].as_f64()), (Some("Пусан"), Some(35.1)));
    }

    #[test]
    fn days_start_today_and_yesterday_is_kept_apart() {
        let times: Vec<String> = (17..20).flat_map(|d| (0..24).map(move |h| format!("2026-12-{d}T{h:02}:00"))).collect();
        let n = times.len();
        let pressure: Vec<f64> = (0..n).map(|i| 1000.0 + i as f64).collect();
        let raw = json!({
            "current": { "time": "2026-12-18T10:15", "temperature_2m": 1.0 },
            "hourly": { "time": times, "temperature_2m": vec![1.0; n], "visibility": vec![9000.0; n],
                        "dew_point_2m": vec![-7.0; n], "uv_index": vec![1.5; n], "pressure_msl": pressure },
            "daily": { "time": ["2026-12-17", "2026-12-18", "2026-12-19"], "temperature_2m_max": [8.0, 4.0, -5.0],
                       "temperature_2m_min": [-1.0, -7.0, -10.0], "weather_code": [3, 2, 0] }
        });
        let v = shape_forecast(&raw, "X", 1.0, 2.0).unwrap();
        assert_eq!(v["daily"]["temperature_2m_max"], json!([4.0, -5.0]));
        assert_eq!(v["yesterday"], json!({ "max": 8.0, "min": -1.0, "weather_code": 3 }));
        assert_eq!(v["hourly"]["time"][0], "2026-12-18T10:00");
        assert_eq!(v["hourly"]["time"].as_array().unwrap().len(), 26);
        assert_eq!(v["now"], json!({ "visibility": 9000.0, "dew_point": -7.0, "uv": 1.5, "pressure_trend": 3.0 }));
        assert!(v["hourly"].get("visibility").is_none(), "only the value of this hour is sent");
    }

    #[test]
    fn city_search_returns_towns_with_region_and_country() {
        let base = serve(|p| {
            assert!(p.contains("name=%D0%9F%D1%83%D1%81") && p.contains("language=ru"), "{p}");
            ("application/json", r#"{"results":[
                {"name":"Пусан","admin1":"Busan","country":"Республика Корея","latitude":35.1,"longitude":129.03,"feature_code":"PPLA"},
                {"name":"Busan","country":"Республика Корея","latitude":37.0,"longitude":128.0,"feature_code":"MT"}]}"#.as_bytes().to_vec())
        });
        let ep = Endpoints { forecast: String::new(), geocode: base, air: String::new() };
        let http = HttpClient::default();
        let v = find_places(&http, &ep, " Пус ", "ru").unwrap();
        assert_eq!(v, json!([{ "name": "Пусан", "region": "Busan", "country": "Республика Корея", "lat": 35.1, "lon": 129.03 }]));
        assert_eq!(find_places(&http, &ep, "П", "ru").unwrap(), json!([]), "too short to search");
    }

    #[test]
    fn air_reads_the_current_block() {
        let base = serve(|_| {
            ("application/json", br#"{"current":{"european_aqi":34,"pm2_5":6.1,"pm10":9.0,"ozone":60.0,"nitrogen_dioxide":12.0}}"#.to_vec())
        });
        let ep = Endpoints { forecast: base.clone(), geocode: base.clone(), air: format!("{base}/air") };
        let mut reg = Registry::new();
        register_with(&mut reg, ep);
        let dir = tempfile::tempdir().unwrap();
        let c = ctx(dir.path(), Arc::new(MemSecretStore::new()));
        let v = reg.provider("air").unwrap().sample(&c, Some("10.0,20.0")).unwrap();
        assert_eq!(v["aqi"], 34);
        assert_eq!(v["no2"], 12.0);
    }

    #[test]
    fn base64_matches_known_vectors() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn photo_index_rotates_by_time_slot() {
        assert_eq!(pick_index(0, 30, false, 3), 0);
        assert_eq!(pick_index(31_000, 30, false, 3), 1);
        assert_eq!(pick_index(95_000, 30, false, 3), 0);
        let a = pick_index(95_000, 30, true, 7);
        assert_eq!(a, pick_index(96_000, 30, true, 7), "same slot, same photo for every phone");
        assert!(a < 7);
    }

    #[test]
    fn folder_photos_are_shrunk_and_encoded() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a_big.png"), png_bytes(1600, 900)).unwrap();
        std::fs::write(dir.path().join("notes.txt"), "x").unwrap();
        let c = ctx(dir.path(), Arc::new(MemSecretStore::new()));
        let p = Photos;
        let param = format!("30|false|{}", dir.path().display());
        let v = p.sample(&c, Some(&param)).unwrap();
        assert_eq!(v["name"], "a_big");
        assert_eq!(v["count"], 1);
        let b64 = v["jpeg"].as_str().unwrap();
        assert!(b64.starts_with("/9j/"), "JPEG magic");
        assert!(p.sample(&c, Some("30|false|/definitely/not/here")).is_err());
        assert!(p.sample(&c, Some("30|false|")).is_err());
    }

    #[test]
    fn immich_lists_album_then_loads_the_preview() {
        let png = png_bytes(300, 200);
        let base = serve(move |p| {
            if p.starts_with("/api/albums/al1") {
                ("application/json", br#"{"assets":[{"id":"as1","type":"IMAGE","originalFileName":"holiday.jpg"},{"id":"v","type":"VIDEO"}]}"#.to_vec())
            } else if p.starts_with("/api/albums") {
                ("application/json", br#"[{"id":"al1","albumName":"Trip"}]"#.to_vec())
            } else if p.starts_with("/api/assets/as1/thumbnail") {
                ("image/png", png.clone())
            } else {
                ("text/plain", b"?".to_vec())
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let secrets = Arc::new(MemSecretStore::new());
        let c = ctx(dir.path(), secrets.clone());
        let imm = Immich { cache: Mutex::new(HashMap::new()) };
        let err = imm.sample(&c, Some("30|true|trip")).unwrap_err();
        assert!(err.to_string().contains("not set up"));
        secrets.set("immich_url", Some(format!("{base}/"))).unwrap();
        secrets.set("immich_key", Some("KEY-123".into())).unwrap();
        let v = imm.sample(&c, Some("30|true|trip")).unwrap();
        assert_eq!(v["name"], "holiday");
        assert_eq!(v["count"], 1);
        assert!(v["jpeg"].as_str().unwrap().starts_with("/9j/"));
        let err = imm.sample(&c, Some("30|true|nope")).unwrap_err();
        assert!(!err.to_string().contains("KEY-123"));
    }
}
