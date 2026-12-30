// hyper-shell, no QML counterpart: the bridge's tests (settings specification, section 11, "Bridge"). The mapping
// functions and the plan run on a fake dconf; the writes through the system's `Client` run on a private session bus
// with hypertk-dconf's service (skipped, with a message, without `dbus-daemon`). Every file lives in a test directory
// under the target directory; no test reads or writes the user's dconf database or settings files.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use hyper_shell_logic::catalogue::{
    Derivation, bridge_targets, by_bridge_target, catalogue, dconf_keys,
};
use hypertk::core::EventLoop;
use hypertk::dconf::Changeset;
use hypertk::gvariant::{ToVariant, Variant};
use hypertk_luaconf::catalogue::Storage;
use hypertk_luaconf::value::{KeyPath, Value};

use super::mapping::{accent_color, color_scheme, picture_options, picture_uri};
use super::*;
use crate::core::settings::testing::{LuaFixture, PrivateDconf, TestDir, run_until, settle};

const COLOR_SCHEME: &str = "/org/gnome/desktop/interface/color-scheme";
const ACCENT: &str = "/org/gnome/desktop/interface/accent-color";
const GTK_THEME: &str = "/org/gnome/desktop/interface/gtk-theme";
const ICON_THEME: &str = "/org/gnome/desktop/interface/icon-theme";
const FONT: &str = "/org/gnome/desktop/interface/font-name";
const CLOCK: &str = "/org/gnome/desktop/interface/clock-format";
const URI: &str = "/org/gnome/desktop/background/picture-uri";
const URI_DARK: &str = "/org/gnome/desktop/background/picture-uri-dark";
const OPTIONS: &str = "/org/gnome/desktop/background/picture-options";
const OLD_FILES_AGE: &str = "/org/gnome/desktop/privacy/old-files-age";
const PROXY_PASSWORD: &str = "/system/proxy/http/authentication-password";
const SHOW_BANNERS: &str = "/org/gnome/desktop/notifications/show-banners";
const CURSOR_THEME: &str = "/org/gnome/desktop/interface/cursor-theme";
const CURSOR_SIZE: &str = "/org/gnome/desktop/interface/cursor-size";

fn string(text: &str) -> Variant {
    Variant::String(text.to_owned())
}

/// A fixture in a directory of its own: `TestDir` names a directory by the name and the process, and empties it first,
/// so a helper that several tests call at once (they run on threads of one process) needs a name per call.
fn unique_fixture(name: &str) -> LuaFixture {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    LuaFixture::new(&format!("{name}-{}", NEXT.fetch_add(1, Ordering::Relaxed)))
}

// ---------------------------------------------------------------------------------------------------------------------
// The mapping functions

#[test]
fn the_color_scheme_follows_dark_mode() {
    assert_eq!(color_scheme(true), "prefer-dark");
    assert_eq!(color_scheme(false), "default");
}

#[test]
fn the_accent_is_the_nearest_gnome_accent_of_the_seed_colour() {
    assert_eq!(accent_color("#3584e4"), "blue");
    assert_eq!(accent_color("#e62d42"), "red");
    assert_eq!(accent_color("#3a944a"), "green");
    assert_eq!(accent_color("#ed5b00"), "orange");
    // A colour with almost no chroma is slate, an unreadable one blue.
    assert_eq!(accent_color("#808080"), "slate");
    assert_eq!(accent_color("not a colour"), "blue");
    // Near a GNOME accent, not equal to it.
    assert_eq!(accent_color("#d6283d"), "red");
}

#[test]
fn the_wallpaper_becomes_a_file_uri_and_a_fit() {
    assert_eq!(picture_uri(""), "");
    assert_eq!(
        picture_uri("/usr/share/backgrounds/example.jpg"),
        "file:///usr/share/backgrounds/example.jpg"
    );
    assert_eq!(
        picture_uri("/pictures/my wall #1.png"),
        "file:///pictures/my%20wall%20%231.png"
    );
    assert_eq!(picture_options(""), "none");
    assert_eq!(
        picture_options("/usr/share/backgrounds/example.jpg"),
        "zoom"
    );
}

/// The value the bridge makes of `values` for the target at `dconf_path`.
fn made(dconf_path: &str, values: &[Value]) -> Result<Variant, MappingError> {
    let target = by_bridge_target(dconf_path).expect("a bridge target");
    let desc = catalogue()
        .get(&target.sources[0])
        .expect("the source key")
        .clone();
    target_value(target, &desc, values)
}

