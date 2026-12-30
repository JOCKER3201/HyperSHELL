// hyper-shell, no QML counterpart: the Desktop rows' tests with their controls (code K of docs/SETTINGS.md section 13.1):
// each row builds its control on the in-memory store, the control writes the key and follows external changes.
//
// Owner: settings-desktop.

use std::rc::Rc;

use hypertk::core::geom::Point;
use hypertk::dconf::Variant;
use hypertk::input::Keysym;
use hypertk::{Item, Memo};

use super::support::*;
use super::{duration, keyboards, pinned};
use crate::controls::{self, Control};
use crate::data::{KeyInfo, KeyKind};
use crate::frame::overlay::OverlayKind;
use crate::page::{Binding, Condition, PageContext, RowKind, RowSpec};
use crate::testing;

// The pages other categories took over from Desktop (their rows are still built with this module's controls).
const WALLPAPER: &str = "appearance";
const SCREENSAVER: &str = "desktop/screensaver";
const IDLE: &str = "power";
const EFFECTS: &str = "accessibility";
const RECORDING: &str = "desktop/recording";
const LOCK: &str = "power";
const HOME: &str = "desktop/home";

/// The default of a key as the schema gives it.
fn default_of(context: &PageContext, path: &str) -> Variant {
    context
        .store
        .model()
        .key(&key(path))
        .unwrap_or_else(|| panic!("{path} is in the model"))
        .default
        .clone()
}

/// Turns on the switch a row waits for, when it waits for one.
fn open_gate(context: &PageContext, row: &RowSpec) {
    if !enabled(context, row)
        && let Some(Condition::True(gate)) = &row.enabled_when
    {
        set(context, gate.path(), Variant::Boolean(true));
    }
    assert!(enabled(context, row), "{} is enabled", row.id);
}

/// A switch: shows its default, a tap flips it, an external change shows.
fn check_toggle(page_id: &str, path: &str) {
    let (window, context) = testing::context(700.0, 600.0);
    let spec = row(page_id, path);
    open_gate(&context, &spec);
    let control = build_row(&context, &spec);
    mount(&window, &control, None);
    let on = default_of(&context, path).as_bool().expect("a bool key");
    let label = |on: bool| if on { "On" } else { "Off" };
    assert_eq!(control.value_text().get(), label(on), "{path}");
    tap(&window, control.item());
    assert_eq!(printed(&context, path), (!on).to_string(), "{path}");
    assert_eq!(control.value_text().get(), label(!on), "{path}");
    set(&context, path, Variant::Boolean(on));
    assert_eq!(control.value_text().get(), label(on), "{path}");
}

#[test]
fn the_switches_write_their_keys_and_follow_them() {
    for (page_id, path) in [
        (WALLPAPER, shell_key!("draw-wallpaper")),
        (SCREENSAVER, shell_key!("screensaver/enabled")),
        (SCREENSAVER, shell_key!("screensaver/manual-control")),
        (SCREENSAVER, shell_key!("screensaver/wait-for-fullscreen")),
        (SCREENSAVER, shell_key!("screensaver/gamepad-activity")),
        (IDLE, shell_key!("idle/enabled")),
        (IDLE, shell_key!("idle/honor-inhibitors")),
        (EFFECTS, shell_key!("invert-colors")),
        (EFFECTS, shell_key!("extra-dim")),
    ] {
        check_toggle(page_id, path);
    }
}

#[test]
fn keep_awake_writes_its_key_and_clears_the_end_of_a_timed_run_of_the_tile() {
    use super::keep_awake::{KEEP_AWAKE, KEEP_AWAKE_UNTIL, ROW_ID};
    let (_window, context) = testing::context(700.0, 600.0);
    let view =
        crate::frame::page_view::PageView::new(&context, &crate::pages::devices::power::page());
    let row = view.row(ROW_ID).expect("the row");
    assert_eq!(row.report()["text"], "Off");
    // The quick settings tile's timed run: on until a moment (milliseconds since the epoch).
    set(
        &context,
        KEEP_AWAKE_UNTIL,
        Variant::Int64(1_766_620_800_000),
    );
    set(&context, KEEP_AWAKE, Variant::Boolean(true));
    assert_eq!(row.report()["text"], "On", "the row follows the key");
    // Off from the settings: the switch and the end of the timed run go.
    row.control().expect("a toggle").activate();
    assert_eq!(printed(&context, KEEP_AWAKE), "false");
    assert!(!is_set(&context, KEEP_AWAKE_UNTIL));
    // On again: until it is turned off, not until the tile's old time.
    set(
        &context,
        KEEP_AWAKE_UNTIL,
        Variant::Int64(1_766_620_800_000),
    );
    row.control().expect("a toggle").activate();
    assert_eq!(printed(&context, KEEP_AWAKE), "true");
    assert!(
        !is_set(&context, KEEP_AWAKE_UNTIL),
        "no end: on until turned off"
    );
}

/// A dropdown: its menu lists the labels, a pick writes the nick.
fn check_dropdown(page_id: &str, path: &str, labels: &[&str], pick: &str, written: Variant) {
    let (window, context) = testing::context(700.0, 600.0);
    let spec = row(page_id, path);
    open_gate(&context, &spec);
    let control = build_row(&context, &spec);
    mount(&window, &control, Some(600.0));
    tap(&window, control.item());
    assert_eq!(context.overlay.kind(), OverlayKind::Menu, "{path}");
    assert_eq!(entries(&context), labels, "{path}");
    assert!(context.overlay.activate(pick), "{path}: {pick}");
    assert_eq!(get(&context, path), written, "{path}");
    assert_eq!(control.value_text().get(), pick, "{path}");
}

#[test]
fn video_files_and_screens_follow_their_keys() {
    for (page_id, schema) in [(WALLPAPER, "wallpaper-video"), (SCREENSAVER, "screensaver")] {
        let (window, context) = testing::context(700.0, 600.0);
        for (name, text) in [("video", "'/videos/loop.mp4'"), ("outputs", "['DP-1']")] {
            let path = format!("/org/hyperde/shell/{schema}/{name}");
            let spec = row(page_id, &path);
            open_gate(&context, &spec);
            let control = build_row(&context, &spec);
            mount(&window, &control, Some(600.0));
            let before = control.value_text().get();
            let info = context.store.model().key(&key(&path)).expect("the key");
            set(&context, &path, info.parse_text(text).expect("a value"));
            let after = control.value_text().get();
            assert_ne!(before, after, "{path}");
            assert!(
                after.contains("loop.mp4") || after.contains("DP-1"),
                "{path}: {after}"
            );
        }
    }
}

