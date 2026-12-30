// hyper-shell, no QML counterpart: the store's tests of HyperDE's keys (the settings specification's sections 3.7,
// 4.3, 6.2 and 6.3): `hyperde.lua` read through hyperde-config's catalogue, writes where a value is set or into the
// main file, the session manager's own checks, the session mode's meaning of unset keys, the badges of the background
// and portal keys, and the services list added to, edited and removed from (with `hyperde.remove` for an entry of the
// defaults). Every test runs on a temporary desktop (`testing::LuaDesk`).
//
// Owner: settings-core.

use hypertk::dconf::VariantType;
use hypertk::luaconf::paths::SessionMode;

use super::*;
use crate::data::hyperde::{SERVICES_ID, ServicesList};
use crate::data::hyperwm_writer::{EditableList, normalized};
use crate::testing::LuaDesk;

const FREEZE: KeyRef = KeyRef::new("hyperde:background.freeze");
const FREEZE_DELAY: KeyRef = KeyRef::new("hyperde:background.freeze_delay");
const NEVER_STOP: KeyRef = KeyRef::new("hyperde:background.never_stop");
const MAX_FPS: KeyRef = KeyRef::new("hyperde:portal.screencopy.max_fps");
const CURSOR_MODE: KeyRef = KeyRef::new("hyperde:portal.screencopy.cursor_mode");
const AUTOSTART: KeyRef = KeyRef::new("hyperde:autostart");
const SESSION_BUS: KeyRef = KeyRef::new("hyperde:session_bus");
const COMPOSITOR: KeyRef = KeyRef::new("hyperde:compositor");
const SERVICES: KeyRef = KeyRef::new(SERVICES_ID);

fn value(store: &Store, key: &KeyRef) -> KeyValue {
    store
        .value(key)
        .unwrap_or_else(|| panic!("{} is in the model", key.path()))
}

fn strings(words: &[&str]) -> Variant {
    Variant::Array(
        VariantType::new("s").unwrap(),
        words
            .iter()
            .map(|w| Variant::String((*w).to_owned()))
            .collect(),
    )
}

/// A service entry as the controls give it.
fn service(name: &str, command: &[&str], extra: &[(&str, Variant)]) -> Variant {
    let mut fields = vec![
        ("name".to_owned(), Variant::String(name.to_owned())),
        ("command".to_owned(), strings(command)),
    ];
    fields.extend(
        extra
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone())),
    );
    Variant::Array(
        VariantType::new("{sv}").unwrap(),
        fields
            .into_iter()
            .map(|(name, value)| {
                Variant::DictEntry(
                    Box::new(Variant::String(name)),
                    Box::new(Variant::Variant(Box::new(value))),
                )
            })
            .collect(),
    )
}

fn services(list: Vec<Variant>) -> Variant {
    Variant::Array(VariantType::new("a{sv}").unwrap(), list)
}

/// The services a store shows, by name, normalised.
fn shown_services(store: &Store) -> Vec<Variant> {
    let Variant::Array(_, entries) = value(store, &SERVICES).get() else {
        panic!("services is a list");
    };
    entries.iter().map(normalized).collect()
}