#[test]
fn a_target_is_made_from_its_source_by_its_derivation() {
    assert_eq!(
        made(COLOR_SCHEME, &[Value::Bool(true)]),
        Ok(string("prefer-dark"))
    );
    assert_eq!(
        made(COLOR_SCHEME, &[Value::Bool(false)]),
        Ok(string("default"))
    );
    assert_eq!(
        made(ACCENT, &[Value::Str("#e62d42".into())]),
        Ok(string("red"))
    );
    let wallpaper = [Value::Str("/w/a b.png".into())];
    assert_eq!(made(URI, &wallpaper), Ok(string("file:///w/a%20b.png")));
    assert_eq!(
        made(URI_DARK, &wallpaper),
        Ok(string("file:///w/a%20b.png"))
    );
    assert_eq!(made(OPTIONS, &wallpaper), Ok(string("zoom")));
    assert_eq!(
        made(OPTIONS, &[Value::Str(String::new())]),
        Ok(string("none"))
    );
    // A direct target: the key's value, the clock's format and a font as they are.
    assert_eq!(made(CLOCK, &[Value::Str("12h".into())]), Ok(string("12h")));
    assert_eq!(
        made(FONT, &[Value::Str("Sans 10".into())]),
        Ok(string("Sans 10"))
    );
    // A value of the wrong type is an error naming the key, not a panic.
    assert!(made(COLOR_SCHEME, &[Value::Str("dark".into())]).is_err());
    assert!(made(COLOR_SCHEME, &[]).is_err());
}

#[test]
fn an_unsigned_key_is_written_as_the_unsigned_it_is_in_dconf() {
    // The catalogue types an integer by its range, so the Lua value of a `uint32` key would be a GVariant `x`.
    assert_eq!(
        made(OLD_FILES_AGE, &[Value::Int(14)]),
        Ok(Variant::Uint32(14))
    );
    assert!(made(OLD_FILES_AGE, &[Value::Int(-1)]).is_err());
}

#[test]
fn every_bridge_target_makes_the_type_of_its_dconf_key_from_its_default() {
    let fixture = LuaFixture::new("bridge-targets");
    let snapshot = fixture.source().snapshot();
    let catalogue = catalogue();
    assert!(!bridge_targets().is_empty());
    for target in bridge_targets() {
        let desc = catalogue.get(&target.sources[0]).expect("the source");
        assert!(
            snapshot.resolved(&target.sources[0]).is_none(),
            "{}",
            target.dconf.path()
        );
        // A source is a setting: the snapshot holds no state key, so a bridged state key would always be its default.
        assert_eq!(desc.storage, Storage::Setting, "{}", desc.path);
        let variant = wanted_value(target, &snapshot)
            .unwrap_or_else(|e| panic!("{}: {e}", target.dconf.path()));
        assert_eq!(
            variant.variant_type().to_string(),
            target.dconf.gvariant_type,
            "{}",
            target.dconf.path()
        );
    }
}

#[test]
fn the_derived_targets_are_the_five_the_specification_names() {
    let derived: BTreeSet<&str> = bridge_targets()
        .iter()
        .filter(|target| target.derivation != Derivation::Direct)
        .map(|target| target.dconf.name.as_str())
        .collect();
    assert_eq!(
        derived,
        BTreeSet::from([
            "accent-color",
            "color-scheme",
            "picture-options",
            "picture-uri",
            "picture-uri-dark"
        ])
    );
}

// ---------------------------------------------------------------------------------------------------------------------
// What the bridge never touches

#[test]
fn notifications_the_cursor_and_secrets_are_never_bridge_targets() {
    for target in bridge_targets() {
        let path = target.dconf.path();
        assert!(!is_never_touched(&path), "{path} is a bridge target");
        assert!(
            path.starts_with("/org/gnome/") || path.starts_with("/system/"),
            "{path} is not a GNOME key"
        );
    }
    for (desc, location) in dconf_keys() {
        let path = location.path();
        let is_target = bridge_targets()
            .iter()
            .any(|target| target.dconf.path() == path);
        if path.starts_with("/org/gnome/desktop/notifications/") || desc.secret {
            assert!(!is_target, "{path}");
            assert!(
                is_never_touched(&path) || location.is_relocatable(),
                "{path}"
            );
        }
    }
    assert!(is_never_touched(SHOW_BANNERS));
    assert!(is_never_touched(
        "/org/gnome/desktop/notifications/application/org-example-app/enable"
    ));
    assert!(is_never_touched(CURSOR_THEME));
    assert!(is_never_touched(CURSOR_SIZE));
    assert!(is_never_touched(PROXY_PASSWORD));
    assert!(!is_never_touched(GTK_THEME));
    assert!(by_bridge_target(CURSOR_THEME).is_none());
    assert!(by_bridge_target(PROXY_PASSWORD).is_none());
    assert!(by_bridge_target(SHOW_BANNERS).is_none());
}

