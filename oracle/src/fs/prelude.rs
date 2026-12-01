//! What the cases of the filesystem share. Each arm compiles this against
//! its own `fs`.

// An arm may not need every import.
#![allow(unused_imports)]

use super::fs;
use crate::observe::bytes;
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;

/// The names in a directory, in order: a directory lists them in an order
/// of its own.
pub async fn names(dir: impl AsRef<Path>) -> io::Result<Vec<String>> {
    let mut entries = fs::read_dir(dir).await?;
    let mut names = Vec::new();
    while let Some(entry) = entries.next_entry().await? {
        names.push(entry.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    Ok(names)
}

/// Everything below `root`, a line for each entry, in the order of their
/// paths: a directory with its mode, a file with its mode, its links and
/// what it holds, a link with where it points. This is what a case leaves
/// behind, for it to note.
pub async fn tree(root: impl AsRef<Path>) -> Vec<String> {
    let root = root.as_ref();
    let mut lines = Vec::new();
    // The directories still to list, each by its path from the root with a
    // slash after it. The root itself is the empty path.
    let mut pending = vec![String::new()];
    while let Some(dir) = pending.pop() {
        let Ok(names) = names(root.join(&dir)).await else {
            let dir = if dir.is_empty() { "<root>/" } else { &dir };
            lines.push(format!("{dir} cannot be listed"));
            continue;
        };
        for name in names {
            let path = format!("{dir}{name}");
            let full = root.join(&path);
            let meta = fs::symlink_metadata(&full).await.unwrap();
            let mode = meta.permissions().mode() & 0o7777;
            if meta.is_dir() {
                lines.push(format!("{path}/ {mode:o}"));
                pending.push(format!("{path}/"));
            } else if meta.is_symlink() {
                let target = fs::read_link(&full).await.unwrap();
                // A link into the scratch directory, which a note may not
                // name.
                let target = match target.strip_prefix(root) {
                    Ok(below) if below.as_os_str().is_empty() => "<root>".into(),
                    Ok(below) => Path::new("<root>").join(below),
                    Err(_) => target,
                };
                lines.push(format!("{path} -> {}", target.display()));
            } else {
                let held = bytes(&fs::read(&full).await.unwrap());
                lines.push(format!("{path} {mode:o} x{} {held}", meta.nlink()));
            }
        }
    }
    lines.sort();
    lines
}
