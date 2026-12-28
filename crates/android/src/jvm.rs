//! The functions of the Kotlin object `Native`.

use crate::Bridge;
use jni::{
    objects::{JClass, JString},
    sys::{jboolean, jbyteArray, jlong, jstring},
    JNIEnv,
};
use serde_json::json;
use std::panic::{catch_unwind, AssertUnwindSafe};

fn text(env: &mut JNIEnv, s: &JString) -> String {
    env.get_string(s).map(Into::into).unwrap_or_default()
}

/// The app opens the bridge once and never closes it.
fn bridge<'a>(at: jlong) -> &'a Bridge {
    unsafe { &*(at as *const Bridge) }
}

fn give(env: &JNIEnv, s: &str) -> jstring {
    env.new_string(s).map_or(std::ptr::null_mut(), |s| s.into_raw())
}

/// Returns 0 if the folder can't be used.
#[no_mangle]
pub extern "system" fn Java_com_bloodkite_browser_addons_Native_open(mut env: JNIEnv, _: JClass, folder: JString, platform: JString, block_ads: jboolean) -> jlong {
    let (folder, platform) = (text(&mut env, &folder), text(&mut env, &platform));
    match catch_unwind(|| Bridge::open(&folder, &platform, block_ads != 0)) {
        Ok(Ok(b)) => Box::into_raw(Box::new(b)) as jlong,
        _ => 0,
    }
}

#[no_mangle]
pub extern "system" fn Java_com_bloodkite_browser_addons_Native_call(mut env: JNIEnv, _: JClass, at: jlong, what: JString, args: JString) -> jstring {
    let (what, args) = (text(&mut env, &what), text(&mut env, &args));
    let answer = catch_unwind(AssertUnwindSafe(|| bridge(at).call(&what, &args)));
    give(&env, &answer.unwrap_or_else(|_| json!({ "x": "Extensions stopped working", "actions": [] }).to_string()))
}

/// A line of JSON about the file, and then the file.
#[no_mangle]
pub extern "system" fn Java_com_bloodkite_browser_addons_Native_resource(mut env: JNIEnv, _: JClass, at: jlong, addon: JString, path: JString, kind: JString) -> jbyteArray {
    let (addon, path, kind) = (text(&mut env, &addon), text(&mut env, &path), text(&mut env, &kind));
    let Ok(found) = catch_unwind(AssertUnwindSafe(|| bridge(at).resource(&addon, &path, &kind))) else { return std::ptr::null_mut() };
    let mut all = json!({ "status": found.status, "mime": found.mime, "csp": found.csp }).to_string().into_bytes();
    all.push(b'\n');
    all.extend(found.body);
    env.byte_array_from_slice(&all).map_or(std::ptr::null_mut(), |a| a.into_raw())
}

#[no_mangle]
pub extern "system" fn Java_com_bloodkite_browser_addons_Native_blocks(mut env: JNIEnv, _: JClass, at: jlong, url: JString, page: JString, private: jboolean) -> jboolean {
    let (url, page) = (text(&mut env, &url), text(&mut env, &page));
    catch_unwind(AssertUnwindSafe(|| bridge(at).blocks(&url, &page, private != 0))).unwrap_or(false) as jboolean
}