#[test]
fn hyperde_values_are_read_from_hyperde_lua_and_written_where_they_are_set() {
    let desk = LuaDesk::new("hyperde-read-write", false);
    desk.write_default(
        "hyperde.lua",
        "hyperde.config{ background = { freeze_delay = 20 } }\n",
    );
    let module = "hyperde.config{ background = { freeze = true } }\n";
    desk.write("hyperde.lua.d/20-background.lua", module);
    let store = desk.store();
    let freeze = value(&store, &FREEZE);
    assert_eq!(freeze.get(), Variant::Boolean(true));
    assert!(freeze.is_set().get_untracked());
    let delay = value(&store, &FREEZE_DELAY);
    assert_eq!(delay.get(), Variant::Int32(20), "the packaged default");
    assert!(!delay.is_set().get_untracked());
    // A value a module sets is locked: the main file ranks below the module.
    assert_eq!(
        freeze.lock_reason().get_untracked().as_deref(),
        Some("Set in hyperde.lua.d/20-background.lua")
    );
    assert!(freeze.set(Variant::Boolean(false)).is_err());
    assert_eq!(desk.read("hyperde.lua.d/20-background.lua"), module);
    assert!(!desk.config().join("hyperde.lua").exists());
    // A value from the defaults goes into the main file; the same value as the defaults' removes it again.
    delay.set(Variant::Int32(45)).expect("written");
    let main = desk.read("hyperde.lua");
    assert!(main.contains("hyperde.config"), "{main}");
    assert!(main.contains("freeze_delay = 45"), "{main}");
    assert_eq!(delay.get(), Variant::Int32(45));
    delay.set(Variant::Int32(20)).expect("written");
    assert!(
        !desk.read("hyperde.lua").contains("freeze_delay"),
        "no pinning"
    );
    assert_eq!(delay.get(), Variant::Int32(20));
    // A list of strings.
    let never = value(&store, &NEVER_STOP);
    never
        .set(strings(&["org.example.Player"]))
        .expect("written");
    assert!(
        desk.read("hyperde.lua")
            .contains("never_stop = { \"org.example.Player\" }"),
        "{}",
        desk.read("hyperde.lua")
    );
    // Nothing of the shell's or HyperWM's files.
    assert!(!desk.config().join("hyper-shell.lua").exists());
    assert!(!desk.config().join("hyperwm.lua").exists());
}

#[test]
fn background_and_portal_keys_apply_at_once_and_the_session_keys_at_the_next_login() {
    let desk = LuaDesk::new("hyperde-badges", false);
    let store = desk.store();
    for key in [&FREEZE, &FREEZE_DELAY, &NEVER_STOP, &MAX_FPS, &CURSOR_MODE] {
        assert_eq!(
            value(&store, key).badge().get_untracked().as_deref(),
            Some(LIVE_BADGE),
            "{}",
            key.path()
        );
    }
    for key in [&AUTOSTART, &SESSION_BUS, &COMPOSITOR] {
        assert_eq!(
            value(&store, key).badge().get_untracked().as_deref(),
            Some(NEXT_LOGIN_BADGE),
            "{}",
            key.path()
        );
    }
    assert_eq!(
        value(&store, &SERVICES).badge().get_untracked().as_deref(),
        Some("applies at the next login; at once: restart_delay, max_restarts, restart_window")
    );
}

#[test]
fn the_portals_integers_take_any_value() {
    let desk = LuaDesk::new("hyperde-portal", false);
    desk.write(
        "hyperde.lua",
        "hyperde.config{ portal = { screencopy = { max_fps = -1 } } }\n",
    );
    let store = desk.store();
    let fps = value(&store, &MAX_FPS);
    assert_eq!(fps.get(), Variant::Int64(-1), "0 or less: no limit");
    fps.set(Variant::Int64(100_000))
        .expect("no made-up maximum");
    assert!(
        desk.read("hyperde.lua").contains("max_fps = 100000"),
        "{}",
        desk.read("hyperde.lua")
    );
    let cursor = value(&store, &CURSOR_MODE);
    cursor.set(Variant::Int64(2)).expect("written");
    assert!(desk.read("hyperde.lua").contains("cursor_mode = 2"));
    assert_eq!(cursor.get(), Variant::Int64(2));
}

