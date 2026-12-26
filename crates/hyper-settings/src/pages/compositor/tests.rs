// hyper-shell, no QML counterpart: the compositor pages' tests (docs/SETTINGS.md section 12.2): every key of
// org.hyperde.hyperwm is placed exactly once, every page builds, each control follows the key and writes it, and a few
// interactions the contract names.
//
// Owner: settings-pages-compositor.

use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use hypertk::core::geom::Point;
use hypertk::dconf::Variant;
use hypertk::input::{DeviceClass, MotionAction};
use hypertk::testing::HeadlessWindow;

use super::{ADVANCED_ONLY, ID_PREFIX, pages};
use crate::controls::{self, ControlKind, DictListControl};
use crate::page::{Condition, ControlSpec, PageContext, PageSpec, RowSpec};
use crate::page_view::{PageView, RowView};
use crate::schema::{COMPOSITOR_SCHEMA, KeyInfo, KeyKind, KeyRef, SchemaModel};
use crate::testing;

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

/// The keys of org.hyperde.hyperwm in the model.
fn compositor_keys(model: &SchemaModel) -> Vec<&KeyInfo> {
    model
        .keys()
        .filter(|key| {
            model
                .schema_of(&key.key)
                .is_some_and(|schema| schema.root == COMPOSITOR_SCHEMA)
        })
        .collect()
}

/// Every row of a page, in page order.
fn rows_of(page: &PageSpec) -> Vec<&RowSpec> {
    page.sections
        .iter()
        .flat_map(|section| section.rows.iter())
        .collect()
}

/// The keys a condition reads.
fn condition_keys(condition: &Condition, into: &mut Vec<KeyRef>) {
    match condition {
        Condition::True(key)
        | Condition::False(key)
        | Condition::Equals(key, _)
        | Condition::NotEquals(key, _) => into.push(key.clone()),
        Condition::All(list) | Condition::Any(list) => {
            for condition in list {
                condition_keys(condition, into);
            }
        }
    }
}

/// A page mounted in a headless window, as the settings window shows it.
struct Mounted {
    window: HeadlessWindow,
    context: Rc<PageContext>,
    view: Rc<PageView>,
    time: Duration,
}

impl Mounted {
    fn new(id: &str) -> Mounted {
        let (window, context) = testing::context(1000.0, 700.0);
        let spec = pages()
            .into_iter()
            .find(|page| page.id == id)
            .unwrap_or_else(|| panic!("{id} is a compositor page"));
        let view = PageView::new(&context, &spec);
        window.content_item().add_child(view.item());
        view.item().anchors().fill(Some(&window.content_item()));
        let mut mounted = Mounted {
            window,
            context,
            view,
            time: ms(16),
        };
        mounted.frame();
        mounted
    }

    /// Runs a frame (layout, bindings) 20 ms later.
    fn frame(&mut self) {
        self.time += ms(20);
        self.window.frame(self.time);
    }

    fn row(&self, id: &str) -> Rc<RowView> {
        self.view
            .rows()
            .into_iter()
            .find(|row| row.geometry().id == id)
            .unwrap_or_else(|| panic!("row {id}"))
    }

    /// Scrolls the row to the top and returns its geometry.
    fn reveal(&mut self, id: &str) -> crate::page_view::RowGeometry {
        assert!(self.view.reveal(id), "the page has {id}");
        self.frame();
        self.frame();
        self.row(id).geometry()
    }

    /// A mouse tap at a window point.
    fn tap(&mut self, at: Point) {
        self.time += ms(30);
        self.window
            .motion(MotionAction::Down, DeviceClass::Mouse, at, self.time);
        self.time += ms(30);
        self.window
            .motion(MotionAction::Up, DeviceClass::Mouse, at, self.time);
        self.frame();
    }

    /// Types text (one key per character) into the focused item.
    fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            self.time += ms(20);
            self.window.press_key(
                hypertk::input::Keysym(c as u32),
                0,
                Some(&c.to_string()),
                self.time,
            );
        }
        self.frame();
    }

    /// Presses a key.
    fn key(&mut self, keysym: hypertk::input::Keysym) {
        self.time += ms(20);
        self.window.press_key(keysym, 0, None, self.time);
        self.frame();
    }

    fn value(&self, path: &'static str) -> Variant {
        self.context
            .store
            .value(&KeyRef::new(path))
            .unwrap_or_else(|| panic!("{path} is in the model"))
            .get()
    }

    fn set(&self, path: &'static str, value: Variant) {
        self.context
            .store
            .value(&KeyRef::new(path))
            .unwrap_or_else(|| panic!("{path} is in the model"))
            .set(value)
            .unwrap_or_else(|error| panic!("{path}: {error}"));
    }
}

