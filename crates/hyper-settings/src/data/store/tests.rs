// hyper-shell, no QML counterpart: the store's tests (the settings specification's section 11, "Settings app"):
// writes of `hyper-shell.lua`, `hyperde.lua`, the state file and `hyperwm.lua` land where the value is set, new keys go
// into the main file, a value equal to the lower one removes the field, resets, lock reasons with file names, files kept
// at their last good settings, lists, conflicts, echo suppression, banners, HyperWM's rows without HyperWM, and the
// proxy password in dconf. Every test runs on a temporary desktop (`testing::LuaDesk`).
//
// Owner: settings-core.

use std::cell::RefCell;
use std::sync::Arc;
use std::time::Duration;

use hypertk::luaconf::catalogue::{Apply, Catalogue, KeyDesc, Strictness, ValueType};
use hypertk::luaconf::data::DataApi;
use hypertk::luaconf::plan::LayerKind;
use hypertk::luaconf::report::FileStatusReport;
use hypertk::luaconf::value::Value;

use super::*;
use crate::data::hyperwm_writer::normalized;
use crate::testing::{self, FakeHyperwm, FakeReports, LuaDesk};

const DARK: KeyRef = KeyRef::new("/org/hyperde/shell/dark-mode");
const DRAW: KeyRef = KeyRef::new("/org/hyperde/shell/draw-wallpaper");
const DIM: KeyRef = KeyRef::new("/org/hyperde/shell/idle/dim-ac");
const GTK: KeyRef = KeyRef::new("/org/gnome/desktop/interface/gtk-theme");
const DND: KeyRef = KeyRef::new("/org/hyperde/shell/do-not-disturb");
const PASSWORD: KeyRef = KeyRef::new("/system/proxy/http/authentication-password");
const BORDER: KeyRef = KeyRef::new("general.border_size");
const DEVICES: KeyRef = KeyRef::new("lists.devices");

fn value(store: &Store, key: &KeyRef) -> KeyValue {
    store
        .value(key)
        .unwrap_or_else(|| panic!("{} is in the model", key.path()))
}

fn text(value: &str) -> Variant {
    Variant::String(value.to_owned())
}

// ---------------------------------------------------------------------------------------------------------------
// The in-memory store
// ---------------------------------------------------------------------------------------------------------------

#[test]
fn in_memory_values_default_set_and_reset() {
    let store = testing::store();
    assert!(store.is_in_memory());
    assert!(!store.is_read_only());
    let border = value(&store, &BORDER);
    assert_eq!(border.get(), Variant::Int64(1));
    assert!(!border.is_set().get());
    assert!(border.writable());
    border.set(Variant::Int64(4)).unwrap();
    assert_eq!(border.get(), Variant::Int64(4));
    assert!(border.is_set().get());
    // Every clone shares the value.
    assert_eq!(value(&store, &BORDER).get(), Variant::Int64(4));
    border.reset().unwrap();
    assert_eq!(border.get(), Variant::Int64(1));
    assert!(!border.is_set().get());
    assert!(store.value(&KeyRef::new("general.nope")).is_none());
    assert!(store.banners().get_untracked().is_empty());
}

#[test]
fn an_invalid_value_is_refused_and_reported() {
    let store = testing::store();
    let seen: Rc<RefCell<Vec<StoreError>>> = Rc::default();
    {
        let seen = seen.clone();
        store
            .errors()
            .connect(move |error| seen.borrow_mut().push(error.clone()))
            .detach();
    }
    let border = value(&store, &BORDER);
    let error = border.set(Variant::Int64(50)).unwrap_err();
    assert_eq!(
        error,
        StoreError::Invalid("50 is above the maximum 20".into())
    );
    assert_eq!(error.to_string(), "50 is above the maximum 20");
    assert_eq!(border.get(), Variant::Int64(1));
    assert_eq!(*seen.borrow(), vec![error]);
    assert_eq!(
        StoreError::NotWritable("/a/b".into()).to_string(),
        "/a/b is locked"
    );
    assert_eq!(StoreError::Io("x".into()).to_string(), "x");
    assert_eq!(StoreError::NoKey("/a/b".into()).to_string(), "no key /a/b");
    assert_eq!(
        StoreError::Conflict("hyperwm.lua".into()).to_string(),
        "hyperwm.lua changed on disk; your change was not saved"
    );
    assert_eq!(
        StoreError::Locked {
            key: "k".into(),
            reason: "Set by code in a.lua:3".into()
        }
        .to_string(),
        "Set by code in a.lua:3"
    );
}

#[test]
fn reset_all_resets_every_key() {
    let store = testing::store();
    let gaps = KeyRef::new("general.gaps_workspaces");
    value(&store, &BORDER).set(Variant::Int64(3)).unwrap();
    value(&store, &gaps).set(Variant::Int64(9)).unwrap();
    store
        .reset_all(&[BORDER, gaps.clone(), KeyRef::new("/not/in/model")])
        .unwrap();
    assert_eq!(value(&store, &BORDER).get(), Variant::Int64(1));
    assert!(!value(&store, &gaps).is_set().get());
}

#[test]
fn relocatable_keys_bind_at_a_page_path() {
    let store = testing::gnome_store();
    let dir = "/org/gnome/desktop/notifications/application/org-example-app/";
    let banners = store
        .value_at(catalogue_schema(), dir, "show-banners")
        .expect("the relocated key");
    assert_eq!(banners.info().key.path(), format!("{dir}show-banners"));
    assert_eq!(banners.get(), Variant::Boolean(true));
    banners.set(Variant::Boolean(false)).unwrap();
    assert_eq!(
        store
            .value_at(catalogue_schema(), dir, "show-banners")
            .unwrap()
            .get(),
        Variant::Boolean(false)
    );
    assert!(
        store
            .value_at(catalogue_schema(), "relative/", "show-banners")
            .is_none()
    );
    assert!(
        store
            .value_at("org.gnome.desktop.no-such", dir, "show-banners")
            .is_none()
    );
    assert!(store.value_at(catalogue_schema(), dir, "no-such").is_none());
}

fn catalogue_schema() -> &'static str {
    crate::data::catalogue::NOTIFICATION_APP_SCHEMA
}

#[test]
fn an_unavailable_store_is_read_only_with_a_banner() {
    let store = Store::unavailable(testing::model(), "HOME is not set");
    assert!(store.is_read_only());
    let banners = store.banners().get_untracked();
    assert_eq!(banners.len(), 1);
    assert_eq!(banners[0].kind, BannerKind::Unavailable);
    let dark = value(&store, &DARK);
    assert!(!dark.writable());
    assert!(matches!(
        dark.set(Variant::Boolean(true)),
        Err(StoreError::Locked { .. })
    ));
}

// ---------------------------------------------------------------------------------------------------------------
// hyper-shell.lua and the state file
// ---------------------------------------------------------------------------------------------------------------

#[test]
fn a_value_set_in_the_main_file_is_written_there() {
    let desk = LuaDesk::new("store-write-main", false);
    desk.write(
        "hyper-shell.lua",
        "-- mine\nhypershell.config{ appearance = { gtk_theme = \"Yaru\" } } -- theme\n",
    );
    let store = desk.store();
    let gtk = value(&store, &GTK);
    assert_eq!(gtk.get(), text("Yaru"));
    assert!(gtk.is_set().get_untracked());
    assert_eq!(gtk.lock_reason().get_untracked(), None);
    gtk.set(text("Adwaita-dark")).expect("written");
    assert_eq!(
        desk.read("hyper-shell.lua"),
        "-- mine\nhypershell.config{ appearance = { gtk_theme = \"Adwaita-dark\" } } -- theme\n"
    );
    assert_eq!(gtk.get(), text("Adwaita-dark"));
}

