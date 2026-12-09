// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 devgalib and Skiff contributors

//! Cross-platform positioned file IO and small filesystem helpers.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use crate::manifest::numbered_name;

/// Reads exactly `buf.len()` bytes at `offset` without moving a shared cursor,
/// so many tasks can read the same file in parallel.
pub fn read_exact_at(f: &File, buf: &mut [u8], offset: u64) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt;
        f.read_exact_at(buf, offset)
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileExt;
        let mut done = 0;
        while done < buf.len() {
            let n = f.seek_read(&mut buf[done..], offset + done as u64)?;
            if n == 0 {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "file is shorter than expected"));
            }
            done += n;
        }
        Ok(())
    }
}

/// Writes all of `buf` at `offset`.
pub fn write_all_at(f: &File, buf: &[u8], offset: u64) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt;
        f.write_all_at(buf, offset)
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileExt;
        let mut done = 0;
        while done < buf.len() {
            let n = f.seek_write(&buf[done..], offset + done as u64)?;
            if n == 0 {
                return Err(io::Error::new(io::ErrorKind::WriteZero, "disk refused the write"));
            }
            done += n;
        }
        Ok(())
    }
}

/// `dir/name`, or `dir/name (1).ext`, `dir/name (2).ext`, … if it already exists.
pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() && !part_path(&first).exists() {
        return first;
    }
    (1..)
        .map(|n| dir.join(numbered_name(name, n)))
        .find(|p| !p.exists() && !part_path(p).exists())
        .expect("unbounded search")
}

/// Temporary name a file is written under until it is complete.
pub fn part_path(dest: &Path) -> PathBuf {
    let mut s = dest.as_os_str().to_owned();
    s.push(".skiffpart");
    PathBuf::from(s)
}

/// Opens a folder (or reveals a file) in the system file manager.
pub fn open_in_file_manager(path: &Path) {
    let target = if path.is_file() { path.parent().unwrap_or(path) } else { path };
    #[cfg(windows)]
    let cmd = "explorer";
    #[cfg(target_os = "macos")]
    let cmd = "open";
    #[cfg(all(unix, not(target_os = "macos")))]
    let cmd = "xdg-open";
    let _ = std::process::Command::new(cmd).arg(target).spawn();
}