// ---------------------------------------------------------------------------------------------------------------------
// The plan, on a fake dconf

/// An in-memory dconf: the user's database over the system's, locked keys, and the change sets written.
#[derive(Default)]
struct FakeDconf {
    user: RefCell<BTreeMap<String, Variant>>,
    system: BTreeMap<String, Variant>,
    locked: BTreeSet<String>,
    changes: RefCell<Vec<BTreeMap<String, Option<Variant>>>>,
    fail: Cell<bool>,
}

impl FakeDconf {
    fn with_user(keys: &[(&str, Variant)]) -> FakeDconf {
        let fake = FakeDconf::default();
        for (key, value) in keys {
            fake.user
                .borrow_mut()
                .insert((*key).to_owned(), value.clone());
        }
        fake
    }

    fn user(&self, key: &str) -> Option<Variant> {
        self.user.borrow().get(key).cloned()
    }

    fn writes(&self) -> usize {
        self.changes.borrow().len()
    }

    /// A dconf whose user database already holds the built-in value of every target.
    fn with_built_ins() -> FakeDconf {
        let fake = FakeDconf::default();
        let fixture = unique_fixture("bridge-built-ins");
        plan(&fixture.source().snapshot(), &fake)
            .changeset
            .apply(&mut fake.user.borrow_mut());
        fake
    }
}

/// The number of targets the bridge writes: every catalogue target but the ones it never touches.
fn writable_targets() -> usize {
    bridge_targets()
        .iter()
        .filter(|target| !is_never_touched(&target.dconf.path()))
        .count()
}

impl Dconf for FakeDconf {
    fn read(&self, key: &str) -> Option<Variant> {
        self.user(key).or_else(|| self.system.get(key).cloned())
    }

    fn is_writable(&self, key: &str) -> bool {
        !self.locked.contains(key)
    }

    fn change(&self, changeset: Changeset) -> io::Result<()> {
        if self.fail.get() {
            return Err(io::Error::other("no writer"));
        }
        changeset.apply(&mut self.user.borrow_mut());
        self.changes.borrow_mut().push(changeset.entries().clone());
        Ok(())
    }
}

/// The plan of a main file's text on `dconf`.
fn plan_of(lua: &str, dconf: &FakeDconf) -> Plan {
    let fixture = unique_fixture("bridge-plan");
    fixture.write("hyper-shell.lua", lua);
    let snapshot = fixture.source().snapshot();
    assert!(snapshot.errors().is_empty(), "{:?}", snapshot.errors());
    plan(&snapshot, dconf)
}

#[test]
fn the_built_ins_are_written_where_dconf_differs() {
    // Nothing sets a key: dconf gets the values the shell uses, its built-ins, for every target it does not hold yet.
    let plan = plan_of("", &FakeDconf::default());
    assert!(plan.failed.is_empty(), "{:?}", plan.failed);
    assert!(plan.unwritable.is_empty(), "{:?}", plan.unwritable);
    assert_eq!(plan.set.len(), writable_targets());
    let entries = plan.changeset.entries();
    assert_eq!(
        entries.get(COLOR_SCHEME),
        Some(&Some(string("prefer-dark")))
    );
    assert_eq!(entries.get(ACCENT), Some(&Some(string("purple"))));
    assert_eq!(entries.get(URI), Some(&Some(string(""))));
    assert_eq!(entries.get(URI_DARK), Some(&Some(string(""))));
    assert_eq!(entries.get(OPTIONS), Some(&Some(string("none"))));
    assert_eq!(entries.get(GTK_THEME), Some(&Some(string("Adwaita"))));
    assert_eq!(entries.get(CLOCK), Some(&Some(string("24h"))));
    assert_eq!(entries.get(OLD_FILES_AGE), Some(&Some(Variant::Uint32(30))));
    // A dconf that already holds them changes nothing.
    assert!(plan_of("", &FakeDconf::with_built_ins()).is_empty());
}