#[test]
fn a_value_set_in_a_module_is_locked_because_the_modules_rank_above_the_main_file() {
    let desk = LuaDesk::new("store-write-module", false);
    let module = "hypershell.config{ dark_mode = true }\n";
    desk.write("hyper-shell.lua.d/10-look.lua", module);
    let store = desk.store();
    let dark = value(&store, &DARK);
    assert_eq!(dark.get(), Variant::Boolean(true));
    assert_eq!(
        dark.lock_reason().get_untracked().as_deref(),
        Some("Set in hyper-shell.lua.d/10-look.lua")
    );
    assert!(!dark.writable());
    let error = dark.set(Variant::Boolean(false)).unwrap_err();
    assert_eq!(error.to_string(), "Set in hyper-shell.lua.d/10-look.lua");
    assert!(dark.reset().is_err(), "a reset is locked too");
    assert_eq!(desk.read("hyper-shell.lua.d/10-look.lua"), module);
    assert!(
        !desk.config().join("hyper-shell.lua").exists(),
        "the main file is not created"
    );
    assert_eq!(dark.get(), Variant::Boolean(true));

    // A main file statement does not help: the module still wins.
    desk.write(
        "hyper-shell.lua",
        "hypershell.config{ dark_mode = false }\n",
    );
    store.reload();
    assert_eq!(dark.get(), Variant::Boolean(true));
    assert_eq!(
        dark.lock_reason().get_untracked().as_deref(),
        Some("Set in hyper-shell.lua.d/10-look.lua")
    );
    // The main file wins over the packaged defaults and keys the modules leave alone.
    assert_eq!(
        desk.read("hyper-shell.lua"),
        "hypershell.config{ dark_mode = false }\n"
    );
}

#[test]
fn a_value_set_in_a_helper_is_locked() {
    let desk = LuaDesk::new("store-write-helper", false);
    desk.write(
        "hyper-shell.lua.d/lib/look.lua",
        "hypershell.config{ appearance = { gtk_theme = \"Yaru\" } }\n",
    );
    desk.write("hyper-shell.lua.d/10-look.lua", "require(\"look\")\n");
    let store = desk.store();
    let gtk = value(&store, &GTK);
    assert_eq!(gtk.get(), text("Yaru"));
    assert_eq!(
        gtk.lock_reason().get_untracked().as_deref(),
        Some("Set in hyper-shell.lua.d/lib/look.lua")
    );
    assert!(gtk.set(text("Adwaita-dark")).is_err());
    assert!(
        desk.read("hyper-shell.lua.d/lib/look.lua")
            .contains("gtk_theme = \"Yaru\""),
        "{}",
        desk.read("hyper-shell.lua.d/lib/look.lua")
    );
    assert_eq!(
        desk.read("hyper-shell.lua.d/10-look.lua"),
        "require(\"look\")\n"
    );
}

#[test]
fn a_new_key_goes_into_the_main_file() {
    let desk = LuaDesk::new("store-write-new", false);
    let store = desk.store();
    let dim = value(&store, &DIM);
    assert_eq!(dim.info().value_type.as_str(), "u");
    assert!(!dim.is_set().get_untracked());
    dim.set(Variant::Uint32(30)).expect("written");
    let main = desk.read("hyper-shell.lua");
    assert!(main.contains("hypershell.config"), "{main}");
    assert!(main.contains("dim_ac = 30"), "{main}");
    assert_eq!(dim.get(), Variant::Uint32(30));
    assert!(dim.is_set().get_untracked());
    // A second key goes into the same call.
    value(&store, &DRAW)
        .set(Variant::Boolean(false))
        .expect("written");
    let main = desk.read("hyper-shell.lua");
    assert_eq!(main.matches("hypershell.config").count(), 1, "{main}");
    assert!(main.contains("draw_wallpaper = false"), "{main}");
}

#[test]
fn a_value_equal_to_the_lower_one_removes_the_main_files_field() {
    let desk = LuaDesk::new("store-write-no-pin", false);
    desk.write_default("hyper-shell.lua", "hypershell.config{ dark_mode = true }\n");
    desk.write(
        "hyper-shell.lua",
        "hypershell.config{\n  dark_mode = false,\n  draw_wallpaper = false,\n}\n",
    );
    let store = desk.store();
    let dark = value(&store, &DARK);
    assert_eq!(
        dark.get(),
        Variant::Boolean(false),
        "the main file wins over the packaged defaults"
    );
    dark.set(Variant::Boolean(true)).expect("written");
    let main = desk.read("hyper-shell.lua");
    assert!(
        !main.contains("dark_mode"),
        "the field is removed, not pinned: {main}"
    );
    assert!(main.contains("draw_wallpaper = false"), "{main}");
    assert_eq!(dark.get(), Variant::Boolean(true));
    assert!(
        !dark.is_set().get_untracked(),
        "only the packaged defaults set it now"
    );
}

#[test]
fn reset_removes_the_winning_literal() {
    let desk = LuaDesk::new("store-reset", false);
    desk.write(
        "hyper-shell.lua",
        "hypershell.config{\n  appearance = { gtk_theme = \"Yaru\" }, -- my theme\n  dark_mode = true,\n}\n",
    );
    let store = desk.store();
    let gtk = value(&store, &GTK);
    assert_eq!(gtk.get(), text("Yaru"));
    gtk.reset().expect("reset");
    let main = desk.read("hyper-shell.lua");
    assert!(!main.contains("Yaru"), "{main}");
    assert!(main.contains("dark_mode = true"), "{main}");
    assert_eq!(gtk.get(), text("Adwaita"));
    assert!(!gtk.is_set().get_untracked());
}

#[test]
fn a_computed_winner_is_locked_with_its_file_and_line() {
    let desk = LuaDesk::new("store-computed", false);
    desk.write(
        "hyper-shell.lua.d/20-theme.lua",
        "local theme = \"Yaru\"\nhypershell.config{ appearance = { gtk_theme = theme } }\n",
    );
    let store = desk.store();
    let gtk = value(&store, &GTK);
    assert_eq!(gtk.get(), text("Yaru"));
    assert_eq!(
        gtk.lock_reason().get_untracked().as_deref(),
        Some("Set by code in hyper-shell.lua.d/20-theme.lua:2")
    );
    assert!(!gtk.writable());
    let error = gtk.set(text("Adwaita")).unwrap_err();
    assert_eq!(
        error.to_string(),
        "Set by code in hyper-shell.lua.d/20-theme.lua:2"
    );
    assert!(
        gtk.reset().is_err(),
        "a computed winner stays locked on reset"
    );
    assert!(
        desk.read("hyper-shell.lua.d/20-theme.lua")
            .contains("theme")
    );
}

