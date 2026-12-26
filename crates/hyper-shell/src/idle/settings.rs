// hyper-shell, no QML counterpart: the idle policy's settings, the keys of org.hyperde.shell.idle (docs/SHELL-P5.md,
// "Settings"). The split into values on AC and on battery, the suspend actions and the fade before locking and before
// the displays go off follow DankMaterialShell's SettingsData (acMonitorTimeout ... batterySuspendBehavior,
// fadeToLockGracePeriod, fadeToDpmsGracePeriod, lockBeforeSuspend; MIT, LICENSES/MIT-DankMaterialShell.txt); the
// screensaver's timeouts replace mpvbackground's `idle_timeout_secs` (MIT, LICENSES/MIT-mpvbackground.txt).
//
// Complete in the contract (props and defaults); owner: idle-policy.

use std::rc::Rc;

use hypertk::{App, Memo, Prop};

use super::keys::KeySet;
use super::policy::Timeouts;

/// The schema's id.
pub const SCHEMA_ID: &str = "org.hyperde.shell.idle";
/// The schema's dconf path.
#[allow(
    dead_code,
    reason = "the schema's path for readers of this file (hyper-settings writes there); the tests check it"
)]
pub const SCHEMA_PATH: &str = "/org/hyperde/shell/idle/";

/// What the suspend stage asks logind for (the enum `org.hyperde.shell.SuspendAction`; logind's methods).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SuspendAction {
    Suspend,
    Hibernate,
    SuspendThenHibernate,
    HybridSleep,
}

impl SuspendAction {
    /// Every action, in the enum's order.
    pub const ALL: [SuspendAction; 4] = [
        SuspendAction::Suspend,
        SuspendAction::Hibernate,
        SuspendAction::SuspendThenHibernate,
        SuspendAction::HybridSleep,
    ];

    /// The schema's nick.
    pub fn nick(self) -> &'static str {
        match self {
            SuspendAction::Suspend => "suspend",
            SuspendAction::Hibernate => "hibernate",
            SuspendAction::SuspendThenHibernate => "suspend-then-hibernate",
            SuspendAction::HybridSleep => "hybrid-sleep",
        }
    }

    /// The action of a nick; an unknown nick is `Suspend`.
    pub fn from_nick(nick: &str) -> SuspendAction {
        SuspendAction::ALL
            .into_iter()
            .find(|action| action.nick() == nick)
            .unwrap_or(SuspendAction::Suspend)
    }

    /// logind's power action.
    pub fn to_logind(self) -> hypertk_svc_system::PowerAction {
        match self {
            SuspendAction::Suspend => hypertk_svc_system::PowerAction::Suspend,
            SuspendAction::Hibernate => hypertk_svc_system::PowerAction::Hibernate,
            SuspendAction::SuspendThenHibernate => {
                hypertk_svc_system::PowerAction::SuspendThenHibernate
            }
            SuspendAction::HybridSleep => hypertk_svc_system::PowerAction::HybridSleep,
        }
    }
}

/// The keys of org.hyperde.shell.idle. Times are seconds without input; 0 turns a stage off.
pub struct IdleSettings {
    /// `enabled`: the policy's stages (dim, lock, displays off, suspend). The screensaver's timer does not depend on it.
    pub enabled: Prop<bool>,
    /// `honor-inhibitors`: the stages' idle watches honour the compositor's idle inhibitors.
    pub honor_inhibitors: Prop<bool>,
    pub dim_ac: Prop<u32>,
    pub dim_battery: Prop<u32>,
    /// `dim-level`: the dim overlay's opacity (black), 0.1 to 0.9.
    pub dim_level: Prop<f64>,
    pub screensaver_ac: Prop<u32>,
    pub screensaver_battery: Prop<u32>,
    pub lock_ac: Prop<u32>,
    pub lock_battery: Prop<u32>,
    pub displays_off_ac: Prop<u32>,
    pub displays_off_battery: Prop<u32>,
    pub suspend_ac: Prop<u32>,
    pub suspend_battery: Prop<u32>,
    /// `suspend-action-ac`: a nick of [`SuspendAction`].
    pub suspend_action_ac: Prop<String>,
    pub suspend_action_battery: Prop<String>,
    /// `locked-displays-off`: while the lock screen is up, the displays go off after this (both power sources).
    pub locked_displays_off: Prop<u32>,
    /// `fade-seconds`: the fade to black before locking and before the displays go off; 0 = none.
    pub fade_seconds: Prop<u32>,
    /// `lock-before-suspend`: the suspend stage locks first and suspends once locked.
    pub lock_before_suspend: Prop<bool>,
    keys: KeySet,
}

