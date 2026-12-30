// hyper-shell, no QML counterpart: the idle policy's settings, the keys of hyper-shell.lua's `idle` section (the former
// schema org.hyperde.shell.idle; docs/SHELL-P5.md, "Settings"). The split into values on AC and on battery, the
// suspend actions and the fade before locking and before the displays go off follow DankMaterialShell's SettingsData
// (acMonitorTimeout ... batterySuspendBehavior, fadeToLockGracePeriod, fadeToDpmsGracePeriod, lockBeforeSuspend; MIT,
// LICENSES/MIT-DankMaterialShell.txt); the screensaver's timeouts replace mpvbackground's `idle_timeout_secs` (MIT,
// LICENSES/MIT-mpvbackground.txt).
//
// Complete in the contract (props and defaults); owner: idle-policy.

use std::rc::Rc;

use hypertk::settings::LuaSettings;
use hypertk::{Memo, Prop};

use super::keys::KeySet;
use super::policy::Timeouts;

/// The section of hyper-shell.lua.
pub const SECTION: &str = "idle";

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

/// The keys of the `idle` section. Times are seconds without input; 0 turns a stage off.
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
    /// Bound to the shell's settings source (`Settings::source`).
    pub fn open(source: &LuaSettings) -> Rc<IdleSettings> {
        Rc::new(IdleSettings::build(KeySet::bind(source, SECTION)))
    }

    /// Every key at its default, in memory.
    pub fn in_memory() -> Rc<IdleSettings> {
        Rc::new(IdleSettings::build(KeySet::in_memory(SECTION)))
    }

    /// The props of `keys` (fallbacks = the built-in defaults, docs/SHELL-P5.md).
    pub fn build(keys: KeySet) -> IdleSettings {
        IdleSettings {
            enabled: keys.prop("enabled", true),
            honor_inhibitors: keys.prop("honor_inhibitors", true),
            dim_ac: keys.prop("dim_ac", 0),
            dim_battery: keys.prop("dim_battery", 120),
            dim_level: keys.prop("dim_level", 0.6),
            screensaver_ac: keys.prop("screensaver_ac", 300),
            screensaver_battery: keys.prop("screensaver_battery", 180),
            lock_ac: keys.prop("lock_ac", 0),
            lock_battery: keys.prop("lock_battery", 0),
            displays_off_ac: keys.prop("displays_off_ac", 600),
            displays_off_battery: keys.prop("displays_off_battery", 300),
            suspend_ac: keys.prop("suspend_ac", 0),
            suspend_battery: keys.prop("suspend_battery", 900),
            suspend_action_ac: keys.prop("suspend_action_ac", "suspend".to_owned()),
            suspend_action_battery: keys.prop("suspend_action_battery", "suspend".to_owned()),
            locked_displays_off: keys.prop("locked_displays_off", 60),
            fade_seconds: keys.prop("fade_seconds", 5),
            lock_before_suspend: keys.prop("lock_before_suspend", true),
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

    /// Whether the props are bound to the settings source.
    pub fn is_bound(&self) -> bool {
        self.keys.is_bound()
    }
}

#[cfg(test)]
mod tests {
    use hypertk::gvariant::{ToVariant, Variant};
    use hypertk_luaconf::catalogue::ValueType;
    use hypertk_luaconf::value::KeyPath;

    use super::*;
    use crate::idle::keys::assert_section_defaults;

    /// Every key's value as a variant, by key name.
    fn values(settings: &IdleSettings) -> Vec<(&'static str, Variant)> {
        vec![
            ("enabled", settings.enabled.get().to_variant()),
            (
                "honor_inhibitors",
                settings.honor_inhibitors.get().to_variant(),
            ),
            ("dim_ac", settings.dim_ac.get().to_variant()),
            ("dim_battery", settings.dim_battery.get().to_variant()),
            ("dim_level", settings.dim_level.get().to_variant()),
            ("screensaver_ac", settings.screensaver_ac.get().to_variant()),
            (
                "screensaver_battery",
                settings.screensaver_battery.get().to_variant(),
            ),
            ("lock_ac", settings.lock_ac.get().to_variant()),
            ("lock_battery", settings.lock_battery.get().to_variant()),
            (
                "displays_off_ac",
                settings.displays_off_ac.get().to_variant(),
            ),
            (
                "displays_off_battery",
                settings.displays_off_battery.get().to_variant(),
            ),
            ("suspend_ac", settings.suspend_ac.get().to_variant()),
            (
                "suspend_battery",
                settings.suspend_battery.get().to_variant(),
            ),
            (
                "suspend_action_ac",
                settings.suspend_action_ac.get().to_variant(),
            ),
            (
                "suspend_action_battery",
                settings.suspend_action_battery.get().to_variant(),
            ),
            (
                "locked_displays_off",
                settings.locked_displays_off.get().to_variant(),
            ),
            ("fade_seconds", settings.fade_seconds.get().to_variant()),
            (
                "lock_before_suspend",
                settings.lock_before_suspend.get().to_variant(),
            ),
        ]
    }

    #[test]
    fn every_fallback_is_its_built_in_default() {
        // A section that does not exist leaves every prop at its fallback.
        let fallbacks = IdleSettings::build(KeySet::in_memory("no_such_section"));
        assert_section_defaults(SECTION, &values(&fallbacks));
        // In memory, the props are the built-in defaults.
        assert_section_defaults(SECTION, &values(&IdleSettings::in_memory()));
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
        // The choices of the catalogue (the former enum org.hyperde.shell.SuspendAction), in their order.
        for key in ["idle.suspend_action_ac", "idle.suspend_action_battery"] {
            let desc = hyper_shell_logic::catalogue::catalogue()
                .get(&KeyPath::parse_dotted(key))
                .cloned()
                .unwrap();
            assert_eq!(
                desc.ty,
                ValueType::Enum(nicks.iter().map(|nick| (*nick).to_owned()).collect())
            );
        }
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