#[test]
fn a_file_kept_at_its_last_good_settings_is_locked_and_has_a_banner() {
    let desk = LuaDesk::new("store-last-good", false);
    desk.write(
        "hyper-shell.lua.d/10-look.lua",
        "hypershell.config{ dark_mode = true }\n",
    );
    let store = desk.store();
    assert!(store.banners().get_untracked().is_empty());
    desk.write(
        "hyper-shell.lua.d/10-look.lua",
        "hypershell.config{ dark_mode = \n",
    );
    store.reload();
    let dark = value(&store, &DARK);
    assert_eq!(
        dark.get(),
        Variant::Boolean(true),
        "the last good value is kept"
    );
    let reason = dark.lock_reason().get_untracked().expect("locked");
    assert!(
        reason.contains("hyper-shell.lua.d/10-look.lua failed to load"),
        "{reason}"
    );
    let banners = store.banners().get_untracked();
    assert_eq!(banners.len(), 1, "{banners:?}");
    assert_eq!(banners[0].kind, BannerKind::FailingFile);
    assert!(
        banners[0].text.contains("hyper-shell.lua.d/10-look.lua"),
        "{}",
        banners[0].text
    );
    assert!(
        banners[0].text.contains("keeps its last good settings"),
        "{}",
        banners[0].text
    );
    // Fixed: the banner goes.
    desk.write(
        "hyper-shell.lua.d/10-look.lua",
        "hypershell.config{ dark_mode = false }\n",
    );
    store.reload();
    assert!(store.banners().get_untracked().is_empty());
    assert_eq!(dark.get(), Variant::Boolean(false));
    assert_eq!(
        dark.lock_reason().get_untracked().as_deref(),
        Some("Set in hyper-shell.lua.d/10-look.lua"),
        "the module is fine again, and still not the main file"
    );
}

#[test]
fn state_keys_go_to_the_state_file_only() {
    let desk = LuaDesk::new("store-state", false);
    let store = desk.store();
    let dnd = value(&store, &DND);
    assert_eq!(dnd.get(), Variant::Boolean(false));
    dnd.set(Variant::Boolean(true)).expect("written");
    let state = std::fs::read_to_string(desk.locations.state_file("hyper-shell-state"))
        .expect("the state file");
    assert!(state.contains("do_not_disturb = true"), "{state}");
    assert!(!desk.config().join("hyper-shell.lua").exists());
    assert_eq!(dnd.get(), Variant::Boolean(true));
    assert!(dnd.is_set().get_untracked());
    // A state key written in hyper-shell.lua is not the state key's value.
    desk.write(
        "hyper-shell.lua",
        "hypershell.config{ do_not_disturb = false }\n",
    );
    store.reload();
    assert_eq!(dnd.get(), Variant::Boolean(true));
}

#[test]
fn safe_mode_makes_the_store_read_only_with_a_banner() {
    let desk = LuaDesk::new("store-safe", true);
    desk.write(
        "hyper-shell.lua",
        "hypershell.config{ dark_mode = false }\n",
    );
    let store = desk.store();
    assert!(store.is_read_only());
    let banners = store.banners().get_untracked();
    assert!(
        banners.iter().any(|b| b.kind == BannerKind::SafeMode),
        "{banners:?}"
    );
    let dark = value(&store, &DARK);
    assert_eq!(
        dark.get(),
        Variant::Boolean(true),
        "user files are not read (the built-in shows)"
    );
    assert_eq!(
        dark.lock_reason().get_untracked().as_deref(),
        Some(SAFE_MODE_REASON)
    );
    assert!(dark.set(Variant::Boolean(true)).is_err());
    let dnd = value(&store, &DND);
    assert_eq!(
        dnd.lock_reason().get_untracked().as_deref(),
        Some(SAFE_MODE_REASON)
    );
    assert!(dnd.set(Variant::Boolean(true)).is_err());
    assert_eq!(
        store.hyperwm_unavailable().as_deref(),
        Some(SAFE_MODE_REASON)
    );
    assert_eq!(
        desk.read("hyper-shell.lua"),
        "hypershell.config{ dark_mode = false }\n"
    );
}

#[test]
fn own_writes_are_no_external_changes_and_an_editors_change_shows() {
    let desk = LuaDesk::new("store-echo", false);
    desk.write(
        "hyper-shell.lua",
        "hypershell.config{ dark_mode = false }\n",
    );
    let event_loop = hypertk::core::EventLoop::new().expect("an event loop");
    let mut options = desk.options();
    options.debounce = Debounce {
        quiet: Duration::from_millis(30),
        max: Duration::from_millis(200),
    };
    let store = Rc::new(Store::lua(testing::model(), options, Some(&event_loop)));
    let external: Rc<RefCell<usize>> = Rc::default();
    let _watch = {
        let external = external.clone();
        store
            .shell_settings()
            .expect("a Lua store")
            .watch_external_changes(move |_| *external.borrow_mut() += 1)
    };
    let dark = value(&store, &DARK);
    dark.set(Variant::Boolean(true)).expect("written");
    let deadline = std::time::Instant::now() + Duration::from_millis(400);
    testing::dispatch_until(&event_loop, Duration::from_millis(400), || {
        std::time::Instant::now() >= deadline
    });
    assert_eq!(
        *external.borrow(),
        0,
        "the own write is an echo, not a change"
    );
    assert_eq!(dark.get(), Variant::Boolean(true));
    // An editor's save (a rename over the file) shows without a reload by hand.
    let path = desk.config().join("hyper-shell.lua");
    let temporary = desk.config().join(".hyper-shell.lua.new");
    std::fs::write(&temporary, "hypershell.config{ dark_mode = false }\n").unwrap();
    std::fs::rename(&temporary, &path).unwrap();
    assert!(testing::dispatch_until(
        &event_loop,
        Duration::from_secs(5),
        || { dark.get() == Variant::Boolean(false) }
    ));
    assert!(*external.borrow() >= 1);
}

#[test]
fn the_proxy_password_is_written_to_its_dconf_key_only() {
    let desk = LuaDesk::new("store-secret-none", false);
    let store = desk.store();
    let password = value(&store, &PASSWORD);
    assert_eq!(
        password.lock_reason().get_untracked().as_deref(),
        Some(NO_SECRET_STORE)
    );
    let Some(dconf) = testing::PrivateDconf::start("store-secret") else {
        return;
    };
    assert!(dconf.wait_ready(), "the private dconf service answers");
    let desk = LuaDesk::new("store-secret", false);
    let mut options = desk.options();
    options.secrets = Some(dconf.client.clone());
    let store = desk.store_with(options);
    let password = value(&store, &PASSWORD);
    assert_eq!(password.lock_reason().get_untracked(), None);
    password.set(text("s3cret")).expect("written");
    dconf.client.sync().expect("synced");
    // Another program sees the value once the service has written its database (that can take a moment after the
    // write is acknowledged on a loaded machine).
    let other = dconf.other_client();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while other.read(PASSWORD.path()).is_none() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(other.read(PASSWORD.path()), Some(text("s3cret")));
    assert_eq!(password.get(), text("s3cret"));
    assert!(
        !desk.config().join("hyper-shell.lua").exists(),
        "never written to a Lua file"
    );
    // The user name next to it is an ordinary setting of hyper-shell.lua.
    value(
        &store,
        &KeyRef::new("/system/proxy/http/authentication-user"),
    )
    .set(text("me"))
    .expect("written");
    let main = desk.read("hyper-shell.lua");
    assert!(main.contains("authentication_user = \"me\""), "{main}");
    assert!(!main.contains("s3cret"), "{main}");
}

// ---------------------------------------------------------------------------------------------------------------
// hyperde.lua (a catalogue source standing in for hyperde-config)
// ---------------------------------------------------------------------------------------------------------------

/// A small HyperDE catalogue: one key that applies at once, one at the next login.
struct FakeHyperde(DataApi);

impl FakeHyperde {
    fn new() -> FakeHyperde {
        let key = |path: &str, ty: ValueType, default: Value, apply: Apply| KeyDesc {
            path: hypertk::luaconf::value::KeyPath::parse_dotted(path),
            ty,
            default,
            summary: format!("The {path} setting"),
            description: String::new(),
            apply,
            storage: hypertk::luaconf::catalogue::Storage::Setting,
            legacy_id: None,
            secret: false,
            bridge: None,
        };
        let catalogue = Catalogue::new(
            vec![
                key(
                    "dev.enabled",
                    ValueType::Bool,
                    Value::Bool(false),
                    Apply::Live,
                ),
                key(
                    "session_bus",
                    ValueType::Str,
                    Value::Str("auto".into()),
                    Apply::NextLogin,
                ),
            ],
            Strictness::Strict,
        )
        .expect("a catalogue");
        FakeHyperde(DataApi {
            program: Program::HyperDe,
            catalogue: Arc::new(catalogue),
            lists: Vec::new(),
        })
    }
}