#[test]
fn the_sliders_write_the_ends_of_their_ranges() {
    for (page_id, path, gate_free, end) in [
        (
            IDLE,
            shell_key!("idle/dim-level"),
            true,
            Variant::Double(0.9),
        ),
        (
            IDLE,
            shell_key!("idle/fade-seconds"),
            true,
            Variant::Uint32(60),
        ),
        (
            EFFECTS,
            shell_key!("extra-dim-intensity"),
            false,
            Variant::Double(1.0),
        ),
    ] {
        let (window, context) = testing::context(700.0, 600.0);
        let spec = row(page_id, path);
        assert_eq!(enabled(&context, &spec), gate_free, "{path}");
        open_gate(&context, &spec);
        let control = build_row(&context, &spec);
        mount(&window, &control, Some(600.0));
        tap_right_end(&window, &part(&control, "track"));
        assert_eq!(get(&context, path), end, "{path}");
    }
}

#[test]
fn the_sound_of_recordings_is_a_choice_of_three() {
    let path = shell_key!("screen-record-audio");
    let (window, context) = testing::context(700.0, 600.0);
    let control = row_control(&context, RECORDING, path);
    mount(&window, &control, Some(600.0));
    assert_eq!(control.value_text().get(), "No sound");
    tap(&window, &part(&control, "segment2"));
    assert_eq!(printed(&context, path), "'microphone'");
    assert_eq!(control.value_text().get(), "Microphone");
    set(&context, path, Variant::String("device".to_owned()));
    assert_eq!(control.value_text().get(), "Device audio");
}

#[test]
fn the_disk_mount_text_follows_the_key() {
    let path = shell_key!("disk-usage-mount");
    let (window, context) = testing::context(700.0, 600.0);
    let control = row_control(&context, RECORDING, path);
    mount(&window, &control, Some(600.0));
    assert_eq!(control.value_text().get(), "/");
    set(&context, path, Variant::String("/srv".to_owned()));
    assert_eq!(control.value_text().get(), "/srv");
}

#[test]
fn the_colour_correction_lists_the_designed_labels() {
    check_dropdown(
        EFFECTS,
        shell_key!("color-correction"),
        &[
            "None",
            "Deuteranomaly (red-green)",
            "Protanomaly (red-green)",
            "Tritanomaly (blue-yellow)",
            "Grayscale",
        ],
        "Grayscale",
        Variant::String("grayscale".to_owned()),
    );
}

/// Runs the action of a reset row on a changed key: the key goes back to its default.
fn check_reset(page_id: &str, path: &str, changed: &str) {
    let (_window, context) = testing::context(700.0, 600.0);
    let spec = row(page_id, path);
    let RowKind::Action { run, .. } = spec.kind else {
        panic!("{path} is an action row");
    };
    let info = context.store.model().key(&key(path)).expect("the key");
    let default = printed(&context, path);
    set(&context, path, info.parse_text(changed).expect("a value"));
    assert!(is_set(&context, path));
    run(&context);
    assert!(!is_set(&context, path), "{path} is reset");
    assert_eq!(printed(&context, path), default, "{path}");
}

#[test]
fn the_reset_actions_put_their_keys_back() {
    check_reset(HOME, shell_key!("home-items"), "'{\"version\": 1}'");
    check_reset(
        HOME,
        shell_key!("apps-launched"),
        "{'org.example.App.desktop': 5}",
    );
    check_reset(
        "desktop/quick-settings",
        shell_key!("quick-settings"),
        "'{\"version\": 1, \"tiles\": []}'",
    );
    check_reset(
        "desktop/keyboards",
        shell_key!("keyboard-positions"),
        "{'DP-1': (10.0, 20.0)}",
    );
}

#[test]
fn the_lock_screens_delay_is_a_dropdown_of_times_and_custom() {
    let path = shell_key!("idle/locked-displays-off");
    let (window, context) = testing::context(700.0, 600.0);
    let spec = row(LOCK, path);
    let (control, model) =
        duration::build_typed(&context, &spec, duration::LOCKED_PRESETS).expect("the key");
    let control: Rc<dyn Control> = control;
    mount(&window, &control, Some(600.0));
    // The schema's default is a minute.
    assert_eq!(control.value_text().get(), "1 min");
    assert_eq!(model.shown_entry(), 3);
    tap(&window, &part(&control, "dropdown"));
    assert_eq!(context.overlay.kind(), OverlayKind::Menu);
    assert_eq!(
        entries(&context),
        ["Never", "10 s", "30 s", "1 min", "2 min", "5 min", "Custom"]
    );
    assert!(context.overlay.activate("30 s"));
    assert_eq!(get(&context, path), Variant::Uint32(30));
    assert_eq!(control.value_text().get(), "30 s");
    assert!(context.overlay.activate("Never") || context.overlay.kind() == OverlayKind::None);
    model.pick(0);
    assert_eq!(get(&context, path), Variant::Uint32(0));
    assert_eq!(control.value_text().get(), "Never");
    // Custom opens the field and writes nothing yet; the typed time writes.
    let field = part(&control, "field");
    model.pick(duration::LOCKED_PRESETS.len());
    assert_eq!(get(&context, path), Variant::Uint32(0));
    assert_eq!(model.shown_entry(), duration::LOCKED_PRESETS.len());
    hypertk::settle();
    assert!(field.visible.get());
    model.commit("7 min");
    assert_eq!(get(&context, path), Variant::Uint32(420));
    assert_eq!(model.shown_entry(), duration::LOCKED_PRESETS.len());
    // A typed time that is a preset shows as the preset.
    model.commit("30 s");
    assert_eq!(get(&context, path), Variant::Uint32(30));
    assert_eq!(model.shown_entry(), 2);
    // Nonsense is refused with a hint and writes nothing.
    model.commit("soon");
    assert_eq!(get(&context, path), Variant::Uint32(30));
    assert!(
        context
            .overlay
            .snackbar_text()
            .is_some_and(|text| text.contains("90 s")),
        "the snackbar says what to type"
    );
    // An external change shows.
    set(&context, path, Variant::Uint32(45));
    assert_eq!(model.shown_entry(), duration::LOCKED_PRESETS.len());
    assert_eq!(control.value_text().get(), "45 s");
}

