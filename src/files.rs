// SPDX-FileCopyrightText: 2026 Marc Jose <marc@hahn-jose.de>
// SPDX-License-Identifier: MIT

//! Finds the directories of the user, and writes files as a whole or not at all.

use crate::i18n::tr;
use std::env;
use std::fs;
use std::io::{Error, ErrorKind, Result, Write as _};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// A directory of the user from the environment, or one below the home directory without it.
///
/// Only an absolute path counts, as the XDG Base Directory Specification says. An empty one would
/// mean the current directory, where the files can be those of someone else.
#[must_use]
pub fn user_directory(variable: &str, below_home: &str) -> Option<PathBuf> {
    let absolute = |variable| {
        env::var_os(variable)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    absolute(variable).or_else(|| Some(absolute("HOME")?.join(below_home)))
}

/// The permissions of a directory such as `/tmp`.
const STICKY_AND_WRITABLE_FOR_ALL: u32 = 0o1002;

/// The file that a path means: the target of a symbolic link, also of one that is missing.
///
/// # Errors
///
/// If the path cannot be followed, or if it is a link in a directory such as `/tmp`. There,
/// everybody can place a link that leads root to another file. Linux refuses such links as well
/// when it opens a file.
pub fn target_of(path: &Path) -> Result<PathBuf> {
    // A directory that is missing is reported when the file is written
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return Ok(path.to_path_buf());
    };
    if !metadata.is_symlink() {
        return Ok(path.to_path_buf());
    }
    let directory = directory_of(path);
    if fs::metadata(directory)?.mode() & STICKY_AND_WRITABLE_FOR_ALL == STICKY_AND_WRITABLE_FOR_ALL
    {
        return Err(Error::new(
            ErrorKind::PermissionDenied,
            tr("It is a symbolic link in a directory where everybody can write"),
        ));
    }
    match fs::metadata(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        // Such as /dev/stdout, whose link names a pipe but no path
        Ok(metadata) if !metadata.is_file() => Ok(path.to_path_buf()),
        // The links end somewhere, or the call above had failed for another reason
        _ => target_of(&directory.join(fs::read_link(path)?)),
    }
}

/// The directory of a file. A name alone means the current one.
pub(crate) fn directory_of(path: &Path) -> &Path {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    }
}

/// A name for a new file next to another one.
fn name_beside(target: &Path) -> PathBuf {
    let mut name = std::ffi::OsString::from(".");
    name.push(target.file_name().unwrap_or_default());
    // Not the process alone: in a container, each run can have the same number
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_or(0, |now| now.as_nanos());
    name.push(format!(".{}-{now}.tmp", std::process::id()));
    target.with_file_name(name)
}

/// Checks that [`replace_file`] can write next to a file, with an empty file that it removes again.
/// Nothing else tells for sure: root, for example, may write anywhere but on a read-only disk.
///
/// # Errors
///
/// If no file can be created there.
pub fn check_writable_beside(target: &Path) -> Result<()> {
    let probe = name_beside(target);
    fs::File::create_new(&probe)?;
    fs::remove_file(&probe)
}

/// Writes a file so that no reader ever sees half of it: a new file next to it takes its place.
///
/// A symbolic link stays one, and its target is replaced. The new file takes over the permissions
/// of the old one and, where the user may do that, its owner.
///
/// # Errors
///
/// If the file cannot be written. The old one then stays as it is.
pub fn replace_file(path: &Path, content: &str) -> Result<()> {
    replace(path, content, false)
}

/// Like [`replace_file`], but only the owner can read the new file, whatever held for the old one.
///
/// # Errors
///
/// If the file cannot be written. The old one then stays as it is.
pub fn replace_private_file(path: &Path, content: &str) -> Result<()> {
    replace(path, content, true)
}

fn replace(path: &Path, content: &str, private: bool) -> Result<()> {
    let target = target_of(path)?;
    let old = fs::metadata(&target).ok();
    // Such as /dev/stdout
    if old.as_ref().is_some_and(|old| !old.is_file()) {
        return fs::write(&target, content);
    }

    let new = name_beside(&target);
    let write = || {
        // Nobody else reads it before it has the permissions of the old one
        let mode = if private || old.is_some() {
            0o600
        } else {
            0o666
        };
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(&new)?;
        file.write_all(content.as_bytes())?;
        if let Some(old) = &old {
            let _ = std::os::unix::fs::fchown(&file, Some(old.uid()), Some(old.gid()));
            let permissions = if private {
                fs::Permissions::from_mode(0o600)
            } else {
                old.permissions()
            };
            file.set_permissions(permissions)?;
        }
        file.sync_all()?;
        fs::rename(&new, &target)
    };
    write().inspect_err(|_| {
        let _ = fs::remove_file(&new);
    })
}