impl CatalogueSource for FakeHyperde {
    fn data_api(&self) -> DataApi {
        self.0.clone()
    }
}

#[test]
fn hyperde_keys_are_written_to_hyperde_lua_with_their_badges() {
    let desk = LuaDesk::new("store-hyperde", false);
    let source: Rc<dyn CatalogueSource> = Rc::new(FakeHyperde::new());
    let model = Rc::new(SchemaModel::embedded(Some(source.as_ref())));
    assert!(model.has_root(crate::data::schema::HYPERDE_SCHEMA));
    let mut options = desk.options();
    options.hyperde = Some(source);
    let store = Rc::new(Store::lua(model, options, None));
    let dev = value(&store, &KeyRef::new("hyperde:dev.enabled"));
    assert_eq!(dev.badge().get_untracked().as_deref(), Some(LIVE_BADGE));
    dev.set(Variant::Boolean(true)).expect("written");
    let main = desk.read("hyperde.lua");
    assert!(main.contains("hyperde.config"), "{main}");
    assert!(main.contains("enabled = true"), "{main}");
    let bus = value(&store, &KeyRef::new("hyperde:session_bus"));
    assert_eq!(
        bus.badge().get_untracked().as_deref(),
        Some(NEXT_LOGIN_BADGE)
    );
    assert!(!desk.config().join("hyper-shell.lua").exists());
}

// ---------------------------------------------------------------------------------------------------------------
// hyperwm.lua
// ---------------------------------------------------------------------------------------------------------------

#[test]
fn hyperwm_rows_are_read_only_without_hyperwm() {
    let desk = LuaDesk::new("store-hyperwm-none", false);
    let store = desk.store();
    let border = value(&store, &BORDER);
    assert_eq!(border.get(), Variant::Int64(1), "the built-in shows");
    assert_eq!(
        border.lock_reason().get_untracked().as_deref(),
        Some(HYPERWM_NOT_RUNNING)
    );
    assert_eq!(
        store.hyperwm_unavailable().as_deref(),
        Some(HYPERWM_NOT_RUNNING)
    );
    let error = border.set(Variant::Int64(3)).unwrap_err();
    assert_eq!(error.to_string(), HYPERWM_NOT_RUNNING);
    assert_eq!(
        value(&store, &DEVICES)
            .lock_reason()
            .get_untracked()
            .as_deref(),
        Some(HYPERWM_NOT_RUNNING)
    );
    assert!(!desk.config().join("hyperwm.lua").exists());
    // A HyperWM that answers something else (no reports) is the same.
    let fake = FakeHyperwm::start();
    let store = desk.store_with_hyperwm(&fake);
    assert_eq!(
        value(&store, &BORDER)
            .lock_reason()
            .get_untracked()
            .as_deref(),
        Some(HYPERWM_NOT_RUNNING)
    );
}

/// A desktop with `hyperwm.lua` files, a fake HyperWM reporting `reports`, and a store on both.
fn hyperwm_desk(
    name: &str,
    files: &[(&str, &str)],
    reports: impl Fn(&LuaDesk) -> FakeReports,
) -> (LuaDesk, FakeHyperwm, Rc<Store>) {
    let desk = LuaDesk::new(name, false);
    for (path, text) in files {
        desk.write(path, text);
    }
    let fake = FakeHyperwm::start();
    reports(&desk).serve(&fake);
    let store = desk.store_with_hyperwm(&fake);
    (desk, fake, store)
}

#[test]
fn a_hyperwm_value_is_written_where_it_is_set() {
    let (desk, _fake, store) = hyperwm_desk(
        "store-hyperwm-main",
        &[(
            "hyperwm.lua",
            "hyperwm.config{\n  general = { border_size = 3 },\n}\n",
        )],
        |desk| {
            FakeReports::new(desk).option(
                "general.border_size",
                Value::Int(3),
                FakeReports::origin(
                    Some(&desk.config().join("hyperwm.lua")),
                    Some(1),
                    LayerKind::Main,
                ),
                Vec::new(),
            )
        },
    );
    let border = value(&store, &BORDER);
    assert_eq!(border.get(), Variant::Int64(3));
    assert!(border.is_set().get_untracked());
    assert_eq!(border.lock_reason().get_untracked(), None);
    border.set(Variant::Int64(5)).expect("written");
    assert_eq!(
        desk.read("hyperwm.lua"),
        "hyperwm.config{\n  general = { border_size = 5 },\n}\n"
    );
    assert_eq!(
        border.get(),
        Variant::Int64(5),
        "shown until HyperWM reports"
    );
}

#[test]
fn a_hyperwm_value_set_in_a_module_or_helper_is_locked() {
    let module = "hyperwm.config{\n  general = { border_size = 3 },\n}\n";
    let helper = "hyperwm.config{ general = { gaps_workspaces = 4 } }\n";
    let (desk, _fake, store) = hyperwm_desk(
        "store-hyperwm-module",
        &[
            ("hyperwm.lua.d/20-gaps.lua", module),
            ("hyperwm.lua.d/lib/sizes.lua", helper),
            (
                "hyperwm.lua",
                "hyperwm.config{ general = { border_size = 2, gaps_workspaces = 1 } }\n",
            ),
        ],
        |desk| {
            let main = desk.config().join("hyperwm.lua");
            let main_origin = FakeReports::origin(Some(&main), Some(1), LayerKind::Main);
            FakeReports::new(desk)
                .option(
                    "general.border_size",
                    Value::Int(3),
                    FakeReports::origin(
                        Some(&desk.config().join("hyperwm.lua.d/20-gaps.lua")),
                        Some(1),
                        LayerKind::Module,
                    ),
                    vec![(Value::Int(2), main_origin.clone())],
                )
                .option(
                    "general.gaps_workspaces",
                    Value::Int(4),
                    FakeReports::origin(
                        Some(&desk.config().join("hyperwm.lua.d/lib/sizes.lua")),
                        Some(1),
                        LayerKind::Module,
                    ),
                    vec![(Value::Int(1), main_origin)],
                )
        },
    );
    let border = value(&store, &BORDER);
    assert_eq!(border.get(), Variant::Int64(3), "the module wins");
    assert_eq!(
        border.lock_reason().get_untracked().as_deref(),
        Some("Set in hyperwm.lua.d/20-gaps.lua")
    );
    assert!(!border.writable());
    let error = border.set(Variant::Int64(5)).unwrap_err();
    assert_eq!(error.to_string(), "Set in hyperwm.lua.d/20-gaps.lua");
    assert!(border.reset().is_err(), "a reset is locked too");
    assert_eq!(desk.read("hyperwm.lua.d/20-gaps.lua"), module);
    assert_eq!(
        desk.read("hyperwm.lua"),
        "hyperwm.config{ general = { border_size = 2, gaps_workspaces = 1 } }\n"
    );
    let gaps = value(&store, &KeyRef::new("general.gaps_workspaces"));
    assert_eq!(
        gaps.lock_reason().get_untracked().as_deref(),
        Some("Set in hyperwm.lua.d/lib/sizes.lua")
    );
    assert!(gaps.set(Variant::Int64(6)).is_err());
    assert_eq!(desk.read("hyperwm.lua.d/lib/sizes.lua"), helper);
}

