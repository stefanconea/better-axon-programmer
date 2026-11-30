use std::path::PathBuf;

use axon_core::config::ConfigBlock;
use axon_core::settings_file::SettingsFile;
use axon_core::settings_library::{clean_name, Entry, Library, LibraryError, MAX_NAME};
use axon_core::sim::REAL_MAXMK2_HEX;

/// A fresh folder in the system temp dir, removed when the test ends.
struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        Temp(std::env::temp_dir().join(format!("axon-library-test-{tag}-{}-{nanos}", std::process::id())))
    }
    fn library(&self) -> Library {
        Library::new(self.0.join("library"))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn settings(model: &str) -> SettingsFile {
    SettingsFile { model: model.into(), firmware: "AISV112208".into(), block: ConfigBlock::from_hex(REAL_MAXMK2_HEX).unwrap() }
}

#[test]
fn a_saved_entry_is_listed_and_loads_back_exactly() {
    let t = Temp::new("roundtrip");
    let lib = t.library();
    assert!(lib.list().is_empty(), "a library that does not exist yet is empty");
    assert_eq!(lib.save("Racing setup", &settings("MAXMK2")).unwrap(), "Racing setup");
    assert_eq!(lib.list(), vec![Entry { name: "Racing setup".into(), model: "MAXMK2".into(), firmware: "AISV112208".into() }]);
    assert_eq!(lib.load("Racing setup").unwrap(), settings("MAXMK2"));
    assert_eq!(lib.load("racing SETUP").unwrap(), settings("MAXMK2"), "names match ignoring case");
}

#[test]
fn saving_never_overwrites() {
    let t = Temp::new("overwrite");
    let lib = t.library();
    lib.save("A", &settings("MAXMK2")).unwrap();
    assert_eq!(lib.save("a", &settings("MINIMK2")), Err(LibraryError::Exists("a".into())));
    assert_eq!(lib.load("A").unwrap().model, "MAXMK2", "the original is untouched");
    assert_eq!(lib.list().len(), 1);
}

#[test]
fn names_that_could_escape_the_folder_or_break_a_file_system_are_refused() {
    for bad in ["", "   ", "../escape", "a/b", "a\\b", "x:y", "what?", "a*b", "q\"q", "<a>", "p|q", ".hidden", "ends.", "CON", "nul", "com1", "LPT9.txt", "tab\there"] {
        assert!(clean_name(bad).is_err(), "{bad:?} must be refused");
    }
    assert_eq!(clean_name(&"x".repeat(MAX_NAME + 1)), Err(LibraryError::TooLong));
    assert!(clean_name(&"x".repeat(MAX_NAME)).is_ok());
    assert_eq!(clean_name("  Servo 1 (fast) v1.2  ").unwrap(), "Servo 1 (fast) v1.2");
    assert!(clean_name("Réglage été").is_ok(), "letters beyond ASCII are fine");
    // and nothing is written outside the library when such a name is tried
    let t = Temp::new("escape");
    let lib = t.library();
    assert!(lib.save("../escape", &settings("MAXMK2")).is_err());
    assert!(!t.0.join("escape.axoncfg").exists());
}

#[test]
fn rename_moves_an_entry_and_refuses_to_take_another_name() {
    let t = Temp::new("rename");
    let lib = t.library();
    lib.save("One", &settings("MAXMK2")).unwrap();
    lib.save("Two", &settings("MINIMK2")).unwrap();
    assert_eq!(lib.rename("One", "Uno").unwrap(), "Uno");
    assert!(!lib.exists("One") && lib.exists("Uno"));
    assert_eq!(lib.rename("Uno", "two"), Err(LibraryError::Exists("two".into())), "another entry's name, ignoring case");
    assert_eq!(lib.rename("Uno", "UNO").unwrap(), "UNO", "changing only the capitals is allowed");
    assert_eq!(lib.rename("Uno", "bad/name"), Err(LibraryError::BadCharacter('/')));
    assert_eq!(lib.rename("Nothing", "x"), Err(LibraryError::Missing("Nothing".into())));
    assert_eq!(lib.load("UNO").unwrap().model, "MAXMK2", "the content moved with the name");
    assert_eq!(lib.list().len(), 2);
}

#[test]
fn delete_removes_only_that_entry() {
    let t = Temp::new("delete");
    let lib = t.library();
    lib.save("Keep", &settings("MAXMK2")).unwrap();
    lib.save("Drop", &settings("MAXMK2")).unwrap();
    lib.delete("drop").unwrap();
    assert_eq!(lib.list().iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["Keep"]);
    assert_eq!(lib.delete("Drop"), Err(LibraryError::Missing("Drop".into())));
    assert_eq!(lib.delete("../Keep"), Err(LibraryError::Missing("../Keep".into())), "a path is not a name");
    assert!(lib.exists("Keep"));
}

#[test]
fn export_copies_the_entry_to_a_file_that_can_be_imported_again() {
    let t = Temp::new("export");
    let lib = t.library();
    lib.save("Mine", &settings("MAXMK2")).unwrap();
    let out = t.0.join("somewhere").join("copy.axoncfg");
    std::fs::create_dir_all(out.parent().unwrap()).unwrap();
    lib.export("Mine", &out).unwrap();
    assert_eq!(SettingsFile::parse(&std::fs::read_to_string(&out).unwrap()).unwrap(), settings("MAXMK2"));
    assert!(lib.exists("Mine"), "export keeps the entry");

    let other = Temp::new("export-other");
    let lib2 = other.library();
    assert_eq!(lib2.import(&out).unwrap(), "copy");
    assert_eq!(lib2.load("copy").unwrap(), settings("MAXMK2"));
    assert_eq!(lib.export("Nope", &out), Err(LibraryError::Missing("Nope".into())));
}

#[test]
fn import_checks_the_file_and_makes_the_name_unique() {
    let t = Temp::new("import");
    let lib = t.library();
    lib.save("Mine", &settings("MAXMK2")).unwrap();
    let good = t.0.join("Mine.axoncfg");
    std::fs::write(&good, settings("MINIMK2").to_text()).unwrap();
    assert_eq!(lib.import(&good).unwrap(), "Mine 2", "an existing name is never overwritten");
    assert_eq!(lib.import(&good).unwrap(), "Mine 3");
    assert_eq!(lib.load("Mine").unwrap().model, "MAXMK2");
    assert_eq!(lib.load("Mine 2").unwrap().model, "MINIMK2");

    let junk = t.0.join("junk.axoncfg");
    std::fs::write(&junk, "this is not a settings file").unwrap();
    assert!(matches!(lib.import(&junk), Err(LibraryError::BadFile(_))));
    assert!(matches!(lib.import(&t.0.join("missing.axoncfg")), Err(LibraryError::Io(_))));
    assert_eq!(lib.list().len(), 3, "a bad file adds nothing");
}

#[test]
fn the_list_is_sorted_and_ignores_files_that_are_not_entries() {
    let t = Temp::new("list");
    let lib = t.library();
    for n in ["banana", "Apple", "cherry"] {
        lib.save(n, &settings("MAXMK2")).unwrap();
    }
    std::fs::write(lib.dir().join("notes.txt"), "x").unwrap();
    std::fs::write(lib.dir().join("broken.axoncfg"), "not a settings file").unwrap();
    std::fs::create_dir(lib.dir().join("folder.axoncfg")).unwrap();
    assert_eq!(lib.list().iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["Apple", "banana", "cherry"]);
}

#[test]
fn unique_name_counts_up() {
    let t = Temp::new("unique");
    let lib = t.library();
    assert_eq!(lib.unique_name("MAXMK2"), "MAXMK2");
    lib.save("MAXMK2", &settings("MAXMK2")).unwrap();
    assert_eq!(lib.unique_name("maxmk2"), "maxmk2 2", "taken ignoring case; the wanted spelling is kept");
    lib.save("MAXMK2 2", &settings("MAXMK2")).unwrap();
    assert_eq!(lib.unique_name("MAXMK2"), "MAXMK2 3");
    assert_eq!(lib.unique_name("???"), "Settings", "an unusable suggestion falls back to a plain name");
    assert!(clean_name(&lib.unique_name(&"y".repeat(200))).is_ok());
}

#[test]
fn a_save_leaves_no_temporary_file_behind() {
    let t = Temp::new("tmpfiles");
    let lib = t.library();
    lib.save("Clean", &settings("MAXMK2")).unwrap();
    let files: Vec<String> = std::fs::read_dir(lib.dir()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect();
    assert_eq!(files, ["Clean.axoncfg"]);
}
