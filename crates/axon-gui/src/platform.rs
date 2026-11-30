//! What differs between the desktop and Android: where the program keeps its files, and how the user picks or saves one.
//!
//! On the desktop this uses the system file dialogs. On Android it asks `AxonActivity` (the Java side of the app) to show the
//! system document picker: a picked document is copied into the app's cache folder and handed back as a path, so the rest of
//! the program reads it like any other file; an export is written to the cache folder first and then copied to the place the
//! user chose.

use std::path::{Path, PathBuf};

/// The folder where the program keeps its settings library and jingle.
pub fn data_dir() -> Option<PathBuf> {
    imp::data_dir()
}

/// Asks the user for a file to open. `None` if they cancel.
pub fn pick_file(title: &str, filter_name: &str, extensions: &[&str]) -> Option<PathBuf> {
    imp::pick_file(title, filter_name, extensions)
}

/// Asks the user where to save a file. Write the file to [`SaveTarget::path`], then call [`SaveTarget::finish`].
pub fn save_target(title: &str, suggested_name: &str, filter_name: &str, extensions: &[&str]) -> Option<SaveTarget> {
    imp::save_target(title, suggested_name, filter_name, extensions)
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

    /// Completes the save. Returns a description of where the file ended up.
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
    use jni::objects::{JObject, JString, JValue};
    use jni::{JNIEnv, JavaVM};

    fn with_activity<R>(f: impl FnOnce(&mut JNIEnv, &JObject) -> jni::errors::Result<R>) -> Option<R> {
        let ctx = ndk_context::android_context();
        // SAFETY: android-activity keeps the VM and the activity alive for the whole process.
        let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }.ok()?;
        let mut env = vm.attach_current_thread().ok()?;
        let activity = unsafe { JObject::from_raw(ctx.context().cast()) };
        let result = f(&mut env, &activity);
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

    pub fn data_dir() -> Option<PathBuf> {
        with_activity(|env, a| {
            let o = env.call_method(a, "dataDir", "()Ljava/lang/String;", &[])?.l()?;
            Ok(string_of(env, o))
        })
        .flatten()
        .map(PathBuf::from)
    }

    /// Blocks until the user has picked a document (or cancelled). Runs on the program's own thread, not Android's UI thread.
    pub fn pick_file(_title: &str, _filter_name: &str, _extensions: &[&str]) -> Option<PathBuf> {
        with_activity(|env, a| {
            let o = env.call_method(a, "pickFile", "()Ljava/lang/String;", &[])?.l()?;
            Ok(string_of(env, o))
        })
        .flatten()
        .map(PathBuf::from)
    }

    pub fn save_target(_title: &str, suggested_name: &str, _filter_name: &str, _extensions: &[&str]) -> Option<SaveTarget> {
        // Ask where to save first; the file is written to the cache folder and copied there when the program calls `finish`.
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