#[test]
fn a_new_hyperwm_value_goes_into_the_main_file_and_its_refusal_is_not_applied() {
    let (desk, fake, store) = hyperwm_desk("store-hyperwm-insert", &[], FakeReports::new);
    let border = value(&store, &BORDER);
    border.set(Variant::Int64(4)).expect("written");
    let main = desk.read("hyperwm.lua");
    assert!(main.contains("hyperwm.config"), "{main}");
    assert!(main.contains("border_size = 4"), "{main}");
    // A colour goes in as HyperWM's classic text.
    value(&store, &KeyRef::new("decoration.blur.acrylic.tint"))
        .set(Variant::Int64(0xff33_ccff))
        .expect("written");
    let main = desk.read("hyperwm.lua");
    assert!(main.contains("tint = \"0xff33ccff\""), "{main}");
    // After HyperWM's reload, the errors naming the written statement come back.
    let path = desk.config().join("hyperwm.lua");
    let mut reports = FakeReports::new(&desk);
    reports.errors = vec![
        format!(
            "{}:1: error setting 'general.border_size': refused",
            path.display()
        ),
        "/somewhere/else.lua:1: unknown config key 'a.b'".to_owned(),
    ];
    reports.serve(&fake);
    let lines = store.hyperwm_reloaded();
    assert_eq!(
        lines,
        vec![format!(
            "Not applied: {}:1: error setting 'general.border_size': refused",
            path.display()
        )]
    );
    // Reported once: the next reload names nothing.
    assert!(store.hyperwm_reloaded().is_empty());
}

#[test]
fn a_hyperwm_value_equal_to_the_lower_one_removes_the_main_files_field() {
    let (desk, _fake, store) = hyperwm_desk(
        "store-hyperwm-no-pin",
        &[(
            "hyperwm.lua",
            "hyperwm.config{\n  general = { border_size = 3, gaps_workspaces = 2 },\n}\n",
        )],
        |desk| {
            let main = desk.config().join("hyperwm.lua");
            FakeReports::new(desk).option(
                "general.border_size",
                Value::Int(3),
                FakeReports::origin(Some(&main), Some(1), LayerKind::Main),
                vec![(
                    Value::Int(2),
                    FakeReports::origin(None, None, LayerKind::Defaults),
                )],
            )
        },
    );
    let border = value(&store, &BORDER);
    border.set(Variant::Int64(2)).expect("written");
    let main = desk.read("hyperwm.lua");
    assert!(!main.contains("border_size"), "{main}");
    assert!(main.contains("gaps_workspaces = 2"), "{main}");
    assert_eq!(border.get(), Variant::Int64(2));
}

#[test]
fn a_hyperwm_reset_removes_the_winning_literal() {
    let (desk, _fake, store) = hyperwm_desk(
        "store-hyperwm-reset",
        &[(
            "hyperwm.lua",
            "hyperwm.config{ general = { border_size = 3 } }\n",
        )],
        |desk| {
            let main = desk.config().join("hyperwm.lua");
            FakeReports::new(desk).option(
                "general.border_size",
                Value::Int(3),
                FakeReports::origin(Some(&main), Some(1), LayerKind::Main),
                Vec::new(),
            )
        },
    );
    let border = value(&store, &BORDER);
    border.reset().expect("reset");
    assert!(
        !desk.read("hyperwm.lua").contains("border_size"),
        "{}",
        desk.read("hyperwm.lua")
    );
    assert_eq!(border.get(), Variant::Int64(1), "the built-in shows");
}

#[test]
fn hyperwm_locks_name_the_file_and_line() {
    let computed = "local size = 3\nhyperwm.config{ general = { border_size = size } }\n";
    let (desk, _fake, store) = hyperwm_desk(
        "store-hyperwm-locks",
        &[
            ("hyperwm.lua.d/20-gaps.lua", computed),
            (
                "hyperwm.lua.d/30-broken.lua",
                "hyperwm.config{ general = { gaps_workspaces = 7 } }\n",
            ),
        ],
        |desk| {
            let gaps = desk.config().join("hyperwm.lua.d/20-gaps.lua");
            let broken = desk.config().join("hyperwm.lua.d/30-broken.lua");
            FakeReports::new(desk)
                .option(
                    "general.border_size",
                    Value::Int(3),
                    FakeReports::origin(Some(&gaps), Some(2), LayerKind::Module),
                    Vec::new(),
                )
                .option(
                    "general.gaps_workspaces",
                    Value::Int(7),
                    FakeReports::origin(Some(&broken), Some(1), LayerKind::Module),
                    Vec::new(),
                )
                .file(
                    &broken,
                    LayerKind::Module,
                    FileStatusReport::ReusedLastGood,
                    Some("syntax error"),
                )
        },
    );
    let border = value(&store, &BORDER);
    assert_eq!(
        border.lock_reason().get_untracked().as_deref(),
        Some("Set by code in hyperwm.lua.d/20-gaps.lua:2")
    );
    assert!(border.set(Variant::Int64(4)).is_err());
    assert_eq!(desk.read("hyperwm.lua.d/20-gaps.lua"), computed);
    let gaps = value(&store, &KeyRef::new("general.gaps_workspaces"));
    let reason = gaps.lock_reason().get_untracked().expect("locked");
    assert!(
        reason.starts_with("hyperwm.lua.d/30-broken.lua failed to load"),
        "{reason}"
    );
    // HyperWM's failing file is a banner too.
    let banners = store.banners().get_untracked();
    assert!(
        banners
            .iter()
            .any(|b| b.kind == BannerKind::FailingFile && b.text.contains("30-broken.lua")),
        "{banners:?}"
    );
}

#[test]
fn hyperwm_badges_say_when_a_value_applies() {
    let (desk, fake, store) = hyperwm_desk("store-hyperwm-badges", &[], |desk| {
        let mut reports = FakeReports::new(desk);
        reports
            .sources
            .runtime
            .push(hypertk::luaconf::report::RuntimeSource {
                key: Some("general.gaps_workspaces".into()),
                list: None,
                value: Value::Int(9),
                kind: hypertk::luaconf::report::RuntimeKind::Keyword,
            });
        reports.files.autoreload = false;
        reports
    });
    let gaps = value(&store, &KeyRef::new("general.gaps_workspaces"));
    assert_eq!(gaps.get(), Variant::Int64(9), "the run-time value shows");
    assert_eq!(gaps.badge().get_untracked().as_deref(), Some(RUNTIME_BADGE));
    let notices: Rc<RefCell<Vec<String>>> = Rc::default();
    {
        let notices = notices.clone();
        store
            .notices()
            .connect(move |text| notices.borrow_mut().push(text.clone()))
            .detach();
    }
    let border = value(&store, &BORDER);
    border.set(Variant::Int64(6)).expect("written");
    assert_eq!(*notices.borrow(), vec![NEXT_RELOAD.to_owned()]);
    assert_eq!(border.badge().get_untracked().as_deref(), Some(NEXT_RELOAD));
    assert!(desk.read("hyperwm.lua").contains("border_size = 6"));
    // HyperWM's next report ends the badge.
    let mut reports = FakeReports::new(&desk);
    reports.files.autoreload = false;
    reports.serve(&fake);
    store.hyperwm_reloaded();
    assert_eq!(border.badge().get_untracked(), None);
}

/// An `a{sv}` entry of fields.
fn entry(fields: &[(&str, Variant)]) -> Variant {
    Variant::Array(
        hypertk::dconf::VariantType::new("{sv}").unwrap(),
        fields
            .iter()
            .map(|(name, value)| {
                Variant::DictEntry(
                    Box::new(text(name)),
                    Box::new(Variant::Variant(Box::new(value.clone()))),
                )
            })
            .collect(),
    )
}

