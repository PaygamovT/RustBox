//! JNI side of app updates: the shell restarts the app or opens Android's installer
//! (`android/java/Engine.java`).

use std::ffi::CString;
use std::path::Path;

use macroquad::miniquad::native::android::{attach_jni_env, ACTIVITY};

/// Start again with the library named in `next`. Render thread only; the process ends soon.
pub fn restart() {
    // SAFETY: see `call`.
    unsafe { call(c"restartEngine", None) }
}

/// Ask Android to install the package at `path`.
pub fn install(path: &Path) {
    if let Ok(p) = CString::new(path.to_string_lossy().as_bytes()) {
        // SAFETY: see `call`.
        unsafe { call(c"installPackage", Some(&p)) }
    }
}

/// Show another app of the phone (`android/java/Apps.java`).
pub fn open_app(package: &str) {
    if let Ok(p) = CString::new(package) {
        // SAFETY: see `call`.
        unsafe { call(c"openApp", Some(&p)) }
    }
}

/// Vibrate for `ms` milliseconds.
pub fn vibrate(ms: i64) {
    // SAFETY: see `call`; `Vibrator.vibrate(long)` exists on every Android version.
    unsafe {
        let env = attach_jni_env();
        let f = &**env;
        let class = f.GetObjectClass.unwrap()(env, ACTIVITY);
        let service = c"(Ljava/lang/String;)Ljava/lang/Object;";
        let id = f.GetMethodID.unwrap()(env, class, c"getSystemService".as_ptr(), service.as_ptr());
        let name = f.NewStringUTF.unwrap()(env, c"vibrator".as_ptr());
        let vibrator = f.CallObjectMethod.unwrap()(env, ACTIVITY, id, name);
        if !vibrator.is_null() {
            let kind = f.GetObjectClass.unwrap()(env, vibrator);
            let id = f.GetMethodID.unwrap()(env, kind, c"vibrate".as_ptr(), c"(J)V".as_ptr());
            if !id.is_null() {
                f.CallVoidMethod.unwrap()(env, vibrator, id, ms);
            }
            f.DeleteLocalRef.unwrap()(env, kind);
            f.DeleteLocalRef.unwrap()(env, vibrator);
        }
        if f.ExceptionCheck.unwrap()(env) != 0 {
            f.ExceptionClear.unwrap()(env); // not allowed or not there
        }
        f.DeleteLocalRef.unwrap()(env, name);
        f.DeleteLocalRef.unwrap()(env, class);
    }
}

/// Call a void method of the activity with an optional string.
///
/// # Safety
/// Render thread only: the activity reference is set before it starts and stays valid.
unsafe fn call(method: &std::ffi::CStr, text: Option<&CString>) {
    let env = attach_jni_env();
    let f = &**env;
    let class = f.GetObjectClass.unwrap()(env, ACTIVITY);
    let signature = if text.is_some() {
        c"(Ljava/lang/String;)V"
    } else {
        c"()V"
    };
    let id = f.GetMethodID.unwrap()(env, class, method.as_ptr(), signature.as_ptr());
    if id.is_null() {
        f.ExceptionClear.unwrap()(env); // a shell from before updates
    } else if let Some(t) = text {
        let arg = f.NewStringUTF.unwrap()(env, t.as_ptr());
        f.CallVoidMethod.unwrap()(env, ACTIVITY, id, arg);
        f.DeleteLocalRef.unwrap()(env, arg);
    } else {
        f.CallVoidMethod.unwrap()(env, ACTIVITY, id);
    }
    f.DeleteLocalRef.unwrap()(env, class);
}
