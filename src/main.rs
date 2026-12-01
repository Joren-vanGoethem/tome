//! The `tome` desktop binary; everything lives in the library crate so the
//! Android build can share it.

#[cfg(not(target_os = "android"))]
fn main() -> std::process::ExitCode {
    tome::desktop_main()
}

/// Android starts Tome from `libtome_android.so`, never from this binary.
#[cfg(target_os = "android")]
fn main() {
    eprintln!("tome: on Android, install target/android/tome.apk instead");
}
