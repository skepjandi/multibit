//! The wallpaper library: a flat directory (`data_dir()/wallpapers/`) of copied media files.

use crate::media::{classify_path, MediaKind};
use crate::WallpaperError;
use serde::Serialize;
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Item {
    pub path: String,
    pub name: String,
    pub kind: MediaKind,
    pub size: u64,
}

#[derive(Debug, Clone)]
pub struct Library {
    dir: PathBuf,
}

impl Library {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    pub fn default_dir() -> PathBuf {
        multibit_config::data_dir().join("wallpapers")
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn item(&self, name: &str, kind: MediaKind, size: u64) -> Item {
        Item {
            path: self.dir.join(name).to_string_lossy().into_owned(),
            name: name.to_owned(),
            kind,
            size,
        }
    }

    /// Media files in the library, sorted by name. A missing directory is an empty library.
    pub fn list(&self) -> Result<Vec<Item>, WallpaperError> {
        let entries = match fs::read_dir(&self.dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(WallpaperError::io("reading wallpaper library", e)),
        };
        let mut items = Vec::new();
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(kind) = classify_path(Path::new(&name)) {
                items.push(self.item(&name, kind, meta.len()));
            }
        }
        items.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(items)
    }

    /// Copies `src` into the library (the original is untouched). A name collision gets a
    /// numeric suffix. A file that already lives in the library is returned as is.
    pub fn add(&self, src: &Path) -> Result<Item, WallpaperError> {
        let meta = fs::metadata(src)
            .map_err(|e| WallpaperError::io(format!("reading {}", src.display()), e))?;
        if !meta.is_file() {
            return Err(WallpaperError::InvalidArgument(format!(
                "{} is not a file",
                src.display()
            )));
        }
        let kind = classify_path(src).ok_or_else(|| {
            WallpaperError::InvalidArgument(format!(
                "{} is not a supported image, gif or video",
                src.display()
            ))
        })?;
        let file_name = src
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.is_empty() && !n.starts_with('.'))
            .ok_or_else(|| {
                WallpaperError::InvalidArgument(format!("invalid file name in {}", src.display()))
            })?;

        fs::create_dir_all(&self.dir)
            .map_err(|e| WallpaperError::io("creating wallpaper library", e))?;
        if let (Ok(a), Ok(b)) = (
            src.parent().map(fs::canonicalize).transpose(),
            fs::canonicalize(&self.dir),
        ) {
            if a.as_deref() == Some(b.as_path()) {
                return Ok(self.item(file_name, kind, meta.len()));
            }
        }

