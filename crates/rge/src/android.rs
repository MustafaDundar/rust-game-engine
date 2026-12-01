//! Android support (NativeActivity, so no Java or Kotlin code is needed).
//!
//! An Android app is a shared library whose entry point is `android_main`.
//! Hand the [`AndroidApp`] to [`init`] and then call your normal `main`,
//! which calls [`crate::run`] as on every other platform:
//!
//! ```ignore
//! #[unsafe(no_mangle)]
//! fn android_main(app: rge::android::AndroidApp) {
//!     rge::android::init(app);
//!     my_game::main();
//! }
//! ```
//!
//! `tools/build_android.sh` builds and signs an APK.

use std::sync::OnceLock;

use winit::event_loop::EventLoop;
use winit::platform::android::EventLoopBuilderExtAndroid;
pub use winit::platform::android::activity::AndroidApp;

use crate::RunError;

static APP: OnceLock<AndroidApp> = OnceLock::new();

/// Stores the app handle that [`crate::run`] needs to create its event loop.
pub fn init(app: AndroidApp) {
    let _ = APP.set(app);
}

/// The app handle passed to [`init`], e.g. to read the internal data path.
pub fn app() -> Option<&'static AndroidApp> {
    APP.get()
}

pub(crate) fn event_loop() -> Result<EventLoop<()>, RunError> {
    let app = APP
        .get()
        .expect("call rge::android::init(app) in android_main before rge::run")
        .clone();
    EventLoop::builder()
        .with_android_app(app)
        .build()
        .map_err(RunError::EventLoop)
}
