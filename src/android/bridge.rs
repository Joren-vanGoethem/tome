//! Calls into `TomeActivity` (Java) over JNI: storage permissions, the
//! back gesture and the playback service. Every call is best effort: a
//! failure is logged and the app carries on.

use std::sync::Mutex;

use anyhow::{Context, Result};
use jni::objects::{GlobalRef, JObject, JValue};
use jni::{JNIEnv, JavaVM};

use super::AndroidApp;
use super::media::Shown;

/// Local references one bridge call may create.
const LOCAL_FRAME: i32 = 8;

struct Bridge {
    vm: JavaVM,
    activity: GlobalRef,
}

static BRIDGE: Mutex<Option<Bridge>> = Mutex::new(None);

/// Binds the bridge to the running activity.
pub fn init(app: &AndroidApp) -> Result<()> {
    // SAFETY: android-activity hands out the process's valid JavaVM and the
    // activity it created, both alive for as long as `app`.
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) }.context("no Java VM")?;
    let activity = {
        let env = vm.attach_current_thread_permanently()?;
        // SAFETY: see above; the global reference keeps it alive.
        let activity = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };
        env.new_global_ref(activity)?
    };
    let mut slot = BRIDGE
        .lock()
        .map_err(|_| anyhow::anyhow!("bridge lock poisoned"))?;
    *slot = Some(Bridge { vm, activity });
    Ok(())
}

/// Runs `call` against the activity inside a local reference frame.
fn with_activity<T>(
    name: &str,
    call: impl FnOnce(&mut JNIEnv, &JObject) -> jni::errors::Result<T>,
) -> Option<T> {
    let guard = BRIDGE.lock().ok()?;
    let bridge = guard.as_ref()?;
    let mut env = bridge.vm.attach_current_thread_permanently().ok()?;
    let activity = bridge.activity.as_obj();
    let result = env.with_local_frame(LOCAL_FRAME, |env| call(env, activity));
    match result {
        Ok(value) => Some(value),
        Err(err) => {
            if env.exception_check().unwrap_or(false) {
                let _ = env.exception_describe();
                let _ = env.exception_clear();
            }
            log::warn!("TomeActivity.{name} failed: {err}");
            None
        }
    }
}

fn call_void(name: &str) {
    with_activity(name, |env, activity| {
        env.call_method(activity, name, "()V", &[]).map(drop)
    });
}

/// Asks for audio (and notification) permissions if not yet granted.
pub fn request_storage_permission() {
    call_void("requestStorage");
}

/// Whether "All files access" is granted, so covers and every folder show.
pub fn has_all_files_access() -> bool {
    with_activity("hasAllFilesAccess", |env, activity| {
        env.call_method(activity, "hasAllFilesAccess", "()Z", &[])?
            .z()
    })
    .unwrap_or(false)
}

/// Window pixels hidden at the bottom by the navigation bar or keyboard.
pub fn bottom_inset_px() -> i32 {
    with_activity("bottomInset", |env, activity| {
        env.call_method(activity, "bottomInset", "()I", &[])?.i()
    })
    .unwrap_or(0)
}

/// Window pixels hidden at the top by the status bar or a camera cutout.
pub fn top_inset_px() -> i32 {
    with_activity("topInset", |env, activity| {
        env.call_method(activity, "topInset", "()I", &[])?.i()
    })
    .unwrap_or(0)
}

/// Opens the system page that grants "All files access" to Tome.
pub fn open_all_files_settings() {
    call_void("openAllFilesSettings");
}

/// Sends the task to the background, as back does on a launcher app.
pub fn move_task_to_back() {
    call_void("goHome");
}

/// Shows or updates the playback notification and its service; `active`
/// false removes them.
pub fn update_session(active: bool, playing: bool, shown: &Shown) {
    with_activity("updateSession", |env, activity| {
        let title = env.new_string(&shown.title)?;
        let text = env.new_string(&shown.text)?;
        let cover = env.new_string(&shown.cover)?;
        let args = [
            JValue::Bool(active.into()),
            JValue::Bool(playing.into()),
            JValue::Object(&title),
            JValue::Object(&text),
            JValue::Object(&cover),
        ];
        let signature = "(ZZLjava/lang/String;Ljava/lang/String;Ljava/lang/String;)V";
        env.call_method(activity, "updateSession", signature, &args)
            .map(drop)
    });
}

/// Removes the playback notification and stops its service.
pub fn stop_session() {
    update_session(false, false, &Shown::default());
}