#[test]
fn every_key_is_placed_by_exactly_one_row() {
    let model = testing::model();
    let mut placed: BTreeMap<String, usize> = BTreeMap::new();
    for page in pages() {
        for row in rows_of(&page) {
            for key in row.keys() {
                assert!(
                    model.key(&key).is_some(),
                    "{} names {}, which is not in the model",
                    row.id,
                    key.path()
                );
                *placed.entry(key.path().to_owned()).or_default() += 1;
            }
        }
    }
    let advanced_only: HashSet<&str> = ADVANCED_ONLY.iter().copied().collect();
    let keys = compositor_keys(&model);
    let missing: Vec<&str> = keys
        .iter()
        .map(|key| key.key.path())
        .filter(|path| !placed.contains_key(*path) && !advanced_only.contains(path))
        .collect();
    assert!(missing.is_empty(), "keys no page places: {missing:?}");
    let twice: Vec<&String> = placed
        .iter()
        .filter(|(_, n)| **n > 1)
        .map(|(k, _)| k)
        .collect();
    assert!(twice.is_empty(), "keys placed more than once: {twice:?}");
    // The counts of docs/SETTINGS.md section 4.7: misc 43, general 18, binds 16, input 31, total 419.
    let count = |schema: &str| {
        keys.iter()
            .filter(|key| key.schema_id == format!("org.hyperde.hyperwm.{schema}"))
            .filter(|key| placed.contains_key(key.key.path()))
            .count()
    };
    assert_eq!(count("misc"), 43);
    assert_eq!(count("general"), 18);
    assert_eq!(count("binds"), 16);
    assert_eq!(count("input"), 31);
    assert_eq!(placed.len(), 419);
    assert_eq!(keys.len(), 419);
}

#[test]
fn the_per_page_counts_of_the_contract_hold() {
    // Section 4.7: the misc keys per page, and the input keys of the keyboard and mouse pages.
    let by_page = |schema: &str| -> BTreeMap<&'static str, usize> {
        let mut counts = BTreeMap::new();
        for page in pages() {
            let n = rows_of(&page)
                .iter()
                .flat_map(|row| row.keys())
                .filter(|key| key.dir() == format!("/org/hyperde/hyperwm/{schema}/"))
                .count();
            if n > 0 {
                counts.insert(page.id, n);
            }
        }
        counts
    };
    let misc = by_page("misc");
    let expected = [
        ("compositor/displays", 4),
        ("compositor/keyboard", 1),
        ("compositor/mouse", 2),
        ("compositor/animations", 2),
        ("compositor/workspaces", 3),
        ("compositor/windows", 13),
        ("compositor/rendering", 2),
        ("compositor/system", 16),
    ];
    assert_eq!(misc, BTreeMap::from(expected));
    let input = by_page("input");
    assert_eq!(input.get("compositor/keyboard"), Some(&10));
    assert_eq!(input.get("compositor/mouse"), Some(&21));
    assert_eq!(by_page("general").get("compositor/gaps"), Some(&13));
    assert_eq!(by_page("binds").get("compositor/workspaces"), Some(&4));
    assert_eq!(by_page("binds").get("compositor/bindings"), Some(&12));
}