#[test]
fn the_idle_and_screen_saver_times_are_dropdowns_with_their_presets() {
    for (page_id, path, presets) in [
        (IDLE, shell_key!("idle/dim-ac"), duration::DIM_PRESETS),
        (IDLE, shell_key!("idle/dim-battery"), duration::DIM_PRESETS),
        (
            SCREENSAVER,
            shell_key!("idle/screensaver-ac"),
            duration::SCREENSAVER_PRESETS,
        ),
        (
            SCREENSAVER,
            shell_key!("idle/screensaver-battery"),
            duration::SCREENSAVER_PRESETS,
        ),
    ] {
        let (window, context) = testing::context(700.0, 600.0);
        let spec = row(page_id, path);
        open_gate(&context, &spec);
        let (control, model) = duration::build_typed(&context, &spec, presets).expect("the key");
        let control: Rc<dyn Control> = control;
        mount(&window, &control, Some(600.0));
        let default = default_of(&context, path).as_u64().expect("seconds") as u32;
        assert_eq!(
            control.value_text().get(),
            duration::format_duration(default),
            "{path}"
        );
        assert_eq!(
            model.shown_entry(),
            presets
                .iter()
                .position(|seconds| *seconds == default)
                .expect("a preset"),
            "{path}"
        );
        let last = presets.len() - 1;
        model.pick(last);
        assert_eq!(
            get(&context, path),
            Variant::Uint32(presets[last]),
            "{path}"
        );
        assert_eq!(
            control.value_text().get(),
            duration::format_duration(presets[last]),
            "{path}"
        );
    }
}

/// The monitor names the keyboard modes row lists, and a pick through its model.
#[test]
fn the_keyboard_mode_of_each_output_is_docked_or_floating() {
    let path = shell_key!("keyboard-modes");
    let (window, context) = testing::context(700.0, 600.0);
    let spec = row("desktop/keyboards", path);
    let (control, model, names) = keyboards::build_typed(&context, &spec).expect("the key");
    let control: Rc<dyn Control> = control;
    mount(&window, &control, Some(600.0));
    // Headless: no compositor, so no outputs but those the value names.
    assert!(names.get().is_empty());
    assert_eq!(control.value_text().get(), "Docked");
    let value = |text: &str| {
        context
            .store
            .model()
            .key(&key(path))
            .expect("the key")
            .parse_text(text)
            .expect("a value")
    };
    set(
        &context,
        path,
        value("{'HDMI-A-1': 'floating', 'DP-2': 'docked'}"),
    );
    assert_eq!(names.get(), ["DP-2", "HDMI-A-1"]);
    assert_eq!(control.value_text().get(), "Floating on HDMI-A-1");
    model.pick("DP-1", 1);
    assert_eq!(
        printed(&context, path),
        "{'DP-1': 'floating', 'DP-2': 'docked', 'HDMI-A-1': 'floating'}"
    );
    model.pick("DP-2", 0);
    model.pick("HDMI-A-1", 0);
    assert_eq!(printed(&context, path), "{'DP-1': 'floating'}");
    assert_eq!(control.value_text().get(), "Floating on DP-1");
    model.pick("DP-1", 0);
    assert_eq!(printed(&context, path), "{}");
    assert_eq!(control.value_text().get(), "Docked");
}

#[test]
fn a_small_screens_keyboard_mode_is_not_offered() {
    let path = shell_key!("keyboard-modes");
    let (window, context) = testing::context(700.0, 600.0);
    let spec = row("desktop/keyboards", path);
    let monitors = Memo::new(|| {
        vec![
            keyboards::tests::monitor("DP-1", (3840, 2160), (598, 336)),
            keyboards::tests::monitor("DSI-1", (1200, 1920), (94, 151)),
        ]
    });
    let (control, _model, names) =
        keyboards::build_with(&context, &spec, monitors).expect("the key");
    let control: Rc<dyn Control> = control;
    mount(&window, &control, Some(600.0));
    assert_eq!(names.get(), ["DP-1", "DSI-1"]);
    // The large screen's dropdown opens its menu and a pick is written.
    tap(&window, &part(&control, "dropdown0"));
    assert_eq!(context.overlay.kind(), OverlayKind::Menu);
    assert!(context.overlay.activate("Floating"));
    assert_eq!(printed(&context, path), "{'DP-1': 'floating'}");
    // The small screen's does nothing: no menu, nothing written.
    tap(&window, &part(&control, "dropdown1"));
    assert_eq!(context.overlay.kind(), OverlayKind::None);
    assert_eq!(printed(&context, path), "{'DP-1': 'floating'}");
}

/// A desktop entry file of a fixture.
fn write_entry(directory: &std::path::Path, id: &str, text: &str) {
    std::fs::create_dir_all(directory).expect("the applications directory");
    std::fs::write(directory.join(id), text).expect("a desktop entry");
}

/// The dock of a `home-items` text: its apps' ids in order (the format is documented in hyper-shell-logic's
/// `core::home_items`: `items` by id, `dock` the ids in order).
fn dock_apps(context: &PageContext) -> Vec<String> {
    let value = get(context, shell_key!("home-items"));
    let text = value.as_str().expect("home-items is a string");
    let json: serde_json::Value = serde_json::from_str(text).expect("the shell's JSON");
    json["dock"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|id| {
            json["items"][id.as_str().expect("an id")]["app"]
                .as_str()
                .expect("an app item")
                .to_owned()
        })
        .collect()
}

