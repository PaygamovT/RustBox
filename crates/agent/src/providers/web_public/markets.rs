//! `stocks`, `crypto` and `exchange` feeds.

use std::collections::{BTreeMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};

use super::{round, split_list, thin, url_encode, Endpoints, BROWSER_UA};
use crate::platform::{Provider, ProviderCtx, Registry};

const UA: &[(&str, &str)] = &[("User-Agent", BROWSER_UA), ("Accept", "application/json")];

pub fn register(reg: &mut Registry, ep: Endpoints) {
    reg.register_provider(Box::new(Stocks { ep: ep.clone() }));
    reg.register_provider(Box::new(Crypto { ep: ep.clone() }));
    reg.register_provider(Box::new(Exchange { ep, supported: Mutex::new(None) }));
}

// ---------------------------------------------------------------- stocks

struct Stocks {
    ep: Endpoints,
}

fn quote(symbol: &str, name: &str, price: f64, prev: Option<f64>, currency: &str, state: &str, series: Vec<f64>) -> Value {
    let (change, pct) = match prev {
        Some(p) if p != 0.0 => (Some(round(price - p, 4)), Some(round((price - p) / p * 100.0, 3))),
        _ => (None, None),
    };
    json!({
        "symbol": symbol, "name": name, "price": round(price, 4), "prev": prev.map(|p| round(p, 4)),
        "change": change, "pct": pct, "currency": currency, "state": state,
        "series": series.iter().map(|x| round(*x, 4)).collect::<Vec<_>>(),
    })
}

/// `sh600519`, `sz000001`, `bj430047`, `hk00700`.
fn is_tencent(s: &str) -> bool {
    let l = s.to_ascii_lowercase();
    let digits = l.get(2..).unwrap_or("");
    ["sh", "sz", "bj", "hk"].iter().any(|p| l.starts_with(p))
        && (5..=6).contains(&digits.len())
        && digits.bytes().all(|b| b.is_ascii_digit())
}

fn valid_symbol(s: &str) -> bool {
    !s.is_empty() && s.len() <= 20 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-.^=_".contains(&b))
}

/// Parse a Yahoo `v8/finance/chart` answer.
pub fn parse_yahoo(v: &Value, symbol: &str) -> Result<Value> {
    let Some(r) = v["chart"]["result"].get(0).filter(|r| r.is_object()) else {
        let why = v["chart"]["error"]["description"].as_str().unwrap_or("unknown symbol");
        bail!("{why}");
    };
    let meta = &r["meta"];
    let price = meta["regularMarketPrice"].as_f64().ok_or_else(|| anyhow!("no price"))?;
    let prev = meta["chartPreviousClose"].as_f64().or_else(|| meta["previousClose"].as_f64());
    let name = meta["shortName"].as_str().or_else(|| meta["longName"].as_str()).unwrap_or(symbol);
    let closes: Vec<f64> = r["indicators"]["quote"][0]["close"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_f64).collect())
        .unwrap_or_default();
    Ok(quote(
        meta["symbol"].as_str().unwrap_or(symbol),
        name,
        price,
        prev,
        meta["currency"].as_str().unwrap_or(""),
        meta["marketState"].as_str().unwrap_or(""),
        thin(&closes, 78),
    ))
}

/// Parse one `v_sh600519="1~name~code~price~prev~..."` line of qt.gtimg.cn (the body is GBK; the
/// name is dropped when it does not decode to readable text).
pub fn parse_tencent(text: &str, symbol: &str) -> Result<Value> {
    let start = text.find("=\"").ok_or_else(|| anyhow!("unknown symbol"))? + 2;
    let end = text[start..].find('"').map_or(text.len(), |e| start + e);
    let f: Vec<&str> = text[start..end].split('~').collect();
    let num = |i: usize| f.get(i).and_then(|s| s.trim().parse::<f64>().ok());
    let price = num(3).filter(|p| *p > 0.0).ok_or_else(|| anyhow!("no price"))?;
    let readable = |n: &str| !n.is_empty() && n.chars().all(|c| c.is_ascii_graphic() || c == ' ' || (c as u32 >= 0x3000 && c != '\u{FFFD}'));
    let name = f.get(1).copied().filter(|n| readable(n)).unwrap_or(symbol);
    let currency = if symbol.to_ascii_lowercase().starts_with("hk") { "HKD" } else { "CNY" };
    Ok(quote(symbol, name, price, num(4), currency, "", Vec::new()))
}

