//! Nonblocking advisory lock for short read-modify-write state transactions.
use anyhow::{Context, Result};
use std::{
    fs::{File, OpenOptions},
    path::Path,
};

pub fn acquire(path: &Path) -> Result<File> {
    use std::os::{fd::AsRawFd, unix::fs::OpenOptionsExt};
    let parent = path.parent().context("State path has no parent")?;
    std::fs::create_dir_all(parent)?;
    let mut lock = path.as_os_str().to_owned();
    lock.push(".lock");
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(lock)?;
    anyhow::ensure!(
        file.metadata()?.is_file(),
        "State lock must be a regular file"
    );
    // SAFETY: flock operates on the live owned descriptor; File closes it on drop.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err(std::io::Error::last_os_error())
            .context("State is in use by another Yute instance");
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    #[test]
    fn exclusive_lock_released_on_drop() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("state.json");
        let a = super::acquire(&path).unwrap();
        assert!(super::acquire(&path).is_err());
        drop(a);
        assert!(super::acquire(&path).is_ok());
    }
}
