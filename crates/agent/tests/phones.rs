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

#[tokio::test]
async fn phone_app_is_offered_checked_and_announced() {
    use rustbox_agent::server::{start, AgentOptions, FakeStats};
    use sha2::{Digest, Sha256};
    let dir = tempfile::tempdir().unwrap();
    let phone = dir.path().join("phone");
    std::fs::create_dir_all(&phone).unwrap();
    let publish = |lib: &[u8], announced: &[u8]| {
        std::fs::write(phone.join("librustbox_phone.so"), lib).unwrap();
        std::fs::write(phone.join("rustbox-phone.apk"), b"apk").unwrap();
        let sha = |b: &[u8]| hex::encode(Sha256::digest(b));
        let m = json!({"abi": "arm64-v8a", "shell": 1, "lib_sha256": sha(announced), "lib_size": lib.len(), "apk_sha256": sha(b"apk"), "apk_size": 3});
        std::fs::write(phone.join("phone.json"), m.to_string()).unwrap();
        sha(announced)
    };
    let sha = publish(b"one", b"one");
    let mut o = AgentOptions::new(dir.path().join("data"));
    (o.local_port, o.usb_port, o.lan_port, o.phone_dir) = (0, 0, 0, Some(phone.clone()));
    let a = start(o, std::sync::Arc::new(FakeStats::new()))
        .await
        .unwrap();
    let http = reqwest::Client::new();
    let usb = |p: &str| format!("http://{}{p}", a.usb_addr);
    let key: rustbox_protocol::PairData = http
        .get(usb("/api/pair"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    // only a paired phone gets the files
    assert_eq!(
        http.get(usb("/api/phone-app/lib"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let get = |p: &str| http.get(usb(p)).header(KEY_HEADER, &key.key).send();
    let info: rustbox_protocol::Info = get("/api/info").await.unwrap().json().await.unwrap();
    assert_eq!(info.phone_app.unwrap().lib_sha256, sha);
    assert_eq!(
        get("/api/phone-app/lib")
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap()
            .as_ref(),
        b"one"
    );
    assert_eq!(
        get("/api/phone-app/apk")
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap()
            .as_ref(),
        b"apk"
    );

    // a connected phone hears about a new build
    let mut stream = get("/api/stream").await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    let sha = publish(b"second", b"second");
    let heard = async {
        let mut text = String::new();
        while !text.contains(&sha) {
            text += &String::from_utf8_lossy(&stream.chunk().await.unwrap().unwrap());
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(8), heard)
        .await
        .expect("announced");

    // a file that is not the announced one is never handed out
    publish(b"brokn", b"fine!");
    assert_eq!(
        get("/api/phone-app/lib").await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    a.shutdown().await;
}