#[test]
fn the_pinned_apps_are_the_docks_and_use_the_ids_the_shell_resolves() {
    let pins = shell_key!("pinned-apps");
    let home = shell_key!("home-items");
    let (window, context) = testing::context(700.0, 600.0);
    let share = context.services.config().data_dirs[0].join("applications");
    write_entry(
        &share,
        "org.example.Alpha.desktop",
        "[Desktop Entry]\nType=Application\nName=Alpha\nExec=alpha\n",
    );
    write_entry(
        &share,
        "Beta.desktop",
        "[Desktop Entry]\nType=Application\nName=beta tool\nExec=beta\n",
    );
    write_entry(
        &share,
        "Gamma.desktop",
        "[Desktop Entry]\nType=Application\nName=Gamma\nExec=gamma\nNoDisplay=true\n",
    );
    let spec = row(HOME, pins);
    let (control, model) = pinned::build_typed(&context, &spec).expect("the keys");
    let control: Rc<dyn Control> = control;
    mount(&window, &control, Some(600.0));
    assert_eq!(control.value_text().get(), "No apps");
    let names = |model: &pinned::PinnedModel| -> Vec<String> {
        model.addable().into_iter().map(|(id, _)| id).collect()
    };
    // The shell's items name an app by its desktop entry's id without `.desktop`: that is what is offered and written.
    assert_eq!(names(&model), ["org.example.Alpha", "Beta"]);
    model.add("Beta");
    assert_eq!(dock_apps(&context), ["Beta"]);
    assert!(!is_set(&context, pins), "the legacy pins are not written");
    assert_eq!(control.value_text().get(), "1 app");
    assert_eq!(names(&model), ["org.example.Alpha"]);
    model.add("org.example.Alpha");
    model.add("org.example.Alpha");
    assert_eq!(dock_apps(&context), ["Beta", "org.example.Alpha"]);
    assert_eq!(control.value_text().get(), "2 apps");
    // The ids of the dock's items are the model's: 1 is Beta, 2 is Alpha.
    model.move_by("2", -1);
    assert_eq!(dock_apps(&context), ["org.example.Alpha", "Beta"]);
    model.remove("1");
    assert_eq!(dock_apps(&context), ["org.example.Alpha"]);
    assert!(names(&model).contains(&"Beta".to_owned()));
    // The written text is a model the shell reads back: a second edit keeps what the first wrote.
    assert!(is_set(&context, home));
    // A change from elsewhere shows: the dock, and a legacy pin the shell has not taken yet (shown by its id when it
    // is not installed, and dropped by its button).
    set(
        &context,
        home,
        Variant::String(
            r#"{"version":1,"next":4,"items":{"1":{"kind":"app","app":"org.example.Alpha"},"2":{"kind":"app","app":"Beta"},"3":{"kind":"folder","name":"Work","items":["1","2"]}},"dock":["3"],"allApps":[],"desktop":{}}"#
                .to_owned(),
        ),
    );
    assert_eq!(control.value_text().get(), "1 app");
    set(&context, pins, Variant::string_array(&["missing"]));
    assert_eq!(control.value_text().get(), "2 apps");
    model.remove_pin("missing");
    assert_eq!(control.value_text().get(), "1 app");
    // The apps a dock folder holds are not the dock's own apps (the shell's "keep in dock" counts the same), so they
    // are still offered.
    assert_eq!(names(&model), ["org.example.Alpha", "Beta"]);
    window.frame(now());
}

#[test]
fn resetting_the_home_screen_lets_the_shell_choose_the_docks_first_apps_again() {
    let (_window, context) = testing::context(700.0, 600.0);
    let home = shell_key!("home-items");
    let applied = shell_key!("dock-defaults-applied");
    // The shell has filled its dock once: it marks that, and keeps an emptied dock empty while the mark is set.
    set(&context, applied, Variant::Boolean(true));
    set(
        &context,
        home,
        Variant::String("{\"version\": 1}".to_owned()),
    );
    let RowKind::Action { run, .. } = row(HOME, home).kind else {
        panic!("the reset is an action row");
    };
    run(&context);
    assert!(!is_set(&context, home), "the layout is back to its default");
    assert!(
        !is_set(&context, applied),
        "the dock's first apps are chosen again (the shell does this while the mark is clear)"
    );
}

/// A valid value that differs from the key's default, made from the key's type and range alone.
fn other_value(info: &KeyInfo) -> Variant {
    let extreme = |min: f64, max: f64| {
        // The far end from the default shows differently in every unit.
        let default = controls::number_of(&info.default).unwrap_or(0.0);
        if (default - max).abs() > f64::EPSILON {
            max
        } else {
            min
        }
    };
    let value = match &info.kind {
        KeyKind::Bool => Variant::Boolean(info.default.as_bool() != Some(true)),
        KeyKind::Integer { min, max, .. } => {
            controls::number_variant(info, extreme(*min as f64, *max as f64))
                .expect("an integer key")
        }
        KeyKind::Double { min, max, ranged } => {
            let target = if *ranged { extreme(*min, *max) } else { 5.0 };
            controls::number_variant(info, target).expect("a double key")
        }
        KeyKind::Enum { nicks } => {
            let current = info.default.as_str().unwrap_or_default();
            Variant::String(
                nicks
                    .iter()
                    .find(|nick| nick.as_str() != current)
                    .expect("an enum has two nicks")
                    .clone(),
            )
        }
        KeyKind::String => Variant::String("other".to_owned()),
        // A list whose count differs from the default's (the control shows the count).
        KeyKind::StringList => match &info.default {
            Variant::Array(_, items) if items.len() == 2 => {
                info.parse_text("['a.desktop']").expect("a list")
            }
            _ => info
                .parse_text("['a.desktop', 'b.desktop']")
                .expect("a list"),
        },
        KeyKind::Color(_) => {
            controls::number_variant(info, f64::from(0xFF33_6699_u32)).expect("a colour")
        }
        KeyKind::Gradient => info
            .parse_text("([4281558681, 4294901760], 45.0)")
            .expect("a gradient"),
        KeyKind::Gaps => info.parse_text("(7, 7, 7, 7)").expect("gaps"),
        KeyKind::Vec2 { .. } => info.parse_text("(1.5, 2.5)").expect("a vector"),
        KeyKind::DictList { fields } => {
            let required: Vec<String> = fields
                .iter()
                .filter(|field| field.default.is_none())
                .map(|field| {
                    let value = match field.value_type.as_str() {
                        "s" => "<'x'>",
                        "as" => "<['x']>",
                        "b" => "<true>",
                        "d" => "<1.0>",
                        _ => "<int64 3>",
                    };
                    format!("'{}': {value}", field.name)
                })
                .collect();
            info.parse_text(&format!("[{{{}}}]", required.join(", ")))
                .expect("a list")
        }
        KeyKind::Other => info
            .parse_text("{'DP-1': 'floating'}")
            .expect("a dictionary of strings"),
        other => panic!("{}: no sample for {other:?}", info.key.path()),
    };
    assert_eq!(info.validate(&value), Ok(()), "{}", info.key.path());
    value
}

/// Every row of a key but the actions' builds its control, and the control follows its key.
fn follow_the_keys(context: &Rc<PageContext>, pages: &[crate::page::PageSpec]) -> usize {
    let model = context.store.model().clone();
    let mut checked = 0;
    for page in pages {
        for spec in page.rows() {
            if !matches!(spec.kind, RowKind::Value | RowKind::Custom(_)) {
                continue;
            }
            // A custom row with no key (the autostart entries) has nothing to follow.
            if matches!(spec.kind, RowKind::Custom(_)) && spec.placed_keys().is_empty() {
                continue;
            }
            // A row with mirrors (the wallpaper image's, in GNOME's background keys) follows its own key.
            let keys = match &spec.binding {
                Binding::Key(own) => vec![own.clone()],
                _ => spec.placed_keys(),
            };
            assert_eq!(keys.len(), 1, "{}", spec.id);
            let info = model.key(&keys[0]).expect("the key is in the model");
            let value = context.store.value(&keys[0]).expect("a value");
            if matches!(spec.binding, Binding::None) && !matches!(spec.kind, RowKind::Custom(_)) {
                continue;
            }
            let control = build_row(context, spec);
            let text = control.value_text();
            let before = text.get_untracked();
            value
                .set(other_value(info))
                .unwrap_or_else(|error| panic!("{}: {error}", spec.id));
            let changed = text.get_untracked();
            assert_ne!(
                before, changed,
                "{}: the control shows the new value",
                spec.id
            );
            value.reset().expect("reset");
            assert_eq!(
                text.get_untracked(),
                before,
                "{}: and the default again",
                spec.id
            );
            checked += 1;
        }
    }
    checked
}