#[test]
fn page_ids_rows_and_conditions_are_well_formed() {
    let model = testing::model();
    let mut page_ids = HashSet::new();
    let mut row_ids = HashSet::new();
    for page in pages() {
        assert!(page.id.starts_with(ID_PREFIX), "{}", page.id);
        assert!(page_ids.insert(page.id), "{} twice", page.id);
        for row in rows_of(&page) {
            assert!(row_ids.insert(row.id.clone()), "row {} twice", row.id);
            let mut keys = Vec::new();
            for condition in row.visible_when.iter().chain(row.enabled_when.iter()) {
                condition_keys(condition, &mut keys);
            }
            for key in keys {
                assert!(
                    model.key(&key).is_some(),
                    "{}: a condition names {}, which is not in the model",
                    row.id,
                    key.path()
                );
            }
            // Labels given for an enum row cover every nick.
            if let Some(key) = &row.key
                && !row.labels.is_empty()
                && let Some(KeyInfo {
                    kind: KeyKind::Enum { nicks },
                    ..
                }) = model.key(key)
            {
                for nick in nicks {
                    assert!(
                        row.labels.iter().any(|(label_nick, _)| label_nick == nick),
                        "{}: no label for {nick}",
                        row.id
                    );
                }
            }
            assert!(!row.title.is_empty(), "{}", row.id);
        }
    }
    assert_eq!(page_ids.len(), 18);
}

#[test]
fn every_page_builds_every_row() {
    for spec in pages() {
        let mounted = Mounted::new(spec.id);
        let rows = mounted.view.rows();
        assert_eq!(
            rows.len(),
            rows_of(&spec).len(),
            "{}: every row of the page is built",
            spec.id
        );
        let ids: Vec<String> = rows.iter().map(|row| row.geometry().id).collect();
        let expected: Vec<&str> = rows_of(&spec).iter().map(|row| row.id.as_str()).collect();
        assert_eq!(ids, expected, "{}", spec.id);
    }
}

/// A GVariant text of one entry of a list, with its required fields set.
fn sample_entry(fields: &[crate::schema::FieldInfo]) -> String {
    let required: Vec<String> = fields
        .iter()
        .filter(|field| field.default.is_none())
        .map(|field| {
            let value = match field.value_type.as_str() {
                "s" => "<'x'>".to_owned(),
                "b" => "<true>".to_owned(),
                "d" => "<1.0>".to_owned(),
                _ => "<int64 3>".to_owned(),
            };
            format!("'{}': {value}", field.name)
        })
        .collect();
    format!("[{{{}}}]", required.join(", "))
}

/// A valid value that differs from the key's default, made from the key's type and range alone.
fn other_value(info: &KeyInfo) -> Variant {
    let extreme = |min: f64, max: f64| {
        // The far end from the default shows differently in every unit.
        let default = crate::controls::number_of(&info.default).unwrap_or(0.0);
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
        KeyKind::StringList => info.parse_text("['a', 'b']").expect("a string list"),
        KeyKind::Color(_) => {
            controls::number_variant(info, f64::from(0xFF33_6699_u32)).expect("a colour")
        }
        KeyKind::Gradient => info
            .parse_text("([4281558681, 4294901760], 45.0)")
            .expect("a gradient"),
        KeyKind::Gaps => info.parse_text("(7, 7, 7, 7)").expect("gaps"),
        KeyKind::Vec2 { .. } => info.parse_text("(1.5, 2.5)").expect("a vector"),
        KeyKind::DictList { fields } => info.parse_text(&sample_entry(fields)).expect("a list"),
        other => panic!("{}: no sample for {other:?}", info.key.path()),
    };
    assert_eq!(info.validate(&value), Ok(()), "{}", info.key.path());
    value
}

#[test]
fn every_control_follows_its_key() {
    let model = testing::model();
    let mut checked = 0;
    for spec in pages() {
        let mounted = Mounted::new(spec.id);
        for row in mounted.view.rows() {
            let geometry = row.geometry();
            let key = geometry
                .key
                .clone()
                .expect("every compositor row has a key");
            let info = model.key(&key).expect("the key is in the model");
            let value = mounted.context.store.value(&key).expect("a value");
            let text = row.control().value_text();
            let before = text.get_untracked();
            value
                .set(other_value(info))
                .unwrap_or_else(|error| panic!("{}: {error}", key.path()));
            let changed = text.get_untracked();
            assert_ne!(
                before, changed,
                "{}: the control shows the new value",
                geometry.id
            );
            value.reset().expect("reset");
            assert_eq!(
                text.get_untracked(),
                before,
                "{}: and the default again",
                geometry.id
            );
            checked += 1;
        }
    }
    assert_eq!(checked, 419);
}

