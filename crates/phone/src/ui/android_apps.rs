//! JNI side of the widget `phoneapps`: the phone's apps, their icons and opening one
//! (`android/java/Apps.java`). Render thread only.

use std::ffi::{CStr, CString};

use macroquad::miniquad::native::android::{attach_jni_env, ACTIVITY};

use crate::widgets::weather_personal::phoneapps::Installed;

/// The installed package has no such method: it is older than the program.
struct OldPackage;

pub fn list() -> Installed {
    match bytes(c"phoneApps", None) {
        Err(OldPackage) => Installed::OldPackage,
        Ok(None) => Installed::Loading,
        Ok(Some(b)) => Installed::Known(String::from_utf8_lossy(&b).into_owned()),
    }
}

/// `None` while Android draws it; empty when the app has none.
pub fn icon(package: &str) -> Option<Vec<u8>> {
    bytes(c"appIcon", Some(package)).ok().flatten()
}

pub fn open(package: &str) -> bool {
    super::android_engine::open_app(package);
    true
}

/// The byte array a method of the activity returns; `Ok(None)` = Java's null.
fn bytes(method: &CStr, text: Option<&str>) -> Result<Option<Vec<u8>>, OldPackage> {
    let text = text.and_then(|t| CString::new(t).ok());
    let signature = if text.is_some() {
        c"(Ljava/lang/String;)[B"
    } else {
        c"()[B"
    };
    // SAFETY: the activity reference is set before the render thread starts and stays valid; the
    // signature is that of the methods `android/build.ps1` adds to MainActivity.
    unsafe {
        let env = attach_jni_env();
        let f = &**env;
        let class = f.GetObjectClass.unwrap()(env, ACTIVITY);
        let id = f.GetMethodID.unwrap()(env, class, method.as_ptr(), signature.as_ptr());
        f.DeleteLocalRef.unwrap()(env, class);
        if id.is_null() {
            f.ExceptionClear.unwrap()(env);
            return Err(OldPackage);
        }
        let array = if let Some(t) = &text {
            let arg = f.NewStringUTF.unwrap()(env, t.as_ptr());
            let a = f.CallObjectMethod.unwrap()(env, ACTIVITY, id, arg);
            f.DeleteLocalRef.unwrap()(env, arg);
            a
        } else {
            f.CallObjectMethod.unwrap()(env, ACTIVITY, id)
        };
        if f.ExceptionCheck.unwrap()(env) != 0 {
            f.ExceptionClear.unwrap()(env);
            return Ok(None);
        }
        if array.is_null() {
            return Ok(None);
        }
        let mut out = vec![0u8; f.GetArrayLength.unwrap()(env, array).max(0) as usize];
        f.GetByteArrayRegion.unwrap()(env, array, 0, out.len() as i32, out.as_mut_ptr().cast());
        f.DeleteLocalRef.unwrap()(env, array);
        Ok(Some(out))
    }
}
