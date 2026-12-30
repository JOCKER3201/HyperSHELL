// hyper-shell, no QML counterpart: the page "On-screen keyboards" (docs/SETTINGS.md section 5.2): per output of the
// compositor, whether the desktop's on-screen keyboard is docked or floating, kept in the shell's `keyboard-modes`
// dictionary (`a{ss}`; an output without an entry is docked). The rows are DMS-style grouped list rows on the controls
// kit.
//
// Owner: settings-desktop.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use hyper_shell_logic::core::density;
use hyper_shell_logic::keyboard::keyboard_size::{self, KeyboardStyle};
use hypertk::dconf::Variant;
use hypertk::gvariant::{FromVariant, ToVariant};
use hypertk::{Item, Memo};
use hypertk_svc_hyperwm::Monitor;

use super::CATEGORY;
use super::common::{enabled_of, inert, key_of, part_name, reset_key, reset_row};
use crate::controls::{Control, Kit, ListRowSpec, Placement};
use crate::data::{KeyRef, KeyValue};
use crate::page::{PageContext, PageSpec, RowSpec, SectionSpec};

/// The page's id.
pub(super) const ID: &str = "desktop/keyboards";

/// The key of the keyboard mode of each output.
pub(super) const MODES: &str = shell_key!("keyboard-modes");
/// The key of the floating keyboard's positions.
pub(super) const POSITIONS: &str = shell_key!("keyboard-positions");

/// The key of the per-output display properties: its `diagonal` overrides the size an output reports.
pub(super) const DISPLAYS: &str = shell_key!("displays");

/// What a row says about an output whose screen is too small for the choice.
pub(super) const SMALL_SCREEN: &str =
    "Screens under 10 inches choose where their keyboard goes by themselves";

/// The value written for a floating keyboard (a docked one has no entry).
pub(super) const FLOATING: &str = "floating";
/// The dropdown's entries, in order: docked is the first.
pub(super) const LABELS: [&str; 2] = ["Docked", "Floating"];

/// The page.
pub(super) fn page() -> PageSpec {
    PageSpec::new(ID, CATEGORY, "On-screen keyboards", "keyboard")
        .hint("Docked or floating, per display")
        .keywords(&["virtual keyboard", "touch", "typing", "tablet"])
        .section(
            SectionSpec::new(
                "Per screen",
                vec![
                    RowSpec::custom(MODES, "Keyboard mode", &[MODES], build)
                        .summary("A docked keyboard takes part of the bottom edge of the screen and windows resize above it; a floating one lies over the windows.")
                        .keywords(&["docked", "floating", "dock"]),
                    reset_row(
                        POSITIONS,
                        "Floating keyboard positions",
                        "Reset floating positions",
                        |context| reset_key(context, POSITIONS),
                        None,
                    )
                    .summary("Where the floating keyboard stands on each display."),
                ],
            )
            .footer("Only screens of 10 inches and more can show a floating keyboard."),
        )
}

/// The mode of each output in a `keyboard-modes` value (an `a{ss}`; anything else is no output).
pub(super) fn modes_of(value: &Variant) -> BTreeMap<String, String> {
    BTreeMap::from_variant(value).unwrap_or_default()
}

/// The dropdown entry an output's mode shows: 1 (Floating) for `floating`, else 0 (Docked).
pub(super) fn entry_of(modes: &BTreeMap<String, String>, output: &str) -> usize {
    usize::from(modes.get(output).is_some_and(|mode| mode == FLOATING))
}

/// The modes with `output` at `entry`: floating is written, docked removes the entry.
pub(super) fn with_entry(
    mut modes: BTreeMap<String, String>,
    output: &str,
    entry: usize,
) -> BTreeMap<String, String> {
    if entry == 1 {
        modes.insert(output.to_owned(), FLOATING.to_owned());
    } else {
        modes.remove(output);
    }
    modes
}

/// What the dropdowns do: the key and the page's overlay.
pub(super) struct ModesModel {
    value: KeyValue,
    context: Rc<PageContext>,
}

impl ModesModel {
    /// Sets an output's mode (the dropdown's entry: 0 docked, 1 floating).
    pub(super) fn pick(&self, output: &str, entry: usize) {
        let modes = with_entry(modes_of(&self.value.get()), output, entry);
        if let Err(error) = self.value.set(modes.to_variant()) {
            self.context
                .overlay
                .snackbar(&format!("Could not set the keyboard mode: {error}"));
        }
    }
}

/// The control of the row: a group of rows, one per output, each with a dropdown.
pub(super) struct ModesControl {
    root: Item,
    text: Memo<String>,
    /// The dropdowns of the rows built now, in the rows' order.
    dropdowns: Rc<RefCell<Vec<Item>>>,
}