#[test]
fn every_desktop_control_follows_its_key() {
    let (_window, context) = testing::context(900.0, 700.0);
    // The shell's 16 keys less the four the reset actions place, and HyperDE's 30 keys of `hyperde.lua`.
    assert_eq!(follow_the_keys(&context, &super::pages()), 42);
}

#[test]
fn the_controls_other_pages_took_over_follow_their_keys() {
    let (_window, context) = testing::context(900.0, 700.0);
    // The wallpaper's rows (Appearance), the screen effects (Accessibility) and the idle policy's dimming rows (Power
    // and lock) are built with this module's controls.
    let moved = [
        ("appearance", shell_key!("wallpaper-video/enabled")),
        ("appearance", shell_key!("wallpaper")),
        ("appearance", shell_key!("wallpaper-video/video")),
        ("appearance", shell_key!("wallpaper-video/outputs")),
        ("appearance", shell_key!("draw-wallpaper")),
        ("accessibility", shell_key!("invert-colors")),
        ("accessibility", shell_key!("color-correction")),
        ("accessibility", shell_key!("extra-dim")),
        ("accessibility", shell_key!("extra-dim-intensity")),
        ("power", shell_key!("idle/enabled")),
        ("power", shell_key!("idle/honor-inhibitors")),
        ("power", shell_key!("idle/dim-ac")),
        ("power", shell_key!("idle/dim-battery")),
        ("power", shell_key!("idle/dim-level")),
        ("power", shell_key!("idle/fade-seconds")),
        ("power", shell_key!("idle/locked-displays-off")),
    ];
    let rows: Vec<RowSpec> = moved.iter().map(|(page_id, id)| row(page_id, id)).collect();
    let page = crate::page::PageSpec::new("moved", "desktop", "Moved", "tune")
        .section(crate::page::SectionSpec::untitled(rows));
    assert_eq!(follow_the_keys(&context, &[page]), moved.len());
}

/// The window coordinates of an item's top left corner.
fn corner(item: &Item) -> Point {
    item.map_to_item(Point::new(0.0, 0.0), None)
}

/// The lines the four steppers of a gap row are drawn in: how many steppers each line holds, top line first.
fn stepper_lines(control: &Rc<dyn Control>) -> Vec<usize> {
    let mut lines: Vec<(f32, usize)> = Vec::new();
    for index in 0..4 {
        let y = corner(&part(control, &format!("increment{index}"))).y;
        match lines.iter_mut().find(|(line, _)| (line - y).abs() < 1.0) {
            Some((_, count)) => *count += 1,
            None => lines.push((y, 1)),
        }
    }
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    lines.into_iter().map(|(_, count)| count).collect()
}

#[test]
fn the_gap_rows_keep_their_four_steppers_in_balanced_lines() {
    for rest in ["general.gaps_in", "general.gaps_out"] {
        let path = rest.to_owned();
        let (window, context) = testing::context(1600.0, 600.0);
        let spec = row("appearance", &path);
        let control = build_row(&context, &spec);
        mount(&window, &control, Some(1500.0));
        // The four sides are equal and so linked: one field stands for all of them, and the other three are hidden.
        assert!(part(&control, "increment0").effective_visible(), "{path}");
        for side in 1..4 {
            assert!(
                !part(&control, &format!("increment{side}")).effective_visible(),
                "{path}: side {side} while linked"
            );
        }
        let linked_value = get(&context, &path);
        tap(&window, &part(&control, "increment0"));
        assert_ne!(get(&context, &path), linked_value, "{path}: one step");
        let Variant::Tuple(sides) = get(&context, &path) else {
            panic!("{path}: a tuple");
        };
        assert!(sides.iter().all(|side| *side == sides[0]), "{path}");
        set(&context, &path, linked_value);
        // Unlinked, the four fields show. Measure a stepper and the link toggle at a width that fits everything, then
        // pick the widths between.
        tap(&window, &part(&control, "link"));
        hypertk::settle();
        for side in 0..4 {
            assert!(
                part(&control, &format!("increment{side}")).effective_visible(),
                "{path}: side {side} after unlinking"
            );
        }
        let first = corner(&part(&control, "decrement0")).x;
        let cell = corner(&part(&control, "increment0")).x
            + part(&control, "increment0").width.get()
            - first;
        let link = part(&control, "link").width.get();
        let (start, gap) = (link + 8.0, 16.0);
        assert_eq!(
            stepper_lines(&control),
            [4],
            "{path}: one line when all four fit"
        );
        // The widths where the core's own flow gives three steppers in a line and one in the next.
        let three = start + 3.0 * cell + 2.0 * gap + 20.0;
        let wider = start + 4.0 * cell + 3.0 * gap - 20.0;
        for width in [three, wider, start + 2.0 * cell + gap + 20.0] {
            control.item().width.set(width);
            hypertk::settle();
            assert_eq!(stepper_lines(&control), [2, 2], "{path}: {width} px wide");
        }
        control
            .item()
            .width
            .set(start + 4.0 * cell + 3.0 * gap + 20.0);
        hypertk::settle();
        assert_eq!(
            stepper_lines(&control),
            [4],
            "{path}: wide enough for one line"
        );
        // A pane too narrow for two steppers still shows them, one per line.
        control.item().width.set(start + cell);
        hypertk::settle();
        assert_eq!(
            stepper_lines(&control),
            [1, 1, 1, 1],
            "{path}: a narrow pane"
        );
        // The link toggle is still in the first line and writes through to the four numbers.
        control.item().width.set(three);
        hypertk::settle();
        assert!(
            (corner(&part(&control, "link")).y - corner(&part(&control, "increment0")).y).abs()
                < 40.0
        );
        let before = get(&context, &path);
        tap(&window, &part(&control, "increment3"));
        assert_ne!(
            get(&context, &path),
            before,
            "{path}: a step writes the key"
        );
    }
}

// Code K of docs/SETTINGS.md section 13.1: the rows whose control writes through a dialog, a menu, a typed text or a
// button, operated as a user does.

