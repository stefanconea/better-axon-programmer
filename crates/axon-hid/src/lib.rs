//! The USB link to the programmer (VID 0x0473 for v2 servos, 0x0471 for v1, PID 0x13AA).
//!
//! * Windows, Linux, macOS: the `hidapi` crate (`desktop.rs`).
//! * Android: the system USB host API through JNI (`android.rs`), because Android hides raw HID devices from apps.

#[cfg(not(target_os = "android"))]
mod desktop;
#[cfg(not(target_os = "android"))]
pub use desktop::*;

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
pub use android::*;
