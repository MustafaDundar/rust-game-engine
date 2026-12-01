//! The platformer example as an Android app.
//!
//! Android starts native apps by calling `android_main` in a shared library.
//! It hands the app handle to RGE and then runs the example's ordinary `main`,
//! so the game code is exactly the same as on desktop and on the web.
//! Build the APK with `tools/build_android.sh`.

#[cfg(target_os = "android")]
#[path = "../../rge/examples/platformer.rs"]
mod platformer;

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: rge::android::AndroidApp) {
    rge::android::init(app);
    platformer::main();
}