#[test]
fn the_video_rows_choose_and_clear_a_file_through_the_dialog() {
    for (page_id, schema) in [(WALLPAPER, "wallpaper-video"), (SCREENSAVER, "screensaver")] {
        let path = format!("/org/hyperde/shell/{schema}/video");
        let (window, context) = testing::context(700.0, 600.0);
        let spec = row(page_id, &path);
        open_gate(&context, &spec);
        let control = build_row(&context, &spec);
        mount(&window, &control, Some(600.0));
        assert_eq!(control.value_text().get(), "");
        // The dialog's path field takes the file; Choose writes it.
        let file = testing::tmp_dir("settings-video-file").join("loop.mp4");
        std::fs::write(&file, b"not a video, a file").expect("a file");
        tap(&window, &part(&control, "choose"));
        assert_eq!(context.overlay.kind(), OverlayKind::Dialog, "{path}");
        let field = context
            .overlay
            .inputs()
            .into_iter()
            .next()
            .expect("a path field");
        field.text.set(file.display().to_string());
        assert!(context.overlay.activate("Choose"), "{path}");
        assert_eq!(
            get(&context, &path),
            Variant::String(file.display().to_string())
        );
        assert_eq!(control.value_text().get(), file.display().to_string());
        // Cancel keeps it; Clear writes the empty path.
        tap(&window, &part(&control, "choose"));
        assert!(context.overlay.activate("Cancel"), "{path}");
        assert_eq!(
            get(&context, &path),
            Variant::String(file.display().to_string())
        );
        tap(&window, &part(&control, "clear"));
        assert_eq!(
            get(&context, &path),
            Variant::String(String::new()),
            "{path}"
        );
        let _ = std::fs::remove_file(&file);
    }
}

#[test]
fn the_screens_rows_check_the_outputs_the_compositor_reports() {
    let fake = crate::testing::FakeHyperwm::start();
    fake.reply(
        "j/monitors all",
        &crate::pages::devices::testkit::monitors_reply(&[
            ("DP-1", 2560, 1440, 0, 0),
            ("HDMI-A-1", 1920, 1080, 2560, 0),
        ]),
    );
    for (page_id, schema) in [(WALLPAPER, "wallpaper-video"), (SCREENSAVER, "screensaver")] {
        let path = format!("/org/hyperde/shell/{schema}/outputs");
        let (window, context, event_loop) = context_with_hyperwm(&fake);
        assert!(
            testing::dispatch_until(&event_loop, std::time::Duration::from_secs(10), || {
                context.compositor.monitors().get_untracked().len() == 2
            }),
            "the helper learns the outputs"
        );
        let spec = row(page_id, &path);
        open_gate(&context, &spec);
        let control = build_row(&context, &spec);
        mount(&window, &control, Some(600.0));
        assert_eq!(control.value_text().get(), "All screens");
        // The rows are checkboxes one below the other: the control's height is one row each.
        hypertk::settle();
        let item = control.item();
        let height = item.height.get() / 2.0;
        let tap_row = |index: usize| {
            let at = item.map_to_item(
                Point::new(item.width.get() / 4.0, height * (index as f32 + 0.5)),
                None,
            );
            tap_at(&window, at);
        };
        tap_row(0);
        assert_eq!(printed(&context, &path), "['DP-1']", "{path}");
        assert_eq!(control.value_text().get(), "DP-1");
        tap_row(1);
        assert_eq!(printed(&context, &path), "['DP-1', 'HDMI-A-1']", "{path}");
        tap_row(0);
        assert_eq!(printed(&context, &path), "['HDMI-A-1']", "{path}");
        tap_row(1);
        assert_eq!(printed(&context, &path), "[]", "{path}");
        assert_eq!(control.value_text().get(), "All screens");
    }
}

#[test]
fn the_disk_mount_field_writes_on_return_and_not_unchanged() {
    let path = shell_key!("disk-usage-mount");
    let (window, context) = testing::context(700.0, 600.0);
    let control = row_control(&context, RECORDING, path);
    mount(&window, &control, Some(600.0));
    let field = part(&control, "field");
    // Return on the untouched field writes nothing.
    tap(&window, &field);
    press(&window, Keysym::RETURN);
    assert!(!is_set(&context, path));
    // Typed text and Return write it; the control follows.
    select_all(&window);
    type_text(&window, "/srv");
    press(&window, Keysym::RETURN);
    assert_eq!(get(&context, path), Variant::String("/srv".to_owned()));
    assert_eq!(control.value_text().get(), "/srv");
    // Losing the focus writes what was typed.
    type_text(&window, "x");
    let other = Item::new();
    window.content_item().add_child(&other);
    other.force_active_focus();
    window.frame(now());
    assert_eq!(get(&context, path), Variant::String("/srvx".to_owned()));
}

#[test]
fn every_duration_row_picks_a_preset_from_its_menu_and_takes_a_typed_time() {
    for (page_id, path, presets) in [
        (IDLE, shell_key!("idle/dim-ac"), duration::DIM_PRESETS),
        (IDLE, shell_key!("idle/dim-battery"), duration::DIM_PRESETS),
        (
            SCREENSAVER,
            shell_key!("idle/screensaver-ac"),
            duration::SCREENSAVER_PRESETS,
        ),
        (
            SCREENSAVER,
            shell_key!("idle/screensaver-battery"),
            duration::SCREENSAVER_PRESETS,
        ),
        (
            LOCK,
            shell_key!("idle/locked-displays-off"),
            duration::LOCKED_PRESETS,
        ),
    ] {
        let (window, context) = testing::context(700.0, 600.0);
        let spec = row(page_id, path);
        open_gate(&context, &spec);
        let (control, _model) = duration::build_typed(&context, &spec, presets).expect("the key");
        let control: Rc<dyn Control> = control;
        mount(&window, &control, Some(600.0));
        // The menu lists the presets and Custom; a pick writes the seconds.
        tap(&window, &part(&control, "dropdown"));
        assert_eq!(context.overlay.kind(), OverlayKind::Menu, "{path}");
        assert_eq!(entries(&context), duration::labels_of(presets), "{path}");
        let last = presets.len() - 1;
        let label = duration::format_duration(presets[last]);
        assert!(context.overlay.activate(&label), "{path}: {label}");
        assert_eq!(
            get(&context, path),
            Variant::Uint32(presets[last]),
            "{path}"
        );
        // Custom opens the field; a typed time written with Return is stored in seconds.
        tap(&window, &part(&control, "dropdown"));
        assert!(context.overlay.activate("Custom"), "{path}");
        hypertk::settle();
        let field = part(&control, "field");
        tap(&window, &field);
        select_all(&window);
        type_text(&window, "7 min");
        press(&window, Keysym::RETURN);
        assert_eq!(get(&context, path), Variant::Uint32(420), "{path}");
    }
}