/// Closing prices of `data.<sym>.data.data` = `["0930 10.5 100 1050", ...]`.
pub fn parse_tencent_minutes(v: &Value, symbol: &str) -> Vec<f64> {
    v["data"][symbol]["data"]["data"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|l| l.as_str()?.split_whitespace().nth(1)?.parse::<f64>().ok())
                .collect()
        })
        .unwrap_or_default()
}

fn fetch_quote(ctx: &ProviderCtx, ep: &Endpoints, sym: &str) -> Result<Value> {
    if is_tencent(sym) {
        let code = sym.to_ascii_lowercase();
        let body = ctx.http.get_text(&format!("{}{}", ep.tencent_quote, code), UA)?;
        let mut q = parse_tencent(&body, &code)?;
        if let Ok(m) = ctx.http.get_json(&format!("{}{}", ep.tencent_minute, code), UA) {
            let series = thin(&parse_tencent_minutes(&m, &code), 78);
            q["series"] = json!(series);
        }
        return Ok(q);
    }
    let url = format!("{}/v8/finance/chart/{}?range=1d&interval=5m", ep.yahoo, url_encode(sym));
    parse_yahoo(&ctx.http.get_json(&url, UA)?, sym)
}

impl Provider for Stocks {
    fn name(&self) -> &'static str {
        "stocks"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(30)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let syms: Vec<String> = split_list(param.ok_or_else(|| anyhow!("no symbols"))?).into_iter().take(12).collect();
        if syms.is_empty() {
            bail!("no symbols");
        }
        let results: Vec<Result<Value>> = std::thread::scope(|s| {
            let hs: Vec<_> = syms
                .iter()
                .map(|sym| {
                    s.spawn(move || {
                        if !valid_symbol(sym) {
                            bail!("invalid symbol");
                        }
                        fetch_quote(ctx, &self.ep, sym)
                    })
                })
                .collect();
            hs.into_iter().map(|h| h.join().unwrap_or_else(|_| Err(anyhow!("worker failed")))).collect()
        });
        if results.iter().all(Result::is_err) {
            bail!("{}", results[0].as_ref().err().unwrap());
        }
        let quotes: Vec<Value> = syms
            .iter()
            .zip(results)
            .map(|(sym, r)| r.unwrap_or_else(|e| json!({ "symbol": sym, "error": e.to_string() })))
            .collect();
        Ok(json!({ "quotes": quotes }))
    }
}

// ---------------------------------------------------------------- crypto

struct Crypto {
    ep: Endpoints,
}

/// Shape a CoinGecko `coins/markets` answer in the order of `ids`.
pub fn shape_coins(raw: &Value, ids: &[String], currency: &str) -> Value {
    let arr = raw.as_array().cloned().unwrap_or_default();
    let mut coins = Vec::new();
    let mut missing = Vec::new();
    for id in ids {
        match arr.iter().find(|c| c["id"].as_str() == Some(id)) {
            Some(c) => {
                let spark: Vec<f64> = c["sparkline_in_7d"]["price"]
                    .as_array()
                    .map(|a| a.iter().filter_map(Value::as_f64).collect())
                    .unwrap_or_default();
                coins.push(json!({
                    "id": id,
                    "symbol": c["symbol"].as_str().unwrap_or("").to_uppercase(),
                    "name": c["name"].as_str().unwrap_or(id),
                    "price": c["current_price"],
                    "change_24h": c["price_change_percentage_24h_in_currency"].as_f64()
                        .or_else(|| c["price_change_percentage_24h"].as_f64()).map(|x| round(x, 2)),
                    "spark": thin(&spark, 56).iter().map(|x| round(*x, 6)).collect::<Vec<_>>(),
                }));
            }
            None => missing.push(id.clone()),
        }
    }
    json!({ "currency": currency, "coins": coins, "missing": missing })
}

