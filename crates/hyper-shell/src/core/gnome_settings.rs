// hyper-shell, no QML counterpart: the desktop settings of GNOME origin the shell honours (docs/SETTINGS.md sections
// 5.3 and 5.15), now keys of hyper-shell.lua: `notifications.show_banners` and `notifications.show_in_lock_screen`,
// per application `notifications.apps[<settings id>]` with `enable`, `show_banners`, `show_in_lock_screen` and
// `details_in_lock_screen`, and `clock.format`. The settings window writes these keys; this file reads them from the
// shell's settings source, follows their changes, and answers the questions the notification pop-ups, the lock
// screen's list and the clocks ask. They are desktop-only settings: the GTK bridge never writes GNOME's notification
// keys, which applications and GNOME's tools own.
//
// PORT: GNOME Shell's rules (the notification policy of its message tray): a notification of an application whose
// `enable` is off is dropped; a banner (here: a pop-up) shows only while the global `show_banners` and the
// application's are both on; the lock screen lists a notification only while the global `show_in_lock_screen` and the
// application's are both on, and shows its title and text only while the application's `details_in_lock_screen` is
// on. A notification of no known application has the generic policy: enabled, banners and lock screen as the global
// keys say, no details on the lock screen. GNOME's per-application sound alerts have no key: this shell plays no
// notification sounds (its notification server does not announce the `sound` capability), and the settings window
// says so.
//
// The application's key in `notifications.apps` is its settings id (`canonical_app_id`: `org-example-app`). A key
// spelt otherwise (`["org.example.App"]`, a desktop file id) is read as the settings id it canonicalises to, below a
// value set under the settings id itself, and logged once per generation.
//
// Reading: every question reads the current generation, and every new generation bumps `generation`, which a question
// tracks, so that the memos and bindings of the pop-ups, the lock screen and the clocks follow. Without settings files
// (a headless context, tests) the keys live in memory.
//
// Owner: settings-system (gap closing, round 2); the Lua source replaced dconf in fleet 5 (unit shell-on-lua).

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use hyper_shell_logic::catalogue::{canonical_app_id, notification_app_key};
use hypertk::Prop;
use hypertk::reactive::Subscription;
use hypertk::settings::LuaSettings;
use hypertk_luaconf::data::Snapshot;
use hypertk_luaconf::value::{KeyPath, Value};

/// The global switch of pop-ups.
pub const SHOW_BANNERS_KEY: &str = "notifications.show_banners";
/// The global switch of the lock screen's list.
pub const SHOW_IN_LOCK_SCREEN_KEY: &str = "notifications.show_in_lock_screen";
/// The clock format (`24h`, the built-in default, or `12h`).
pub const CLOCK_FORMAT_KEY: &str = "clock.format";

/// `clock.format`: its built-in default is `24h`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockFormat {
    /// `24h`.
    H24,
    /// `12h`.
    H12,
}

/// What the settings say about one application's notifications (see the file's header for sound alerts).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppPolicy {
    /// `enable`: the application's notifications are kept and shown at all.
    pub enable: bool,
    /// `show_banners`.
    pub show_banners: bool,
    /// `show_in_lock_screen`.
    pub show_in_lock_screen: bool,
    /// `details_in_lock_screen`.
    pub details_in_lock_screen: bool,
}

/// Where the keys are read from.
enum Source {
    /// The shell's settings source (hyper-shell.lua), with the per-application values set under spellings that are
    /// not settings ids, by the settings id's key path.
    Lua {
        source: LuaSettings,
        aliases: RefCell<BTreeMap<KeyPath, Value>>,
    },
    /// No settings files: keys set in memory (a headless context).
    Memory(RefCell<HashMap<KeyPath, Value>>),
}

/// The GNOME-origin settings as the shell reads them.
pub struct GnomeSettings {
    source: Source,
    /// Bumped at every new generation of the settings; every question tracks it.
    generation: Prop<u64>,
    /// What keeps the watch.
    watch: RefCell<Option<Subscription>>,
}

/// The per-application values of `snapshot` set under a key that is not a settings id, by the settings id's key path
/// (the strongest write of each wins); each one is logged.
fn aliases_of(snapshot: &Snapshot) -> BTreeMap<KeyPath, Value> {
    let mut found: BTreeMap<KeyPath, (u32, u64, Value)> = BTreeMap::new();
    for (key, resolved) in snapshot.generation().scalars() {
        let [section, apps, app, field] = key.0.as_slice() else {
            continue;
        };
        if section != "notifications" || apps != "apps" {
            continue;
        }
        let canonical = canonical_app_id(app);
        if canonical == *app {
            continue;
        }
        log::info!(
            "hyper-shell.lua: {key} is read as notifications.apps[\"{canonical}\"].{field} (application keys are \
             settings ids)"
        );
        let path = notification_app_key(app, field);
        let rank = (resolved.origin.rank.0, resolved.origin.seq);
        if found
            .get(&path)
            .is_none_or(|(old_rank, old_seq, _)| rank > (*old_rank, *old_seq))
        {
            found.insert(path, (rank.0, rank.1, resolved.value.clone()));
        }
    }
    found
        .into_iter()
        .map(|(path, (_, _, value))| (path, value))
        .collect()
}

impl GnomeSettings {
    /// The settings of a session: on the shell's settings source, or in memory without one (a headless context,
    /// settings files that cannot be located).
    pub fn open(source: Option<&LuaSettings>) -> Rc<GnomeSettings> {
        match source {
            Some(source) => GnomeSettings::on_source(source),
            None => GnomeSettings::in_memory(),
        }
    }

