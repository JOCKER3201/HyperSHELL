// hyper-shell, no QML counterpart: the props of one section of hyper-shell.lua (`idle`, `screensaver`,
// `wallpaper_video`, the former child schemas org.hyperde.shell.idle, .screensaver and .wallpaper-video;
// docs/SHELL-P5.md, "Settings"), bound to the shell's settings source the way core/settings.rs binds the top-level
// keys: every prop reads its key, follows changes on disk and writes when set; a write that fails on disk is kept in
// memory, a write the files refuse puts the prop back (core/settings.rs, `bind_key`).
//
// Complete in the contract; owner: idle-policy (it keeps and tests it; p5-screensaver and p5-wallpaper-video use it).

use std::any::Any;
use std::cell::RefCell;

use hypertk::Prop;
use hypertk::gvariant::{FromVariant, ToVariant};
use hypertk::settings::LuaSettings;

use crate::core::settings::{bind_key, default_of};

/// The props of one section. Keep it for as long as the props are used: it holds the bindings.
pub struct KeySet {
    section: &'static str,
    source: Option<LuaSettings>,
    bindings: RefCell<Vec<Box<dyn Any>>>,
}

impl KeySet {
    /// Every prop at its key's built-in default, kept in memory (tests, headless contexts, no settings files).
    pub fn in_memory(section: &'static str) -> KeySet {
        KeySet {
            section,
            source: None,
            bindings: RefCell::new(Vec::new()),
        }
    }

    /// The props bound to the section's keys of `source` (the shell's settings source, `Settings::source`).
    pub fn bind(source: &LuaSettings, section: &'static str) -> KeySet {
        KeySet {
            section,
            source: Some(source.clone()),
            bindings: RefCell::new(Vec::new()),
        }
    }

    /// The section (`idle`).
    pub fn section(&self) -> &'static str {
        self.section
    }

    /// Whether the props are bound to the settings source (false: in memory).
    pub fn is_bound(&self) -> bool {
        self.source.is_some()
    }

    /// The dotted key path of `key` in the section (`idle.dim_ac`).
    pub fn path(&self, key: &str) -> String {
        format!("{}.{key}", self.section)
    }

    /// The prop of `key` (its name in the section, `dim_ac`): bound to the settings source, or in memory at the
    /// key's built-in default. `fallback` is used (logged) only when the catalogue lacks the key or its value does not
    /// convert; the settings' tests check that every fallback equals the built-in default.
    pub fn prop<T: ToVariant + FromVariant + Clone + PartialEq + 'static>(
        &self,
        key: &str,
        fallback: T,
    ) -> Prop<T> {
        let path = self.path(key);
        match &self.source {
            None => match default_of::<T>(&path) {
                Ok(value) => Prop::new(value),
                Err(error) => {
                    log::warn!("settings: {path}: {error}");
                    Prop::new(fallback)
                }
            },
            Some(source) => match bind_key::<T>(source, &path) {
                Ok(setting) => {
                    let prop = setting.prop().clone();
                    self.bindings.borrow_mut().push(Box::new(setting));
                    prop
                }
                Err(error) => {
                    log::warn!("settings: {path}: {error}");
                    Prop::new(fallback)
                }
            },
        }
    }
}

/// Checks that `props` (every prop of a section's settings, by key name, as its variant) are exactly the section's
/// catalogue keys and hold their built-in defaults (number types compared after conversion).
#[cfg(test)]
pub(crate) fn assert_section_defaults(section: &str, props: &[(&str, hypertk::gvariant::Variant)]) {
    use hypertk::settings::coerce_variant;
    let catalogue = hyper_shell_logic::catalogue::catalogue();
    let mut keys: Vec<&str> = catalogue
        .keys()
        .filter(|desc| desc.path.0.len() == 2 && desc.path.0[0] == section)
        .map(|desc| desc.path.0[1].as_str())
        .collect();
    let mut names: Vec<&str> = props.iter().map(|(name, _)| *name).collect();
    keys.sort_unstable();
    names.sort_unstable();
    assert_eq!(names, keys, "every key of {section} has a prop");
    for (name, value) in props {
        let desc = catalogue
            .get(&hypertk_luaconf::value::KeyPath(vec![
                section.to_owned(),
                (*name).to_owned(),
            ]))
            .unwrap();
        let default = desc.default.to_variant(&desc.ty).unwrap();
        let default = coerce_variant(&default, &value.variant_type()).unwrap_or(default);
        assert_eq!(&default, value, "{section}.{name}");
    }
}