fn entries(list: Vec<Variant>) -> Variant {
    Variant::Array(hypertk::dconf::VariantType::new("a{sv}").unwrap(), list)
}

#[test]
fn hyperwm_list_entries_are_added_edited_and_removed() {
    let main_text = "hyperwm.device{ name = \"mouse\", sensitivity = 0.5 }\nhyperwm.device{ name = \"pad\", enabled = false }\n";
    let (desk, _fake, store) = hyperwm_desk(
        "store-hyperwm-lists",
        &[("hyperwm.lua", main_text)],
        |desk| {
            let main = desk.config().join("hyperwm.lua");
            FakeReports::new(desk)
                .entry(
                    "devices",
                    &[
                        ("name", Value::Str("mouse".into())),
                        ("sensitivity", Value::Float(0.5)),
                    ],
                    Some(&[("name", "mouse")]),
                    FakeReports::origin(Some(&main), Some(1), LayerKind::Main),
                )
                .entry(
                    "devices",
                    &[
                        ("name", Value::Str("pad".into())),
                        ("enabled", Value::Bool(false)),
                    ],
                    Some(&[("name", "pad")]),
                    FakeReports::origin(Some(&main), Some(2), LayerKind::Main),
                )
                .entry(
                    "devices",
                    &[
                        ("name", Value::Str("pen".into())),
                        ("enabled", Value::Bool(true)),
                    ],
                    Some(&[("name", "pen")]),
                    FakeReports::origin(None, None, LayerKind::Defaults),
                )
        },
    );
    let devices = value(&store, &DEVICES);
    let Variant::Array(_, now) = devices.get() else {
        panic!("a list");
    };
    assert_eq!(now.len(), 3);
    // Edit the mouse's sensitivity (a literal entry: field by field), remove the pad (a literal statement), remove
    // the pen (from the defaults: hyperwm.remove), add a tablet (a new call after the last device call).
    let wanted = entries(vec![
        entry(&[
            ("name", text("mouse")),
            ("sensitivity", Variant::Double(0.25)),
        ]),
        entry(&[
            ("name", text("tablet")),
            ("enabled", Variant::Boolean(false)),
        ]),
    ]);
    devices.set(wanted.clone()).expect("written");
    let main = desk.read("hyperwm.lua");
    assert!(
        main.contains("hyperwm.device{ name = \"mouse\", sensitivity = 0.25 }"),
        "{main}"
    );
    assert!(!main.contains("\"pad\""), "{main}");
    assert!(
        main.contains("hyperwm.remove(\"devices\", { name = \"pen\" })"),
        "{main}"
    );
    assert!(main.contains("name = \"tablet\""), "{main}");
    let Variant::Array(_, shown) = devices.get() else {
        panic!("a list");
    };
    let Variant::Array(_, wanted) = wanted else {
        unreachable!()
    };
    assert_eq!(
        shown.iter().map(normalized).collect::<Vec<_>>(),
        wanted.iter().map(normalized).collect::<Vec<_>>()
    );
}

/// A reset of a HyperWM list gives the defaults back: the user's literal entries and the main file's
/// `hyperwm.remove` of the list go; the defaults' entries are never removed.
#[test]
fn a_reset_of_a_hyperwm_list_gives_the_defaults_back() {
    let main_text = "hyperwm.config{ general = { gaps_in = 2 } }\nhyperwm.device{ name = \"mouse\", sensitivity = 0.5 }\nhyperwm.remove(\"devices\", { name = \"pad\" })\nhyperwm.remove(\"binds\", { keys = \"SUPER + Q\" })\n";
    let (desk, _fake, store) = hyperwm_desk(
        "store-hyperwm-list-reset",
        &[("hyperwm.lua", main_text)],
        |desk| {
            let main = desk.config().join("hyperwm.lua");
            FakeReports::new(desk)
                .entry(
                    "devices",
                    &[
                        ("name", Value::Str("mouse".into())),
                        ("sensitivity", Value::Float(0.5)),
                    ],
                    Some(&[("name", "mouse")]),
                    FakeReports::origin(Some(&main), Some(2), LayerKind::Main),
                )
                .entry(
                    "devices",
                    &[
                        ("name", Value::Str("pen".into())),
                        ("enabled", Value::Bool(true)),
                    ],
                    Some(&[("name", "pen")]),
                    FakeReports::origin(None, None, LayerKind::Defaults),
                )
        },
    );
    let devices = value(&store, &DEVICES);
    assert!(devices.is_set().get_untracked());
    devices.reset().expect("reset");
    assert_eq!(
        desk.read("hyperwm.lua"),
        "hyperwm.config{ general = { gaps_in = 2 } }\nhyperwm.remove(\"binds\", { keys = \"SUPER + Q\" })\n",
        "the other list's remove stays"
    );
    let Variant::Array(_, shown) = devices.get() else {
        panic!("a list");
    };
    assert_eq!(
        shown.iter().map(normalized).collect::<Vec<_>>(),
        [normalized(&entry(&[
            ("name", text("pen")),
            ("enabled", Variant::Boolean(true)),
        ]))],
        "shown until HyperWM reports"
    );
}

#[test]
fn a_hyperwm_conflict_is_resolved_once_or_refused() {
    use crate::data::hyperwm_writer::tests::set_before_write;
    let desk = LuaDesk::new("store-hyperwm-conflict", false);
    let path = desk.write(
        "hyperwm.lua",
        "hyperwm.config{ general = { border_size = 3 } }\nhyperwm.config{ general = { gaps_workspaces = 1 } }\n",
    );
    let reports = {
        let fake = FakeReports::new(&desk).option(
            "general.border_size",
            Value::Int(3),
            FakeReports::origin(Some(&path), Some(1), LayerKind::Main),
            Vec::new(),
        );
        HyperwmReports {
            sources: fake.sources,
            files: fake.files,
            errors: Vec::new(),
        }
    };
    let writer = HyperwmWriter::new(desk.locations.clone());
    let border = hyperwm::option("general.border_size").unwrap();
    // An editor changes another statement while the write is under way: resolved again and applied.
    {
        let path = path.clone();
        set_before_write(Some(Box::new(move |_| {
            let text = std::fs::read_to_string(&path).unwrap();
            std::fs::write(
                &path,
                text.replace("gaps_workspaces = 1", "gaps_workspaces = 2"),
            )
            .unwrap();
        })));
    }
    let written = writer
        .write_option(&reports, border, Some(&Variant::Int64(5)))
        .expect("resolved again");
    assert!(written.is_some());
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        text.contains("border_size = 5") && text.contains("gaps_workspaces = 2"),
        "{text}"
    );
    // An editor changes the same value: refused, the editor's content stays.
    std::fs::write(
        &path,
        "hyperwm.config{ general = { border_size = 3 } }\nhyperwm.config{ general = { gaps_workspaces = 1 } }\n",
    )
    .unwrap();
    {
        let path = path.clone();
        set_before_write(Some(Box::new(move |_| {
            let text = std::fs::read_to_string(&path).unwrap();
            std::fs::write(&path, text.replace("border_size = 3", "border_size = 8")).unwrap();
        })));
    }
    let error = writer
        .write_option(&reports, border, Some(&Variant::Int64(5)))
        .unwrap_err();
    set_before_write(None);
    assert_eq!(error, StoreError::Conflict("hyperwm.lua".into()));
    assert_eq!(
        error.to_string(),
        "hyperwm.lua changed on disk; your change was not saved"
    );
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("border_size = 8")
    );
}

// ---------------------------------------------------------------------------------------------------------------
// hyperwm.lua between a write and HyperWM's next report
// ---------------------------------------------------------------------------------------------------------------

