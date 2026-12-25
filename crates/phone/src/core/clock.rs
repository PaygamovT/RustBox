//! The wall clock and the local time zone. Rust has neither in a browser: there the page lends them.

use chrono::{DateTime, Duration, NaiveDateTime};

/// Unix time in milliseconds.
pub fn now_ms() -> i64 {
    #[cfg(target_arch = "wasm32")]
    return crate::core::web::now_ms();
    #[cfg(not(target_arch = "wasm32"))]
    chrono::Utc::now().timestamp_millis()
}

/// The local date and time now.
pub fn now() -> NaiveDateTime {
    local(now_ms())
}

/// Local date and time of a unix time.
pub fn local(ms: i64) -> NaiveDateTime {
    let utc = DateTime::from_timestamp_millis(ms).unwrap_or_default();
    #[cfg(target_arch = "wasm32")]
    return utc.naive_utc() + Duration::minutes(crate::core::web::zone_minutes(ms));
    #[cfg(not(target_arch = "wasm32"))]
    utc.with_timezone(&chrono::Local).naive_local()
}

/// Unix time of a local date and time. A time the clocks skip counts an hour later, one that comes
/// twice means the first.
pub fn to_ms(t: NaiveDateTime) -> i64 {
    let as_utc = t.and_utc().timestamp_millis();
    // the zone's offset before and after a possible change of the clocks around `t`
    let day = Duration::days(1).num_milliseconds();
    let offset = |at: i64| local(at).and_utc().timestamp_millis() - at;
    let (before, after) = (offset(as_utc - day), offset(as_utc + day));
    for o in [before.max(after), before.min(after)] {
        if offset(as_utc - o) == o {
            return as_utc - o;
        }
    }
    as_utc - before
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_time_there_and_back() {
        // every quarter of an hour over a year, whatever zone the test runs in
        let start = 1_767_225_600_000;
        for i in (0..365 * 96).step_by(7) {
            let ms = start + i * 900_000;
            let back = to_ms(local(ms));
            assert_eq!(local(back), local(ms));
            assert!(back == ms || (back - ms).abs() == 3_600_000, "{ms}: {back}");
        }
        assert!((to_ms(now()) - now_ms()).abs() < 1_000);
    }
}
