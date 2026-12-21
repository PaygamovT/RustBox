//! Paired phones (list / rename / revoke / report) and the wallpaper, against an in-process agent.

mod common;

use common::*;
use reqwest::StatusCode;
use rustbox_protocol::KEY_HEADER;
use serde_json::{json, Value};

fn png(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbImage::from_pixel(w, h, image::Rgb([200, 30, 90]));
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(img)
        .write_to(
            &mut std::io::Cursor::new(&mut out),
            image::ImageOutputFormat::Png,
        )
        .unwrap();
    out
}

#[tokio::test]
async fn phones_are_listed_reported_renamed_and_revoked() {
    let h = Harness::new(false).await;
    let key = h.usb_key().await;
    let list: Value = h
        .http
        .get(h.local("/api/phones"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(list["phones"].as_array().unwrap().len(), 1);
    assert_eq!(list["phones"][0]["name"], "usb");
    assert_eq!(list["phones"][0]["via"], "usb");
    assert!(
        !serde_json::to_string(&list).unwrap().contains(&key),
        "the key never leaves the agent"
    );

    // the phone reports its name and page with its own key
    let r = h
        .http
        .post(h.usb("/api/phone/report"))
        .header(KEY_HEADER, &key)
        .json(&json!({"name": "Flip 3", "page": "system"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    let list: Value = h
        .http
        .get(h.local("/api/phones"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(list["phones"][0]["name"], "Flip 3");
    assert_eq!(list["phones"][0]["page"], "system");
    let id = list["phones"][0]["id"].as_str().unwrap().to_string();

    // the phone listener cannot list, rename or revoke phones (local editor only)
    for req in [
        h.http.get(h.usb("/api/phones")),
        h.http
            .put(h.usb(&format!("/api/phones/{id}")))
            .json(&json!({"name": "x"})),
        h.http.delete(h.usb(&format!("/api/phones/{id}"))),
    ] {
        let r = req.header(KEY_HEADER, &key).send().await.unwrap();
        assert_eq!(r.status(), StatusCode::FORBIDDEN);
    }

    // an event stream marks the phone online while it is open
    let mut stream = h
        .http
        .get(h.usb("/api/stream"))
        .header(KEY_HEADER, &key)
        .send()
        .await
        .unwrap();
    let _ = stream.chunk().await;
    let list: Value = h
        .http
        .get(h.local("/api/phones"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(list["phones"][0]["online"], true);
    drop(stream);

    // rename sticks, empty names are refused
    let r = h
        .http
        .put(h.local(&format!("/api/phones/{id}")))
        .json(&json!({"name": "Desk panel"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    h.http
        .post(h.usb("/api/phone/report"))
        .header(KEY_HEADER, &key)
        .json(&json!({"name": "Flip 3"}))
        .send()
        .await
        .unwrap();
    let list: Value = h
        .http
        .get(h.local("/api/phones"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(list["phones"][0]["name"], "Desk panel");
    let r = h
        .http
        .put(h.local(&format!("/api/phones/{id}")))
        .json(&json!({"name": "  "}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::BAD_REQUEST);

    // revoke: the key stops working at once
    let r = h
        .http
        .delete(h.local(&format!("/api/phones/{id}")))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    let r = h
        .http
        .get(h.usb("/api/info"))
        .header(KEY_HEADER, &key)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
    let r = h
        .http
        .delete(h.local(&format!("/api/phones/{id}")))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn wallpaper_is_downscaled_served_and_local_only_to_change() {
    let h = Harness::new(false).await;
    let key = h.usb_key().await;
    // none yet
    let r = h.http.get(h.local("/api/wallpaper")).send().await.unwrap();
    assert_eq!(r.status(), StatusCode::NOT_FOUND);
    // garbage is refused
    let r = h
        .http
        .put(h.local("/api/wallpaper"))
        .body("nope")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::BAD_REQUEST);
    // a phone cannot change it
    let r = h
        .http
        .put(h.usb("/api/wallpaper"))
        .header(KEY_HEADER, &key)
        .body(png(10, 10))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::FORBIDDEN);
    // upload (bigger than the 2 MB default axum limit would allow only if raised: 4000x3000 PNG of one colour is tiny)
    let r = h
        .http
        .put(h.local("/api/wallpaper"))
        .body(png(4000, 2000))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    let j: Value = r.json().await.unwrap();
    let rev = j["rev"].as_str().unwrap().to_string();
    assert_eq!(rev.len(), 12);
    // the phone fetches it with its key; the size is capped at 1280
    let r = h
        .http
        .get(h.usb("/api/wallpaper"))
        .header(KEY_HEADER, &key)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    assert_eq!(r.headers()["content-type"], "image/jpeg");
    let bytes = r.bytes().await.unwrap();
    let img = image::load_from_memory(&bytes).unwrap();
    assert_eq!((img.width(), img.height()), (1280, 640));
    // without a key the phone listener refuses
    let r = h.http.get(h.usb("/api/wallpaper")).send().await.unwrap();
    assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
    // remove
    h.http
        .delete(h.local("/api/wallpaper"))
        .send()
        .await
        .unwrap();
    let r = h.http.get(h.local("/api/wallpaper")).send().await.unwrap();
    assert_eq!(r.status(), StatusCode::NOT_FOUND);
}