#[test]
fn blur_off_disables_its_rows() {
    const BLUR: &str = key!("decoration/blur/enabled");
    let mut mounted = Mounted::new("compositor/decoration");
    let rows = [
        key!("decoration/blur/variant"),
        key!("decoration/blur/size"),
        key!("decoration/blur/passes"),
        key!("decoration/blur/popups"),
        key!("decoration/blur/xray"),
    ];
    for id in rows {
        assert!(
            mounted.row(id).geometry().enabled,
            "{id} is enabled while blur is on"
        );
    }
    let geometry = mounted.reveal(BLUR);
    assert_eq!(mounted.value(BLUR).as_bool(), Some(true));
    mounted.tap(geometry.control.center());
    assert_eq!(
        mounted.value(BLUR).as_bool(),
        Some(false),
        "a tap on the switch turns blur off"
    );
    for id in rows {
        assert!(
            !mounted.row(id).geometry().enabled,
            "{id} is disabled while blur is off"
        );
    }
    assert!(
        mounted.row(BLUR).geometry().enabled,
        "the switch itself stays usable"
    );
    // An external change turns it back on and the rows follow.
    mounted.set(BLUR, Variant::Boolean(true));
    mounted.frame();
    for id in rows {
        assert!(mounted.row(id).geometry().enabled, "{id} is enabled again");
    }
}

#[test]
fn the_variant_choice_shows_its_section() {
    const VARIANT: &str = key!("decoration/blur/variant");
    let mut mounted = Mounted::new("compositor/decoration");
    let shown = |m: &Mounted, id: &str| m.row(id).shown().get_untracked();
    let glass = key!("decoration/blur/glass/refraction");
    let acrylic = key!("decoration/blur/acrylic/tint");
    let ripple = key!("decoration/blur/ripple/radius");
    // Dual Kawase (the default) reads none of the variant options.
    assert_eq!(mounted.value(VARIANT).as_str(), Some("kawase"));
    for id in [glass, acrylic, ripple] {
        assert!(!shown(&mounted, id), "{id} is hidden for kawase");
    }
    let geometry = mounted.reveal(VARIANT);
    mounted.tap(geometry.control.center());
    assert!(
        mounted.context.overlay.activate("Acrylic"),
        "the menu offers Acrylic"
    );
    mounted.frame();
    assert_eq!(mounted.value(VARIANT).as_str(), Some("acrylic"));
    assert!(shown(&mounted, acrylic));
    assert!(!shown(&mounted, glass));
    assert!(!shown(&mounted, ripple));
    // Frost, prism, drops, heat shimmer and aurora read the glass options.
    for nick in ["frost", "prism", "drops", "heat_shimmer", "aurora"] {
        mounted.set(VARIANT, Variant::String(nick.to_owned()));
        mounted.frame();
        assert!(shown(&mounted, glass), "glass options for {nick}");
        assert!(!shown(&mounted, acrylic), "no acrylic options for {nick}");
    }
    mounted.set(VARIANT, Variant::String("ripple".to_owned()));
    mounted.frame();
    assert!(shown(&mounted, ripple));
    assert!(!shown(&mounted, glass));
}

#[test]
fn a_slider_click_at_its_end_writes_the_maximum() {
    const BORDER: &str = key!("general/border-size");
    let mut mounted = Mounted::new("compositor/gaps");
    assert_eq!(mounted.value(BORDER), Variant::Int64(1));
    let geometry = mounted.reveal(BORDER);
    let (_, track) = geometry
        .parts
        .iter()
        .find(|(name, _)| name == "track")
        .expect("a slider reports its track");
    mounted.tap(Point::new(track.right() - 1.0, track.center().y));
    // The range of border-size is 0..20 (the schema's range).
    assert_eq!(mounted.value(BORDER), Variant::Int64(20));
    assert_eq!(mounted.row(BORDER).geometry().text, "20 px");
}

#[test]
fn a_choice_menu_writes_the_nick() {
    const CURSORS: &str = key!("cursor/no-hardware-cursors");
    let mut mounted = Mounted::new("compositor/cursor");
    assert_eq!(mounted.value(CURSORS).as_str(), Some("Auto"));
    let geometry = mounted.reveal(CURSORS);
    mounted.tap(geometry.control.center());
    let labels: Vec<String> = mounted
        .context
        .overlay
        .entries()
        .into_iter()
        .map(|(label, _)| label)
        .collect();
    // The schema's enum order: Disabled, Enabled, Auto.
    assert_eq!(labels, ["Disabled", "Enabled", "Auto"]);
    assert!(mounted.context.overlay.activate(&labels[1]));
    mounted.frame();
    assert_eq!(mounted.value(CURSORS).as_str(), Some("Enabled"));
}

