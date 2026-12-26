// Ported from DankMaterialShell (MIT), HyperDE's tree:
//   core/internal/screenshot/state.go
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: the file is `$XDG_CACHE_HOME/hyper-screenshot/screenshot-state.json` (DMS: `…/dms/screenshot-state.json`);
// the cache directory is a parameter for the tests.
//
// Owner: app-screenshot.

use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::Region;

/// `PersistentState`.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct PersistentState {
    #[serde(default)]
    pub last_region: Region,
}

/// The state file under a cache directory.
pub fn state_file(cache_dir: &Path) -> PathBuf {
    cache_dir
        .join("hyper-screenshot")
        .join("screenshot-state.json")
}

/// The user's cache directory: `$XDG_CACHE_HOME`, else `$HOME/.cache`.
pub fn cache_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("XDG_CACHE_HOME").filter(|dir| !dir.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(|home| PathBuf::from(home).join(".cache"))
}

/// `LoadState`: missing or unparsable → empty.
pub fn load(cache_dir: &Path) -> io::Result<PersistentState> {
    match std::fs::read(state_file(cache_dir)) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes).unwrap_or_default()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(PersistentState::default()),
        Err(error) => Err(error),
    }
}

/// `SaveState`: the directory created (0755), the JSON two-space indented.
pub fn save(cache_dir: &Path, state: &PersistentState) -> io::Result<()> {
    let path = state_file(cache_dir);
    if let Some(dir) = path.parent() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o755)
            .create(dir)?;
    }
    let json = serde_json::to_string_pretty(state).map_err(io::Error::other)?;
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o644)
        .open(&path)?;
    file.write_all(json.as_bytes())
}

/// `GetLastRegion` in the user's cache directory (empty on any error).
pub fn last_region() -> Region {
    cache_dir()
        .and_then(|dir| load(&dir).ok())
        .map(|state| state.last_region)
        .unwrap_or_default()
}

/// `SaveLastRegion` in the user's cache directory.
pub fn save_last_region(region: Region) -> io::Result<()> {
    let dir = cache_dir().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "neither XDG_CACHE_HOME nor HOME is set",
        )
    })?;
    let mut state = load(&dir).unwrap_or_default();
    state.last_region = region;
    save(&dir, &state)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cache(name: &str) -> PathBuf {
        let dir = crate::test_support::tmp_dir()
            .join("hyper-screenshot-state")
            .join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn round_trip_and_layout() {
        let dir = cache("round-trip");
        assert_eq!(load(&dir).unwrap(), PersistentState::default());
        let state = PersistentState {
            last_region: Region {
                x: 10,
                y: -20,
                width: 300,
                height: 400,
                output: "DP-1".into(),
            },
        };
        save(&dir, &state).unwrap();
        assert_eq!(load(&dir).unwrap(), state);
        // Go's json.MarshalIndent(state, "", "  ").
        assert_eq!(
            std::fs::read_to_string(state_file(&dir)).unwrap(),
            "{\n  \"last_region\": {\n    \"x\": 10,\n    \"y\": -20,\n    \"width\": 300,\n    \"height\": 400,\n    \"output\": \"DP-1\"\n  }\n}"
        );
        // The output is omitted when empty.
        save(
            &dir,
            &PersistentState {
                last_region: Region::default(),
            },
        )
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(state_file(&dir)).unwrap(),
            "{\n  \"last_region\": {\n    \"x\": 0,\n    \"y\": 0,\n    \"width\": 0,\n    \"height\": 0\n  }\n}"
        );
    }

    #[test]
    fn a_corrupt_file_is_empty() {
        let dir = cache("corrupt");
        std::fs::create_dir_all(state_file(&dir).parent().unwrap()).unwrap();
        std::fs::write(state_file(&dir), "{ not json").unwrap();
        assert_eq!(load(&dir).unwrap(), PersistentState::default());
        std::fs::write(state_file(&dir), "{}").unwrap();
        assert_eq!(load(&dir).unwrap(), PersistentState::default());
    }
}