#[test]
fn repeated_hyperwm_writes_before_a_report_edit_one_inserted_literal() {
    // Without autoreload HyperWM reports nothing new until a reload by hand: every write sees the same old reports.
    let (desk, _fake, store) = hyperwm_desk("store-hyperwm-stale-insert", &[], |desk| {
        let mut reports = FakeReports::new(desk);
        reports.files.autoreload = false;
        reports
    });
    let border = value(&store, &BORDER);
    border.set(Variant::Int64(4)).expect("inserted");
    border.set(Variant::Int64(6)).expect("edited");
    let main = desk.read("hyperwm.lua");
    assert_eq!(main.matches("border_size").count(), 1, "{main}");
    assert!(main.contains("border_size = 6"), "{main}");
    assert_eq!(main.matches("hyperwm.config").count(), 1, "{main}");
    assert_eq!(border.get(), Variant::Int64(6));
    // Back to the built-in: the field goes (no pinning); it is not a no-op against the old report.
    border.set(Variant::Int64(1)).expect("removed");
    let main = desk.read("hyperwm.lua");
    assert!(!main.contains("border_size"), "{main}");
    assert_eq!(border.get(), Variant::Int64(1));
    assert_eq!(border.lock_reason().get_untracked(), None);
    border.set(Variant::Int64(2)).expect("inserted again");
    let main = desk.read("hyperwm.lua");
    assert_eq!(main.matches("border_size = 2").count(), 1, "{main}");
    assert_eq!(main.matches("hyperwm.config").count(), 1, "{main}");
}

#[test]
fn hyperwm_writes_before_a_report_follow_the_literal_and_shifted_lines() {
    let text = "hyperwm.config{\n  general = {\n    border_size = 3,\n  },\n}\nhyperwm.config{ general = { gaps_workspaces = 2 } }\n";
    let (desk, _fake, store) = hyperwm_desk(
        "store-hyperwm-stale-literal",
        &[("hyperwm.lua", text)],
        |desk| {
            let main = desk.config().join("hyperwm.lua");
            FakeReports::new(desk)
                .option(
                    "general.border_size",
                    Value::Int(3),
                    FakeReports::origin(Some(&main), Some(1), LayerKind::Main),
                    Vec::new(),
                )
                .option(
                    "general.gaps_workspaces",
                    Value::Int(2),
                    FakeReports::origin(Some(&main), Some(6), LayerKind::Main),
                    Vec::new(),
                )
        },
    );
    let border = value(&store, &BORDER);
    border.set(Variant::Int64(5)).expect("written");
    // The reported value again: written back, not taken for a no-op.
    border.set(Variant::Int64(3)).expect("written back");
    assert!(desk.read("hyperwm.lua").contains("border_size = 3,"));
    // A reset removes the field's line, so the second statement now starts a line earlier than reported.
    border.reset().expect("reset");
    let main = desk.read("hyperwm.lua");
    assert!(!main.contains("border_size"), "{main}");
    let gaps = value(&store, &KeyRef::new("general.gaps_workspaces"));
    assert_eq!(gaps.lock_reason().get_untracked(), None);
    gaps.set(Variant::Int64(7)).expect("found at its new line");
    let main = desk.read("hyperwm.lua");
    assert!(main.contains("gaps_workspaces = 7"), "{main}");
    // The removed value goes in again instead of locking the row ("Set by code" at the old line).
    assert_eq!(border.lock_reason().get_untracked(), None);
    border.set(Variant::Int64(4)).expect("inserted");
    let main = desk.read("hyperwm.lua");
    assert_eq!(main.matches("border_size = 4").count(), 1, "{main}");
}

#[test]
fn a_hyperwm_value_changed_at_run_time_edits_the_files_winner() {
    let (desk, _fake, store) = hyperwm_desk(
        "store-hyperwm-runtime",
        &[(
            "hyperwm.lua",
            "hyperwm.config{ general = { border_size = 3 } }\n",
        )],
        |desk| {
            let main = desk.config().join("hyperwm.lua");
            FakeReports::new(desk).option(
                "general.border_size",
                Value::Int(9),
                FakeReports::origin(None, None, LayerKind::Runtime),
                vec![(
                    Value::Int(3),
                    FakeReports::origin(Some(&main), Some(1), LayerKind::Main),
                )],
            )
        },
    );
    let border = value(&store, &BORDER);
    assert_eq!(border.lock_reason().get_untracked(), None);
    border.set(Variant::Int64(5)).expect("written");
    assert_eq!(
        desk.read("hyperwm.lua"),
        "hyperwm.config{ general = { border_size = 5 } }\n"
    );
}

#[test]
fn a_colour_written_as_a_number_stays_a_number() {
    let tint = KeyRef::new("decoration.blur.acrylic.tint");
    let (desk, _fake, store) = hyperwm_desk(
        "store-hyperwm-colour",
        &[(
            "hyperwm.lua",
            "hyperwm.config{ decoration = { blur = { acrylic = { tint = 0xff112233 } } } }\n",
        )],
        |desk| {
            let main = desk.config().join("hyperwm.lua");
            FakeReports::new(desk).option(
                "decoration.blur.acrylic.tint",
                Value::Int(0xff11_2233),
                FakeReports::origin(Some(&main), Some(1), LayerKind::Main),
                Vec::new(),
            )
        },
    );
    value(&store, &tint)
        .set(Variant::Int64(0xff33_ccff))
        .expect("written");
    let main = desk.read("hyperwm.lua");
    assert!(main.contains("tint = 0xff33ccff"), "{main}");
}

/// The fake reports of a device list: `(name, enabled, file, line)` per entry (`None`: from the defaults).
fn device_reports(desk: &LuaDesk, devices: &[(&str, bool, Option<&str>, u32)]) -> FakeReports {
    let mut reports = FakeReports::new(desk);
    for (name, enabled, file, line) in devices {
        let origin = match file {
            Some(file) => {
                let layer = if *file == "hyperwm.lua" {
                    LayerKind::Main
                } else {
                    LayerKind::Module
                };
                FakeReports::origin(Some(&desk.config().join(file)), Some(*line), layer)
            }
            None => FakeReports::origin(None, None, LayerKind::Defaults),
        };
        reports = reports.entry(
            "devices",
            &[
                ("name", Value::Str((*name).into())),
                ("enabled", Value::Bool(*enabled)),
            ],
            Some(&[("name", name)]),
            origin,
        );
    }
    reports
}

fn device(name: &str, enabled: bool) -> Variant {
    entry(&[("name", text(name)), ("enabled", Variant::Boolean(enabled))])
}

#[test]
fn a_reorder_within_one_file_moves_the_entries() {
    let main_text = "hyperwm.device{ name = \"mouse\", enabled = true }\nhyperwm.device{ name = \"pad\", enabled = false } -- the touchpad\n";
    let (desk, _fake, store) = hyperwm_desk(
        "store-hyperwm-reorder",
        &[("hyperwm.lua", main_text)],
        |desk| {
            device_reports(
                desk,
                &[
                    ("mouse", true, Some("hyperwm.lua"), 1),
                    ("pad", false, Some("hyperwm.lua"), 2),
                ],
            )
        },
    );
    let devices = value(&store, &DEVICES);
    devices
        .set(entries(vec![device("pad", false), device("mouse", true)]))
        .expect("reordered");
    assert_eq!(
        desk.read("hyperwm.lua"),
        "hyperwm.device{ name = \"pad\", enabled = false }\nhyperwm.device{ name = \"mouse\", enabled = true } -- the touchpad\n"
    );
}