#[test]
fn a_disabled_row_takes_no_input() {
    const WOBBLE: &str = key!("decoration/wobble/enabled");
    const MESH: &str = key!("decoration/wobble/mesh");
    let mut mounted = Mounted::new("compositor/decoration");
    assert_eq!(mounted.value(WOBBLE).as_bool(), Some(false));
    let geometry = mounted.reveal(MESH);
    assert!(!geometry.enabled);
    let (_, track) = geometry
        .parts
        .iter()
        .find(|(name, _)| name == "track")
        .expect("a track");
    mounted.tap(Point::new(track.right() - 1.0, track.center().y));
    assert_eq!(
        mounted.value(MESH),
        Variant::Int64(12),
        "the schema's default stays"
    );
    // Switching wobble on enables it, and the same tap writes the range's maximum 32.
    mounted.set(WOBBLE, Variant::Boolean(true));
    mounted.frame();
    let geometry = mounted.row(MESH).geometry();
    assert!(geometry.enabled);
    let (_, track) = geometry
        .parts
        .iter()
        .find(|(name, _)| name == "track")
        .expect("a track");
    mounted.tap(Point::new(track.right() - 1.0, track.center().y));
    assert_eq!(mounted.value(MESH), Variant::Int64(32));
}

#[test]
fn the_snap_options_follow_the_snap_switch() {
    let mounted = Mounted::new("compositor/gaps");
    let gap = key!("general/snap/window-gap");
    assert!(
        !mounted.row(gap).geometry().enabled,
        "snapping is off by default"
    );
    mounted.set(key!("general/snap/enabled"), Variant::Boolean(true));
    assert!(mounted.row(gap).geometry().enabled);
    // The grab area depends on resizing by the border.
    let grab = key!("general/extend-border-grab-area");
    assert!(!mounted.row(grab).geometry().enabled);
    mounted.set(key!("general/resize-on-border"), Variant::Boolean(true));
    assert!(mounted.row(grab).geometry().enabled);
}

#[test]
fn a_monitor_rule_is_written_with_its_output() {
    const MONITORS: &str = key!("lists/monitors");
    let (window, context) = testing::context(900.0, 700.0);
    let key = context
        .store
        .value(&KeyRef::new(MONITORS))
        .expect("the list");
    let spec = pages()
        .into_iter()
        .find(|page| page.id == "compositor/displays")
        .and_then(|page| page.row(MONITORS).cloned())
        .expect("the monitors row");
    let ControlKind::DictList {
        fields,
        summary_field,
    } = controls::resolve(&spec, key.info())
    else {
        panic!("the monitors are a dictionary list");
    };
    assert_eq!(summary_field.as_deref(), Some("output"));
    let control = DictListControl::new(
        &controls::ControlContext {
            value: key.clone(),
            label: spec.title.to_owned(),
            enabled: hypertk::Memo::new(|| true),
            page: context.clone(),
        },
        fields,
        summary_field,
    );
    window
        .content_item()
        .add_child(controls::Control::item(&*control));
    controls::Control::item(&*control).width.set(600.0);
    let mut time = ms(16);
    window.frame(time);
    window.frame(time + ms(16));
    time += ms(32);
    let (_, add) = controls::Control::parts(&*control)
        .into_iter()
        .find(|(name, _)| *name == "add")
        .expect("an add button");
    let at = add.window_bounds().center();
    window.motion(MotionAction::Down, DeviceClass::Mouse, at, time + ms(10));
    window.motion(MotionAction::Up, DeviceClass::Mouse, at, time + ms(20));
    window.frame(time + ms(40));
    let output = control
        .field(0, "output")
        .expect("the new entry's output field");
    let input = output.input.expect("a text field");
    // Nothing is written until the required field is set.
    assert_eq!(key.get().print(false), "[]");
    input.text.set("DP-1".to_owned());
    input.editing_finished.emit(());
    window.frame(time + ms(60));
    assert_eq!(key.get().print(false), "[{'output': <'DP-1'>}]");
}