impl Control for ModesControl {
    fn item(&self) -> &Item {
        &self.root
    }

    fn placement(&self) -> Placement {
        Placement::Below
    }

    fn value_text(&self) -> Memo<String> {
        self.text.clone()
    }

    fn parts(&self) -> Vec<(&'static str, Item)> {
        self.dropdowns
            .borrow()
            .iter()
            .enumerate()
            .map(|(index, dropdown)| (part_name("dropdown", index), dropdown.clone()))
            .collect()
    }
}

/// The builder of the row (`RowSpec::custom`).
pub(super) fn build(context: &Rc<PageContext>, row: &RowSpec) -> Rc<dyn Control> {
    build_typed(context, row).map_or_else(inert, |(control, _, _)| control as Rc<dyn Control>)
}

/// What [`build_typed`] makes: the control, the model its dropdowns call and the names of the outputs it lists.
pub(super) type BuiltModes = (Rc<ModesControl>, Rc<ModesModel>, Memo<Vec<String>>);

/// The control of the row with the model its dropdowns call and the names of the outputs it lists; `None` when its
/// key is not in the model.
pub(super) fn build_typed(context: &Rc<PageContext>, row: &RowSpec) -> Option<BuiltModes> {
    build_with(context, row, context.compositor.monitors())
}

/// The inches of an output's screen as the shell measures them (`core::density`: the override in `displays` when it
/// has one, else the size the monitor reports when that is plausible; a screen of unknown size counts as a desktop
/// screen).
pub(super) fn diagonal_of(monitor: &Monitor, override_inches: f64) -> f64 {
    density::measure(&density::Input {
        mode_width: Some(f64::from(monitor.width)),
        mode_height: Some(f64::from(monitor.height)),
        mm_width: Some(f64::from(monitor.physical_width)),
        mm_height: Some(f64::from(monitor.physical_height)),
        logical_width: f64::from(monitor.width) / monitor.scale.max(0.01),
        logical_height: f64::from(monitor.height) / monitor.scale.max(0.01),
        scale: Some(monitor.scale),
        diagonal: Some(override_inches),
        user_scale: None,
    })
    .diagonal
}

/// Whether the shell lets the choice decide on a screen of this size (the desktop keyboard: from 10 inches).
pub(super) fn can_float(diagonal: f64) -> bool {
    keyboard_size::style(diagonal) == KeyboardStyle::Desktop
}

/// What the row knows of an output.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub(super) struct OutputInfo {
    /// What the compositor calls it.
    pub description: String,
    /// Whether its screen is too small for the choice (its keyboard goes where the shell puts it).
    pub small: bool,
}

/// The outputs the row lists: the compositor's (with their sizes) and those the modes already mention.
pub(super) fn outputs_of(
    monitors: &[Monitor],
    overrides: &BTreeMap<String, BTreeMap<String, Variant>>,
    modes: &BTreeMap<String, String>,
) -> BTreeMap<String, OutputInfo> {
    let mut outputs: BTreeMap<String, OutputInfo> = monitors
        .iter()
        .map(|monitor| {
            let inches = overrides
                .get(&monitor.name)
                .and_then(|properties| properties.get("diagonal"))
                .and_then(Variant::as_f64)
                .unwrap_or(0.0);
            (
                monitor.name.clone(),
                OutputInfo {
                    description: monitor.description.clone(),
                    small: !can_float(diagonal_of(monitor, inches)),
                },
            )
        })
        .collect();
    for output in modes.keys() {
        outputs.entry(output.clone()).or_default();
    }
    outputs
}