#[test]
fn the_reset_buttons_ask_first_and_cancel_keeps_the_value() {
    use crate::frame::page_view::RowView;
    for (page_id, path, changed, confirm_label) in [
        (
            HOME,
            shell_key!("home-items"),
            "'{\"version\": 1}'",
            Some("Reset home screen"),
        ),
        (
            HOME,
            shell_key!("apps-launched"),
            "{'org.example.App.desktop': 5}",
            Some("Clear app suggestions"),
        ),
        (
            "desktop/quick-settings",
            shell_key!("quick-settings"),
            "'{\"version\": 1, \"tiles\": []}'",
            Some("Reset tiles"),
        ),
        (
            "desktop/keyboards",
            shell_key!("keyboard-positions"),
            "{'DP-1': (10.0, 20.0)}",
            None,
        ),
    ] {
        let (window, context) = testing::context(700.0, 600.0);
        let spec = row(page_id, path);
        let view = RowView::new(&context, &spec).expect("the row builds");
        window.content_item().add_child(view.item());
        view.item().width.set(600.0);
        window.frame(now());
        let info = context.store.model().key(&key(path)).expect("the key");
        set(&context, path, info.parse_text(changed).expect("a value"));
        let button = view.control().expect("the button").item().clone();
        match confirm_label {
            Some(label) => {
                // The button opens the confirmation; nothing is reset until the answer.
                tap(&window, &button);
                assert_eq!(context.overlay.kind(), OverlayKind::Dialog, "{path}");
                assert!(is_set(&context, path), "{path}: asks first");
                assert!(context.overlay.activate("Cancel"), "{path}");
                assert!(is_set(&context, path), "{path}: Cancel keeps it");
                tap(&window, &button);
                assert!(context.overlay.activate(label), "{path}: {label}");
                assert!(!is_set(&context, path), "{path}: the answer resets it");
            }
            None => {
                tap(&window, &button);
                assert_eq!(context.overlay.kind(), OverlayKind::None, "{path}");
                assert!(!is_set(&context, path), "{path}: no confirmation, reset");
            }
        }
    }
}

