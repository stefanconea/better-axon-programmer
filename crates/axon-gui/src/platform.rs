//! What differs between the desktop and Android: where the program keeps its files, and how the user picks or saves one.

use std::path::{Path, PathBuf};

pub fn data_dir() -> Option<PathBuf> {
    imp::data_dir()
}

pub fn pick_file(title: &str, filter_name: &str, extensions: &[&str]) -> Option<PathBuf> {
    imp::pick_file(title, filter_name, extensions)
}

pub fn save_target(title: &str, suggested_name: &str, filter_name: &str, extensions: &[&str]) -> Option<SaveTarget> {
    imp::save_target(title, suggested_name, filter_name, extensions)
}

#[cfg(target_os = "android")]
pub fn insets_points(pixels_per_point: f32) -> (f32, f32) {
    imp::insets_points(pixels_per_point)
}

#[cfg(target_os = "android")]
pub fn prompt_text(title: &str, initial: &str, multiline: bool, numeric: bool) -> Option<String> {
    imp::prompt_text(title, initial, multiline, numeric)
}

pub struct SaveTarget {
    path: PathBuf,
    #[cfg(target_os = "android")]
    display_name: String,
}

impl SaveTarget {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn finish(self) -> Result<String, String> {
        imp::finish(self)
    }
}

#[cfg(not(target_os = "android"))]
mod imp {
    use super::*;

    pub fn data_dir() -> Option<PathBuf> {
        eframe::storage_dir("Axon Programmer")
    }

    pub fn pick_file(title: &str, filter_name: &str, extensions: &[&str]) -> Option<PathBuf> {
        rfd::FileDialog::new().set_title(title).add_filter(filter_name, extensions).pick_file()
    }

    pub fn save_target(title: &str, suggested_name: &str, filter_name: &str, extensions: &[&str]) -> Option<SaveTarget> {
        rfd::FileDialog::new().set_title(title).set_file_name(suggested_name).add_filter(filter_name, extensions).save_file().map(|path| SaveTarget { path })
    }

    pub fn finish(target: SaveTarget) -> Result<String, String> {
        Ok(target.path.display().to_string())
    }
}

#[cfg(target_os = "android")]
mod imp {
    use super::*;
    use jni::objects::{JClass, JObject, JString, JValue};
    use jni::{JNIEnv, JavaVM};

fn find_activity<'a>(env: &mut JNIEnv<'a>, context: &JObject) -> jni::errors::Result<JObject<'a>> {
    let loader = env.call_method(context, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?.l()?;
    let name = env.new_string("eu.qrobotics.axon.AxonActivity")?;
    let class = env.call_method(&loader, "loadClass", "(Ljava/lang/String;)Ljava/lang/Class;", &[JValue::Object(&name)])?.l()?;
    env.get_static_field(JClass::from(class), "instance", "Leu/qrobotics/axon/AxonActivity;")?.l()
}

    fn with_activity<R>(f: impl FnOnce(&mut JNIEnv, &JObject) -> jni::errors::Result<R>) -> Option<R> {
        let ctx = ndk_context::android_context();
        // SAFETY: android-activity keeps the VM and the activity alive for the whole process.
        let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }.ok()?;
        let mut env = vm.attach_current_thread().ok()?;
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
            return None;
        }
        result.ok()
    }

    fn string_of(env: &mut JNIEnv, obj: JObject) -> Option<String> {
        if obj.is_null() {
            return None;
        }
        env.get_string(&JString::from(obj)).ok().map(Into::into)
    }

    pub fn insets_points(pixels_per_point: f32) -> (f32, f32) {
        use std::sync::Mutex;
        use std::time::{Duration, Instant};
        static CACHE: Mutex<Option<(Instant, (i32, i32))>> = Mutex::new(None);
        let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if cache.map_or(true, |(t, _)| t.elapsed() > Duration::from_millis(500)) {
            let px = with_activity(|env, a| Ok((env.call_method(a, "insetTop", "()I", &[])?.i()?, env.call_method(a, "insetBottom", "()I", &[])?.i()?))).unwrap_or((0, 0));
            *cache = Some((Instant::now(), px));
        }
        let (top, bottom) = cache.map_or((0, 0), |(_, px)| px);
        (top as f32 / pixels_per_point, bottom as f32 / pixels_per_point)
    }

    pub fn prompt_text(title: &str, initial: &str, multiline: bool, numeric: bool) -> Option<String> {
        with_activity(|env, a| {
            let t = env.new_string(title)?;
            let i = env.new_string(initial)?;
            let o = env
                .call_method(a, "promptText", "(Ljava/lang/String;Ljava/lang/String;ZZ)Ljava/lang/String;", &[JValue::Object(&t), JValue::Object(&i), JValue::Bool(multiline as u8), JValue::Bool(numeric as u8)])?
                .l()?;
            Ok(string_of(env, o))
        })
        .flatten()
    }

    pub fn data_dir() -> Option<PathBuf> {
        with_activity(|env, a| {
            let o = env.call_method(a, "dataDir", "()Ljava/lang/String;", &[])?.l()?;
            Ok(string_of(env, o))
        })
        .flatten()
        .map(PathBuf::from)
    }

    pub fn pick_file(_title: &str, _filter_name: &str, _extensions: &[&str]) -> Option<PathBuf> {
        with_activity(|env, a| {
            let o = env.call_method(a, "pickFile", "()Ljava/lang/String;", &[])?.l()?;
            Ok(string_of(env, o))
        })
        .flatten()
        .map(PathBuf::from)
    }

    pub fn save_target(_title: &str, suggested_name: &str, _filter_name: &str, _extensions: &[&str]) -> Option<SaveTarget> {
        let cache = with_activity(|env, a| {
            let o = env.call_method(a, "cacheDirPath", "()Ljava/lang/String;", &[])?.l()?;
            Ok(string_of(env, o))
        })
        .flatten()?;
        let safe: String = suggested_name.chars().map(|c| if c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') { c } else { '_' }).collect();
        Some(SaveTarget { path: PathBuf::from(cache).join(&safe), display_name: safe })
    }

    pub fn finish(target: SaveTarget) -> Result<String, String> {
        let staged = target.path.to_string_lossy().to_string();
        let saved = with_activity(|env, a| {
            let path = env.new_string(&staged)?;
            let name = env.new_string(&target.display_name)?;
            let o = env.call_method(a, "saveFile", "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;", &[JValue::Object(&path), JValue::Object(&name)])?.l()?;
            Ok(string_of(env, o))
        })
        .flatten();
        let _ = std::fs::remove_file(&target.path);
        saved.ok_or_else(|| "The file was not saved (cancelled).".to_string())
    }
}