impl IdleSettings {
    /// Bound to dconf on the app's client (in memory without dconf).
    pub fn open(app: &App) -> Rc<IdleSettings> {
        Rc::new(IdleSettings::build(KeySet::open(app, SCHEMA_ID)))
    }

    /// Every key at its default, in memory.
    pub fn in_memory() -> Rc<IdleSettings> {
        Rc::new(IdleSettings::build(KeySet::in_memory(SCHEMA_ID)))
    }

    /// The props of `keys` (fallbacks = the schema's defaults, docs/SHELL-P5.md).
    pub fn build(keys: KeySet) -> IdleSettings {
        IdleSettings {
            enabled: keys.prop("enabled", true),
            honor_inhibitors: keys.prop("honor-inhibitors", true),
            dim_ac: keys.prop("dim-ac", 0),
            dim_battery: keys.prop("dim-battery", 120),
            dim_level: keys.prop("dim-level", 0.6),
            screensaver_ac: keys.prop("screensaver-ac", 300),
            screensaver_battery: keys.prop("screensaver-battery", 180),
            lock_ac: keys.prop("lock-ac", 0),
            lock_battery: keys.prop("lock-battery", 0),
            displays_off_ac: keys.prop("displays-off-ac", 600),
            displays_off_battery: keys.prop("displays-off-battery", 300),
            suspend_ac: keys.prop("suspend-ac", 0),
            suspend_battery: keys.prop("suspend-battery", 900),
            suspend_action_ac: keys.prop("suspend-action-ac", "suspend".to_owned()),
            suspend_action_battery: keys.prop("suspend-action-battery", "suspend".to_owned()),
            locked_displays_off: keys.prop("locked-displays-off", 60),
            fade_seconds: keys.prop("fade-seconds", 5),
            lock_before_suspend: keys.prop("lock-before-suspend", true),
            keys,
        }
    }

    /// The timeouts of the power source (`on_battery` tracked), read tracked.
    pub fn timeouts(&self, on_battery: bool) -> Timeouts {
        let pick =
            |ac: &Prop<u32>, battery: &Prop<u32>| if on_battery { battery.get() } else { ac.get() };
        Timeouts {
            dim: pick(&self.dim_ac, &self.dim_battery),
            screensaver: pick(&self.screensaver_ac, &self.screensaver_battery),
            lock: pick(&self.lock_ac, &self.lock_battery),
            displays_off: pick(&self.displays_off_ac, &self.displays_off_battery),
            suspend: pick(&self.suspend_ac, &self.suspend_battery),
            locked_displays_off: self.locked_displays_off.get(),
        }
    }

    /// The suspend action of the power source, read tracked.
    pub fn suspend_action(&self, on_battery: bool) -> SuspendAction {
        let nick = if on_battery {
            self.suspend_action_battery.get()
        } else {
            self.suspend_action_ac.get()
        };
        SuspendAction::from_nick(&nick)
    }

    /// [`IdleSettings::timeouts`] as a memo following `on_battery`.
    pub fn timeouts_memo(self: &Rc<Self>, on_battery: Memo<bool>) -> Memo<Timeouts> {
        let settings = self.clone();
        Memo::new(move || settings.timeouts(on_battery.get()))
    }

    /// Whether the props are bound to dconf.
    pub fn is_bound(&self) -> bool {
        self.keys.is_bound()
    }
}

#[cfg(test)]
mod tests {
    use hypertk::gvariant::{ToVariant, Variant};

    use super::*;

    /// Every key's value as a variant, by key name.
    fn values(settings: &IdleSettings) -> Vec<(&'static str, Variant)> {
        vec![
            ("enabled", settings.enabled.get().to_variant()),
            (
                "honor-inhibitors",
                settings.honor_inhibitors.get().to_variant(),
            ),
            ("dim-ac", settings.dim_ac.get().to_variant()),
            ("dim-battery", settings.dim_battery.get().to_variant()),
            ("dim-level", settings.dim_level.get().to_variant()),
            ("screensaver-ac", settings.screensaver_ac.get().to_variant()),
            (
                "screensaver-battery",
                settings.screensaver_battery.get().to_variant(),
            ),
            ("lock-ac", settings.lock_ac.get().to_variant()),
            ("lock-battery", settings.lock_battery.get().to_variant()),
            (
                "displays-off-ac",
                settings.displays_off_ac.get().to_variant(),
            ),
            (
                "displays-off-battery",
                settings.displays_off_battery.get().to_variant(),
            ),
            ("suspend-ac", settings.suspend_ac.get().to_variant()),
            (
                "suspend-battery",
                settings.suspend_battery.get().to_variant(),
            ),
            (
                "suspend-action-ac",
                settings.suspend_action_ac.get().to_variant(),
            ),
            (
                "suspend-action-battery",
                settings.suspend_action_battery.get().to_variant(),
            ),
            (
                "locked-displays-off",
                settings.locked_displays_off.get().to_variant(),
            ),
            ("fade-seconds", settings.fade_seconds.get().to_variant()),
            (
                "lock-before-suspend",
                settings.lock_before_suspend.get().to_variant(),
            ),
        ]
    }