/// [`build_typed`] over the compositor's outputs given.
pub(super) fn build_with(
    context: &Rc<PageContext>,
    row: &RowSpec,
    monitors: Memo<Vec<Monitor>>,
) -> Option<BuiltModes> {
    let value = key_of(context, row)?;
    let displays = context
        .store
        .value(&KeyRef::new(DISPLAYS))
        .map(|value| value.value());
    let kit = Rc::new(Kit::new(context));
    let enabled = enabled_of(context, row, &value);
    let model = Rc::new(ModesModel {
        value: value.clone(),
        context: context.clone(),
    });
    let modes: Memo<BTreeMap<String, String>> = {
        let value = value.value();
        Memo::new(move || modes_of(&value.get()))
    };
    // The outputs the compositor reports (with what it calls them and how large they are) and those the value already
    // mentions.
    let outputs: Memo<BTreeMap<String, OutputInfo>> = {
        let modes = modes.clone();
        Memo::new(move || {
            let overrides = displays
                .as_ref()
                .map(|value| BTreeMap::from_variant(&value.get()).unwrap_or_default())
                .unwrap_or_default();
            outputs_of(&monitors.get(), &overrides, &modes.get())
        })
    };
    let names = {
        let outputs = outputs.clone();
        Memo::new(move || outputs.get().into_keys().collect::<Vec<_>>())
    };
    let dropdowns: Rc<RefCell<Vec<Item>>> = Rc::default();
    let rows = {
        let (kit, model, modes, enabled, outputs, dropdowns) = (
            kit.clone(),
            model.clone(),
            modes.clone(),
            enabled.clone(),
            outputs.clone(),
            dropdowns.clone(),
        );
        Memo::new(move || {
            let outputs = outputs.get();
            hypertk::untracked(|| {
                dropdowns.borrow_mut().clear();
                if outputs.is_empty() {
                    return vec![kit.list_row(ListRowSpec {
                        icon: Some(Memo::new(|| "monitor".to_owned())),
                        title: Memo::new(|| "No displays found".to_owned()),
                        hint: Memo::new(String::new),
                        trailing: Vec::new(),
                        on_click: None,
                        selected: Memo::new(|| false),
                        enabled: enabled.clone(),
                    })];
                }
                outputs
                    .into_iter()
                    .map(|(output, info)| {
                        let (row, dropdown) =
                            output_row(&kit, &model, &modes, &enabled, output, info);
                        dropdowns.borrow_mut().push(dropdown);
                        row
                    })
                    .collect()
            })
        })
    };
    let group = kit.group(rows);
    group.accessible().name.set(row.title.to_owned());
    let text = Memo::new(move || {
        let modes = modes.get();
        let floating: Vec<&str> = modes
            .iter()
            .filter(|(_, mode)| mode.as_str() == FLOATING)
            .map(|(output, _)| output.as_str())
            .collect();
        if floating.is_empty() {
            "Docked".to_owned()
        } else {
            format!("Floating on {}", floating.join(", "))
        }
    });
    Some((
        Rc::new(ModesControl {
            root: group,
            text,
            dropdowns,
        }),
        model,
        names,
    ))
}

