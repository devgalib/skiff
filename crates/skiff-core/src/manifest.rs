// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 devgalib and Skiff contributors

//! What gets sent: a flat list of files and folders with relative paths.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Relative path using `/` separators, e.g. `Photos/2024/img.jpg`.
    pub path: String,
    pub size: u64,
    #[serde(default)]
    pub dir: bool,
}

/// A top-level item the user picked (shown in the accept dialog).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Root {
    pub name: String,
    pub dir: bool,
    pub size: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Manifest {
    pub entries: Vec<Entry>,
    pub roots: Vec<Root>,
    pub total_bytes: u64,
    pub file_count: u64,
}

impl Manifest {
    pub fn title(&self) -> String {
        match self.roots.as_slice() {
            [] => "Empty transfer".into(),
            [one] => one.name.clone(),
            [first, rest @ ..] => format!("{} + {} more", first.name, rest.len()),
        }
    }
}

/// A manifest plus the local source path of every entry (same order).
pub struct SourceSet {
    pub manifest: Manifest,
    pub sources: Vec<PathBuf>,
    pub skipped: u64,
}

/// Walks the selected files and folders and builds the manifest.
pub fn build(paths: &[PathBuf]) -> Result<SourceSet> {
    let mut used = HashSet::new();
    let mut m = Manifest::default();
    let mut sources = Vec::new();
    let mut skipped = 0;

    for p in paths {
        let Ok(meta) = std::fs::metadata(p) else {
            skipped += 1;
            continue;
        };
        let base = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Shared".into());
        let name = unique_root(&base, &mut used);

        if meta.is_dir() {
            let mut root_size = 0;
            m.entries.push(Entry { path: name.clone(), size: 0, dir: true });
            sources.push(p.clone());
            for e in WalkDir::new(p).min_depth(1).follow_links(false).sort_by_file_name() {
                let Ok(e) = e else {
                    skipped += 1;
                    continue;
                };
                let Ok(rel) = e.path().strip_prefix(p) else { continue };
                let rel = rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
                let path = format!("{name}/{rel}");
                let ft = e.file_type();
                if ft.is_dir() {
                    m.entries.push(Entry { path, size: 0, dir: true });
                    sources.push(e.path().to_path_buf());
                } else if ft.is_file() {
                    let Ok(md) = e.metadata() else {
                        skipped += 1;
                        continue;
                    };
                    root_size += md.len();
                    m.file_count += 1;
                    m.entries.push(Entry { path, size: md.len(), dir: false });
                    sources.push(e.path().to_path_buf());
                } else {
                    // Symlinks, sockets, devices: not transferred.
                    skipped += 1;
                }
            }
            m.total_bytes += root_size;
            m.roots.push(Root { name, dir: true, size: root_size });
        } else if meta.is_file() {
            m.total_bytes += meta.len();
            m.file_count += 1;
            m.entries.push(Entry { path: name.clone(), size: meta.len(), dir: false });
            sources.push(p.clone());
            m.roots.push(Root { name, dir: false, size: meta.len() });
        } else {
            skipped += 1;
        }
    }

    if m.entries.is_empty() {
        bail!("Nothing to send: the selected items could not be read");
    }
    Ok(SourceSet { manifest: m, sources, skipped })
}

/// Total size and file count of a path (used for the send list preview).
/// `progress` is called periodically with running totals.
pub fn measure(path: &Path, mut progress: impl FnMut(u64, u64)) -> (u64, u64) {
    let (mut bytes, mut files) = (0u64, 0u64);
    for e in WalkDir::new(path).follow_links(false).into_iter().flatten() {
        if e.file_type().is_file() {
            bytes += e.metadata().map(|m| m.len()).unwrap_or(0);
            files += 1;
            if files % 512 == 0 {
                progress(bytes, files);
            }
        }
    }
    progress(bytes, files);
    (bytes, files)
}

fn unique_root(base: &str, used: &mut HashSet<String>) -> String {
    if used.insert(base.to_lowercase()) {
        return base.to_string();
    }
    (2..).map(|n| numbered_name(base, n)).find(|c| used.insert(c.to_lowercase())).expect("unbounded search")
}

/// `report.pdf` + 2 -> `report (2).pdf`
pub fn numbered_name(name: &str, n: u32) -> String {
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    format!("{stem} ({n}){ext}")
}

/// Turns a relative path received from a peer into a safe local relative path.
/// Rejects anything that could escape the download folder.
pub fn sanitize_rel_path(p: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for comp in p.split(['/', '\\']) {
        match comp {
            "" | "." => continue,
            ".." => return None,
            c => {
                let clean = sanitize_component(c);
                // Belt and braces: the cleaned component must be a single normal part.
                let mut parts = Path::new(&clean).components();
                match (parts.next(), parts.next()) {
                    (Some(Component::Normal(_)), None) => out.push(clean),
                    _ => return None,
                }
            }
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

/// Makes one path component valid on both Windows and Linux.
fn sanitize_component(c: &str) -> String {
    let mut s: String = c
        .chars()
        .map(|ch| match ch {
            '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
            ch if (ch as u32) < 32 => '_',
            ch => ch,
        })
        .collect();
    while s.ends_with('.') || s.ends_with(' ') {
        s.pop();
    }
    if s.is_empty() {
        s.push('_');
    }
    let stem = s.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit());
    if reserved {
        s.insert(0, '_');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_traversal() {
        assert!(sanitize_rel_path("../etc/passwd").is_none());
        assert!(sanitize_rel_path("a/../../b").is_none());
        assert!(sanitize_rel_path("").is_none());
        assert!(sanitize_rel_path("/").is_none());
    }

    #[test]
    fn cleans_names() {
        assert_eq!(sanitize_rel_path("/abs/x.txt").unwrap(), PathBuf::from("abs").join("x.txt"));
        assert_eq!(sanitize_rel_path("C:/x").unwrap(), PathBuf::from("C_").join("x"));
        assert_eq!(sanitize_rel_path("a/CON.txt").unwrap(), PathBuf::from("a").join("_CON.txt"));
        assert_eq!(sanitize_rel_path("what?.txt").unwrap(), PathBuf::from("what_.txt"));
    }

    #[test]
    fn numbering() {
        assert_eq!(numbered_name("a.tar.gz", 2), "a.tar (2).gz");
        assert_eq!(numbered_name("folder", 1), "folder (1)");
        assert_eq!(numbered_name(".bashrc", 1), ".bashrc (1)");
    }
}
