//! Shared atomic private file publication and advisory locks.
use crate::Result;
use nix::fcntl::{Flock, FlockArg};
use serde::Serialize;
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    os::unix::fs::PermissionsExt,
    path::Path,
};

pub fn atomic(path: &Path, content: &[u8]) -> Result<()> {
    publish(path, content, true)
}
/// `atomic` without the fsync, for files only running processes read: on btrfs an fsync
/// can wait seconds for the log commit, and the daemon's event loop must not.
pub fn replace(path: &Path, content: &[u8]) -> Result<()> {
    publish(path, content, false)
}
fn publish(path: &Path, content: &[u8], durable: bool) -> Result<()> {
    let parent = path.parent().ok_or("Invalid state path")?;
    fs::create_dir_all(parent)?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    temporary.write_all(content)?;
    if durable {
        temporary.as_file().sync_all()?;
    }
    temporary.persist(path)?;
    Ok(())
}
pub fn json_write<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    crate::state::write(path, &serde_json::to_value(value)?)
}
pub fn lock(path: &Path) -> Result<Flock<File>> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    Flock::lock(file, FlockArg::LockExclusive).map_err(|(_, error)| error.into())
}