impl Provider for Crypto {
    fn name(&self) -> &'static str {
        "crypto"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(5 * 60)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let (cur, coins) = param.and_then(|p| p.split_once('|')).ok_or_else(|| anyhow!("no coins"))?;
        let cur = cur.trim().to_ascii_lowercase();
        if cur.len() < 3 || cur.len() > 5 || !cur.bytes().all(|b| b.is_ascii_lowercase()) {
            bail!("bad currency");
        }
        let ids: Vec<String> = split_list(coins)
            .into_iter()
            .map(|c| c.to_ascii_lowercase())
            .filter(|c| c.len() <= 40 && c.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)))
            .take(20)
            .collect();
        if ids.is_empty() {
            bail!("no coins");
        }
        let url = format!(
            "{}/api/v3/coins/markets?vs_currency={cur}&ids={}&sparkline=true&price_change_percentage=24h",
            self.ep.coingecko,
            ids.join(",")
        );
        let raw = ctx.http.get_json(&url, UA)?;
        if !raw.is_array() {
            bail!("{}", raw["status"]["error_message"].as_str().unwrap_or("unexpected answer"));
        }
        Ok(shape_coins(&raw, &ids, &cur))
    }
}

// ---------------------------------------------------------------- exchange

struct Exchange {
    ep: Endpoints,
    /// Currency codes Frankfurter knows (fetched once).
    supported: Mutex<Option<HashSet<String>>>,
}

fn currency_code(s: &str) -> Option<String> {
    (s.len() == 3 && s.bytes().all(|b| b.is_ascii_alphabetic())).then(|| s.to_ascii_uppercase())
}

/// Turn a Frankfurter time series (`rates: {date: {CUR: v}}`) into per-currency rate, previous
/// rate and trend (last 30 days).
pub fn shape_rates(raw: &Value, codes: &[String]) -> Result<(String, Vec<Value>)> {
    let by_date: BTreeMap<&String, &Value> = raw["rates"].as_object().map(|o| o.iter().collect()).unwrap_or_default();
    let (date, _) = by_date.iter().next_back().ok_or_else(|| anyhow!("no rates"))?;
    let mut out = Vec::new();
    for code in codes {
        let series: Vec<f64> = by_date.values().filter_map(|d| d[code.as_str()].as_f64()).collect();
        let Some(&rate) = series.last() else { continue };
        let prev = series.len().checked_sub(2).map(|i| series[i]);
        let trend: Vec<f64> = series[series.len().saturating_sub(30)..].to_vec();
        out.push(rate_json(code, rate, prev, &trend, "ecb"));
    }
    Ok(((*date).clone(), out))
}

fn rate_json(code: &str, rate: f64, prev: Option<f64>, trend: &[f64], source: &str) -> Value {
    let pct = prev.filter(|p| *p != 0.0).map(|p| round((rate - p) / p * 100.0, 3));
    json!({ "code": code, "rate": round(rate, 6), "prev": prev.map(|p| round(p, 6)), "change_pct": pct,
            "trend": trend.iter().map(|x| round(*x, 6)).collect::<Vec<_>>(), "source": source })
}

/// RUB per one `base` from the CBR daily file, and the previous value.
pub fn cbr_rub_per(raw: &Value, base: &str) -> Option<(f64, f64)> {
    if base == "RUB" {
        return Some((1.0, 1.0));
    }
    let v = &raw["Valute"][base];
    let nominal = v["Nominal"].as_f64().filter(|n| *n > 0.0)?;
    Some((v["Value"].as_f64()? / nominal, v["Previous"].as_f64()? / nominal))
}

impl Exchange {
    fn supported(&self, ctx: &ProviderCtx) -> Result<HashSet<String>> {
        if let Some(s) = self.supported.lock().unwrap().clone() {
            return Ok(s);
        }
        let v = ctx.http.get_json(&format!("{}/v1/currencies", self.ep.frankfurter), UA)?;
        let set: HashSet<String> = v.as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default();
        if set.is_empty() {
            bail!("no currency list");
        }
        *self.supported.lock().unwrap() = Some(set.clone());
        Ok(set)
    }
}

