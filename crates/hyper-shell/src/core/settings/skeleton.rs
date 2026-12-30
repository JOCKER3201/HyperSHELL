// hyper-shell, no QML counterpart: the comments-only main file the shell writes at its first start (the skeleton rule
// of the settings specification, section 1.5, the same for HyperWM, the shell and HyperDE).
//
// The skeleton has no active statement: a full example in the main file would pin every default forever (the main file
// beats every other layer). It says what the file is, the priority of the layers, where the modules and the packaged
// defaults are, and where the documentation is. It is written with O_EXCL only when neither the main file nor its
// module directory exists, not in safe mode, and not with `HYPERDE_CONFIG_DIR` (tests, rigs, the acceptance farm) or
// `$HYPER_SHELL_CONFIG`.

use std::path::Path;

use hyper_shell_logic::catalogue::PROGRAM;
use hypertk_luaconf::paths::Locations;
use hypertk_luaconf::write::create_exclusive;

/// The skeleton's text, naming the packaged defaults in `defaults_dir` (`$DEFAULTS`).
pub fn skeleton_text(defaults_dir: &Path) -> String {
    let file = PROGRAM.file_name();
    let modules = PROGRAM.module_dir_name();
    let defaults = defaults_dir.join(file);
    let defaults = defaults.display();
    format!(
        "-- {file}: your settings of the desktop shell.
--
-- The shell wrote this file once, with comments only; it is yours to edit. The settings application writes only this
-- file: it edits the values you change here, or adds them to the last hypershell.config{{}} call of this file. A
-- setting that a module sets cannot be changed from here, so the application shows it locked.
--
-- Priority, highest first: the modules in {modules}/ next to this file, where the earlier name wins (00-x.lua beats
-- 10-y.lua, which beats 99-z.lua); this file; the packaged defaults ({defaults}); the built-in defaults. A setting left
-- out keeps its default, so write only what you want to change, for example:
--
--     hypershell.config{{ dark_mode = false, idle = {{ dim_battery = 60 }} }}
--
-- The shell's runtime state (do not disturb, the dock's apps, the quick settings' switches) is not kept here: the
-- shell writes it to its state file, hyper-shell-state.lua in $XDG_STATE_HOME/HyperDE.
--
-- docs/CONFIG.md describes the files, the layers, the modules and every key.
"
    )
}

/// Whether the skeleton rule asks for the skeleton now: neither the main file nor its module directory exists
/// (a dangling symlink counts as existing), not in safe mode, `HYPERDE_CONFIG_DIR` unset, and no main file override.
pub fn skeleton_due(locations: &Locations, main_override: Option<&Path>) -> bool {
    if locations.safe_mode || locations.config_dir_overridden || main_override.is_some() {
        return false;
    }
    let main = locations.main_file(PROGRAM);
    let modules = locations.config_dir.join(PROGRAM.module_dir_name());
    let exists = |path: &Path| path.symlink_metadata().is_ok();
    !exists(&main) && !exists(&modules)
}

