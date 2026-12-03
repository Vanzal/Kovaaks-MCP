//! Path guards, write log and name collision checks.
//!
//! This is the only code that creates files in the KovaaK's install. It only
//! ever creates *new* files, only inside the Scenarios or Playlists folder,
//! and only when the owner switched writing on.

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::error::{Error, Result};

/// The two folders the server may create files in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteDir {
    Scenarios,
    Playlists,
}

impl WriteDir {
    /// The one file extension allowed in this folder (with the dot).
    fn extension(self) -> &'static str {
        match self {
            WriteDir::Scenarios => ".sce",
            WriteDir::Playlists => ".json",
        }
    }

    fn path(self, cfg: &Config) -> PathBuf {
        match self {
            WriteDir::Scenarios => cfg.scenarios_dir(),
            WriteDir::Playlists => cfg.playlists_dir(),
        }
    }
}

/// Names Windows refuses to use for files, with or without an extension.
fn is_reserved(base: &str) -> bool {
    let upper = base.to_ascii_uppercase();
    if matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
        return true;
    }
    for prefix in ["COM", "LPT"] {
        if let Some(digit) = upper.strip_prefix(prefix) {
            if matches!(digit, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9") {
                return true;
            }
        }
    }
    false
}

/// Turns a user-supplied name into something safe to use as a file name
/// (without extension): forbidden characters are removed, surrounding
/// spaces and trailing dots are trimmed, and anything that could still be
/// dangerous or empty is rejected.
pub fn sanitize_file_stem(name: &str) -> Result<String> {
    let cleaned: String = name
        .chars()
        .filter(|c| !c.is_control() && !"<>:\"/\\|?*".contains(*c))
        .collect();
    let stem = cleaned
        .trim_start_matches(' ')
        .trim_end_matches([' ', '.'])
        .to_string();

    let reject = |why: &str| Err(Error::UnsafePath(format!("\"{name}\" {why}")));
    if stem.is_empty() || stem == "." || stem == ".." {
        return reject("is empty once unsafe characters are removed");
    }
    // Windows treats `CON.txt` like `CON`, so only the part before the
    // first dot counts; trailing spaces there are ignored too.
    let base = stem.split('.').next().unwrap_or("").trim_end_matches(' ');
    if is_reserved(base) {
        return reject("is a reserved Windows device name");
    }
    if stem.len() > 200 {
        return reject("is longer than 200 bytes");
    }
    Ok(stem)
}

/// True for symlinks, and on Windows also junctions and other reparse points.
fn is_link(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    false
}

/// Checks that `file_name` is a plain, already-clean file name for this
/// folder, that the folder is the genuine one (no links on the way), and
/// that nothing exists at the target yet. Returns the full target path.
pub fn resolve_target(cfg: &Config, dir: WriteDir, file_name: &str) -> Result<PathBuf> {
    // 1. The name must be exactly "<clean stem><allowed extension>".
    let unsafe_name = || Error::UnsafePath(format!("\"{file_name}\" is not a plain file name"));
    if file_name.contains(['/', '\\', ':']) {
        return Err(unsafe_name());
    }
    let stem = file_name
        .strip_suffix(dir.extension())
        .ok_or_else(unsafe_name)?;
    if sanitize_file_stem(stem)? != stem {
        return Err(unsafe_name());
    }

    // 2. No symlink or junction on the folder or anything above it, up to
    // (not including) the install root, which the owner chose themselves.
    let folder = dir.path(cfg);
    let mut current: &Path = &folder;
    while current != cfg.install_root {
        let meta = fs::symlink_metadata(current).map_err(|e| Error::io(current, e))?;
        if is_link(&meta) {
            return Err(Error::UnsafePath(format!(
                "{} is a link, not a real folder",
                current.display()
            )));
        }
        match current.parent() {
            Some(parent) => current = parent,
            None => break,
        }
    }

    // 3. The real location must be the expected folder under the real root.
    let canonical_folder = fs::canonicalize(&folder).map_err(|e| Error::io(&folder, e))?;
    let canonical_root =
        fs::canonicalize(&cfg.install_root).map_err(|e| Error::io(&cfg.install_root, e))?;
    let relative = folder
        .strip_prefix(&cfg.install_root)
        .map_err(|_| Error::UnsafePath(format!("{} is outside the install", folder.display())))?;
    if canonical_folder != canonical_root.join(relative) {
        return Err(Error::UnsafePath(format!(
            "{} does not resolve to the expected folder",
            folder.display()
        )));
    }

    // 4. Never touch something that is already there (a dangling link counts).
    let target = folder.join(file_name);
    if fs::symlink_metadata(&target).is_ok() {
        return Err(Error::AlreadyExists(target.display().to_string()));
    }
    Ok(target)
}

/// Creates a brand-new file with `bytes` and records it in the write log.
/// Fails (leaving everything untouched) if writing is disabled, the path is
/// unsafe, or the file already exists.
pub fn write_new_file(
    cfg: &Config,
    dir: WriteDir,
    file_name: &str,
    bytes: &[u8],
) -> Result<PathBuf> {
    if !cfg.writes_enabled {
        return Err(Error::WritesDisabled);
    }
    let target = resolve_target(cfg, dir, file_name)?;

    // Open the log first: if it cannot be written, no file is created.
    fs::create_dir_all(&cfg.log_dir).map_err(|e| Error::io(&cfg.log_dir, e))?;
    let log_path = cfg.log_dir.join("writes.log");
    let mut log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .map_err(|e| Error::io(&log_path, e))?;

    // `create_new` fails if the file exists, even if it appeared since the
    // check above, so an existing file can never be overwritten.
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&target)
        .map_err(|e| {
            if e.kind() == ErrorKind::AlreadyExists {
                Error::AlreadyExists(target.display().to_string())
            } else {
                Error::io(&target, e)
            }
        })?;
    file.write_all(bytes).map_err(|e| Error::io(&target, e))?;
    file.flush().map_err(|e| Error::io(&target, e))?;

    let line = format!(
        "{}\t{}\n",
        chrono::Local::now().to_rfc3339(),
        target.display()
    );
    log.write_all(line.as_bytes())
        .map_err(|e| Error::io(&log_path, e))?;
    Ok(target)
}
