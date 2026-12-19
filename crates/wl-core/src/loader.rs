//! Access to imported scripts and assets. `wl-core` never touches the filesystem directly:
//! the CLI supplies a filesystem loader, tests use [`MemLoader`].

use std::collections::HashMap;
use std::io;
use std::path::{Component, Path, PathBuf};

pub trait SourceLoader {
    /// True only for sources that already went through the macro expander.
    fn already_expanded(&self, _path: &Path) -> bool { false }
    fn exists(&self, path: &Path) -> bool;
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;
}

/// In-memory loader for tests and embedding.
#[derive(Debug, Default, Clone)]
pub struct MemLoader {
    files: HashMap<PathBuf, Vec<u8>>,
}

impl MemLoader {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with(mut self, path: impl AsRef<Path>, contents: impl Into<Vec<u8>>) -> Self {
        self.insert(path, contents);
        self
    }

    pub fn insert(&mut self, path: impl AsRef<Path>, contents: impl Into<Vec<u8>>) {
        self.files.insert(normalize(path.as_ref()), contents.into());
    }
}

impl SourceLoader for MemLoader {
    fn exists(&self, path: &Path) -> bool {
        self.files.contains_key(&normalize(path))
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.files
            .get(&normalize(path))
            .cloned()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "file not found"))
    }
}

/// Lexically removes `.` and `..` components so the same file always has the same key.
pub fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                let ends_in_name =
                    matches!(out.components().next_back(), Some(Component::Normal(_)));
                if ends_in_name {
                    out.pop();
                } else {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Directory containing `file` (empty path for a bare file name).
pub fn parent_dir(file: &Path) -> PathBuf {
    file.parent().map(Path::to_path_buf).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_keeps_every_leading_parent_dir() {
        let path = Path::new("../../../root.wl");

        assert_eq!(normalize(path), Path::new("../../../root.wl"));
    }

    #[test]
    fn normalize_removes_a_parent_dir_after_a_name() {
        let path = Path::new("a/./b/../../../c.wl");

        assert_eq!(normalize(path), Path::new("../c.wl"));
    }
}