#[cfg(test)]
mod tests {
    use hypertk::core::EventLoop;

    use super::*;
    use crate::core::settings::testing::{LuaFixture, run_until};

    #[test]
    fn in_memory_props_are_the_built_in_defaults() {
        let keys = KeySet::in_memory("idle");
        assert!(!keys.is_bound());
        assert_eq!(keys.section(), "idle");
        assert_eq!(keys.path("dim_ac"), "idle.dim_ac");
        // The catalogue's defaults win over the fallbacks given here.
        assert_eq!(keys.prop::<u32>("dim_battery", 7).get(), 120);
        assert_eq!(keys.prop::<f64>("dim_level", 0.0).get(), 0.6);
        assert_eq!(
            keys.prop::<String>("suspend_action_ac", String::new())
                .get(),
            "suspend"
        );
        // A key the catalogue lacks takes the fallback (logged).
        assert_eq!(keys.prop::<u32>("no_such_key", 7).get(), 7);
        // A value that does not convert takes the fallback too.
        assert_eq!(keys.prop::<String>("dim_battery", "x".into()).get(), "x");
    }

    #[test]
    fn a_missing_section_falls_back() {
        let keys = KeySet::in_memory("no_such_section");
        assert!(keys.prop::<bool>("enabled", true).get());
        assert_eq!(keys.prop::<u32>("dim_ac", 42).get(), 42);
    }

    #[test]
    fn bound_props_follow_the_file_and_write_their_keys() {
        let fixture = LuaFixture::new("idle-keys-bind");
        fixture.write(
            "hyper-shell.lua",
            "hypershell.config{\n  idle = { dim_ac = 45 },\n}\n",
        );
        let event_loop = EventLoop::new().unwrap();
        let source = fixture.attached_source(&event_loop);
        let keys = KeySet::bind(&source, "idle");
        assert!(keys.is_bound());
        let dim: Prop<u32> = keys.prop("dim_ac", 0);
        let fade: Prop<u32> = keys.prop("fade_seconds", 5);
        assert_eq!(dim.get(), 45, "a value written before binding is read");
        assert_eq!(fade.get(), 5, "an unset key is its default");
        // An external change (a module) reaches the prop.
        fixture.write(
            "hyper-shell.lua.d/10-idle.lua",
            "hypershell.config{ idle = { fade_seconds = 9 } }\n",
        );
        run_until(&event_loop, "the external change", || fade.get() == 9);
        // A write through the prop replaces the literal in the main file.
        dim.set(70);
        assert_eq!(
            fixture.read("hyper-shell.lua"),
            "hypershell.config{\n  idle = { dim_ac = 70 },\n}\n"
        );
        // A value a module sets cannot be changed from the main file: the write is refused and the prop put back.
        fade.set(12);
        assert_eq!(fade.get(), 9);
        assert_eq!(
            fixture.read("hyper-shell.lua.d/10-idle.lua"),
            "hypershell.config{ idle = { fade_seconds = 9 } }\n"
        );
        // A value outside the range is refused and put back.
        let level: Prop<f64> = keys.prop("dim_level", 0.6);
        level.set(2.0);
        assert_eq!(level.get(), 0.6);
    }

    #[test]
    fn a_failed_write_is_kept_in_memory() {
        let fixture = LuaFixture::new("idle-keys-failed");
        // The configuration directory is a regular file: neither the main file nor the lock can be made.
        std::fs::write(fixture.config_dir(), "not a directory").unwrap();
        let source = fixture.source();
        let keys = KeySet::bind(&source, "idle");
        let dim: Prop<u32> = keys.prop("dim_ac", 0);
        assert_eq!(dim.get(), 0);
        dim.set(30);
        assert_eq!(dim.get(), 30, "the value stays in memory");
    }
}