#[test]
fn values_are_checked_as_the_session_manager_checks_them() {
    let desk = LuaDesk::new("hyperde-checks", false);
    let store = desk.store();
    let bus = value(&store, &SESSION_BUS);
    let error = bus.set(strings(&[])).unwrap_err();
    assert_eq!(
        error,
        StoreError::Invalid("'session_bus' must be a non-empty list of strings".to_owned())
    );
    assert!(
        !desk.config().join("hyperde.lua").exists(),
        "nothing written"
    );
    bus.set(strings(&["dbus-broker-launch", "--scope", "user"]))
        .expect("written");
    assert!(desk.read("hyperde.lua").contains("dbus-broker-launch"));
    // A range of the catalogue.
    let delay = value(&store, &FREEZE_DELAY);
    assert!(delay.set(Variant::Int32(0)).is_err());
}

#[test]
fn a_bare_compositor_string_reads_as_a_one_word_command() {
    let desk = LuaDesk::new("hyperde-command", false);
    desk.write(
        "hyperde.lua",
        "hyperde.config{ compositor = \"hyperwm\" }\n",
    );
    let store = desk.store();
    let compositor = value(&store, &COMPOSITOR);
    assert_eq!(compositor.get(), strings(&["hyperwm"]));
    assert!(compositor.is_set().get_untracked());
    compositor
        .set(strings(&["start-hyperwm", "--path", "hyperwm"]))
        .expect("written");
    assert!(
        desk.read("hyperde.lua")
            .contains("compositor = { \"start-hyperwm\", \"--path\", \"hyperwm\" }"),
        "{}",
        desk.read("hyperde.lua")
    );
}

#[test]
fn unset_mode_dependent_keys_show_what_the_session_mode_does() {
    for (mode, expected) in [
        (SessionMode::HyperDe, true),
        (SessionMode::Standalone, false),
    ] {
        let mut desk = LuaDesk::new("hyperde-mode", false);
        desk.locations.mode = mode;
        let store = desk.store();
        let autostart = value(&store, &AUTOSTART);
        assert_eq!(autostart.get(), Variant::Boolean(expected), "{mode:?}");
        assert!(!autostart.is_set().get_untracked());
        // A value in a file wins over the mode.
        desk.write(
            "hyperde.lua",
            &format!("hyperde.config{{ autostart = {} }}\n", !expected),
        );
        store.reload();
        assert_eq!(autostart.get(), Variant::Boolean(!expected), "{mode:?}");
        assert!(autostart.is_set().get_untracked());
    }
    // Turning a mode-dependent key off in HyperDE mode, where the catalogue's display default is also off, writes it:
    // unset it would be on.
    let mut desk = LuaDesk::new("hyperde-mode-off", false);
    desk.locations.mode = SessionMode::HyperDe;
    let store = desk.store();
    let autostart = value(&store, &AUTOSTART);
    autostart.set(Variant::Boolean(false)).expect("written");
    assert!(
        desk.read("hyperde.lua").contains("autostart = false"),
        "{}",
        desk.read("hyperde.lua")
    );
    assert_eq!(autostart.get(), Variant::Boolean(false));
    // Back on, the mode's own value: the literal goes instead of pinning it (the same file also serves the other mode).
    autostart.set(Variant::Boolean(true)).expect("written");
    assert!(
        !desk.read("hyperde.lua").contains("autostart"),
        "{}",
        desk.read("hyperde.lua")
    );
    assert_eq!(autostart.get(), Variant::Boolean(true));
    assert!(!autostart.is_set().get_untracked());
    // Off again: written again.
    autostart.set(Variant::Boolean(false)).expect("written");
    assert!(
        desk.read("hyperde.lua").contains("autostart = false"),
        "{}",
        desk.read("hyperde.lua")
    );
    assert_eq!(autostart.get(), Variant::Boolean(false));
    autostart.reset().expect("reset");
    assert!(!desk.read("hyperde.lua").contains("autostart"));
    assert_eq!(
        autostart.get(),
        Variant::Boolean(true),
        "the mode decides again"
    );
}