#[test]
fn a_reorder_that_touches_a_module_or_another_source_is_refused() {
    let (desk, _fake, store) = hyperwm_desk(
        "store-hyperwm-reorder-files",
        &[
            (
                "hyperwm.lua.d/10-dev.lua",
                "hyperwm.device{ name = \"mouse\", enabled = true }\n",
            ),
            (
                "hyperwm.lua",
                "hyperwm.device{ name = \"pad\", enabled = false }\n",
            ),
        ],
        |desk| {
            device_reports(
                desk,
                &[
                    ("mouse", true, Some("hyperwm.lua.d/10-dev.lua"), 1),
                    ("pad", false, Some("hyperwm.lua"), 1),
                    ("pen", true, None, 0),
                ],
            )
        },
    );
    let devices = value(&store, &DEVICES);
    // The module's entry ranks above the main file: it cannot move from there.
    let error = devices
        .set(entries(vec![
            device("pad", false),
            device("mouse", true),
            device("pen", true),
        ]))
        .unwrap_err();
    assert!(
        matches!(&error, StoreError::Locked { reason, .. } if reason == "Set in hyperwm.lua.d/10-dev.lua"),
        "{error:?}"
    );
    // An entry from the defaults cannot move either.
    let error = devices
        .set(entries(vec![
            device("mouse", true),
            device("pen", true),
            device("pad", false),
        ]))
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains(crate::data::hyperwm_writer::REORDER_ONE_FILE),
        "{error}"
    );
    assert_eq!(
        desk.read("hyperwm.lua"),
        "hyperwm.device{ name = \"pad\", enabled = false }\n"
    );
    assert_eq!(
        desk.read("hyperwm.lua.d/10-dev.lua"),
        "hyperwm.device{ name = \"mouse\", enabled = true }\n"
    );
}

#[test]
fn a_list_written_since_the_last_report_waits_for_hyperwm() {
    let (desk, fake, store) = hyperwm_desk(
        "store-hyperwm-list-pending",
        &[(
            "hyperwm.lua",
            "hyperwm.device{ name = \"mouse\", enabled = true }\n",
        )],
        |desk| device_reports(desk, &[("mouse", true, Some("hyperwm.lua"), 1)]),
    );
    let devices = value(&store, &DEVICES);
    devices
        .set(entries(vec![device("mouse", true), device("pad", false)]))
        .expect("added");
    // From the old report the pad would be added a second time.
    let error = devices
        .set(entries(vec![
            device("mouse", true),
            device("pad", false),
            device("pen", false),
        ]))
        .unwrap_err();
    assert!(error.to_string().contains("not applied"), "{error}");
    let main = desk.read("hyperwm.lua");
    assert_eq!(main.matches("\"pad\"").count(), 1, "{main}");
    assert!(!main.contains("\"pen\""), "{main}");
    // HyperWM reloaded and reports the pad: the list can change again.
    device_reports(
        &desk,
        &[
            ("mouse", true, Some("hyperwm.lua"), 1),
            ("pad", false, Some("hyperwm.lua"), 2),
        ],
    )
    .serve(&fake);
    store.hyperwm_reloaded();
    devices
        .set(entries(vec![
            device("mouse", true),
            device("pad", false),
            device("pen", false),
        ]))
        .expect("added after the report");
    let main = desk.read("hyperwm.lua");
    assert_eq!(main.matches("\"pad\"").count(), 1, "{main}");
    assert_eq!(main.matches("\"pen\"").count(), 1, "{main}");
    // Without autoreload the list says so until a reload.
    let mut reports = device_reports(
        &desk,
        &[
            ("mouse", true, Some("hyperwm.lua"), 1),
            ("pad", false, Some("hyperwm.lua"), 2),
            ("pen", false, Some("hyperwm.lua"), 3),
        ],
    );
    reports.files.autoreload = false;
    reports.serve(&fake);
    store.hyperwm_reloaded();
    assert_eq!(devices.lock_reason().get_untracked(), None);
    devices
        .set(entries(vec![device("mouse", true), device("pad", false)]))
        .expect("removed");
    assert_eq!(
        devices.lock_reason().get_untracked().as_deref(),
        Some(LIST_NEXT_RELOAD)
    );
}

#[test]
fn a_list_conflict_is_resolved_once_or_refused() {
    use crate::data::hyperwm_writer::tests::set_before_write;
    let main_text = "hyperwm.device{ name = \"mouse\", enabled = true }\nhyperwm.config{ general = { border_size = 3 } }\n";
    let desk = LuaDesk::new("store-hyperwm-list-conflict", false);
    let main = desk.write("hyperwm.lua", main_text);
    let fake_reports = device_reports(&desk, &[("mouse", true, Some("hyperwm.lua"), 1)]);
    let reports = HyperwmReports {
        sources: fake_reports.sources,
        files: fake_reports.files,
        errors: Vec::new(),
    };
    let writer = HyperwmWriter::new(desk.locations.clone());
    let list = hyperwm::list("devices").unwrap();
    let wanted = [device("mouse", false)];
    // An editor changes another statement of the file once, while the write is under way: resolved again and applied.
    {
        let (main, done) = (main.clone(), std::cell::Cell::new(false));
        set_before_write(Some(Box::new(move |path| {
            if path == main && !done.replace(true) {
                let text = std::fs::read_to_string(&main).unwrap();
                std::fs::write(&main, text.replace("border_size = 3", "border_size = 2")).unwrap();
            }
        })));
    }
    let written = writer
        .write_list(&reports, &list, &wanted)
        .expect("resolved again");
    assert_eq!(written.len(), 1, "{written:?}");
    let main_now = std::fs::read_to_string(&main).unwrap();
    assert!(
        main_now.contains("name = \"mouse\", enabled = false"),
        "{main_now}"
    );
    assert!(main_now.contains("border_size = 2"), "{main_now}");
    // An editor keeps changing the file: refused, and the editor's content stays.
    std::fs::write(&main, main_text).unwrap();
    {
        let main = main.clone();
        set_before_write(Some(Box::new(move |path| {
            if path == main {
                let text = std::fs::read_to_string(&main).unwrap();
                std::fs::write(&main, format!("{text}-- edited\n")).unwrap();
            }
        })));
    }
    let error = writer.write_list(&reports, &list, &wanted).unwrap_err();
    set_before_write(None);
    assert_eq!(error, StoreError::Conflict("hyperwm.lua".into()));
    let main_now = std::fs::read_to_string(&main).unwrap();
    assert!(main_now.starts_with(main_text), "{main_now}");
    assert!(main_now.contains("-- edited"), "{main_now}");
}

#[test]
fn an_entry_whose_field_is_dropped_loses_it_despite_a_comment() {
    // A bracket in a comment once hid a field from the count, and the field stayed.
    let main_text = "hyperwm.device{ name = \"mouse\", -- (left-handed\n  enabled = true, sensitivity = 0.5 }\n";
    let (desk, _fake, store) = hyperwm_desk(
        "store-hyperwm-field-comment",
        &[("hyperwm.lua", main_text)],
        |desk| {
            let main = desk.config().join("hyperwm.lua");
            FakeReports::new(desk).entry(
                "devices",
                &[
                    ("name", Value::Str("mouse".into())),
                    ("enabled", Value::Bool(true)),
                    ("sensitivity", Value::Float(0.5)),
                ],
                Some(&[("name", "mouse")]),
                FakeReports::origin(Some(&main), Some(1), LayerKind::Main),
            )
        },
    );
    value(&store, &DEVICES)
        .set(entries(vec![device("mouse", false)]))
        .expect("written");
    let main = desk.read("hyperwm.lua");
    assert!(!main.contains("sensitivity"), "{main}");
    assert!(main.contains("enabled = false"), "{main}");
}