/// What a control of each kind writes for one interaction, by hand from docs/SETTINGS.md section 9.
#[test]
fn switches_sliders_spin_boxes_and_menus_write_their_keys() {
    let model = testing::model();
    let (mut switches, mut sliders, mut spin_boxes, mut menus) = (0, 0, 0, 0);
    for spec in pages() {
        let mut mounted = Mounted::new(spec.id);
        for row_spec in rows_of(&spec) {
            if matches!(row_spec.control, ControlSpec::Custom(_)) {
                continue;
            }
            let key = row_spec.key.clone().expect("a key");
            let info = model.key(&key).expect("in the model");
            let kind = controls::resolve(row_spec, info);
            // Rows of a blur variant that is not chosen are hidden (the variant test covers them).
            if !mounted.row(&row_spec.id).shown().get_untracked() {
                continue;
            }
            let geometry = mounted.reveal(&row_spec.id);
            if !geometry.enabled {
                continue;
            }
            let value = mounted.context.store.value(&key).expect("a value");
            let before = value.get();
            let part = |name: &str| {
                geometry
                    .parts
                    .iter()
                    .find(|(part, _)| part == name)
                    .map(|(_, rect)| *rect)
                    .unwrap_or_else(|| panic!("{}: no part {name}", row_spec.id))
            };
            match kind {
                ControlKind::Switch => {
                    mounted.tap(geometry.control.center());
                    assert_eq!(
                        value.get(),
                        Variant::Boolean(before.as_bool() != Some(true)),
                        "{}",
                        row_spec.id
                    );
                    switches += 1;
                }
                ControlKind::Slider(params) => {
                    // The track's end writes the maximum; at the maximum already, its start writes the minimum.
                    let current = controls::number_of(&before).expect("a number");
                    let (x, expected) = if current < params.max {
                        (part("track").right() - 1.0, params.max)
                    } else {
                        (part("track").x + 1.0, params.min)
                    };
                    mounted.tap(Point::new(x, part("track").center().y));
                    let written = controls::number_of(&value.get()).expect("a number");
                    assert!(
                        (written - expected).abs() < 1e-9,
                        "{}: {written} is not {expected}",
                        row_spec.id
                    );
                    sliders += 1;
                }
                ControlKind::SpinBox(params) => {
                    let current = controls::number_of(&before).expect("a number");
                    let round = |v: f64| {
                        let factor = 10f64.powi(i32::from(params.decimals));
                        (v * factor).round() / factor
                    };
                    let (name, expected) = if current + params.step <= params.max {
                        ("increment", round(current + params.step))
                    } else {
                        ("decrement", round(current - params.step).max(params.min))
                    };
                    mounted.tap(part(name).center());
                    let written = controls::number_of(&value.get()).expect("a number");
                    assert!(
                        (written - expected).abs() < 1e-6 * expected.abs().max(1.0),
                        "{}: {written} is not {expected}",
                        row_spec.id
                    );
                    spin_boxes += 1;
                }
                ControlKind::Choice { options, .. } => {
                    mounted.tap(geometry.control.center());
                    let labels: Vec<String> = mounted
                        .context
                        .overlay
                        .entries()
                        .into_iter()
                        .map(|(label, _)| label)
                        .collect();
                    let expected_labels: Vec<&str> =
                        options.iter().map(|option| option.label.as_str()).collect();
                    assert_eq!(labels, expected_labels, "{}", row_spec.id);
                    let other = options
                        .iter()
                        .find(|option| option.value != before)
                        .expect("two options");
                    assert!(
                        mounted.context.overlay.activate(&other.label),
                        "{}",
                        row_spec.id
                    );
                    mounted.frame();
                    assert_eq!(value.get(), other.value, "{}", row_spec.id);
                    menus += 1;
                }
                _ => {}
            }
        }
    }
    // Rows exist of every kind: the check is not empty.
    // Rows that are hidden (blur variants not chosen) or disabled (rows behind an off switch) are left out.
    assert!(switches >= 140, "{switches} switches");
    assert!(sliders >= 30, "{sliders} sliders");
    assert!(spin_boxes >= 20, "{spin_boxes} spin boxes");
    assert!(menus >= 45, "{menus} menus");
}