#[test]
fn the_session_modes_own_value_is_never_pinned() {
    // Standalone, unset `portals` is off: turning it off writes nothing.
    let mut desk = LuaDesk::new("hyperde-mode-no-pin", false);
    desk.locations.mode = SessionMode::Standalone;
    let store = desk.store();
    let portals = value(&store, &KeyRef::new("hyperde:portals"));
    portals
        .set(Variant::Boolean(false))
        .expect("nothing to write");
    assert!(!desk.config().join("hyperde.lua").exists());
    // On is written; a value from the packaged defaults is overridden in the main file, even with the mode's value.
    portals.set(Variant::Boolean(true)).expect("written");
    assert!(desk.read("hyperde.lua").contains("portals = true"));
    portals.reset().expect("reset");
    desk.write_default("hyperde.lua", "hyperde.config{ portals = true }\n");
    store.reload();
    assert_eq!(portals.get(), Variant::Boolean(true));
    portals.set(Variant::Boolean(false)).expect("written");
    assert!(
        desk.read("hyperde.lua").contains("portals = false"),
        "{}",
        desk.read("hyperde.lua")
    );
    assert_eq!(portals.get(), Variant::Boolean(false));
}

#[test]
fn a_computed_hyperde_value_is_locked_with_its_file_and_line() {
    let desk = LuaDesk::new("hyperde-computed", false);
    desk.write(
        "hyperde.lua.d/30-delay.lua",
        "local seconds = 15\nhyperde.config{ background = { freeze_delay = seconds * 2 } }\n",
    );
    let store = desk.store();
    let delay = value(&store, &FREEZE_DELAY);
    assert_eq!(delay.get(), Variant::Int32(30));
    assert_eq!(
        delay.lock_reason().get_untracked().as_deref(),
        Some("Set by code in hyperde.lua.d/30-delay.lua:2")
    );
    assert!(delay.set(Variant::Int32(5)).is_err());
}

#[test]
fn services_are_added_edited_and_removed() {
    let desk = LuaDesk::new("hyperde-services", false);
    desk.write_default(
        "hyperde.lua",
        "hyperde.service{ name = \"agent\", command = { \"polkit-agent\" } }\n",
    );
    desk.write(
        "hyperde.lua",
        "hyperde.config{ dev = { enabled = false } }\n-- file sync\nhyperde.service{ name = \"sync\", command = { \"syncd\", \"--quiet\" }, restart_delay = 5 }\nhyperde.service{ name = \"notes\", command = { \"notesd\" } }\n",
    );
    let store = desk.store();
    let list = value(&store, &SERVICES);
    assert!(list.is_set().get_untracked());
    assert_eq!(list.lock_reason().get_untracked(), None);
    let names = |store: &Store| -> Vec<String> {
        shown_services(store)
            .iter()
            .filter_map(|entry| {
                crate::data::hyperwm::entry_fields(entry)
                    .into_iter()
                    .find(|(name, _)| name == "name")
                    .and_then(|(_, value)| value.as_str().map(str::to_owned))
            })
            .collect()
    };
    let mut now = names(&store);
    now.sort();
    assert_eq!(now, ["agent", "notes", "sync"]);
    // Edit the main file's `sync` (a literal entry: field by field, its integer style kept), remove its `notes` (the
    // statement goes), remove the default one (`hyperde.remove` in the main file), add a new one.
    let wanted = services(vec![
        service(
            "sync",
            &["syncd", "--quiet"],
            &[("restart_delay", Variant::Double(9.0))],
        ),
        service(
            "clipboard",
            &["clipd"],
            &[("optional", Variant::Boolean(true))],
        ),
    ]);
    list.set(wanted).expect("written");
    let main = desk.read("hyperde.lua");
    assert!(
        main.starts_with("hyperde.config{ dev = { enabled = false } }\n-- file sync\nhyperde.service{ name = \"sync\", command = { \"syncd\", \"--quiet\" }, restart_delay = 9 }\n"),
        "{main}"
    );
    assert!(!main.contains("notes"), "{main}");
    assert!(
        main.contains("hyperde.remove(\"services\", { name = \"agent\" })"),
        "{main}"
    );
    assert!(
        main.contains(
            "hyperde.service{ name = \"clipboard\", command = { \"clipd\" }, optional = true }"
        ),
        "{main}"
    );
    // The new generation shows at once.
    let mut now = names(&store);
    now.sort();
    assert_eq!(now, ["clipboard", "sync"]);
    assert!(store.shell_settings().is_some());
}