impl Provider for Exchange {
    fn name(&self) -> &'static str {
        "exchange"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(3600)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let mut parts = param.ok_or_else(|| anyhow!("no currencies"))?.split('|');
        let base = parts.next().and_then(|b| currency_code(b.trim())).ok_or_else(|| anyhow!("bad base currency"))?;
        let wanted: Vec<String> = split_list(parts.next().unwrap_or(""))
            .iter()
            .filter_map(|s| currency_code(s))
            .filter(|c| *c != base)
            .take(12)
            .collect();
        let cbr = parts.next() == Some("true");
        if wanted.is_empty() {
            bail!("no currencies");
        }
        let known = self.supported(ctx)?;
        let (mut ecb, mut unsupported): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
        let mut cbr_codes = Vec::new();
        for c in &wanted {
            if known.contains(c) {
                ecb.push(c.clone());
            } else if cbr && c == "RUB" {
                cbr_codes.push(c.clone());
            } else {
                unsupported.push(c.clone());
            }
        }
        let mut rates = Vec::new();
        let mut date = String::new();
        if !ecb.is_empty() {
            if !known.contains(&base) {
                bail!("{base} is not an ECB currency");
            }
            let now = chrono::DateTime::from_timestamp_millis(ctx.clock.now_ms() as i64)
                .ok_or_else(|| anyhow!("bad clock"))?;
            let from = (now - chrono::Duration::days(45)).format("%Y-%m-%d");
            let url = format!("{}/v1/{from}..?base={base}&symbols={}", self.ep.frankfurter, ecb.join(","));
            let raw = ctx.http.get_json(&url, UA)?;
            let (d, r) = shape_rates(&raw, &ecb)?;
            date = d;
            rates = r;
        }
        if !cbr_codes.is_empty() {
            let raw = ctx.http.get_json(&self.ep.cbr, UA)?;
            let (now, prev) = cbr_rub_per(&raw, &base).ok_or_else(|| anyhow!("{base} has no Bank of Russia rate"))?;
            rates.push(rate_json("RUB", now, Some(prev), &[], "cbr"));
            if date.is_empty() {
                date = raw["Date"].as_str().unwrap_or("").chars().take(10).collect();
            }
        }
        // keep the order the user wrote
        rates.sort_by_key(|r| wanted.iter().position(|w| Some(w.as_str()) == r["code"].as_str()));
        Ok(json!({ "base": base, "date": date, "rates": rates, "unsupported": unsupported }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::web_public::testutil::{ctx, serve};

    fn yahoo_json(sym: &str, price: f64) -> Vec<u8> {
        json!({"chart": {"result": [{
            "meta": {"symbol": sym, "regularMarketPrice": price, "chartPreviousClose": 100.0, "currency": "USD",
                     "shortName": format!("{sym} Inc"), "marketState": "REGULAR"},
            "indicators": {"quote": [{"close": [100.0, null, 101.0, price]}]}}], "error": null}})
        .to_string()
        .into_bytes()
    }

    fn eps(base: &str) -> Endpoints {
        Endpoints {
            yahoo: base.into(),
            tencent_quote: format!("{base}/tq?q="),
            tencent_minute: format!("{base}/tm?code="),
            coingecko: base.into(),
            frankfurter: base.into(),
            cbr: format!("{base}/cbr"),
            ..Endpoints::default()
        }
    }

    #[test]
    fn yahoo_quotes_and_a_failed_symbol() {
        let base = serve(|p, _| {
            if p.contains("/AAPL?") {
                (200, "application/json", yahoo_json("AAPL", 110.0))
            } else if p.contains("/NVDA?") {
                (200, "application/json", yahoo_json("NVDA", 90.0))
            } else {
                (404, "application/json", br#"{"chart":{"result":null,"error":{"description":"No data found"}}}"#.to_vec())
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let p = Stocks { ep: eps(&base) };
        let d = p.sample(&ctx(dir.path()), Some("AAPL, NVDA,BAD")).unwrap();
        let q = d["quotes"].as_array().unwrap();
        assert_eq!(q.len(), 3);
        assert_eq!((q[0]["symbol"].as_str(), q[0]["price"].as_f64(), q[0]["pct"].as_f64()), (Some("AAPL"), Some(110.0), Some(10.0)));
        assert_eq!(q[0]["series"].as_array().unwrap().len(), 3);
        assert_eq!(q[1]["pct"].as_f64(), Some(-10.0));
        assert!(q[2]["error"].is_string());
        assert!(p.sample(&ctx(dir.path()), Some("BAD")).is_err());
        assert!(p.sample(&ctx(dir.path()), Some("!!")).is_err());
    }

    #[test]
    fn tencent_quote_with_minutes() {
        let line = "v_sh600519=\"1~name~600519~1500.50~1490.00~1491~1~2\";";
        let base = serve(move |p, _| {
            if p.starts_with("/tq") {
                (200, "text/plain", line.as_bytes().to_vec())
            } else {
                let body = json!({"data": {"sh600519": {"data": {"data": ["0930 1495.0 10 1", "0931 1500.5 5 1"]}}}});
                (200, "application/json", body.to_string().into_bytes())
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let d = Stocks { ep: eps(&base) }.sample(&ctx(dir.path()), Some("SH600519")).unwrap();
        let q = &d["quotes"][0];
        assert_eq!((q["name"].as_str(), q["price"].as_f64(), q["currency"].as_str()), (Some("name"), Some(1500.5), Some("CNY")));
        assert_eq!(q["series"], json!([1495.0, 1500.5]));
        assert!(is_tencent("hk00700") && !is_tencent("shell") && !is_tencent("sh12"));
        assert!(parse_tencent("v_x=\"\";", "sh1").is_err());
        // an unreadable (GBK) name falls back to the code
        assert_eq!(parse_tencent("v_sh1=\"1~\u{FFFD}\u{FFFD}~1~5.0~4.0\"", "sh000001").unwrap()["name"], "sh000001");
    }

    #[test]
    fn crypto_shape_and_missing_coin() {
        let raw = json!([{"id": "ethereum", "symbol": "eth", "name": "Ethereum", "current_price": 2000.5,
            "price_change_percentage_24h": -1.234, "sparkline_in_7d": {"price": (0..168).map(f64::from).collect::<Vec<_>>()}}]);
        let base = serve(move |p, _| {
            assert!(p.contains("vs_currency=eur") && p.contains("ids=ethereum,nope"), "{p}");
            (200, "application/json", raw.to_string().into_bytes())
        });
        let dir = tempfile::tempdir().unwrap();
        let d = Crypto { ep: eps(&base) }.sample(&ctx(dir.path()), Some("eur|Ethereum, nope")).unwrap();
        assert_eq!(d["coins"][0]["symbol"], "ETH");
        assert_eq!(d["coins"][0]["change_24h"], -1.23);
        assert_eq!(d["coins"][0]["spark"].as_array().unwrap().len(), 56);
        assert_eq!(d["missing"], json!(["nope"]));
        assert!(Crypto { ep: eps(&base) }.sample(&ctx(dir.path()), Some("e$|x")).is_err());
    }

    #[test]
    fn exchange_ecb_series_and_cbr_rub() {
        let base = serve(|p, _| {
            if p.starts_with("/v1/currencies") {
                (200, "application/json", br#"{"EUR":"Euro","USD":"US Dollar","TRY":"Lira"}"#.to_vec())
            } else if p.starts_with("/cbr") {
                let b = json!({"Date": "2026-12-18T11:30:00+03:00", "Valute": {"EUR": {"Nominal": 1, "Value": 90.0, "Previous": 89.0}}});
                (200, "application/json", b.to_string().into_bytes())
            } else {
                assert!(p.contains("base=EUR") && p.contains("symbols=USD,TRY"), "{p}");
                let b = json!({"base": "EUR", "rates": {"2026-12-16": {"USD": 1.0, "TRY": 40.0},
                    "2026-12-17": {"USD": 1.1, "TRY": 41.0}, "2026-12-18": {"USD": 1.2, "TRY": 41.0}}});
                (200, "application/json", b.to_string().into_bytes())
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let p = Exchange { ep: eps(&base), supported: Mutex::new(None) };
        let d = p.sample(&ctx(dir.path()), Some("EUR|USD,RUB,TRY,XXX|true")).unwrap();
        assert_eq!(d["date"], "2026-12-18");
        let codes: Vec<&str> = d["rates"].as_array().unwrap().iter().map(|r| r["code"].as_str().unwrap()).collect();
        assert_eq!(codes, ["USD", "RUB", "TRY"]);
        assert_eq!(d["rates"][0]["trend"], json!([1.0, 1.1, 1.2]));
        assert_eq!(d["rates"][0]["change_pct"].as_f64(), Some(9.091));
        assert_eq!((d["rates"][1]["rate"].as_f64(), d["rates"][1]["source"].as_str()), (Some(90.0), Some("cbr")));
        assert_eq!(d["unsupported"], json!(["XXX"]));
        // without the CBR switch RUB is unsupported
        let d = p.sample(&ctx(dir.path()), Some("EUR|USD,TRY,RUB|false")).unwrap();
        assert_eq!(d["unsupported"], json!(["RUB"]));
        assert!(p.sample(&ctx(dir.path()), Some("EU|USD|false")).is_err());
    }
}
