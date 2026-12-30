//! The finished folder: every file of it, read once, and the digest that names exactly this state.
//!
//! Everything later (server, scanners, report, answers) refers to these bytes. Reading once means
//! the pages the browser sees are the pages that were digested, even if a builder is still writing.

use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::problem::Problem;

/// How [`Folder::digest`] is made, said in the report so that anyone can make it again.
pub const DIGEST_IS: &str = "sha256 of the lines '<sha256 of the file, hex>  <path with />' of every file, sorted by the bytes of the path (the same as sha256sum over that list)";

#[derive(Debug, Clone)]
pub struct Folder {
    root: PathBuf,
    /// Path with `/` to content. A `BTreeMap` of strings iterates in byte order, which is the
    /// order `LC_ALL=C sort` gives.
    files: BTreeMap<String, Vec<u8>>,
}

fn refuse(detail: String) -> Problem {
    Problem::new("folder", "The folder cannot be checked", detail)
}

fn walk(dir: &Path, prefix: &str, out: &mut BTreeMap<String, Vec<u8>>) -> Result<(), Problem> {
    let entries = std::fs::read_dir(dir).map_err(|e| refuse(format!("{}: {e}", dir.display())))?;
    for entry in entries {
        let entry = entry.map_err(|e| refuse(format!("{}: {e}", dir.display())))?;
        let path = entry.path();
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            return Err(refuse(format!("{}: the name is not UTF-8", path.display())));
        };
        if name.contains('\n') {
            return Err(refuse(format!("{:?}: a name with a line break", path)));
        }
        let rel = format!("{prefix}{name}");
        // `file_type` does not follow links, so a link is seen as a link.
        let kind = entry
            .file_type()
            .map_err(|e| refuse(format!("{rel}: {e}")))?;
        if kind.is_dir() {
            walk(&path, &format!("{rel}/"), out)?;
        } else if kind.is_file() {
            let bytes = std::fs::read(&path).map_err(|e| refuse(format!("{rel}: {e}")))?;
            out.insert(rel, bytes);
        } else {
            // A link can point anywhere, also outside what was checked and what goes online.
            return Err(refuse(format!(
                "{rel} is a symbolic link or a special file; a finished folder holds plain files only"
            )));
        }
    }
    Ok(())
}

pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

impl Folder {
    pub fn read(root: &Path) -> Result<Self, Problem> {
        let root = root
            .canonicalize()
            .map_err(|e| refuse(format!("{}: {e}", root.display())))?;
        if !root.is_dir() {
            return Err(refuse(format!("{} is not a folder", root.display())));
        }
        let mut files = BTreeMap::new();
        walk(&root, "", &mut files)?;
        if files.is_empty() {
            return Err(refuse(format!("{} holds no file", root.display())));
        }
        Ok(Self { root, files })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn get(&self, path: &str) -> Option<&[u8]> {
        self.files.get(path).map(Vec::as_slice)
    }

    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.files.keys().map(String::as_str)
    }

    /// The pages: every `.html` file.
    pub fn pages(&self) -> Vec<&str> {
        self.paths()
            .filter(|p| p.ends_with(".html") || p.ends_with(".htm"))
            .collect()
    }

    pub fn digest(&self) -> String {
        let mut lines = Vec::new();
        for (path, bytes) in &self.files {
            // sha256sum marks a line whose name needed escaping with a leading backslash.
            let escaped = path.replace('\\', "\\\\").replace('\r', "\\r");
            let mark = if escaped == *path { "" } else { "\\" };
            lines.extend_from_slice(
                format!("{mark}{}  {escaped}\n", hex(&Sha256::digest(bytes))).as_bytes(),
            );
        }
        hex(&Sha256::digest(&lines))
    }
}