/// Services a user module sets rank above the main file, so the app cannot edit, remove or reorder them from there;
/// the others (the defaults', the main file's) and new ones stay writable.
#[test]
fn a_service_set_in_a_module_is_locked_and_the_rest_stays_writable() {
    let desk = LuaDesk::new("hyperde-services-module", false);
    desk.write_default(
        "hyperde.lua",
        "hyperde.service{ name = \"agent\", command = { \"polkit-agent\" } }\n",
    );
    let module = "-- file sync\nhyperde.service{ name = \"sync\", command = { \"syncd\" } }\n";
    desk.write("hyperde.lua.d/40-sync.lua", module);
    let store = desk.store();
    let list = value(&store, &SERVICES);
    assert_eq!(shown_services(&store).len(), 2);
    let locked = |error: StoreError| match error {
        StoreError::Locked { reason, .. } => reason,
        other => panic!("{other:?}"),
    };
    // Editing it, and removing it, are refused with the module's name.
    let edited = services(vec![
        service("agent", &["polkit-agent"], &[]),
        service("sync", &["syncd", "--loud"], &[]),
    ]);
    assert_eq!(
        locked(list.set(edited).unwrap_err()),
        "Set in hyperde.lua.d/40-sync.lua"
    );
    let removed = services(vec![service("agent", &["polkit-agent"], &[])]);
    assert_eq!(
        locked(list.set(removed).unwrap_err()),
        "Set in hyperde.lua.d/40-sync.lua"
    );
    // A reset cannot remove it either.
    assert_eq!(
        locked(list.reset().unwrap_err()),
        "Set in hyperde.lua.d/40-sync.lua"
    );
    assert_eq!(desk.read("hyperde.lua.d/40-sync.lua"), module);
    assert!(!desk.config().join("hyperde.lua").exists());
    // A new service, and the removal of the default one, go into the main file.
    let wanted = services(vec![
        service("sync", &["syncd"], &[]),
        service("clipboard", &["clipd"], &[]),
    ]);
    list.set(wanted).expect("written");
    let main = desk.read("hyperde.lua");
    assert!(
        main.contains("hyperde.remove(\"services\", { name = \"agent\" })"),
        "{main}"
    );
    assert!(main.contains("name = \"clipboard\""), "{main}");
    assert_eq!(desk.read("hyperde.lua.d/40-sync.lua"), module);
}

/// A service removed from the defaults (`hyperde.remove` after the main file's services) and added again later: the new
/// call goes after the remove, which would drop it otherwise.
#[test]
fn a_removed_default_service_can_be_added_again() {
    let desk = LuaDesk::new("hyperde-services-again", false);
    desk.write_default(
        "hyperde.lua",
        "hyperde.service{ name = \"agent\", command = { \"polkit-agent\" } }\n",
    );
    desk.write(
        "hyperde.lua",
        "hyperde.service{ name = \"notes\", command = { \"notesd\" } }\n",
    );
    let store = desk.store();
    let list = value(&store, &SERVICES);
    list.set(services(vec![service("notes", &["notesd"], &[])]))
        .expect("removed");
    assert_eq!(
        desk.read("hyperde.lua"),
        "hyperde.service{ name = \"notes\", command = { \"notesd\" } }\nhyperde.remove(\"services\", { name = \"agent\" })\n"
    );
    let wanted = vec![
        service("notes", &["notesd"], &[]),
        service("agent", &["other-agent"], &[]),
    ];
    list.set(services(wanted.clone())).expect("added");
    let main = desk.read("hyperde.lua");
    let remove = main
        .find("hyperde.remove")
        .unwrap_or_else(|| panic!("{main}"));
    let add = main
        .find("hyperde.service{ name = \"agent\"")
        .unwrap_or_else(|| panic!("{main}"));
    assert!(remove < add, "{main}");
    let mut shown = shown_services(&store);
    shown.sort_by_key(|entry| entry.print(false));
    let mut expected: Vec<Variant> = wanted.iter().map(normalized).collect();
    expected.sort_by_key(|entry| entry.print(false));
    assert_eq!(shown, expected, "{main}");
}

