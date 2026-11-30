//! The program's own library of saved settings: one `.axoncfg` file per entry (the format of [`crate::settings_file`]) in
//! a folder the program manages, so nobody has to pick a place on disk to keep a set of settings. Entries can be saved,
//! loaded, renamed, deleted, exported to any file and imported from one.
//!
//! A name is validated before it ever touches the file system (no path separators, no tricks, nothing the common
//! operating systems reserve), so a name can never point outside the library folder. Files are written to a temporary
//! name and renamed into place, so an interrupted save cannot leave a half-written entry.

use std::fs;
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::settings_file::{SettingsFile, EXTENSION};

/// Longest name, in characters.
pub const MAX_NAME: usize = 60;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum LibraryError {
    #[error("Give the settings a name.")]
    Empty,
    #[error("The name can be at most {MAX_NAME} characters.")]
    TooLong,
    #[error("The name cannot contain {0:?}.")]
    BadCharacter(char),
    #[error("\"{0}\" cannot be used as a name.")]
    Reserved(String),
    #[error("There is already a saved setting called \"{0}\".")]
    Exists(String),
    #[error("There is no saved setting called \"{0}\".")]
    Missing(String),
    #[error("{0}")]
    Io(String),
    #[error("Not a usable settings file: {0}")]
    BadFile(String),
}

fn io(context: &str, e: std::io::Error) -> LibraryError {
    LibraryError::Io(format!("{context}: {e}"))
}

/// One saved entry, as listed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub model: String,
    pub firmware: String,
}

/// Checks a name typed by the user and returns it trimmed.
pub fn clean_name(raw: &str) -> Result<String, LibraryError> {
    const DEVICE_NAMES: [&str; 22] =
        ["CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9"];
    let name = raw.trim();
    if name.is_empty() {
        return Err(LibraryError::Empty);
    }
    if name.chars().count() > MAX_NAME {
        return Err(LibraryError::TooLong);
    }
    if let Some(c) = name.chars().find(|c| c.is_control() || "/\\:*?\"<>|".contains(*c)) {
        return Err(LibraryError::BadCharacter(c));
    }
    if name.starts_with('.') || name.ends_with('.') {
        return Err(LibraryError::Reserved(name.to_string()));
    }
    let first_part = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    if DEVICE_NAMES.contains(&first_part.as_str()) {
        return Err(LibraryError::Reserved(name.to_string()));
    }
    Ok(name.to_string())
}

fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

#[derive(Clone, Debug)]
pub struct Library {
    dir: PathBuf,
}

impl Library {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Library { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path_of(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.{EXTENSION}"))
    }

    /// Names of all entries (file names only; nothing is opened). A missing folder is an empty library.
    fn names(&self) -> Vec<String> {
        let suffix = format!(".{EXTENSION}");
        let Ok(read) = fs::read_dir(&self.dir) else { return Vec::new() };
        read.filter_map(|e| e.ok())
            .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
            .filter_map(|e| {
                let file = e.file_name().to_string_lossy().to_string();
                let cut = file.len().checked_sub(suffix.len())?;
                (file.is_char_boundary(cut) && file[cut..].eq_ignore_ascii_case(&suffix) && cut > 0).then(|| file[..cut].to_string())
            })
            .collect()
    }

    /// The stored name that matches `name` ignoring case (file systems differ on case), if there is one.
    pub fn find(&self, name: &str) -> Option<String> {
        self.names().into_iter().find(|n| same_name(n, name))
    }

    pub fn exists(&self, name: &str) -> bool {
        self.find(name).is_some()
    }

    /// All readable entries, sorted by name. Files that are not valid settings files are left out.
    pub fn list(&self) -> Vec<Entry> {
        let mut entries: Vec<Entry> = self
            .names()
            .into_iter()
            .filter_map(|name| {
                let text = fs::read_to_string(self.path_of(&name)).ok()?;
                let file = SettingsFile::parse(&text).ok()?;
                Some(Entry { name, model: file.model, firmware: file.firmware })
            })
            .collect();
        entries.sort_by_key(|e| e.name.to_lowercase());
        entries
    }