/// Writes the skeleton as `$CFG/hyper-shell.lua` (creating `$CFG`) when [`skeleton_due`] says so. Returns whether it
/// wrote it; a failure is logged and changes nothing else (the defaults apply without a main file).
pub fn write_skeleton_if_due(locations: &Locations, main_override: Option<&Path>) -> bool {
    if !skeleton_due(locations, main_override) {
        return false;
    }
    let main = locations.main_file(PROGRAM);
    match create_exclusive(&main, skeleton_text(&locations.defaults_dir).as_bytes()) {
        Ok(written) => {
            if written {
                log::info!("settings: wrote the comments-only {}", main.display());
            }
            written
        }
        Err(error) => {
            log::warn!(
                "settings: the skeleton {} was not written: {error}",
                main.display()
            );
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::path::PathBuf;

    use super::*;
    use crate::core::settings::testing::{LuaFixture, TestDir};

    /// Locations below `dir` with `$CFG` from XDG_CONFIG_HOME (no HYPERDE_CONFIG_DIR), plus `extra`.
    fn xdg_locations(dir: &Path, extra: &[(&str, &str)]) -> Locations {
        let vars: Vec<(String, OsString)> = [
            ("XDG_CONFIG_HOME", dir.join("xdg")),
            ("HYPERDE_STATE_DIR", dir.join("state")),
            ("HYPERDE_DEFAULTS_DIR", dir.join("defaults")),
        ]
        .into_iter()
        .map(|(name, path)| (name.to_owned(), path.into_os_string()))
        .chain(
            extra
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).into())),
        )
        .collect();
        Locations::from_vars(&|name| {
            vars.iter()
                .find(|(var, _)| var == name)
                .map(|(_, value)| value.clone())
        })
        .unwrap()
    }

    #[test]
    fn the_skeleton_is_written_once_on_a_first_start() {
        let dir = TestDir::new("skeleton-first-start");
        let locations = xdg_locations(dir.path(), &[]);
        let main = dir.path().join("xdg/HyperDE/hyper-shell.lua");
        assert_eq!(locations.main_file(PROGRAM), main);
        assert!(skeleton_due(&locations, None));
        assert!(write_skeleton_if_due(&locations, None));
        let text = std::fs::read_to_string(&main).unwrap();
        assert_eq!(text, skeleton_text(&dir.path().join("defaults")));
        assert!(!skeleton_due(&locations, None), "the main file exists now");
        assert!(!write_skeleton_if_due(&locations, None));
        // A file the user changed is never replaced.
        std::fs::write(&main, "hypershell.config{ dark_mode = false }\n").unwrap();
        assert!(!write_skeleton_if_due(&locations, None));
        assert_eq!(
            std::fs::read_to_string(&main).unwrap(),
            "hypershell.config{ dark_mode = false }\n"
        );
    }

    #[test]
    fn the_skeleton_has_only_comments_and_evaluates_to_the_defaults() {
        let fixture = LuaFixture::new("skeleton-comments");
        let text = skeleton_text(&fixture.path().join("defaults"));
        for line in text.lines() {
            assert!(line.is_empty() || line.starts_with("--"), "{line:?}");
        }
        assert!(text.contains("hyper-shell.lua.d/"));
        assert!(text.contains("docs/CONFIG.md"));
        assert!(
            text.contains(
                &fixture
                    .path()
                    .join("defaults/hyper-shell.lua")
                    .display()
                    .to_string()
            )
        );
        assert!(text.contains("00-x.lua"));
        fixture.write("hyper-shell.lua", &text);
        let snapshot = fixture.source().snapshot();
        assert!(snapshot.errors().is_empty(), "{:?}", snapshot.errors());
        assert!(
            snapshot.generation().scalars().is_empty(),
            "no value is set"
        );
    }

    #[test]
    fn no_skeleton_when_the_rule_says_no() {
        let dir = TestDir::new("skeleton-rule");
        let base = xdg_locations(dir.path(), &[]);
        let modules = dir.path().join("xdg/HyperDE/hyper-shell.lua.d");
        // A module directory alone is the user's configuration.
        std::fs::create_dir_all(&modules).unwrap();
        assert!(!skeleton_due(&base, None));
        std::fs::remove_dir(&modules).unwrap();
        // A dangling symlink as the main file counts as existing.
        std::fs::create_dir_all(dir.path().join("xdg/HyperDE")).unwrap();
        let main = base.main_file(PROGRAM);
        std::os::unix::fs::symlink(dir.path().join("nowhere.lua"), &main).unwrap();
        assert!(!skeleton_due(&base, None));
        std::fs::remove_file(&main).unwrap();
        assert!(skeleton_due(&base, None));
        // Safe mode, from the variable or the flag.
        assert!(!skeleton_due(
            &xdg_locations(dir.path(), &[("HYPERDE_SAFE_MODE", "1")]),
            None
        ));
        assert!(!skeleton_due(&base.clone().with_safe_mode(true), None));
        // HYPERDE_CONFIG_DIR (tests, rigs) and a main file override.
        let config_dir = dir.path().join("cfg").display().to_string();
        let overridden = xdg_locations(dir.path(), &[("HYPERDE_CONFIG_DIR", &config_dir)]);
        assert!(overridden.config_dir_overridden);
        assert!(!skeleton_due(&overridden, None));
        assert!(!write_skeleton_if_due(&overridden, None));
        assert!(!PathBuf::from(&config_dir).exists());
        assert!(!skeleton_due(&base, Some(&dir.path().join("mine.lua"))));
        // Nothing was written by any of these.
        assert!(!main.exists());
    }
}