/// A reset of the services gives the defaults back: the main file's literal entries go with their statements, and so do
/// its calls that drop entries of the list; the defaults are never removed.
#[test]
fn a_reset_of_the_services_gives_the_defaults_back() {
    let desk = LuaDesk::new("hyperde-services-reset", false);
    desk.write_default(
        "hyperde.lua",
        "hyperde.service{ name = \"agent\", command = { \"polkit-agent\" } }\nhyperde.service{ name = \"keyring\", command = { \"keyringd\" } }\n",
    );
    let main_text = "hyperde.config{ dev = { enabled = false } }\n-- file sync\nhyperde.service{ name = \"sync\", command = { \"syncd\" } }\nhyperde.service{ name = \"agent\", command = { \"other-agent\" } }\nhyperde.remove(\"services\", { name = \"keyring\" })\nhyperde.remove('service', { name = \"gone\" })\n";
    desk.write("hyperde.lua", main_text);
    let store = desk.store();
    let list = value(&store, &SERVICES);
    assert!(list.is_set().get_untracked());
    assert_eq!(
        shown_services(&store).len(),
        2,
        "agent (the main file's), sync"
    );
    list.reset().expect("reset");
    assert_eq!(
        desk.read("hyperde.lua"),
        "hyperde.config{ dev = { enabled = false } }\n-- file sync\n"
    );
    let mut shown = shown_services(&store);
    shown.sort_by_key(|entry| entry.print(false));
    let mut defaults = vec![
        normalized(&service("agent", &["polkit-agent"], &[])),
        normalized(&service("keyring", &["keyringd"], &[])),
    ];
    defaults.sort_by_key(|entry| entry.print(false));
    assert_eq!(shown, defaults);
    assert!(!list.is_set().get_untracked());
    // Nothing of the user's left: a second reset writes nothing.
    list.reset().expect("nothing to reset");
    assert_eq!(
        desk.read("hyperde.lua"),
        "hyperde.config{ dev = { enabled = false } }\n-- file sync\n"
    );
}

#[test]
fn a_reset_keeps_a_service_set_by_code_and_writes_nothing() {
    let desk = LuaDesk::new("hyperde-services-reset-code", false);
    let module = "for _, name in ipairs({ \"one\" }) do\n  hyperde.service{ name = name, command = { name } }\nend\n";
    desk.write("hyperde.lua.d/50-gen.lua", module);
    let main_text = "hyperde.service{ name = \"two\", command = { \"two\" } }\n";
    desk.write("hyperde.lua", main_text);
    let store = desk.store();
    let error = value(&store, &SERVICES).reset().unwrap_err();
    assert_eq!(
        error,
        StoreError::Locked {
            key: SERVICES_ID.to_owned(),
            reason: "Set by code in hyperde.lua.d/50-gen.lua:2".to_owned()
        }
    );
    assert_eq!(desk.read("hyperde.lua"), main_text);
    assert_eq!(desk.read("hyperde.lua.d/50-gen.lua"), module);
}

