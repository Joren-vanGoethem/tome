//! `libtome_android.so`: the symbols Android looks up by name. All logic
//! lives in the `tome` crate; this only exports the entry points.

#[cfg(target_os = "android")]
mod entry {
    use jni::JNIEnv;
    use jni::objects::JClass;
    use jni::sys::jint;

    /// Called by android-activity's `NativeActivity` glue on its own thread.
    #[unsafe(no_mangle)]
    fn android_main(app: tome::android::AndroidApp) {
        tome::android::main(app);
    }

    /// `PlaybackService.nativeCommand(int)`: a notification or headset button.
    #[unsafe(no_mangle)]
    extern "system" fn Java_io_github_tome_PlaybackService_nativeCommand(
        _env: JNIEnv,
        _class: JClass,
        code: jint,
    ) {
        tome::android::media::on_command(code);
    }
}
