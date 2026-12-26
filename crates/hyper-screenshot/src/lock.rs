// Ported from DankMaterialShell (MIT), HyperDE's tree:
//   core/internal/utils/instancelock.go (LockSelectionOverlay, TryLock, lockPath, lockHolderPID)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: `std::fs::File::try_lock` instead of flock(2); the lock's name is this program's.
//
// Owner: app-screenshot.

use std::ffi::OsString;
use std::fs::{File, TryLockError};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

/// Shared by the region selector and the colour picker: one grabbing overlay at a time.
pub const SELECTION_OVERLAY_LOCK: &str = "hyper-screenshot-selection-overlay";

/// What the Wayland client connects to when `WAYLAND_DISPLAY` is unset (`defaultWaylandDisplay`).
const DEFAULT_WAYLAND_DISPLAY: &str = "wayland-0";

/// A held lock, released on drop.
#[derive(Debug)]
pub struct FileLock {
    file: File,
}

impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

/// Go's `filepath.Base`.
fn base_name(path: &str) -> &str {
    if path.is_empty() {
        return ".";
    }
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return "/";
    }
    trimmed.rsplit('/').next().unwrap_or(trimmed)
}

/// `lockPath`: `$XDG_RUNTIME_DIR/{name}-{uid}-{display}.lock`, `display` the base name of `$WAYLAND_DISPLAY`
/// (`wayland-0` when unset or `.`, `..`, `/`); `None` without a runtime directory.
pub fn lock_path(name: &str, env: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let runtime = env("XDG_RUNTIME_DIR").filter(|dir| !dir.is_empty())?;
    let display = env("WAYLAND_DISPLAY")
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_default();
    let display = match base_name(&display) {
        "." | ".." | "/" => DEFAULT_WAYLAND_DISPLAY,
        other => other,
    };
    // SAFETY: getuid has no preconditions and cannot fail.
    let uid = unsafe { libc::getuid() };
    Some(PathBuf::from(runtime).join(format!("{name}-{uid}-{display}.lock")))
}

/// `lockHolderPID`: the pid the lock file holds, 0 when none.
fn holder_pid(path: &Path) -> u32 {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(0)
}

/// `LockSelectionOverlay` at `path`: `Ok(Some(lock))`, `Ok(None)` when locking is impossible (runs unguarded), `Err`
/// with `another hyper-screenshot selection overlay is already open (pid N)` when another process holds it.
pub fn lock_at(path: Option<PathBuf>) -> Result<Option<FileLock>, String> {
    let Some(path) = path else {
        log::debug!("selection overlay lock unavailable: no runtime directory");
        return Ok(None);
    };
    let file = match std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(&path)
    {
        Ok(file) => file,
        Err(error) => {
            log::debug!("selection overlay lock unavailable: {error}");
            return Ok(None);
        }
    };
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            return Err(match holder_pid(&path) {
                0 => "another hyper-screenshot selection overlay is already open".to_owned(),
                pid => format!(
                    "another hyper-screenshot selection overlay is already open (pid {pid})"
                ),
            });
        }
        Err(TryLockError::Error(error)) => {
            log::debug!("selection overlay lock unavailable: {error}");
            return Ok(None);
        }
    }
    if file.set_len(0).is_ok() {
        let _ = (&file).write_all(std::process::id().to_string().as_bytes());
    }
    Ok(Some(FileLock { file }))
}

/// `LockSelectionOverlay` with the process environment.
pub fn lock_selection_overlay() -> Result<Option<FileLock>, String> {
    lock_at(lock_path(SELECTION_OVERLAY_LOCK, &|name| {
        std::env::var_os(name)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runtime_dir(name: &str) -> PathBuf {
        let dir = crate::test_support::tmp_dir()
            .join("hyper-screenshot-lock")
            .join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn paths() {
        let dir = runtime_dir("paths");
        // SAFETY: getuid has no preconditions.
        let uid = unsafe { libc::getuid() };
        let env = |display: Option<&'static str>| {
            let dir = dir.clone();
            move |name: &str| match name {
                "XDG_RUNTIME_DIR" => Some(dir.clone().into_os_string()),
                "WAYLAND_DISPLAY" => display.map(OsString::from),
                _ => None,
            }
        };
        let expect =
            |display: &str| dir.join(format!("{SELECTION_OVERLAY_LOCK}-{uid}-{display}.lock"));
        assert_eq!(
            lock_path(SELECTION_OVERLAY_LOCK, &env(Some("wayland-1"))),
            Some(expect("wayland-1"))
        );
        assert_eq!(
            lock_path(SELECTION_OVERLAY_LOCK, &env(Some("/run/user/x/wayland-7"))),
            Some(expect("wayland-7"))
        );
        for display in [None, Some(""), Some("."), Some(".."), Some("/")] {
            assert_eq!(
                lock_path(SELECTION_OVERLAY_LOCK, &env(display)),
                Some(expect("wayland-0")),
                "{display:?}"
            );
        }
        assert_eq!(lock_path(SELECTION_OVERLAY_LOCK, &|_| None), None);
    }

    #[test]
    fn a_second_lock_fails_with_the_pid() {
        let dir = runtime_dir("second");
        let path = dir.join("overlay.lock");
        let first = lock_at(Some(path.clone()))
            .unwrap()
            .expect("the first lock");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            std::process::id().to_string()
        );
        let second = lock_at(Some(path.clone())).unwrap_err();
        assert_eq!(
            second,
            format!(
                "another hyper-screenshot selection overlay is already open (pid {})",
                std::process::id()
            )
        );
        // Without a pid in the file.
        std::fs::write(&path, "").unwrap();
        assert_eq!(
            lock_at(Some(path.clone())).unwrap_err(),
            "another hyper-screenshot selection overlay is already open"
        );
        drop(first);
        assert!(lock_at(Some(path)).unwrap().is_some(), "released on drop");
    }

    #[test]
    fn no_lock_without_a_directory() {
        assert!(lock_at(None).unwrap().is_none());
        let missing = runtime_dir("missing").join("no/such/dir/overlay.lock");
        assert!(lock_at(Some(missing)).unwrap().is_none());
    }
}