#[test]
fn invalid_or_duplicate_services_are_refused_and_nothing_is_written() {
    let desk = LuaDesk::new("hyperde-services-invalid", false);
    let store = desk.store();
    let list = value(&store, &SERVICES);
    let error = list
        .set(services(vec![
            service("a", &["a"], &[]),
            service("a", &["b"], &[]),
        ]))
        .unwrap_err();
    assert_eq!(
        error,
        StoreError::Invalid("service 'a': a service of that name exists already".to_owned())
    );
    let error = list
        .set(services(vec![service(
            "a",
            &["a"],
            &[("restart_window", Variant::Double(-1.0))],
        )]))
        .unwrap_err();
    assert_eq!(
        error,
        StoreError::Invalid("service 'a': 'restart_window' must not be negative".to_owned())
    );
    assert!(!desk.config().join("hyperde.lua").exists());
    assert_eq!(shown_services(&store), Vec::<Variant>::new());
}

#[test]
fn a_service_set_by_code_is_replaced_through_remove_and_a_new_call() {
    let desk = LuaDesk::new("hyperde-services-code", false);
    desk.write(
        "hyperde.lua",
        "for _, name in ipairs({ \"one\" }) do\n  hyperde.service{ name = name, command = { name } }\nend\n",
    );
    let store = desk.store();
    let list = value(&store, &SERVICES);
    assert_eq!(shown_services(&store).len(), 1);
    list.set(services(vec![service("one", &["one", "--verbose"], &[])]))
        .expect("written");
    let main = desk.read("hyperde.lua");
    let remove = main
        .find("hyperde.remove(\"services\", { name = \"one\" })")
        .unwrap_or_else(|| panic!("{main}"));
    let add = main
        .find("hyperde.service{ name = \"one\", command = { \"one\", \"--verbose\" } }")
        .unwrap_or_else(|| panic!("{main}"));
    assert!(remove < add, "the remove comes before the new call: {main}");
    assert!(main.contains("ipairs"), "the code is left as it is: {main}");
    let shown = shown_services(&store);
    assert_eq!(shown.len(), 1);
    assert_eq!(
        shown[0],
        normalized(&service("one", &["one", "--verbose"], &[]))
    );
}

/// A generator in a user module ranks above the main file: neither a `remove` nor a new call there changes what it
/// adds, so the entry is locked.
#[test]
fn a_service_set_by_code_in_a_module_is_locked() {
    let desk = LuaDesk::new("hyperde-services-module-code", false);
    let module = "for _, name in ipairs({ \"one\" }) do\n  hyperde.service{ name = name, command = { name } }\nend\n";
    desk.write("hyperde.lua.d/50-gen.lua", module);
    let store = desk.store();
    let list = value(&store, &SERVICES);
    let error = list
        .set(services(vec![service("one", &["one", "--verbose"], &[])]))
        .unwrap_err();
    assert_eq!(
        error,
        StoreError::Locked {
            key: SERVICES_ID.to_owned(),
            reason: "Set by code in hyperde.lua.d/50-gen.lua:2".to_owned()
        }
    );
    assert_eq!(desk.read("hyperde.lua.d/50-gen.lua"), module);
    assert!(!desk.config().join("hyperde.lua").exists());
}

#[test]
fn hyperde_is_read_only_in_safe_mode() {
    let desk = LuaDesk::new("hyperde-safe", true);
    let store = desk.store();
    for key in [&FREEZE, &SERVICES] {
        let value = value(&store, key);
        assert!(
            value.lock_reason().get_untracked().is_some(),
            "{}",
            key.path()
        );
        assert!(!value.writable());
    }
    assert!(
        value(&store, &SERVICES)
            .set(services(vec![service("a", &["a"], &[])]))
            .is_err()
    );
    assert!(!desk.config().join("hyperde.lua").exists());
}

#[test]
fn the_services_list_writes_hyperdes_calls() {
    assert_eq!(ServicesList.function(), "hyperde.service");
    assert_eq!(ServicesList.remove_function(), "hyperde.remove");
    assert_eq!(ServicesList.file_name(), "hyperde.lua");
    assert_eq!(ServicesList.id(), SERVICES_ID);
}