        let name = self.unique_name(file_name);
        let target = self.dir.join(&name);
        let partial = self.dir.join(format!(".{name}.part"));
        let copied = fs::copy(src, &partial).and_then(|_| fs::rename(&partial, &target));
        if let Err(e) = copied {
            let _ = fs::remove_file(&partial);
            return Err(WallpaperError::io("copying into the library", e));
        }
        Ok(self.item(&name, kind, meta.len()))
    }

    /// Writes `data` into the library as `file_name` (suffixed on collision). `data` must yield at
    /// most `max_bytes + 1` bytes; a longer stream is rejected and nothing is kept.
    pub fn store(
        &self,
        file_name: &str,
        mut data: impl Read,
        max_bytes: u64,
    ) -> Result<Item, WallpaperError> {
        let kind = classify_path(Path::new(file_name)).ok_or_else(|| {
            WallpaperError::InvalidArgument(format!("{file_name} is not a supported media name"))
        })?;
        fs::create_dir_all(&self.dir)
            .map_err(|e| WallpaperError::io("creating wallpaper library", e))?;
        let name = self.unique_name(file_name);
        let partial = self.dir.join(format!(".{name}.part"));
        let written = fs::File::create(&partial)
            .and_then(|mut f| std::io::copy(&mut data, &mut f))
            .map_err(|e| WallpaperError::io("writing the library file", e));
        let size = match written {
            Ok(n) if n <= max_bytes => n,
            Ok(_) => {
                let _ = fs::remove_file(&partial);
                return Err(WallpaperError::InvalidArgument(format!(
                    "download exceeds {max_bytes} bytes"
                )));
            }
            Err(e) => {
                let _ = fs::remove_file(&partial);
                return Err(e);
            }
        };
        if let Err(e) = fs::rename(&partial, self.dir.join(&name)) {
            let _ = fs::remove_file(&partial);
            return Err(WallpaperError::io("finishing the library file", e));
        }
        Ok(self.item(&name, kind, size))
    }

    fn unique_name(&self, file_name: &str) -> String {
        if !self.dir.join(file_name).exists() {
            return file_name.to_owned();
        }
        let path = Path::new(file_name);
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(file_name);
        let ext = path.extension().and_then(|s| s.to_str());
        (1u32..)
            .map(|n| match ext {
                Some(ext) => format!("{stem}-{n}.{ext}"),
                None => format!("{stem}-{n}"),
            })
            .find(|candidate| !self.dir.join(candidate).exists())
            .unwrap_or_else(|| file_name.to_owned())
    }

    /// Resolves `path` (absolute or a bare name) to a file directly inside the library.
    /// Rejects `..`, nested directories and anything resolving outside the library.
    pub fn resolve(&self, path: &Path) -> Result<PathBuf, WallpaperError> {
        let bad = |why: &str| {
            WallpaperError::InvalidArgument(format!(
                "{} is not a library file ({why})",
                path.display()
            ))
        };
        if path.components().any(|c| matches!(c, Component::ParentDir)) {
            return Err(bad("path traversal"));
        }
        let full = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.dir.join(path)
        };
        let name = full.file_name().ok_or_else(|| bad("no file name"))?;
        let parent = full.parent().ok_or_else(|| bad("no parent"))?;
        let parent = fs::canonicalize(parent).map_err(|_| bad("outside the library"))?;
        let dir = fs::canonicalize(&self.dir).map_err(|_| bad("library does not exist"))?;
        if parent != dir {
            return Err(bad("outside the library"));
        }
        let resolved = dir.join(name);
        // symlink_metadata: removing a symlink removes the link, never its target.
        match fs::symlink_metadata(&resolved) {
            Ok(m) if !m.is_dir() => Ok(self.dir.join(name)),
            _ => Err(WallpaperError::NotFound(path.display().to_string())),
        }
    }

    pub fn remove(&self, path: &Path) -> Result<(), WallpaperError> {
        let target = self.resolve(path)?;
        fs::remove_file(&target).map_err(|e| WallpaperError::io("removing library file", e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, Library, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let lib = Library::new(tmp.path().join("lib"));
        let src = tmp.path().join("src");
        fs::create_dir_all(&src).unwrap();
        (tmp, lib, src)
    }

    #[test]
    fn add_copies_and_lists_sorted() {
        let (_t, lib, src) = setup();
        assert!(lib.list().unwrap().is_empty());
        let b = src.join("b.png");
        let a = src.join("a.mp4");
        fs::write(&b, b"png").unwrap();
        fs::write(&a, b"video!").unwrap();
        let item = lib.add(&b).unwrap();
        assert_eq!(item.kind, MediaKind::Image);
        assert_eq!(item.size, 3);
        lib.add(&a).unwrap();
        assert!(b.exists(), "original must be kept");
        let names: Vec<_> = lib.list().unwrap().into_iter().map(|i| i.name).collect();
        assert_eq!(names, ["a.mp4", "b.png"]);
    }

    #[test]
    fn store_enforces_the_size_cap_and_leaves_no_partial_file() {
        let (_t, lib, _src) = setup();
        let item = lib.store("a.jpg", &b"12345"[..], 5).unwrap();
        assert_eq!(item.size, 5);
        assert!(lib.store("b.jpg", &b"123456"[..], 5).is_err());
        assert!(lib.store("c.txt", &b"1"[..], 5).is_err());
        let names: Vec<_> = fs::read_dir(lib.dir())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["a.jpg"]);
    }

    #[test]
    fn add_rejects_unknown_types_and_dirs() {
        let (_t, lib, src) = setup();
        let txt = src.join("x.txt");
        fs::write(&txt, b"x").unwrap();
        assert!(lib.add(&txt).is_err());
        assert!(lib.add(&src).is_err());
        assert!(lib.add(&src.join("missing.png")).is_err());
    }

    #[test]
    fn collisions_get_a_suffix_and_in_library_files_are_not_recopied() {
        let (_t, lib, src) = setup();
        let p = src.join("a.png");
        fs::write(&p, b"1").unwrap();
        let first = lib.add(&p).unwrap();
        let second = lib.add(&p).unwrap();
        assert_eq!(first.name, "a.png");
        assert_eq!(second.name, "a-1.png");
        let again = lib.add(Path::new(&second.path)).unwrap();
        assert_eq!(again.name, "a-1.png");
        assert_eq!(lib.list().unwrap().len(), 2);
    }

    #[test]
    fn remove_by_name_or_path_and_rejects_traversal() {
        let (t, lib, src) = setup();
        let p = src.join("a.png");
        fs::write(&p, b"1").unwrap();
        let outside = t.path().join("secret.png");
        fs::write(&outside, b"s").unwrap();
        let item = lib.add(&p).unwrap();
        assert!(lib.remove(Path::new("../secret.png")).is_err());
        assert!(lib
            .remove(&lib.dir().join("..").join("secret.png"))
            .is_err());
        assert!(lib.remove(&outside).is_err());
        assert!(lib.remove(&src.join("a.png")).is_err());
        assert!(outside.exists() && p.exists());
        lib.remove(Path::new(&item.path)).unwrap();
        assert!(lib.list().unwrap().is_empty());
        assert!(matches!(
            lib.remove(Path::new("a.png")),
            Err(WallpaperError::NotFound(_))
        ));
    }

    #[test]
    fn remove_by_bare_name() {
        let (_t, lib, src) = setup();
        let p = src.join("a.png");
        fs::write(&p, b"1").unwrap();
        lib.add(&p).unwrap();
        lib.remove(Path::new("a.png")).unwrap();
        assert!(lib.list().unwrap().is_empty());
    }
}
