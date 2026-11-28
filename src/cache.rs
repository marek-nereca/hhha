//! The last layout that passed validation, kept as `layout.cache.json` next
//! to the config file so the app still shows tiles when the layout host is
//! down. Only `ha::load_layout` writes it, with the exact downloaded text.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

const FILE: &str = "layout.cache.json";

fn file(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

/// The cached layout text, if there is one.
pub fn read(dir: &Path) -> Option<String> {
    fs::read_to_string(file(dir)).ok()
}

/// Replaces the cache. Written to a temporary file first, so a failed or
/// interrupted write leaves the previous cache in place.
pub fn write(dir: &Path, json: &str) -> io::Result<()> {
    let tmp = dir.join(format!("{FILE}.tmp"));
    fs::write(&tmp, json)?;
    fs::rename(tmp, file(dir))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::{env, process};

    /// A fresh, empty directory under the system temp dir, removed on drop.
    pub struct TempDir(pub PathBuf);

    impl TempDir {
        pub fn new(name: &str) -> Self {
            let dir = env::temp_dir().join(format!("hhha-test-{}-{name}", process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn read_without_a_cache_is_none() {
        let dir = TempDir::new("cache-empty");
        assert_eq!(read(&dir.0), None);
    }

    #[test]
    fn write_then_read_round_trips() {
        let dir = TempDir::new("cache-round-trip");
        let text = "{\"version\": 1,\n  \"items\": []}\n";
        write(&dir.0, text).unwrap();
        assert_eq!(read(&dir.0).as_deref(), Some(text));
        assert_eq!(fs::read(dir.0.join("layout.cache.json")).unwrap(), text.as_bytes());
    }

    #[test]
    fn write_replaces_the_cache_and_leaves_no_temporary_file() {
        let dir = TempDir::new("cache-replace");
        write(&dir.0, "first").unwrap();
        write(&dir.0, "second").unwrap();
        assert_eq!(read(&dir.0).as_deref(), Some("second"));
        let names: Vec<_> =
            fs::read_dir(&dir.0).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, ["layout.cache.json"]);
    }

    #[test]
    fn write_into_a_missing_directory_fails() {
        let dir = TempDir::new("cache-missing");
        assert!(write(&dir.0.join("nope"), "x").is_err());
    }
}