    /// The settings on `source`, following its generations.
    pub fn on_source(source: &LuaSettings) -> Rc<GnomeSettings> {
        let settings = Rc::new(GnomeSettings {
            source: Source::Lua {
                source: source.clone(),
                aliases: RefCell::new(aliases_of(&source.snapshot())),
            },
            generation: Prop::new(0),
            watch: RefCell::new(None),
        });
        let weak = Rc::downgrade(&settings);
        let watch = source.watch_generation(move |snapshot| {
            if let Some(settings) = weak.upgrade() {
                if let Source::Lua { aliases, .. } = &settings.source {
                    aliases.replace(aliases_of(snapshot));
                }
                settings.bump();
            }
        });
        settings.watch.replace(Some(watch));
        settings
    }

    /// The settings kept in memory, every key unset.
    pub fn in_memory() -> Rc<GnomeSettings> {
        Rc::new(GnomeSettings {
            source: Source::Memory(RefCell::new(HashMap::new())),
            generation: Prop::new(0),
            watch: RefCell::new(None),
        })
    }

    fn bump(&self) {
        self.generation.set(self.generation.get_untracked() + 1);
    }

    /// Sets a key (dotted: `notifications.apps.org-example-chat.enable`) of the in-memory settings, what a test or a
    /// headless context does in place of a program writing the key; ignored on a settings source.
    #[cfg(test)]
    pub fn set_in_memory(&self, key: &str, value: Value) {
        if let Source::Memory(keys) = &self.source {
            keys.borrow_mut().insert(KeyPath::parse_dotted(key), value);
            self.bump();
        }
    }

    /// A key's value (tracked): on a settings source its effective value (a file's, else the built-in default); in
    /// memory the value set, `None` while unset.
    fn read(&self, key: &KeyPath) -> Option<Value> {
        self.generation.get();
        match &self.source {
            Source::Lua { source, aliases } => {
                let snapshot = source.snapshot();
                snapshot
                    .resolved(key)
                    .map(|resolved| resolved.value.clone())
                    .or_else(|| aliases.borrow().get(key).cloned())
                    .or_else(|| snapshot.get(key).cloned())
            }
            Source::Memory(keys) => keys.borrow().get(key).cloned(),
        }
    }

    fn flag(&self, key: &KeyPath, default: bool) -> bool {
        match self.read(key) {
            Some(Value::Bool(flag)) => flag,
            _ => default,
        }
    }

    /// `notifications.show_banners` (tracked): pop-ups show at all.
    pub fn show_banners(&self) -> bool {
        self.flag(&KeyPath::parse_dotted(SHOW_BANNERS_KEY), true)
    }

    /// `notifications.show_in_lock_screen` (tracked): the lock screen lists notifications at all.
    pub fn show_in_lock_screen(&self) -> bool {
        self.flag(&KeyPath::parse_dotted(SHOW_IN_LOCK_SCREEN_KEY), true)
    }

    /// The policy of the application with this settings id ([`settings_id`]; `None`: no known application), tracked.
    /// The built-in defaults are on, but for `details_in_lock_screen`.
    pub fn app_policy(&self, id: Option<&str>) -> AppPolicy {
        let flag = |field: &str, default: bool| match id {
            Some(id) => self.flag(&notification_app_key(id, field), default),
            None => default,
        };
        AppPolicy {
            enable: flag("enable", true),
            show_banners: flag("show_banners", true),
            show_in_lock_screen: flag("show_in_lock_screen", true),
            details_in_lock_screen: flag("details_in_lock_screen", false),
        }
    }

    /// Whether a pop-up shows for an application (tracked): the global and the application's banner switches.
    pub fn banner_allowed(&self, policy: &AppPolicy) -> bool {
        self.show_banners() && policy.show_banners
    }

    /// Whether the lock screen lists the application's notifications (tracked): the global and the application's
    /// switches.
    pub fn lock_screen_allowed(&self, policy: &AppPolicy) -> bool {
        self.show_in_lock_screen() && policy.show_in_lock_screen
    }

    /// The clock format (tracked). On a settings source the key's value, `24h` (the built-in default) while no file
    /// sets it; in memory `None` while it is unset, and the clocks go by the locale.
    pub fn clock_format(&self) -> Option<ClockFormat> {
        match self.read(&KeyPath::parse_dotted(CLOCK_FORMAT_KEY)) {
            Some(Value::Str(format)) if format == "12h" => Some(ClockFormat::H12),
            Some(Value::Str(format)) if format == "24h" => Some(ClockFormat::H24),
            _ => matches!(self.source, Source::Lua { .. }).then_some(ClockFormat::H24),
        }
    }

    /// Whether a clock shows 24 hours (tracked): the format key, else `locale_24h` (the locale's habit).
    pub fn use_24_hour(&self, locale_24h: bool) -> bool {
        self.clock_format()
            .map_or(locale_24h, |format| format == ClockFormat::H24)
    }
}

/// The settings id an application's notification settings are kept under, for a notification: the id of the desktop
/// entry it resolves to, else the `desktop-entry` hint, canonicalised (`canonical_app_id`); `None` for a notification
/// of no known application.
pub fn settings_id(resolved_desktop_id: Option<&str>, desktop_entry_hint: &str) -> Option<String> {
    let id = resolved_desktop_id
        .filter(|id| !id.is_empty())
        .or_else(|| (!desktop_entry_hint.is_empty()).then_some(desktop_entry_hint))?;
    Some(canonical_app_id(id))
}

#[cfg(test)]
mod tests;