    /// `wanted`, or `wanted 2`, `wanted 3`... if that name is taken. Always a valid name.
    pub fn unique_name(&self, wanted: &str) -> String {
        let base = clean_name(wanted).unwrap_or_else(|_| "Settings".to_string());
        if !self.exists(&base) {
            return base;
        }
        for n in 2.. {
            let suffix = format!(" {n}");
            let room = MAX_NAME - suffix.chars().count();
            let candidate = format!("{}{suffix}", base.chars().take(room).collect::<String>().trim_end());
            if !self.exists(&candidate) {
                return candidate;
            }
        }
        unreachable!("an unused name always exists")
    }

    fn write(&self, name: &str, bytes: &[u8]) -> Result<(), LibraryError> {
        fs::create_dir_all(&self.dir).map_err(|e| io("Cannot create the library folder", e))?;
        let temporary = self.dir.join(format!(".{name}.saving"));
        fs::write(&temporary, bytes).map_err(|e| io("Cannot write the settings", e))?;
        fs::rename(&temporary, self.path_of(name)).map_err(|e| {
            let _ = fs::remove_file(&temporary);
            io("Cannot save the settings", e)
        })
    }

    /// Saves a new entry. Never overwrites: an existing name is an error.
    pub fn save(&self, name: &str, file: &SettingsFile) -> Result<String, LibraryError> {
        let name = clean_name(name)?;
        if self.exists(&name) {
            return Err(LibraryError::Exists(name));
        }
        self.write(&name, file.to_text().as_bytes())?;
        Ok(name)
    }

    pub fn load(&self, name: &str) -> Result<SettingsFile, LibraryError> {
        let stored = self.find(name).ok_or_else(|| LibraryError::Missing(name.to_string()))?;
        let text = fs::read_to_string(self.path_of(&stored)).map_err(|e| io("Cannot read the settings", e))?;
        SettingsFile::parse(&text).map_err(|e| LibraryError::BadFile(e.to_string()))
    }

    /// Renames an entry. Changing only the capitals of a name is allowed; taking another entry's name is not.
    pub fn rename(&self, from: &str, to: &str) -> Result<String, LibraryError> {
        let from = self.find(from).ok_or_else(|| LibraryError::Missing(from.to_string()))?;
        let to = clean_name(to)?;
        if to == from {
            return Ok(to);
        }
        if !same_name(&to, &from) && self.exists(&to) {
            return Err(LibraryError::Exists(to));
        }
        fs::rename(self.path_of(&from), self.path_of(&to)).map_err(|e| io("Cannot rename the settings", e))?;
        Ok(to)
    }

    pub fn delete(&self, name: &str) -> Result<(), LibraryError> {
        let stored = self.find(name).ok_or_else(|| LibraryError::Missing(name.to_string()))?;
        fs::remove_file(self.path_of(&stored)).map_err(|e| io("Cannot delete the settings", e))
    }

    /// Copies an entry to any file (the user's choice of place); the entry stays in the library.
    pub fn export(&self, name: &str, destination: &Path) -> Result<(), LibraryError> {
        let stored = self.find(name).ok_or_else(|| LibraryError::Missing(name.to_string()))?;
        fs::copy(self.path_of(&stored), destination).map(|_| ()).map_err(|e| io("Cannot export the settings", e))
    }

    /// Adds a settings file to the library under the file's name (made unique). The file is checked first: a file that
    /// is not a settings file adds nothing.
    pub fn import(&self, source: &Path) -> Result<String, LibraryError> {
        let text = fs::read_to_string(source).map_err(|e| io("Cannot read the file", e))?;
        let file = SettingsFile::parse(&text).map_err(|e| LibraryError::BadFile(e.to_string()))?;
        let stem = source.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let readable: String = stem.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '_' } else { c }).collect();
        let name = self.unique_name(if readable.trim().is_empty() { "Imported settings" } else { &readable });
        self.write(&name, file.to_text().as_bytes())?;
        Ok(name)
    }
}