/// One output's row: its name and what the compositor calls it, and the dropdown of its mode.
fn output_row(
    kit: &Kit,
    model: &Rc<ModesModel>,
    modes: &Memo<BTreeMap<String, String>>,
    enabled: &Memo<bool>,
    output: String,
    info: OutputInfo,
) -> (Item, Item) {
    let current = {
        let (modes, output) = (modes.clone(), output.clone());
        Memo::new(move || Some(entry_of(&modes.get(), &output)))
    };
    let choosable = {
        let (enabled, small) = (enabled.clone(), info.small);
        Memo::new(move || enabled.get() && !small)
    };
    let dropdown = {
        let (model, output) = (model.clone(), output.clone());
        kit.dropdown(
            Memo::new(|| LABELS.iter().map(|label| (*label).to_owned()).collect()),
            current,
            choosable,
            Rc::new(move |entry| model.pick(&output, entry)),
        )
    };
    dropdown
        .accessible()
        .name
        .set(format!("Keyboard of {output}"));
    let row = kit.list_row(ListRowSpec {
        icon: Some(Memo::new(|| "monitor".to_owned())),
        title: Memo::new(move || output.clone()),
        hint: Memo::new(move || {
            if info.small {
                SMALL_SCREEN.to_owned()
            } else {
                info.description.clone()
            }
        }),
        trailing: vec![dropdown.clone()],
        on_click: None,
        selected: Memo::new(|| false),
        enabled: enabled.clone(),
    });
    (row, dropdown)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    #[test]
    fn floating_is_written_and_docked_removes_the_entry() {
        let start: BTreeMap<String, String> =
            BTreeMap::from([("DP-1".to_owned(), FLOATING.to_owned())]);
        let both = with_entry(start, "DP-2", 1);
        assert_eq!(both.len(), 2);
        assert_eq!(both["DP-2"], "floating");
        assert_eq!(
            with_entry(both, "DP-1", 0),
            BTreeMap::from([("DP-2".to_owned(), "floating".to_owned())])
        );
    }

    #[test]
    fn unknown_modes_and_outputs_read_as_docked() {
        let modes = BTreeMap::from([
            ("HDMI-A-1".to_owned(), "floating".to_owned()),
            ("DP-2".to_owned(), "docked".to_owned()),
            ("DP-1".to_owned(), "something-else".to_owned()),
        ]);
        assert_eq!(entry_of(&modes, "HDMI-A-1"), 1);
        assert_eq!(entry_of(&modes, "DP-2"), 0);
        assert_eq!(entry_of(&modes, "DP-1"), 0);
        assert_eq!(entry_of(&modes, "NOT-THERE"), 0);
        assert!(modes_of(&Variant::Boolean(true)).is_empty());
    }

    /// An output as HyperWM's `j/monitors` reports it: its mode in pixels and its size in millimetres.
    pub(in crate::pages::desktop) fn monitor(
        name: &str,
        mode: (i32, i32),
        mm: (i32, i32),
    ) -> Monitor {
        let (width, height) = mode;
        let (mm_width, mm_height) = mm;
        serde_json::from_str(&format!(
            r#"{{
    "id": 0, "name": "{name}", "description": "Acme Panel ({name})", "make": "Acme", "model": "Panel",
    "serial": "", "width": {width}, "height": {height}, "physicalWidth": {mm_width}, "physicalHeight": {mm_height},
    "refreshRate": 60.0, "x": 0, "y": 0,
    "activeWorkspace": {{"address": "1", "id": 1, "type": "normal", "name": "1"}},
    "specialWorkspace": {{"address": "", "type": "", "name": ""}},
    "reserved": [0, 0, 0, 0], "scale": 1.0, "transform": 0, "focused": false, "dpmsStatus": true, "vrr": false,
    "solitary": "0", "solitaryBlockedBy": null, "activelyTearing": false, "tearingBlockedBy": null,
    "directScanoutTo": "0", "directScanoutBlockedBy": null, "disabled": false, "currentFormat": "XRGB8888",
    "mirrorOf": "none", "availableModes": ["{width}x{height}@60.00Hz"],
    "colorManagementPreset": "srgb", "sdrBrightness": 1, "sdrSaturation": 1, "sdrMinLuminance": 0.2,
    "sdrMaxLuminance": 80, "hardwareCursorsInUse": true,
    "hardwareDetails": {{"backend": "drm", "hdr": true, "chroma": true, "bt2020": true, "vrrCapable": true}}
}}"#
        ))
        .expect("a monitor reply parses")
    }

    #[test]
    fn the_diagonal_is_the_physical_size_unless_overridden() {
        // Square roots of the sizes in millimetres, over 25.4 mm per inch: 94 x 151 mm is 7.0 inches, 598 x 336 mm 27.
        let phone = monitor("DSI-1", (1200, 1920), (94, 151));
        let desk = monitor("DP-1", (3840, 2160), (598, 336));
        assert!((diagonal_of(&phone, 0.0) - 7.0).abs() < 0.05);
        assert!((diagonal_of(&desk, 0.0) - 27.0).abs() < 0.1);
        // An override wins; a size the monitor does not report counts as the assumed desktop size.
        assert!((diagonal_of(&desk, 6.1) - 6.1).abs() < 1e-9);
        let unknown = monitor("HDMI-A-1", (1920, 1080), (0, 0));
        assert!(can_float(diagonal_of(&unknown, 0.0)));
    }

    #[test]
    fn only_screens_of_ten_inches_and_more_can_float() {
        assert!(!can_float(7.0));
        assert!(!can_float(9.99));
        assert!(can_float(10.0));
        assert!(can_float(27.0));
    }

    #[test]
    fn small_screens_are_marked_and_the_override_counts() {
        let monitors = [
            monitor("DSI-1", (1200, 1920), (94, 151)),
            monitor("DP-1", (3840, 2160), (598, 336)),
        ];
        let modes = BTreeMap::from([("GONE-1".to_owned(), FLOATING.to_owned())]);
        let outputs = outputs_of(&monitors, &BTreeMap::new(), &modes);
        assert!(outputs["DSI-1"].small);
        assert!(!outputs["DP-1"].small);
        // An output only the value names has no size: it is offered.
        assert!(!outputs["GONE-1"].small);
        assert_eq!(outputs["DP-1"].description, "Acme Panel (DP-1)");
        // A diagonal in `displays` makes the large panel a small screen, and the small one a large screen.
        let overrides = BTreeMap::from([
            (
                "DP-1".to_owned(),
                BTreeMap::from([("diagonal".to_owned(), Variant::Double(6.1))]),
            ),
            (
                "DSI-1".to_owned(),
                BTreeMap::from([("diagonal".to_owned(), Variant::Double(13.3))]),
            ),
        ]);
        let outputs = outputs_of(&monitors, &overrides, &modes);
        assert!(outputs["DP-1"].small);
        assert!(!outputs["DSI-1"].small);
    }
}