#[test]
fn a_set_key_is_written_and_a_derived_key_follows_its_source() {
    let dconf = FakeDconf::with_built_ins();
    let plan = plan_of(
        "hypershell.config{ dark_mode = false, seed_color = \"#e62d42\", appearance = { gtk_theme = \"Adwaita-dark\" },
            clock = { format = \"12h\" } }",
        &dconf,
    );
    let entries = plan.changeset.entries();
    assert_eq!(entries.get(COLOR_SCHEME), Some(&Some(string("default"))));
    assert_eq!(entries.get(ACCENT), Some(&Some(string("red"))));
    assert_eq!(entries.get(GTK_THEME), Some(&Some(string("Adwaita-dark"))));
    assert_eq!(entries.get(CLOCK), Some(&Some(string("12h"))));
    assert_eq!(entries.len(), 4, "{entries:?}");
    assert!(entries.values().all(Option::is_some), "nothing is reset");
}

#[test]
fn the_wallpaper_sets_its_three_keys_together() {
    let plan = plan_of(
        "hypershell.config{ wallpaper = \"/pictures/a b.jpg\" }",
        &FakeDconf::with_built_ins(),
    );
    let entries = plan.changeset.entries();
    assert_eq!(
        entries.get(URI),
        Some(&Some(string("file:///pictures/a%20b.jpg")))
    );
    assert_eq!(
        entries.get(URI_DARK),
        Some(&Some(string("file:///pictures/a%20b.jpg")))
    );
    assert_eq!(entries.get(OPTIONS), Some(&Some(string("zoom"))));
    assert_eq!(entries.len(), 3, "{entries:?}");
}

#[test]
fn only_the_keys_that_differ_are_written() {
    let dconf = FakeDconf::with_built_ins();
    for (key, value) in [(GTK_THEME, string("Old")), (ICON_THEME, string("Papirus"))] {
        dconf.user.borrow_mut().insert(key.to_owned(), value);
    }
    let plan = plan_of(
        "hypershell.config{ dark_mode = true, appearance = { gtk_theme = \"New\", icon_theme = \"Papirus\" } }",
        &dconf,
    );
    assert_eq!(plan.set, vec![GTK_THEME.to_owned()]);
    assert_eq!(plan.changeset.entries().len(), 1);
}

#[test]
fn a_foreign_value_gives_way_to_the_built_in_and_so_does_a_system_value() {
    let mut dconf = FakeDconf::with_built_ins();
    dconf
        .user
        .borrow_mut()
        .insert(GTK_THEME.to_owned(), string("Hand-set"));
    // A system database's value that differs from hyper-shell.lua (no user value), and one that agrees with it.
    dconf.user.borrow_mut().remove(ICON_THEME);
    dconf
        .system
        .insert(ICON_THEME.to_owned(), string("From-the-system"));
    dconf.user.borrow_mut().remove(CLOCK);
    dconf.system.insert(CLOCK.to_owned(), string("24h"));
    let plan = plan_of("", &dconf);
    assert_eq!(plan.set, vec![GTK_THEME.to_owned(), ICON_THEME.to_owned()]);
    let entries = plan.changeset.entries();
    assert_eq!(entries.get(GTK_THEME), Some(&Some(string("Adwaita"))));
    assert_eq!(entries.get(ICON_THEME), Some(&Some(string("Adwaita"))));
}

#[test]
fn a_locked_key_is_reported_and_left_alone() {
    let mut dconf = FakeDconf::with_built_ins();
    dconf.locked.insert(GTK_THEME.to_owned());
    let plan = plan_of(
        "hypershell.config{ appearance = { gtk_theme = \"New\", icon_theme = \"Papirus\" } }",
        &dconf,
    );
    assert_eq!(plan.unwritable, vec![GTK_THEME.to_owned()]);
    assert_eq!(plan.set, vec![ICON_THEME.to_owned()]);
    assert!(!plan.changeset.entries().contains_key(GTK_THEME));
}

#[test]
fn notifications_cursor_and_the_proxy_password_are_not_planned() {
    let dconf = FakeDconf::with_user(&[
        (SHOW_BANNERS, true.to_variant()),
        (CURSOR_THEME, string("Hand-set")),
        (CURSOR_SIZE, 48i32.to_variant()),
        (PROXY_PASSWORD, string("secret")),
    ]);
    let plan = plan_of(
        "hypershell.config{
            notifications = { show_banners = false, apps = { [\"org-example-app\"] = { enable = false } } },
            appearance = { cursor_theme = \"Other\", cursor_size = 32 },
            proxy = { http = { authentication_user = \"someone\" } },
         }",
        &dconf,
    );
    for path in plan.changeset.entries().keys() {
        assert!(!is_never_touched(path), "{path}");
    }
    assert!(!plan.changeset.entries().contains_key(SHOW_BANNERS));
    assert!(!plan.changeset.entries().contains_key(CURSOR_THEME));
    assert!(!plan.changeset.entries().contains_key(PROXY_PASSWORD));
    // The user name is bridged, the password is not.
    assert!(
        plan.changeset
            .entries()
            .contains_key("/system/proxy/http/authentication-user")
    );
}

// ---------------------------------------------------------------------------------------------------------------------
// The bridge, on a fake dconf

/// A fixture with a bridge on a fake dconf.
struct Setup {
    fixture: LuaFixture,
    dconf: Rc<FakeDconf>,
}

impl Setup {
    fn new(name: &str, dconf: FakeDconf) -> Setup {
        Setup {
            fixture: LuaFixture::new(name),
            dconf: Rc::new(dconf),
        }
    }

    fn open(&self) -> impl Fn() -> io::Result<Rc<dyn Dconf>> + 'static {
        let dconf = self.dconf.clone();
        move || {
            let dconf: Rc<dyn Dconf> = dconf.clone();
            Ok(dconf)
        }
    }
}

const DARK: &str = "hypershell.config{ dark_mode = true }\n";

#[test]
fn the_start_pushes_the_current_values_in_one_change_set() {
    let setup = Setup::new("bridge-start", FakeDconf::default());
    setup.fixture.write(
        "hyper-shell.lua",
        "hypershell.config{ dark_mode = true, seed_color = \"#3584e4\", wallpaper = \"/p/w.png\",
           appearance = { font = \"Sans 9\" }, privacy = { old_files_age = 7 } }\n",
    );
    let source = setup.fixture.source();
    let bridge = Bridge::start(&source, setup.open());
    assert_eq!(setup.dconf.writes(), 1, "one change set");
    // An empty dconf: every target, the file's values and the built-ins of the rest.
    let written = setup.dconf.changes.borrow()[0].clone();
    assert_eq!(written.len(), writable_targets(), "{written:?}");
    assert_eq!(setup.dconf.user(OLD_FILES_AGE), Some(Variant::Uint32(7)));
    assert_eq!(setup.dconf.user(FONT), Some(string("Sans 9")));
    assert_eq!(setup.dconf.user(ACCENT), Some(string("blue")));
    assert_eq!(setup.dconf.user(OPTIONS), Some(string("zoom")));
    assert_eq!(setup.dconf.user(GTK_THEME), Some(string("Adwaita")));
    // The same state again writes nothing.
    assert_eq!(bridge.push_now(), Outcome::Unchanged);
    source.reload();
    assert_eq!(setup.dconf.writes(), 1);
}

#[test]
fn a_generation_writes_only_what_it_changed() {
    let setup = Setup::new("bridge-generation", FakeDconf::default());
    setup.fixture.write("hyper-shell.lua", DARK);
    let source = setup.fixture.source();
    let _bridge = Bridge::start(&source, setup.open());
    assert_eq!(setup.dconf.writes(), 1);

    setup.fixture.write(
        "hyper-shell.lua",
        "hypershell.config{ dark_mode = true, appearance = { icon_theme = \"Papirus\" } }\n",
    );
    source.reload();
    assert_eq!(setup.dconf.writes(), 2);
    let second = &setup.dconf.changes.borrow()[1];
    assert_eq!(
        second.keys().map(String::as_str).collect::<Vec<_>>(),
        vec![ICON_THEME]
    );
}

#[test]
fn a_setting_removed_from_the_file_reaches_dconf_as_its_built_in() {
    let setup = Setup::new("bridge-removed", FakeDconf::default());
    setup.fixture.write(
        "hyper-shell.lua",
        "hypershell.config{ dark_mode = false, appearance = { gtk_theme = \"Mine\" } }\n",
    );
    let source = setup.fixture.source();
    let _bridge = Bridge::start(&source, setup.open());
    assert_eq!(setup.dconf.user(COLOR_SCHEME), Some(string("default")));
    assert_eq!(setup.dconf.user(GTK_THEME), Some(string("Mine")));
    // The built-in is dark and Adwaita: with no file setting them, those are what the shell uses, and what dconf gets.
    setup.fixture.write("hyper-shell.lua", "");
    source.reload();
    assert_eq!(setup.dconf.user(COLOR_SCHEME), Some(string("prefer-dark")));
    assert_eq!(setup.dconf.user(GTK_THEME), Some(string("Adwaita")));
    let last = setup.dconf.changes.borrow().last().cloned().unwrap();
    assert_eq!(last.len(), 2, "{last:?}");
}

#[test]
fn a_switch_set_back_to_its_default_through_the_writer_reaches_dconf() {
    // The settings app's write model: setting a value equal to the next one of the chain removes the field instead of
    // pinning it, so the file no longer sets the key and the bridge writes the built-in.
    let setup = Setup::new("bridge-switch", FakeDconf::default());
    let source = setup.fixture.source();
    let _bridge = Bridge::start(&source, setup.open());
    assert_eq!(setup.dconf.user(COLOR_SCHEME), Some(string("prefer-dark")));
    let dark_mode = KeyPath::parse_dotted("dark_mode");

    source.set(&dark_mode, Value::Bool(false)).unwrap();
    assert!(setup.fixture.read("hyper-shell.lua").contains("dark_mode"));
    assert_eq!(setup.dconf.user(COLOR_SCHEME), Some(string("default")));

    source.set(&dark_mode, Value::Bool(true)).unwrap();
    assert!(
        !setup.fixture.read("hyper-shell.lua").contains("dark_mode"),
        "{}",
        setup.fixture.read("hyper-shell.lua")
    );
    assert!(source.snapshot().resolved(&dark_mode).is_none());
    assert_eq!(setup.dconf.user(COLOR_SCHEME), Some(string("prefer-dark")));
}

#[test]
fn a_direct_change_of_a_mapped_key_is_overwritten_at_the_next_run() {
    let setup = Setup::new("bridge-overwrite", FakeDconf::default());
    setup.fixture.write(
        "hyper-shell.lua",
        "hypershell.config{ appearance = { gtk_theme = \"Mine\" } }\n",
    );
    let source = setup.fixture.source();
    let bridge = Bridge::start(&source, setup.open());
    setup
        .dconf
        .user
        .borrow_mut()
        .insert(GTK_THEME.to_owned(), string("Hand-set"));
    assert_eq!(
        bridge.push_now(),
        Outcome::Written(vec![GTK_THEME.to_owned()])
    );
    assert_eq!(setup.dconf.user(GTK_THEME), Some(string("Mine")));
}

#[test]
fn safe_mode_pushes_nothing() {
    let setup = Setup::new("bridge-safe", FakeDconf::default());
    setup.fixture.write("hyper-shell.lua", DARK);
    let locations = setup.fixture.locations_with(&[("HYPERDE_SAFE_MODE", "1")]);
    let source = crate::core::settings::testing::source_at(locations, None);
    let bridge = Bridge::start(&source, setup.open());
    assert_eq!(bridge.push_now(), Outcome::SafeMode);
    assert_eq!(setup.dconf.writes(), 0);
}

#[test]
fn a_file_that_did_not_load_stops_the_push() {
    let setup = Setup::new(
        "bridge-broken",
        FakeDconf::with_user(&[(GTK_THEME, string("Mine"))]),
    );
    setup
        .fixture
        .write("hyper-shell.lua", "hypershell.config{ dark_mode = \n");
    let source = setup.fixture.source();
    let bridge = Bridge::start(&source, setup.open());
    assert!(matches!(bridge.push_now(), Outcome::Incomplete(_)));
    // The user's dconf value was not taken back while the file that sets it does not load.
    assert_eq!(setup.dconf.user(GTK_THEME), Some(string("Mine")));
    assert_eq!(setup.dconf.writes(), 0);

    // The file is fixed: the push happens.
    setup.fixture.write(
        "hyper-shell.lua",
        "hypershell.config{ appearance = { gtk_theme = \"Mine\" }, dark_mode = true }\n",
    );
    source.reload();
    assert_eq!(setup.dconf.user(COLOR_SCHEME), Some(string("prefer-dark")));
    assert_eq!(setup.dconf.user(GTK_THEME), Some(string("Mine")));
    assert_eq!(setup.dconf.writes(), 1);

    // Broken again: the file keeps its last good values, which dconf already holds.
    setup
        .fixture
        .write("hyper-shell.lua", "hypershell.config{ dark_mode = \n");
    source.reload();
    assert!(!source.snapshot().errors().is_empty());
    assert_eq!(bridge.push_now(), Outcome::Unchanged);
    assert_eq!(setup.dconf.user(GTK_THEME), Some(string("Mine")));
    assert_eq!(setup.dconf.writes(), 1);
}

#[test]
fn an_unreachable_dconf_is_retried_at_the_next_run() {
    let setup = Setup::new("bridge-unavailable", FakeDconf::default());
    setup.fixture.write("hyper-shell.lua", DARK);
    let source = setup.fixture.source();
    let available = Rc::new(Cell::new(false));
    let bridge = {
        let (available, dconf) = (available.clone(), setup.dconf.clone());
        Bridge::start(&source, move || {
            if available.get() {
                let dconf: Rc<dyn Dconf> = dconf.clone();
                Ok(dconf)
            } else {
                Err(io::Error::other("no session bus"))
            }
        })
    };
    assert!(matches!(bridge.push_now(), Outcome::Unavailable(_)));
    available.set(true);
    assert!(matches!(bridge.push_now(), Outcome::Written(_)));
    assert_eq!(setup.dconf.user(COLOR_SCHEME), Some(string("prefer-dark")));

    // A refused write is reported and tried again.
    setup.dconf.fail.set(true);
    setup.fixture.write(
        "hyper-shell.lua",
        "hypershell.config{ dark_mode = false }\n",
    );
    source.reload();
    assert_eq!(setup.dconf.user(COLOR_SCHEME), Some(string("prefer-dark")));
    setup.dconf.fail.set(false);
    assert_eq!(
        bridge.push_now(),
        Outcome::Written(vec![COLOR_SCHEME.to_owned()])
    );
    assert_eq!(setup.dconf.user(COLOR_SCHEME), Some(string("default")));
}

#[test]
fn a_hand_edit_of_hyper_shell_lua_propagates() {
    let setup = Setup::new("bridge-hand-edit", FakeDconf::default());
    setup.fixture.write("hyper-shell.lua", "");
    let event_loop = EventLoop::new().unwrap();
    let source = setup.fixture.attached_source(&event_loop);
    let _bridge = Bridge::start(&source, setup.open());
    // The start writes the built-ins.
    assert_eq!(setup.dconf.writes(), 1);
    assert_eq!(setup.dconf.user(CLOCK), Some(string("24h")));

    // An editor saves the main file.
    setup.fixture.write(
        "hyper-shell.lua",
        "hypershell.config{ clock = { format = \"12h\" } }\n",
    );
    run_until(&event_loop, "the clock format in dconf", || {
        setup.dconf.user(CLOCK) == Some(string("12h"))
    });

    // A module adds a value, a later save of the main file takes one away.
    setup.fixture.write(
        "hyper-shell.lua.d/50-look.lua",
        "hypershell.config{ appearance = { icon_theme = \"Papirus\" } }\n",
    );
    run_until(&event_loop, "the icon theme in dconf", || {
        setup.dconf.user(ICON_THEME) == Some(string("Papirus"))
    });
    setup.fixture.write("hyper-shell.lua", "");
    run_until(&event_loop, "the clock format back at its built-in", || {
        setup.dconf.user(CLOCK) == Some(string("24h"))
    });
    settle(&event_loop, Duration::from_millis(100));
    assert_eq!(setup.dconf.user(ICON_THEME), Some(string("Papirus")));
}

// ---------------------------------------------------------------------------------------------------------------------
// Through the system's client, on a private dconf

#[test]
fn the_client_writes_one_change_set_and_leaves_the_other_keys_alone() {
    let dir = TestDir::new("bridge-private-dconf");
    let Some(private) = PrivateDconf::start(dir.path()) else {
        println!("skipped: dbus-daemon is not installed");
        return;
    };
    let fixture = LuaFixture::new("bridge-private-dconf-files");

    // Keys the bridge must not touch, set the way their owners set them.
    let owner = private.client();
    owner.write(SHOW_BANNERS, Some(true.to_variant())).unwrap();
    owner
        .write(CURSOR_THEME, Some(string("Owned-by-the-compositor")))
        .unwrap();
    owner.write(CURSOR_SIZE, Some(36i32.to_variant())).unwrap();
    owner.write(PROXY_PASSWORD, Some(string("secret"))).unwrap();
    owner
        .write(
            "/org/gnome/desktop/notifications/application/org-example-app/enable",
            Some(true.to_variant()),
        )
        .unwrap();
    // A GNOME key the catalogue does not map.
    owner
        .write(
            "/org/gnome/desktop/interface/enable-hot-corners",
            Some(true.to_variant()),
        )
        .unwrap();
    // A mapped key somebody set by hand while the file says nothing about it.
    owner.write(GTK_THEME, Some(string("Hand-set"))).unwrap();
    owner.sync().unwrap();

    fixture.write(
        "hyper-shell.lua",
        "hypershell.config{
            dark_mode = true, seed_color = \"#3a944a\", wallpaper = \"/pictures/a b.jpg\",
            clock = { format = \"12h\" }, appearance = { icon_theme = \"Papirus\", cursor_theme = \"Other\", cursor_size = 48 },
            notifications = { show_banners = false, apps = { [\"org-example-app\"] = { enable = false } } },
            privacy = { old_files_age = 7 },
         }\n",
    );
    let event_loop = EventLoop::new().unwrap();
    let source = fixture.attached_source(&event_loop);
    let client = private.client();
    let bridge = {
        let client = client.clone();
        Bridge::start(&source, move || {
            let dconf: Rc<dyn Dconf> = client.clone();
            Ok(dconf)
        })
    };
    client.sync().unwrap();

    let read = || private.client();
    let fresh = read();
    assert_eq!(fresh.read(COLOR_SCHEME), Some(string("prefer-dark")));
    assert_eq!(fresh.read(ACCENT), Some(string("green")));
    assert_eq!(fresh.read(URI), Some(string("file:///pictures/a%20b.jpg")));
    assert_eq!(
        fresh.read(URI_DARK),
        Some(string("file:///pictures/a%20b.jpg"))
    );
    assert_eq!(fresh.read(OPTIONS), Some(string("zoom")));
    assert_eq!(fresh.read(CLOCK), Some(string("12h")));
    assert_eq!(fresh.read(ICON_THEME), Some(string("Papirus")));
    assert_eq!(fresh.read(OLD_FILES_AGE), Some(Variant::Uint32(7)));
    // The hand-set value of a mapped key the file leaves to the built-in gives way to the built-in, and a key dconf did
    // not hold gets the built-in too.
    assert_eq!(fresh.read(GTK_THEME), Some(string("Adwaita")));
    assert_eq!(fresh.read(FONT), Some(string("Adwaita Sans 11")));
    // Never touched.
    assert_eq!(fresh.read(SHOW_BANNERS), Some(true.to_variant()));
    assert_eq!(
        fresh.read(CURSOR_THEME),
        Some(string("Owned-by-the-compositor"))
    );
    assert_eq!(fresh.read(CURSOR_SIZE), Some(36i32.to_variant()));
    assert_eq!(fresh.read(PROXY_PASSWORD), Some(string("secret")));
    assert_eq!(
        fresh.read("/org/gnome/desktop/notifications/application/org-example-app/enable"),
        Some(true.to_variant())
    );
    assert_eq!(
        fresh.read("/org/gnome/desktop/interface/enable-hot-corners"),
        Some(true.to_variant())
    );

    // Nothing differs now: the run writes nothing.
    assert_eq!(bridge.push_now(), Outcome::Unchanged);

    // A hand edit propagates through the client as well.
    fixture.write(
        "hyper-shell.lua",
        "hypershell.config{ dark_mode = false, seed_color = \"#3a944a\", wallpaper = \"/pictures/a b.jpg\",
            clock = { format = \"12h\" }, appearance = { icon_theme = \"Papirus\" }, privacy = { old_files_age = 7 } }\n",
    );
    run_until(&event_loop, "the colour scheme in dconf", || {
        client.read(COLOR_SCHEME) == Some(string("default"))
    });
    client.sync().unwrap();
    assert_eq!(read().read(COLOR_SCHEME), Some(string("default")));
    assert_eq!(
        read().read(CURSOR_THEME),
        Some(string("Owned-by-the-compositor"))
    );
}

#[test]
fn the_key_paths_of_the_tests_are_catalogue_keys() {
    for (path, key) in [
        (COLOR_SCHEME, "dark_mode"),
        (GTK_THEME, "appearance.gtk_theme"),
        (ICON_THEME, "appearance.icon_theme"),
        (FONT, "appearance.font"),
        (CLOCK, "clock.format"),
        (OLD_FILES_AGE, "privacy.old_files_age"),
    ] {
        let target = by_bridge_target(path).expect(path);
        assert_eq!(target.sources, vec![KeyPath::parse_dotted(key)], "{path}");
    }
}
