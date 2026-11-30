//! The programmer's USB link on Android.
//!
//! Android does not give apps the raw HID device, so the work is done by the Java side of the app (`AxonActivity`,
//! see `android/java`) with the system USB host API: it finds the programmer, asks the user for permission, and
//! reads and writes the 64-byte reports on the HID interface's endpoints. This file is the Rust end of that: the same
//! `exchange` loop as the desktop link, with the byte transfers done through JNI.

use std::time::{Duration, Instant};

use axon_core::error::{Error, Result};
use axon_core::link::{Generation, ProgrammerLink};
use jni::objects::{JByteArray, JClass, JObject, JString, JValue};
use jni::{JNIEnv, JavaVM};

pub const VID: u16 = 0x0473;
pub const PID: u16 = 0x13AA;
/// The v1 programmer.
pub const V1_VID: u16 = 0x0471;

fn io(e: impl std::fmt::Display) -> Error {
    Error::Io(e.to_string())
}

/// The running `AxonActivity`. The context android-activity hands over is the Application, so the activity is looked up in the
/// static field `AxonActivity.instance` through the app's class loader (a plain FindClass cannot see app classes from here).
fn find_activity<'a>(env: &mut JNIEnv<'a>, context: &JObject) -> jni::errors::Result<JObject<'a>> {
    let loader = env.call_method(context, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?.l()?;
    let name = env.new_string("eu.qrobotics.axon.AxonActivity")?;
    let class = env.call_method(&loader, "loadClass", "(Ljava/lang/String;)Ljava/lang/Class;", &[JValue::Object(&name)])?.l()?;
    env.get_static_field(JClass::from(class), "instance", "Leu/qrobotics/axon/AxonActivity;")?.l()
}

/// Runs `f` with a JNI environment for this thread and the activity object.
fn with_activity<R>(f: impl FnOnce(&mut JNIEnv, &JObject) -> jni::errors::Result<R>) -> Result<R> {
    let ctx = ndk_context::android_context();
    // SAFETY: the pointers come from android-activity, which keeps the VM and the activity alive for the whole process.
    let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }.map_err(io)?;
    let mut env = vm.attach_current_thread().map_err(io)?;
    let context = unsafe { JObject::from_raw(ctx.context().cast()) };
    let result = find_activity(&mut env, &context).and_then(|activity| {
        if activity.is_null() {
            return Err(jni::errors::Error::NullPtr("the activity is not running"));
        }
        f(&mut env, &activity)
    });
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
        return Err(Error::Io("The Android USB call failed (see the log).".into()));
    }
    result.map_err(io)
}

fn call_string(env: &mut JNIEnv, activity: &JObject, name: &str) -> jni::errors::Result<String> {
    let obj = env.call_method(activity, name, "()Ljava/lang/String;", &[])?.l()?;
    if obj.is_null() {
        return Ok(String::new());
    }
    Ok(env.get_string(&JString::from(obj))?.into())
}

pub struct HidLink {
    product: String,
    generation: Generation,
}

impl HidLink {
    /// True if a programmer is plugged in.
    pub fn is_present() -> bool {
        with_activity(|env, a| call_string(env, a, "usbFind")).map(|s| !s.is_empty()).unwrap_or(false)
    }

    /// Opens the programmer. The first time, Android asks the user to allow this app to use it; this waits for the answer.
    pub fn open() -> Result<Self> {
        let found = with_activity(|env, a| call_string(env, a, "usbFind"))?;
        // "vid:product" (vid in hex)
        let mut parts = found.splitn(2, ':');
        let vid = u16::from_str_radix(parts.next().unwrap_or(""), 16).unwrap_or(0);
        let product = parts.next().unwrap_or("").to_string();
        if found.is_empty() || vid == 0 {
            return Err(Error::Io(format!(
                "No programmer found (VID 0x{VID:04X} for v2 servos or 0x{V1_VID:04X} for v1, PID 0x{PID:04X}). Plug it into the phone's USB port (an OTG adapter may be needed) and try again."
            )));
        }
        let generation = if vid == V1_VID { Generation::V1 } else { Generation::V2 };

        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            // 0 = open, 1 = no device, 2 = waiting for the user's permission, 3 = failed
            let code = with_activity(|env, a| env.call_method(a, "usbOpen", "()I", &[])?.i())?;
            match code {
                0 => break,
                2 if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(250)),
                2 => return Err(Error::Io("Android did not give this app permission to use the programmer. Unplug it, plug it in again and tap OK.".into())),
                1 => return Err(Error::Io("The programmer was unplugged.".into())),
                _ => {
                    let why = with_activity(|env, a| call_string(env, a, "usbError")).unwrap_or_default();
                    return Err(Error::Io(format!("Could not open the programmer: {why}")));
                }
            }
        }
        Ok(Self { product: if product.is_empty() { "programmer".into() } else { product }, generation })
    }

    fn write(&self, frame: &[u8]) -> Result<()> {
        let n = with_activity(|env, a| {
            let arr = env.byte_array_from_slice(frame)?;
            env.call_method(a, "usbWrite", "([B)I", &[JValue::Object(&arr)])?.i()
        })?;
        if n < 0 {
            return Err(Error::Io("Writing to the programmer failed. Was it unplugged?".into()));
        }
        Ok(())
    }

    fn read(&self, wait: Duration) -> Result<Vec<u8>> {
        with_activity(|env, a| {
            let arr: JByteArray = env.new_byte_array(64)?;
            let n = env.call_method(a, "usbRead", "([BI)I", &[JValue::Object(&arr), JValue::Int(wait.as_millis() as i32)])?.i()?;
            if n <= 0 {
                return Ok(Vec::new());
            }
            let mut out = vec![0i8; n as usize];
            env.get_byte_array_region(&arr, 0, &mut out)?;
            Ok(out.into_iter().map(|b| b as u8).collect())
        })
    }
}

impl Drop for HidLink {
    fn drop(&mut self) {
        let _ = with_activity(|env, a| env.call_method(a, "usbClose", "()V", &[]).map(|_| ()));
    }
}

impl ProgrammerLink for HidLink {
    fn exchange(&mut self, frame: &[u8], is_reply: &dyn Fn(&[u8]) -> bool, timeout: Duration) -> Result<Vec<u8>> {
        // Frames start with the report ID (0x04) and are 64 bytes long, as in the stock program's traffic.
        self.write(frame)?;

        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(Error::Timeout("The programmer did not answer. Is the servo plugged into it?".into()));
            }
            let reply = self.read(remaining.min(Duration::from_millis(100)))?;
            if reply.len() < 5 {
                continue;
            }
            if is_reply(&reply) {
                return Ok(reply);
            }
            // anything else (for example a telemetry reply) belongs to someone else: keep waiting
        }
    }

    fn description(&self) -> String {
        match self.generation {
            Generation::V2 => format!("USB programmer ({})", self.product),
            Generation::V1 => format!("USB v1 programmer ({})", self.product),
        }
    }

    fn generation(&self) -> Generation {
        self.generation
    }
}