/// A drag with the primary button from `from` to `to`, in ten steps.
fn drag(window: &hypertk::testing::HeadlessWindow, from: Point, to: Point) {
    use hypertk::input::{DeviceClass, MotionAction};
    window.motion(MotionAction::Down, DeviceClass::Mouse, from, now());
    for step in 1..=10 {
        let t = step as f32 / 10.0;
        let at = Point::new(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
        window.motion(MotionAction::Move, DeviceClass::Mouse, at, now());
    }
    window.motion(MotionAction::Up, DeviceClass::Mouse, to, now());
    window.frame(now());
}

/// The middle of an item in window coordinates.
fn middle(item: &Item) -> Point {
    hypertk::settle();
    item.map_to_item(
        Point::new(item.width.get() / 2.0, item.height.get() / 2.0),
        None,
    )
}

#[test]
fn the_pinned_rows_handles_and_buttons_move_unpin_and_remove_folders() {
    let pins = shell_key!("pinned-apps");
    let home = shell_key!("home-items");
    let (window, context) = testing::context(700.0, 900.0);
    let share = context.services.config().data_dirs[0].join("applications");
    for (id, name) in [
        ("a.desktop", "A app"),
        ("b.desktop", "B app"),
        ("c.desktop", "C app"),
    ] {
        write_entry(
            &share,
            id,
            &format!("[Desktop Entry]\nType=Application\nName={name}\nExec=x\n"),
        );
    }
    let dock = |apps: &[&str]| {
        let items: Vec<String> = apps
            .iter()
            .enumerate()
            .map(|(at, app)| format!(r#""{}":{{"kind":"app","app":"{app}"}}"#, at + 1))
            .collect();
        let ids: Vec<String> = (1..=apps.len()).map(|id| format!("\"{id}\"")).collect();
        Variant::String(format!(
            r#"{{"version":1,"next":{},"items":{{{}}},"dock":[{}]}}"#,
            apps.len() + 1,
            items.join(","),
            ids.join(",")
        ))
    };
    set(&context, home, dock(&["a", "b", "c"]));
    let spec = row(HOME, pins);
    let control: Rc<dyn Control> = pinned::build_typed(&context, &spec).expect("the keys").0;
    mount(&window, &control, Some(600.0));
    let names: Vec<&str> = control.parts().iter().map(|(name, _)| *name).collect();
    assert_eq!(
        names,
        [
            "handle0", "remove0", "handle1", "remove1", "handle2", "remove2", "add"
        ]
    );
    // A drag of the first handle one row down moves the app one place.
    let (first, second) = (
        middle(&part(&control, "handle0")),
        middle(&part(&control, "handle1")),
    );
    drag(&window, first, Point::new(first.x, second.y));
    assert_eq!(dock_apps(&context), ["b", "a", "c"]);
    // A drag that stays within the row moves nothing; one past the end stops at the end.
    let (a, b) = (
        middle(&part(&control, "handle0")),
        middle(&part(&control, "handle1")),
    );
    drag(&window, a, Point::new(a.x, a.y + (b.y - a.y) / 4.0));
    assert_eq!(dock_apps(&context), ["b", "a", "c"]);
    let last = middle(&part(&control, "handle2"));
    drag(&window, a, Point::new(a.x, last.y + 300.0));
    assert_eq!(dock_apps(&context), ["a", "c", "b"]);
    // Ctrl+Up on the focused handle moves the app one place up; Ctrl+Down down; the other keys do nothing.
    part(&control, "handle2").force_active_focus();
    window.press_key(Keysym::UP, 1 << 2, None, now());
    assert_eq!(dock_apps(&context), ["a", "b", "c"]);
    window.press_key(Keysym::UP, 0, None, now());
    assert_eq!(
        dock_apps(&context),
        ["a", "b", "c"],
        "Up alone does not move it"
    );
    part(&control, "handle0").force_active_focus();
    window.press_key(Keysym::DOWN, 1 << 2, None, now());
    assert_eq!(dock_apps(&context), ["b", "a", "c"]);
    // The button of a row takes its app out.
    tap(&window, &part(&control, "remove0"));
    assert_eq!(dock_apps(&context), ["a", "c"]);
    assert_eq!(control.value_text().get(), "2 apps");
    // A legacy pin the shell has not taken yet has its own button.
    set(&context, pins, Variant::string_array(&["missing"]));
    assert!(control.parts().iter().any(|(name, _)| *name == "pending0"));
    tap(&window, &part(&control, "pending0"));
    assert!(pins_of_context(&context).is_empty());
    // A folder is taken out with its apps, after the answer.
    set(
        &context,
        home,
        Variant::String(
            r#"{"version":1,"next":4,"items":{"1":{"kind":"app","app":"a"},"2":{"kind":"app","app":"b"},"3":{"kind":"folder","name":"Work","items":["1","2"]}},"dock":["3"]}"#
                .to_owned(),
        ),
    );
    tap(&window, &part(&control, "remove0"));
    assert_eq!(context.overlay.kind(), OverlayKind::Dialog);
    assert_eq!(entries(&context), ["Cancel", "Remove"]);
    assert!(context.overlay.activate("Cancel"));
    assert_eq!(
        control.value_text().get(),
        "1 app",
        "Cancel keeps the folder"
    );
    tap(&window, &part(&control, "remove0"));
    assert!(context.overlay.activate("Remove"));
    assert_eq!(control.value_text().get(), "No apps");
    let text = get(&context, home);
    let json: serde_json::Value = serde_json::from_str(text.as_str().expect("text")).expect("JSON");
    assert!(json["dock"].as_array().is_some_and(Vec::is_empty), "{json}");
    assert!(
        json["items"].get("3").is_none(),
        "the folder is gone: {json}"
    );
}

/// The legacy pins in the store.
fn pins_of_context(context: &PageContext) -> Vec<String> {
    pinned::pins_of(&get(context, shell_key!("pinned-apps")))
}

#[test]
fn a_dock_of_any_length_has_a_handle_and_a_button_for_each_row() {
    let home = shell_key!("home-items");
    let (window, context) = testing::context(700.0, 900.0);
    let apps: Vec<String> = (1..=12).map(|n| format!("app{n}")).collect();
    let refs: Vec<&str> = apps.iter().map(String::as_str).collect();
    let items: Vec<String> = refs
        .iter()
        .enumerate()
        .map(|(at, app)| format!(r#""{}":{{"kind":"app","app":"{app}"}}"#, at + 1))
        .collect();
    let ids: Vec<String> = (1..=refs.len()).map(|id| format!("\"{id}\"")).collect();
    set(
        &context,
        home,
        Variant::String(format!(
            r#"{{"version":1,"next":13,"items":{{{}}},"dock":[{}]}}"#,
            items.join(","),
            ids.join(",")
        )),
    );
    let spec = row(HOME, shell_key!("pinned-apps"));
    let control: Rc<dyn Control> = pinned::build_typed(&context, &spec).expect("the keys").0;
    mount(&window, &control, Some(600.0));
    let names: Vec<&str> = control.parts().iter().map(|(name, _)| *name).collect();
    assert!(
        names.contains(&"handle11") && names.contains(&"remove11"),
        "{names:?}"
    );
    assert_eq!(names.len(), 12 * 2 + 1);
}

#[test]
fn the_keyboard_row_names_a_dropdown_for_every_output() {
    let path = shell_key!("keyboard-modes");
    let (window, context) = testing::context(700.0, 900.0);
    let outputs: Vec<String> = (1..=10).map(|n| format!("'DP-{n}': 'docked'")).collect();
    set(
        &context,
        path,
        context
            .store
            .model()
            .key(&key(path))
            .expect("the key")
            .parse_text(&format!("{{{}}}", outputs.join(", ")))
            .expect("a value"),
    );
    let spec = row("desktop/keyboards", path);
    let control: Rc<dyn Control> = keyboards::build_typed(&context, &spec).expect("the key").0;
    mount(&window, &control, Some(600.0));
    let names: Vec<&str> = control.parts().iter().map(|(name, _)| *name).collect();
    assert_eq!(names.len(), 10, "{names:?}");
    assert!(names.contains(&"dropdown9"), "{names:?}");
}

#[test]
fn a_drag_of_the_handle_inside_the_scrolling_pane_moves_the_row_and_does_not_scroll_the_page() {
    use crate::frame::page_view::PageView;
    let pins = shell_key!("pinned-apps");
    let home = shell_key!("home-items");
    let (window, context) = testing::context(700.0, 560.0);
    let share = context.services.config().data_dirs[0].join("applications");
    for (id, name) in [
        ("a.desktop", "A app"),
        ("b.desktop", "B app"),
        ("c.desktop", "C app"),
    ] {
        write_entry(
            &share,
            id,
            &format!("[Desktop Entry]\nType=Application\nName={name}\nExec=x\n"),
        );
    }
    set(
        &context,
        home,
        Variant::String(
            r#"{"version":1,"next":4,"items":{"1":{"kind":"app","app":"a"},"2":{"kind":"app","app":"b"},"3":{"kind":"app","app":"c"}},"dock":["1","2","3"]}"#
                .to_owned(),
        ),
    );
    // The page as the window shows it: a vertical flickable much taller than its viewport, with the row in it.
    let view = PageView::new(&context, &page(HOME));
    window.content_item().add_child(view.item());
    view.item().width.set(700.0);
    view.item().height.set(560.0);
    window.frame(now());
    assert!(view.reveal(pins, false), "the dock's row is on the page");
    window.frame(now());
    let row = view.row(pins).expect("the row");
    let control = row.control().expect("a control").clone();
    let flickable = view.flickable();
    assert!(
        flickable.content_height.get() > flickable.height.get(),
        "the page scrolls"
    );
    let (first, second) = (
        middle(&part(&control, "handle0")),
        middle(&part(&control, "handle1")),
    );
    assert!(
        first.y > 0.0 && second.y < 560.0,
        "both handles are in the viewport: {first:?} {second:?}"
    );
    let scrolled = flickable.content_y.get();
    {
        use hypertk::input::{DeviceClass, MotionAction};
        let to = Point::new(first.x, second.y);
        window.motion(MotionAction::Down, DeviceClass::Mouse, first, now());
        for step in 1..=10 {
            let t = step as f32 / 10.0;
            let at = Point::new(first.x, first.y + (to.y - first.y) * t);
            window.motion(MotionAction::Move, DeviceClass::Mouse, at, now());
        }
        assert_eq!(
            flickable.content_y.get(),
            scrolled,
            "the page does not follow the drag of the handle"
        );
        window.motion(MotionAction::Up, DeviceClass::Mouse, to, now());
        window.frame(now());
    }
    assert_eq!(
        dock_apps(&context),
        ["b", "a", "c"],
        "the drag moved the app, the pane did not take it"
    );
    // A drag that starts beside the handle still scrolls the page, as before.
    let before = flickable.content_y.get();
    let aside = Point::new(first.x + 300.0, 300.0);
    drag(&window, aside, Point::new(aside.x, 100.0));
    assert_ne!(flickable.content_y.get(), before, "the page scrolls");
}