    #[test]
    fn every_fallback_is_its_schema_default() {
        let schema = super::super::keys::schema(SCHEMA_ID).expect("the idle schema");
        assert_eq!(schema.path.as_deref(), Some(SCHEMA_PATH));
        // A schema that does not exist leaves every prop at its fallback.
        let fallbacks = IdleSettings::build(KeySet::in_memory("org.hyperde.shell.no-such-schema"));
        let listed = values(&fallbacks);
        let mut names: Vec<&str> = listed.iter().map(|(name, _)| *name).collect();
        let mut schema_names: Vec<&str> = schema.keys.iter().map(|key| key.name.as_str()).collect();
        names.sort_unstable();
        schema_names.sort_unstable();
        assert_eq!(names, schema_names, "every key has a prop");
        for (name, fallback) in listed {
            assert_eq!(schema.key(name).unwrap().default, fallback, "{name}");
        }
        // In memory, the props are the schema's defaults.
        assert_eq!(values(&IdleSettings::in_memory()), values(&fallbacks));
        assert!(!IdleSettings::in_memory().is_bound());
    }

    #[test]
    fn the_documented_defaults() {
        // docs/SHELL-P5.md section 5's table.
        let settings = IdleSettings::in_memory();
        assert_eq!(
            settings.timeouts(false),
            Timeouts {
                dim: 0,
                screensaver: 300,
                lock: 0,
                displays_off: 600,
                suspend: 0,
                locked_displays_off: 60,
            }
        );
        assert_eq!(
            settings.timeouts(true),
            Timeouts {
                dim: 120,
                screensaver: 180,
                lock: 0,
                displays_off: 300,
                suspend: 900,
                locked_displays_off: 60,
            }
        );
        assert_eq!(settings.dim_level.get(), 0.6);
        assert_eq!(settings.fade_seconds.get(), 5);
        assert!(settings.enabled.get() && settings.honor_inhibitors.get());
        assert!(settings.lock_before_suspend.get());
        assert_eq!(settings.suspend_action(false), SuspendAction::Suspend);
    }

    #[test]
    fn timeouts_follow_the_power_source() {
        let settings = IdleSettings::in_memory();
        settings.lock_ac.set(400);
        settings.lock_battery.set(200);
        settings.suspend_action_battery.set("hibernate".to_owned());
        let on_battery = Prop::new(false);
        let memo = settings.timeouts_memo(on_battery.read_only());
        assert_eq!(memo.get().lock, 400);
        on_battery.set(true);
        assert_eq!(memo.get().lock, 200);
        assert_eq!(memo.get().displays_off, 300);
        assert_eq!(settings.suspend_action(true), SuspendAction::Hibernate);
        assert_eq!(settings.suspend_action(false), SuspendAction::Suspend);
        // `locked-displays-off` is the same on both.
        settings.locked_displays_off.set(30);
        assert_eq!(memo.get().locked_displays_off, 30);
        on_battery.set(false);
        assert_eq!(memo.get().locked_displays_off, 30);
    }

    #[test]
    fn suspend_actions_are_the_enums_nicks_and_loginds_methods() {
        let nicks: Vec<&str> = SuspendAction::ALL
            .iter()
            .map(|action| action.nick())
            .collect();
        // The enum org.hyperde.shell.SuspendAction of the schema, in its order.
        let schema = super::super::keys::schema(SCHEMA_ID).unwrap();
        assert_eq!(schema.key("suspend-action-ac").unwrap().choices, nicks);
        assert_eq!(
            nicks,
            [
                "suspend",
                "hibernate",
                "suspend-then-hibernate",
                "hybrid-sleep"
            ]
        );
        for action in SuspendAction::ALL {
            assert_eq!(SuspendAction::from_nick(action.nick()), action);
        }
        assert_eq!(SuspendAction::from_nick("poweroff"), SuspendAction::Suspend);
        let methods: Vec<&str> = SuspendAction::ALL
            .iter()
            .map(|action| action.to_logind().method())
            .collect();
        // org.freedesktop.login1(5)'s manager methods.
        assert_eq!(
            methods,
            [
                "Suspend",
                "Hibernate",
                "SuspendThenHibernate",
                "HybridSleep"
            ]
        );
    }
}