#[test]
fn a_text_option_with_a_marker_default_shows_empty_and_resets_when_cleared() {
    const MODEL: &str = key!("input/kb-model");
    let mut mounted = Mounted::new("compositor/keyboard");
    // The schema's default is upstream's empty marker; the row shows the placeholder, not the marker.
    assert_eq!(mounted.value(MODEL).as_str(), Some("[[EMPTY]]"));
    assert_eq!(mounted.row(MODEL).geometry().text, "Default");
    let geometry = mounted.reveal(MODEL);
    let (_, field) = geometry
        .parts
        .iter()
        .find(|(name, _)| name == "field")
        .expect("a field")
        .clone();
    mounted.tap(field.center());
    // Return without an edit writes nothing.
    mounted.key(hypertk::input::Keysym::RETURN);
    assert_eq!(mounted.value(MODEL).as_str(), Some("[[EMPTY]]"));
    let key = mounted
        .context
        .store
        .value(&KeyRef::new(MODEL))
        .expect("the key");
    assert!(!key.is_set().get());
    // Typed text and Return write it.
    mounted.type_text("pc105");
    mounted.key(hypertk::input::Keysym::RETURN);
    assert_eq!(mounted.value(MODEL).as_str(), Some("pc105"));
    assert_eq!(mounted.row(MODEL).geometry().text, "pc105");
    // Clearing the field and Return put the option back to its default.
    for _ in 0..5 {
        mounted.key(hypertk::input::Keysym::BACKSPACE);
    }
    mounted.key(hypertk::input::Keysym::RETURN);
    assert_eq!(mounted.value(MODEL).as_str(), Some("[[EMPTY]]"));
    assert!(!key.is_set().get());
    assert_eq!(mounted.row(MODEL).geometry().text, "Default");
    // An external change shows in the field.
    mounted.set(MODEL, Variant::String("pc104".to_owned()));
    mounted.frame();
    assert_eq!(mounted.row(MODEL).geometry().text, "pc104");
}

#[test]
fn the_touch_screen_marker_shows_as_auto() {
    let mounted = Mounted::new("compositor/touch");
    let output = key!("input/touchdevice/output");
    assert_eq!(mounted.value(output).as_str(), Some("[[Auto]]"));
    assert_eq!(mounted.row(output).geometry().text, "Auto");
}

#[test]
fn integer_choices_show_their_labels() {
    let mounted = Mounted::new("compositor/touchpad");
    let drag_lock = key!("input/touchpad/drag-lock");
    assert_eq!(mounted.row(drag_lock).geometry().text, "Off");
    mounted.set(drag_lock, Variant::Int64(2));
    assert_eq!(
        mounted.row(drag_lock).geometry().text,
        "On, ends with a tap"
    );
}

#[test]
fn the_group_bar_text_colours_can_go_back_to_unset() {
    // Review regression: these keys' default -1 means "use another text colour" (Hyprland 0.57.2's
    // CHyprGroupBarDecoration.cpp), but their descriptions do not mention -1, so the automatic colour control had no
    // "Unset" and a picked colour could not be undone on the page.
    const INACTIVE: &str = key!("group/groupbar/text-color-inactive");
    let mut mounted = Mounted::new("compositor/windows");
    mounted.set(key!("group/groupbar/enabled"), Variant::Boolean(true));
    mounted.set(key!("group/groupbar/render-titles"), Variant::Boolean(true));
    mounted.frame();
    for path in [
        INACTIVE,
        key!("group/groupbar/text-color-locked-active"),
        key!("group/groupbar/text-color-locked-inactive"),
    ] {
        assert_eq!(mounted.value(path), Variant::Int64(-1), "{path}");
        assert_eq!(mounted.row(path).control().value_text().get(), "Unset");
    }
    let control = mounted.row(INACTIVE).control();
    control.activate();
    mounted.frame();
    assert!(mounted.context.overlay.activate("OK"));
    mounted.frame();
    assert_eq!(mounted.value(INACTIVE), Variant::Int64(0xFFFF_FFFF));
    control.activate();
    mounted.frame();
    assert!(
        mounted.context.overlay.activate("Unset"),
        "the dialog offers Unset"
    );
    mounted.frame();
    assert_eq!(mounted.value(INACTIVE), Variant::Int64(-1));
}
