// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/DisplayConfig/MonitorCanvas.qml, MonitorRect.qml (the arrangement view with dragging
//   and snapping), OutputCard.qml (one card per output) and HyprlandOutputSettings.qml (10 bit, HDR, SDR values)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: every HDR field of HyperWM's monitor rule is a row of the card (DMS has 10 bit, HDR and the two SDR values):
// the colour preset, SDR brightness and saturation, SDR white and black, the peak, frame-average and minimum
// luminance (each with "From EDID", HyperWM's -1), the transfer function of the SDR presets and the two EDID
// overrides; luminances and the brightness factor are logarithmic sliders with a number field. The sliders write when
// a drag ends: each write of the list makes HyperWM reload, and the list takes no second change before that.
//
// PORT: DMS keeps pending changes and applies them with a button; here each control stores its output's rule at once
// in HyperWM's `lists/monitors` through the compositor helper, and HyperWM applies it at the reload the write causes.
// The changes that can leave no usable screen (mode, position, scale, orientation, turning an output on or off) are
// previewed instead: the candidate rule goes to HyperWM's run-time layer with `keyword monitor` (never saved; HyperWM's
// docs/KEYWORD.md) and "Keep these display settings?" counts 15 seconds (GNOME's behaviour; docs/SETTINGS.md section
// 5.5). "Keep" stores the rule in dconf (which drops the run-time value, KEYWORD.md section 3); "Revert", the end of
// the countdown, a dialog closed otherwise and the window's closing send `keyword reset monitor <output>`, so the
// stored rule applies again and dconf is never written. Without a compositor connection there is nothing to preview:
// the rule is stored as the other changes are.
//
// Owner: settings-devices.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use hypertk::core::geom::Color;
use hypertk::{DragHandler, HAlign, Item, Memo, Prop, Rectangle, Text, Timer, VAlign};
use hypertk_svc_hyperwm::Monitor;

use super::confirm;
use super::identify::{self, Identify};
use super::model::{self, Placed};
use super::rules::{self, Change};
use crate::compositor::{MonitorRule, is_hdr_preset, monitor_field_default};
use crate::controls::{
    ButtonStyle, Control, Kit, ListRowSpec, NumberParams, Placement, SpecialValue, TextRole,
    number_of,
};
use crate::frame::overlay::{DialogButton, OverlayKind};
use crate::page::{PageContext, RowSpec};
use crate::pages::devices::ui;
use crate::style;
use crate::theme::roles;

/// The arrangement view's height (dp), DMS's `MonitorCanvas`.
pub const CANVAS_HEIGHT: f32 = 280.0;

/// The variable refresh labels: the rule's -1 (the global default) to 3.
pub const VRR_LABELS: [(i64, &str); 5] = [
    (rules::VRR_DEFAULT, "Default"),
    (0, "Off"),
    (1, "On"),
    (2, "Fullscreen only"),
    (3, "Fullscreen games"),
];

/// A previewed change waiting for "Keep".
struct Pending {
    /// The output.
    output: String,
    /// The rule previewed, stored on "Keep".
    candidate: MonitorRule,
}

/// What the outputs control shares.
pub(in crate::pages::devices) struct State {
    context: Rc<PageContext>,
    kit: Kit,
    pub(in crate::pages::devices) monitors: Memo<Vec<Monitor>>,
    rules: Memo<Vec<MonitorRule>>,
    pending: RefCell<Option<Pending>>,
    timer: RefCell<Option<Timer>>,
    /// Counted up to have the arrangement view place its rectangles again (a drop that changed nothing).
    relayout: Prop<u32>,
    /// The controls of the first cards, for the layout report (`scale0`, `hdr1`, …).
    parts: RefCell<Vec<(&'static str, Item)>>,
    /// The rectangles of the arrangement view, for the layout report (`monitor0`, …).
    rects: RefCell<Vec<(&'static str, Item)>>,
    /// The timers that ask the compositor for its outputs again after a rule was sent.
    refreshes: RefCell<Vec<Timer>>,
    /// The overlays that name each display (DMS's identify overlay).
    identify: Rc<Identify>,
    /// Whether the Identify button is held.
    held: Prop<bool>,
    /// Whether an output is being dragged in the arrangement view.
    dragging: Prop<bool>,
    /// The Identify button, for the layout report.
    identify_button: RefCell<Option<Item>>,
    /// Per output, the SDR colour preset its rule had when HDR was turned on here, which turning HDR off restores.
    /// HyperWM's monitor rule has no field to keep it in (it refuses unknown fields), so it lasts while the
    /// settings application runs; after a restart HDR off goes to `srgb`.
    sdr_presets: RefCell<HashMap<String, String>>,
}

/// The names of the arrangement view's rectangles in the layout report.
const RECT_NAMES: [&str; REPORTED_OUTPUTS] = ["monitor0", "monitor1", "monitor2", "monitor3"];

/// How many outputs' controls the layout report names.
const REPORTED_OUTPUTS: usize = 4;

/// The names of the controls of a card in the layout report, by output index: `use0`, `resolution0`, …
const PART_NAMES: [[&str; REPORTED_OUTPUTS]; 20] = [
    ["use0", "use1", "use2", "use3"],
    ["resolution0", "resolution1", "resolution2", "resolution3"],
    ["rate0", "rate1", "rate2", "rate3"],
    ["scale0", "scale1", "scale2", "scale3"],
    [
        "orientation0",
        "orientation1",
        "orientation2",
        "orientation3",
    ],
    ["mirror0", "mirror1", "mirror2", "mirror3"],
    ["vrr0", "vrr1", "vrr2", "vrr3"],
    ["tenbit0", "tenbit1", "tenbit2", "tenbit3"],
    ["hdr0", "hdr1", "hdr2", "hdr3"],
    ["preset0", "preset1", "preset2", "preset3"],
    [
        "sdrbrightness0",
        "sdrbrightness1",
        "sdrbrightness2",
        "sdrbrightness3",
    ],
    [
        "sdrsaturation0",
        "sdrsaturation1",
        "sdrsaturation2",
        "sdrsaturation3",
    ],
    ["sdrwhite0", "sdrwhite1", "sdrwhite2", "sdrwhite3"],
    ["sdrblack0", "sdrblack1", "sdrblack2", "sdrblack3"],
    ["peak0", "peak1", "peak2", "peak3"],
    ["average0", "average1", "average2", "average3"],
    ["minimum0", "minimum1", "minimum2", "minimum3"],
    ["sdreotf0", "sdreotf1", "sdreotf2", "sdreotf3"],
    ["hdrsupport0", "hdrsupport1", "hdrsupport2", "hdrsupport3"],
    ["widecolor0", "widecolor1", "widecolor2", "widecolor3"],
];

/// The part name of a card's last row (the cards are complete once it is there).
pub const LAST_PART: &str = "widecolor";

/// A row and its control (the part the layout report names).
struct RowItems {
    row: Item,
    control: Item,
}

/// Why the variable refresh rate dropdown is switched off: the display (or the compositor's backend) does not offer it.
pub const NO_VRR: &str = "This display does not support variable refresh rate.";

/// The display's name: make and model, else the connector's name.
pub fn display_name(monitor: &Monitor) -> String {
    let text = format!("{} {}", monitor.make, monitor.model)
        .trim()
        .to_owned();
    if text.is_empty() {
        monitor.name.clone()
    } else {
        text
    }
}

/// The index of `value` among `values` within `tolerance`.
fn index_near(values: &[f64], value: f64, tolerance: f64) -> Option<usize> {
    values
        .iter()
        .position(|candidate| (candidate - value).abs() <= tolerance)
}

/// Whether the output uses a ten bit format (`XRGB2101010`, `XBGR2101010`, …).
pub fn is_ten_bit(monitor: &Monitor) -> bool {
    monitor.current_format.contains("2101010")
}

/// Whether the output is in an HDR colour preset now (`hdr` or `hdredid`).
pub fn hdr_on(monitor: &Monitor) -> bool {
    is_hdr_preset(&monitor.color_management_preset)
}

/// Whether the output's HDR switch can work, by HyperWM's own test (its `Monitor::supports_hdr`): wide colour support
/// (the EDID's BT.2020 colorimetry, `hardwareDetails.bt2020`) and HDR support (the EDID's HDR block,
/// `hardwareDetails.hdr`), each as the stored rule's override says (`supports_wide_color`, `supports_hdr`: 1 forces it
/// on, -1 off, anything else follows the EDID). An output in an HDR preset already can always be switched off.
pub fn hdr_capable(monitor: &Monitor, stored: Option<&MonitorRule>) -> bool {
    let details = &monitor.hardware_details;
    let overridden = |forced: Option<i64>, reported: bool| match forced {
        Some(1) => true,
        Some(-1) => false,
        _ => reported,
    };
    let wide = overridden(
        stored.and_then(|rule| rule.supports_wide_color),
        details.bt2020,
    );
    let hdr = overridden(stored.and_then(|rule| rule.supports_hdr), details.hdr);
    (wide && hdr) || hdr_on(monitor)
}

/// The modes the output offers: its `availableModes` and the mode it runs now (a custom mode, such as a virtual
/// output's, is not in the list).
pub fn all_modes(monitor: &Monitor) -> Vec<model::Mode> {
    let mut modes = model::modes_of(&monitor.available_modes);
    let current = model::Mode {
        width: monitor.width.max(0) as u32,
        height: monitor.height.max(0) as u32,
        rate: monitor.refresh_rate,
    };
    let known = modes.iter().any(|mode| {
        mode.width == current.width
            && mode.height == current.height
            && (mode.rate - current.rate).abs() < 0.05
    });
    if current.width > 0 && current.height > 0 && current.rate > 0.0 && !known {
        modes.push(current);
    }
    modes
}

/// The output's placed rectangle in the layout.
pub fn placed(monitor: &Monitor) -> Placed {
    let (width, height) = model::logical_size(
        monitor.width,
        monitor.height,
        monitor.scale,
        i64::from(monitor.transform),
    );
    Placed {
        name: monitor.name.clone(),
        x: monitor.x,
        y: monitor.y,
        width,
        height,
    }
}

/// The name of the output a monitor mirrors (`mirrorOf` is an id or `none`).
pub fn mirror_target<'a>(monitor: &Monitor, all: &'a [Monitor]) -> Option<&'a str> {
    let id: i64 = monitor.mirror_of.trim().parse().ok()?;
    all.iter()
        .find(|other| other.id == id)
        .map(|other| other.name.as_str())
}

/// The control of the outputs row.
struct Outputs {
    item: Item,
    text: Memo<String>,
    canvas: Item,
    state: Rc<State>,
}

impl Control for Outputs {
    fn item(&self) -> &Item {
        &self.item
    }

    fn placement(&self) -> Placement {
        Placement::Below
    }

    fn value_text(&self) -> Memo<String> {
        self.text.clone()
    }

    fn parts(&self) -> Vec<(&'static str, Item)> {
        let mut parts = vec![("arrangement", self.canvas.clone())];
        if let Some(button) = self.state.identify_button.borrow().as_ref() {
            parts.push(("identify", button.clone()));
        }
        parts.extend(self.state.rects.borrow().iter().cloned());
        parts.extend(self.state.parts.borrow().iter().cloned());
        parts
    }
}

/// The state of the outputs control on a page context.
pub(in crate::pages::devices) fn new_state(context: &Rc<PageContext>) -> Rc<State> {
    Rc::new(State {
        context: context.clone(),
        kit: Kit::new(context),
        monitors: context.compositor.monitors(),
        rules: context.compositor.monitor_rules(),
        pending: RefCell::new(None),
        timer: RefCell::new(None),
        relayout: Prop::new(0),
        parts: RefCell::new(Vec::new()),
        rects: RefCell::new(Vec::new()),
        refreshes: RefCell::new(Vec::new()),
        identify: Identify::new(),
        held: Prop::new(false),
        dragging: Prop::new(false),
        identify_button: RefCell::new(None),
        sdr_presets: RefCell::new(HashMap::new()),
    })
}

/// Asks the compositor for its outputs again soon after a rule was stored: HyperWM applies it at the reload the write
/// causes, and the cards should show the new mode, scale or transform without waiting for an event.
fn refresh_soon(state: &Rc<State>) {
    let Some(hyperwm) = state.context.services.hyperwm() else {
        return;
    };
    let mut timers = state.refreshes.borrow_mut();
    timers.clear();
    for delay in [300u64, 1200] {
        let timer = Timer::new();
        timer.interval.set(std::time::Duration::from_millis(delay));
        let hyperwm = hyperwm.clone();
        timer.triggered.connect(move |_| hyperwm.refresh()).detach();
        timer.running.set(true);
        timers.push(timer);
    }
}

/// Builds the arrangement view and the cards.
pub fn build(context: &Rc<PageContext>, _row: &RowSpec) -> Rc<dyn Control> {
    let state = new_state(context);
    let root = ui::stack(context, style::CARD_GAP);
    let canvas = arrangement(&state);
    root.add_child(&canvas);
    ui::fill_width(&root, &canvas);
    let cards = ui::stack(context, style::CARD_GAP);
    root.add_child(&cards);
    ui::fill_width(&root, &cards);
    // One card per output; rebuilt when the set of outputs changes.
    {
        let names: Memo<Vec<String>> = {
            let monitors = state.monitors.clone();
            Memo::new(move || {
                monitors
                    .get()
                    .iter()
                    .map(|monitor| monitor.name.clone())
                    .collect()
            })
        };
        let (state, cards, built) = (
            state.clone(),
            cards.clone(),
            RefCell::new(Vec::<Item>::new()),
        );
        cards.clone().scope().effect(move || {
            let names = names.get();
            hypertk::untracked(|| {
                for old in built.borrow_mut().drain(..) {
                    old.destroy();
                }
                state.parts.borrow_mut().clear();
                if names.is_empty() {
                    let empty = state.kit.empty_state(
                        "desktop_access_disabled",
                        ui::constant("No displays were found".to_owned()),
                    );
                    cards.add_child(&empty);
                    ui::fill_width(&cards, &empty);
                    built.borrow_mut().push(empty);
                }
                for (index, name) in names.iter().enumerate() {
                    let card = card(&state, name, index);
                    cards.add_child(&card);
                    ui::fill_width(&cards, &card);
                    built.borrow_mut().push(card);
                }
            });
        });
    }
    let text = {
        let monitors = state.monitors.clone();
        Memo::new(move || {
            monitors
                .get()
                .iter()
                .map(|monitor| {
                    if monitor.disabled {
                        format!("{}: off", monitor.name)
                    } else {
                        format!(
                            "{}: {}×{}@{}",
                            monitor.name,
                            monitor.width,
                            monitor.height,
                            model::trim_number(monitor.refresh_rate, 2)
                        )
                    }
                })
                .collect::<Vec<_>>()
                .join(", ")
        })
    };
    root.accessible().name.set("Displays".to_owned());
    // While HyperWM's settings cannot be changed (HyperWM not running, safe mode) the cards show the outputs but take
    // no input (the row says why, frame/page_view.rs).
    if context.store.hyperwm_unavailable().is_some() {
        root.item.enabled.set(false);
    }
    Rc::new(Outputs {
        item: root.item.clone(),
        text,
        canvas,
        state,
    })
}

/// The arrangement view: the enabled outputs as rectangles in their positions, draggable, snapping to edges.
fn arrangement(state: &Rc<State>) -> Item {
    let context = &state.context;
    let canvas = Rectangle::new();
    {
        let height = context.style.px(CANVAS_HEIGHT);
        canvas.implicit_height.bind(move || height.get());
        let height = canvas.implicit_height.clone();
        canvas.height.bind(move || height.get());
        let (own, width, height) = (
            context.style.px(style::RADIUS_L),
            canvas.width.clone(),
            canvas.height.clone(),
        );
        context.theme.shape().bind_radius(
            &canvas.radius,
            move || own.get(),
            move || width.get().min(height.get()),
        );
        let color = context.theme.color(roles::SURFACE_CONTAINER_HIGH);
        canvas.color.bind(move || color.get());
    }
    canvas
        .accessible()
        .name
        .set("Arrangement of the displays".to_owned());
    let drawn: Rc<RefCell<Vec<Item>>> = Rc::default();
    {
        let (state, canvas_item, drawn) = (state.clone(), canvas.item.downgrade(), drawn);
        let (width, height) = (canvas.width.clone(), canvas.height.clone());
        canvas.scope().effect(move || {
            let monitors = state.monitors.get();
            let (width, height) = (width.get(), height.get());
            let _ = state.relayout.get();
            let Some(canvas_item) = canvas_item.upgrade() else {
                return;
            };
            hypertk::untracked(|| {
                for old in drawn.borrow_mut().drain(..) {
                    old.destroy();
                }
                state.rects.borrow_mut().clear();
                let outputs: Vec<(Monitor, Placed)> = monitors
                    .iter()
                    .filter(|monitor| !monitor.disabled)
                    .map(|monitor| (monitor.clone(), placed(monitor)))
                    .collect();
                let placed_all: Vec<Placed> =
                    outputs.iter().map(|(_, placed)| placed.clone()).collect();
                let padding = state.context.style.px(style::SPACING_L).get_untracked();
                let (factor, (offset_x, offset_y)) =
                    model::canvas_fit(model::bounds(&placed_all), width, height, padding);
                for (index, (monitor, rect)) in outputs.iter().enumerate() {
                    let item = monitor_rect(
                        &state,
                        monitor,
                        rect,
                        factor,
                        (offset_x, offset_y),
                        &placed_all,
                    );
                    canvas_item.add_child(&item);
                    if index < REPORTED_OUTPUTS {
                        state
                            .rects
                            .borrow_mut()
                            .push((RECT_NAMES[index], item.clone()));
                    }
                    drawn.borrow_mut().push(item);
                }
            });
        });
    }
    identify_button(state, &canvas);
    canvas.item.clone()
}

/// The Identify button at the top right of the arrangement view (DMS `MonitorCanvas`): while it is held, and while an
/// output is dragged, every display shows its name.
fn identify_button(state: &Rc<State>, canvas: &Rectangle) {
    let parts = crate::controls::parts::Parts::new(
        state.context.theme.clone(),
        state.context.style.clone(),
    );
    let (button, glyph, interaction) = parts.icon_button(
        "badge",
        "Identify the displays",
        roles::ON_SURFACE_VARIANT,
        None,
    );
    canvas.add_child(&button);
    {
        let margin = parts.px(style::SPACING_S);
        let (width, own) = (canvas.width.clone(), button.width.clone());
        let margin_x = margin.clone();
        button
            .x
            .bind(move || width.get() - own.get() - margin_x.get());
        button.y.bind(move || margin.get());
        button.z.set(200.0);
    }
    {
        // The glyph is the primary colour while it is held.
        let (pressed, primary, muted) = (
            interaction.pressed.clone(),
            state.context.theme.color(roles::PRIMARY),
            state.context.theme.color(roles::ON_SURFACE_VARIANT),
        );
        glyph.color.bind(move || {
            if pressed.get() {
                primary.get()
            } else {
                muted.get()
            }
        });
    }
    {
        let (held, pressed) = (state.held.clone(), interaction.pressed.clone());
        canvas.scope().effect(move || held.set(pressed.get()));
    }
    // The overlays follow the button and the dragging.
    {
        let (state_for_effect, held, dragging) =
            (state.clone(), state.held.clone(), state.dragging.clone());
        canvas.scope().effect(move || {
            let on = identify::wanted(held.get(), dragging.get());
            hypertk::untracked(|| {
                let monitors = state_for_effect.monitors.get_untracked();
                state_for_effect
                    .identify
                    .set(&state_for_effect.context, &monitors, on);
            });
        });
    }
    *state.identify_button.borrow_mut() = Some(button);
}

/// One output's rectangle in the arrangement view.
fn monitor_rect(
    state: &Rc<State>,
    monitor: &Monitor,
    rect: &Placed,
    factor: f32,
    offset: (f32, f32),
    all: &[Placed],
) -> Item {
    let context = &state.context;
    let item = Rectangle::new();
    item.x.set(rect.x as f32 * factor + offset.0);
    item.y.set(rect.y as f32 * factor + offset.1);
    item.width.set((rect.width as f32 * factor).max(1.0));
    item.height.set((rect.height as f32 * factor).max(1.0));
    {
        let (own, width, height) = (
            context.style.px(style::RADIUS_M),
            item.width.clone(),
            item.height.clone(),
        );
        context.theme.shape().bind_radius(
            &item.radius,
            move || own.get(),
            move || width.get().min(height.get()),
        );
        let border = context.style.px(2.0);
        item.border_width.bind(move || border.get());
        let (fill, outline, primary) = (
            context.theme.color(roles::SURFACE_CONTAINER_HIGHEST),
            context.theme.color(roles::OUTLINE),
            context.theme.color(roles::PRIMARY),
        );
        let focused = monitor.focused;
        let dragging = Prop::new(false);
        {
            let dragging = dragging.clone();
            let fill = fill.clone();
            let primary = primary.clone();
            item.color.bind(move || {
                if dragging.get() {
                    Color::new(primary.get().r, primary.get().g, primary.get().b, 0.4)
                } else {
                    fill.get()
                }
            });
        }
        item.border_color.bind(move || {
            if focused {
                primary.get()
            } else {
                outline.get()
            }
        });
        let handler = DragHandler::new(&item);
        {
            let (dragging, any_dragging) = (dragging.clone(), state.dragging.clone());
            handler
                .active
                .on_change(move |active| {
                    dragging.set(*active);
                    any_dragging.set(*active);
                })
                .detach();
        }
        item.z.bind({
            let dragging = dragging.clone();
            move || if dragging.get() { 100.0 } else { 1.0 }
        });
        // On the drop: the snapped position of the dragged rectangle.
        let (state, name, others) = (
            state.clone(),
            monitor.name.clone(),
            all.iter()
                .filter(|other| other.name != monitor.name)
                .cloned()
                .collect::<Vec<Placed>>(),
        );
        let (size, weak) = ((rect.width, rect.height), item.downgrade());
        let origin = (rect.x, rect.y);
        handler
            .active
            .on_change(move |active| {
                if *active {
                    return;
                }
                let Some(item) = weak.upgrade() else { return };
                let x = ((item.x.get_untracked() - offset.0) / factor).round() as i32;
                let y = ((item.y.get_untracked() - offset.1) / factor).round() as i32;
                let (x, y) = model::snap(&others, x, y, size.0, size.1);
                if (x, y) == origin || model::overlaps(&others, x, y, size.0, size.1) {
                    state.relayout.set(state.relayout.get_untracked() + 1);
                } else {
                    apply(&state, &name, Change::Position(x, y));
                }
            })
            .detach();
    }
    let label = Text::new();
    item.add_child(&label);
    label.text.set(format!(
        "{}\n{} × {}",
        monitor.name, monitor.width, monitor.height
    ));
    label.horizontal_alignment.set(HAlign::Center);
    label.vertical_alignment.set(VAlign::Center);
    {
        let families = context.style.fonts.text.clone();
        label
            .font_families
            .bind(move || ui::families_of(&families.get()));
        let size = context.style.font_px(style::FONT_SMALL);
        label.font_size.bind(move || size.get());
        let color = context.theme.color(roles::ON_SURFACE);
        label.color.bind(move || color.get());
    }
    label.anchors().fill(Some(&item));
    item.accessible()
        .name
        .set(format!("{}: drag to move", display_name(monitor)));
    item.item.clone()
}

/// A change of an output: stored and applied; when it can leave no usable screen, previewed and confirmed.
pub(in crate::pages::devices) fn apply(state: &Rc<State>, name: &str, change: Change) {
    if state.pending.borrow().is_some() {
        return;
    }
    if let Some(reason) = state.context.store.hyperwm_unavailable() {
        state.context.overlay.snackbar(&reason);
        return;
    }
    let monitors = state.monitors.get_untracked();
    let Some(live) = monitors.iter().find(|monitor| monitor.name == name) else {
        return;
    };
    let stored = rules::rule_for(&state.rules.get_untracked(), name).cloned();
    let mirror = mirror_target(live, &monitors);
    let base = rules::base_rule(live, stored.as_ref(), mirror);
    // Turning HDR on remembers the SDR preset the output's rule has, which turning it off restores.
    if change == Change::Hdr(true)
        && let Some(cm) = base.cm.as_deref().filter(|cm| !is_hdr_preset(cm))
    {
        state
            .sdr_presets
            .borrow_mut()
            .insert(name.to_owned(), cm.to_owned());
    }
    let sdr_preset = state.sdr_presets.borrow().get(name).cloned();
    let next = rules::apply_restoring(&base, &change, sdr_preset.as_deref());
    if next == base {
        return;
    }
    if change.needs_confirmation() {
        // Such a change can leave no usable screen: it is only ever applied as a preview the user confirms, so
        // without HyperWM's connection it is refused rather than stored unconfirmed.
        if state.context.compositor.connected().get_untracked() {
            preview(state, next);
        } else {
            state.context.overlay.snackbar(NOT_CONNECTED_REASON);
        }
        return;
    }
    store(state, &next);
}

/// Why a change that needs confirmation is refused while HyperWM is not connected.
pub(in crate::pages::devices) const NOT_CONNECTED_REASON: &str =
    "HyperWM is not connected, so the change cannot be previewed";

/// Stores an output's rule in `lists/monitors`; HyperWM applies it at the reload the write causes. `false` when the
/// write failed (the reason is shown).
fn store(state: &Rc<State>, rule: &MonitorRule) -> bool {
    log::info!("settings: displays: storing {rule:?}");
    match state.context.compositor.set_monitor_rule(rule) {
        Ok(()) => {
            refresh_soon(state);
            true
        }
        Err(error) => {
            state.context.overlay.snackbar(&error.to_string());
            false
        }
    }
}

/// Applies the candidate rule at once through HyperWM's run-time layer and asks to keep it; a refusal closes the
/// question and says why (nothing was applied, nothing is stored).
fn preview(state: &Rc<State>, candidate: MonitorRule) {
    log::info!("settings: displays: previewing {candidate:?}");
    let output = candidate.output.clone();
    let weak = Rc::downgrade(state);
    let answered = {
        let output = output.clone();
        move |result: Result<String, String>| {
            let Some(state) = weak.upgrade() else { return };
            match result {
                Ok(_) => refresh_soon(&state),
                Err(reply) => {
                    let waiting = state
                        .pending
                        .borrow()
                        .as_ref()
                        .is_some_and(|pending| pending.output == output);
                    if waiting {
                        state.pending.borrow_mut().take();
                        if let Some(timer) = state.timer.borrow_mut().take() {
                            timer.running.set(false);
                        }
                        state.context.overlay.close();
                    }
                    state
                        .context
                        .overlay
                        .snackbar(&format!("Not applied: {reply}"));
                }
            }
        }
    };
    let sent = state
        .context
        .compositor
        .preview_monitor_rule(&candidate, answered);
    match sent {
        Ok(()) => ask_to_keep(state, &output, candidate),
        Err(error) => state.context.overlay.snackbar(&error.to_string()),
    }
}

/// Opens "Keep these display settings?" with its countdown; "Keep" stores the candidate, "Revert", the end of the
/// countdown and a dialog closed otherwise drop the preview.
fn ask_to_keep(state: &Rc<State>, output: &str, candidate: MonitorRule) {
    *state.pending.borrow_mut() = Some(Pending {
        output: output.to_owned(),
        candidate,
    });
    let remaining = Prop::new(confirm::SECONDS);
    let text = {
        let remaining = remaining.clone();
        Memo::new(move || confirm::countdown_text(remaining.get()))
    };
    let content = state.kit.text(text, TextRole::Body, true);
    let width = state.context.style.px(style::FORM_DIALOG_WIDTH * 0.6);
    content.width.bind(move || width.get());
    let finish = {
        let state = state.clone();
        Rc::new(move |keep: bool| {
            let pending = state.pending.borrow_mut().take();
            if let Some(timer) = state.timer.borrow_mut().take() {
                timer.running.set(false);
            }
            let Some(pending) = pending else { return };
            // A failed store leaves nothing to keep: the preview is dropped, or it would stay in HyperWM's run-time
            // layer until its next reload.
            if !(keep && store(&state, &pending.candidate)) {
                revert(&state, pending);
            }
            state.context.overlay.close();
        })
    };
    state.context.overlay.dialog(
        "Keep these display settings?",
        content,
        vec![
            DialogButton {
                label: "Revert".to_owned(),
                style: ButtonStyle::Text,
                on_click: {
                    let finish = finish.clone();
                    Rc::new(move || finish(false))
                },
            },
            DialogButton {
                label: "Keep".to_owned(),
                style: ButtonStyle::Filled,
                on_click: {
                    let finish = finish.clone();
                    Rc::new(move || finish(true))
                },
            },
        ],
    );
    let timer = Timer::new();
    timer.interval.set(std::time::Duration::from_secs(1));
    timer.repeat.set(true);
    {
        let (state, remaining, finish) = (state.clone(), remaining, finish);
        timer
            .triggered
            .connect(move |_| {
                // A dialog closed by Escape or a tap outside counts as a revert.
                if state.context.overlay.kind() != OverlayKind::Dialog {
                    finish(false);
                    return;
                }
                let left = remaining.get_untracked().saturating_sub(1);
                remaining.set(left);
                if left == 0 {
                    finish(false);
                }
            })
            .detach();
    }
    timer.running.set(true);
    *state.timer.borrow_mut() = Some(timer);
}

/// Drops the preview of the output (`keyword reset monitor <output>`): HyperWM applies the stored rule again, or its
/// defaults for an output without one. dconf is not written.
fn revert(state: &Rc<State>, pending: Pending) {
    log::info!(
        "settings: displays: reverting the preview of {}",
        pending.output
    );
    let weak = Rc::downgrade(state);
    let sent = state
        .context
        .compositor
        .revert_monitor_preview(&pending.output, move |result| {
            let Some(state) = weak.upgrade() else { return };
            match result {
                Ok(_) => refresh_soon(&state),
                Err(reply) => state
                    .context
                    .overlay
                    .snackbar(&format!("The display settings did not go back: {reply}")),
            }
        });
    if let Err(error) = sent {
        state.context.overlay.snackbar(&error.to_string());
    }
}

/// The monitor of a card, followed.
fn monitor_memo(state: &Rc<State>, name: &str) -> Memo<Option<Monitor>> {
    let (monitors, name) = (state.monitors.clone(), name.to_owned());
    Memo::new(move || {
        monitors
            .get()
            .into_iter()
            .find(|monitor| monitor.name == name)
    })
}

/// The stored rule HyperWM applies to a card's output ([`rules::rule_for`]), followed.
fn stored_memo(state: &Rc<State>, name: &str) -> Memo<Option<MonitorRule>> {
    let (stored, name) = (state.rules.clone(), name.to_owned());
    Memo::new(move || rules::rule_for(&stored.get(), &name).cloned())
}

/// One output's card: its title and the rows of its settings.
fn card(state: &Rc<State>, name: &str, index: usize) -> Item {
    let kit = &state.kit;
    let monitor = monitor_memo(state, name);
    let stored = stored_memo(state, name);
    let column = ui::stack(&state.context, style::SPACING_S);
    let title = {
        let monitor = monitor.clone();
        let name = name.to_owned();
        kit.text(
            Memo::new(move || {
                monitor
                    .get()
                    .map_or_else(|| name.clone(), |monitor| display_name(&monitor))
            }),
            TextRole::Label,
            false,
        )
    };
    column.add_child(&title);
    let mut rows: Vec<Item> = Vec::new();
    let enabled = {
        let monitor = monitor.clone();
        Memo::new(move || monitor.get().is_some_and(|monitor| !monitor.disabled))
    };
    // The header: which display it is.
    rows.push(kit.list_row(ListRowSpec {
        icon: Some({
            let enabled = enabled.clone();
            Memo::new(move || {
                if enabled.get() {
                    "desktop_windows".to_owned()
                } else {
                    "desktop_access_disabled".to_owned()
                }
            })
        }),
        title: {
            let name = name.to_owned();
            Memo::new(move || name.clone())
        },
        hint: {
            let monitor = monitor.clone();
            Memo::new(move || {
                monitor.get().map_or_else(String::new, |monitor| {
                    if monitor.disabled {
                        "Turned off".to_owned()
                    } else {
                        format!(
                            "{} at {}",
                            model::size_label((monitor.width as u32, monitor.height as u32)),
                            model::rate_label(monitor.refresh_rate)
                        )
                    }
                })
            })
        },
        // DMS's badge for an output that is off.
        trailing: vec![{
            let badge = kit.text(ui::constant("Disabled".to_owned()), TextRole::Hint, false);
            let enabled = enabled.clone();
            badge.visible.bind(move || !enabled.get());
            badge
        }],
        on_click: None,
        selected: ui::constant(false),
        enabled: ui::constant(true),
    }));
    let hdr_on = {
        let monitor = monitor.clone();
        Memo::new(move || {
            monitor
                .get()
                .is_some_and(|monitor| !monitor.disabled && hdr_on(&monitor))
        })
    };
    // The rows of the settings, each with its control for the layout report; all but "Use this display" show while
    // the output is on, the values of HDR mode (SDR content's and the luminances) while HDR is on.
    let settings: [(RowItems, Option<&Memo<bool>>); 20] = [
        (use_row(state, name, &monitor), None),
        (resolution_row(state, name, &monitor), Some(&enabled)),
        (rate_row(state, name, &monitor), Some(&enabled)),
        (scale_row(state, name, &monitor), Some(&enabled)),
        (orientation_row(state, name, &monitor), Some(&enabled)),
        (mirror_row(state, name, &monitor), Some(&enabled)),
        (vrr_row(state, name, &monitor), Some(&enabled)),
        (ten_bit_row(state, name, &monitor), Some(&enabled)),
        (hdr_row(state, name, &monitor), Some(&enabled)),
        (
            preset_row(state, name, &monitor, &stored, &hdr_on),
            Some(&enabled),
        ),
        (
            sdr_brightness_row(state, name, &monitor, &stored),
            Some(&hdr_on),
        ),
        (
            sdr_saturation_row(state, name, &monitor, &stored),
            Some(&hdr_on),
        ),
        (
            luminance_row(state, name, &monitor, &stored, Luminance::SdrWhite),
            Some(&hdr_on),
        ),
        (
            luminance_row(state, name, &monitor, &stored, Luminance::SdrBlack),
            Some(&hdr_on),
        ),
        (
            luminance_row(state, name, &monitor, &stored, Luminance::Peak),
            Some(&hdr_on),
        ),
        (
            luminance_row(state, name, &monitor, &stored, Luminance::Average),
            Some(&hdr_on),
        ),
        (
            luminance_row(state, name, &monitor, &stored, Luminance::Minimum),
            Some(&hdr_on),
        ),
        (sdr_eotf_row(state, name, &stored), Some(&enabled)),
        (support_row(state, name, &stored, true), Some(&enabled)),
        (support_row(state, name, &stored, false), Some(&enabled)),
    ];
    for (kind, (items, shown)) in settings.into_iter().enumerate() {
        if let Some(shown) = shown {
            let shown = shown.clone();
            items.row.visible.bind(move || shown.get());
        }
        if index < REPORTED_OUTPUTS {
            state
                .parts
                .borrow_mut()
                .push((PART_NAMES[kind][index], items.control.clone()));
        }
        rows.push(items.row);
    }
    let group = kit.group(ui::constant(rows));
    column.add_child(&group);
    ui::fill_width(&column, &group);
    column.item.clone()
}

/// A row with a toggle at its end.
fn toggle_row(
    state: &Rc<State>,
    icon: &str,
    title: &str,
    hint: Memo<String>,
    on: Memo<bool>,
    enabled: Memo<bool>,
    set: Rc<dyn Fn(bool)>,
) -> RowItems {
    let kit = &state.kit;
    let toggle = kit.toggle(on, enabled.clone(), set);
    let row = kit.list_row(ListRowSpec {
        icon: Some(ui::constant(icon.to_owned())),
        title: ui::constant(title.to_owned()),
        hint,
        trailing: vec![toggle.clone()],
        on_click: None,
        selected: ui::constant(false),
        enabled,
    });
    RowItems {
        row,
        control: toggle,
    }
}

/// A row with a dropdown at its end.
fn dropdown_row(
    state: &Rc<State>,
    icon: &str,
    title: &str,
    labels: Memo<Vec<String>>,
    current: Memo<Option<usize>>,
    enabled: Memo<bool>,
    pick: Rc<dyn Fn(usize)>,
) -> RowItems {
    dropdown_row_with_hint(
        state,
        icon,
        title,
        ui::constant(String::new()),
        labels,
        current,
        enabled,
        pick,
    )
}

/// A row with a dropdown at its end and a hint under its title (why it is switched off, for one that is).
#[allow(
    clippy::too_many_arguments,
    reason = "a row is described by its parts; a struct would only rename them"
)]
fn dropdown_row_with_hint(
    state: &Rc<State>,
    icon: &str,
    title: &str,
    hint: Memo<String>,
    labels: Memo<Vec<String>>,
    current: Memo<Option<usize>>,
    enabled: Memo<bool>,
    pick: Rc<dyn Fn(usize)>,
) -> RowItems {
    let kit = &state.kit;
    let dropdown = kit.dropdown(labels, current, enabled.clone(), pick);
    dropdown.accessible().name.set(title.to_owned());
    {
        // Assistive technology hears why a dropdown is off, as the page shows it.
        let hint = hint.clone();
        dropdown.accessible().description.bind(move || hint.get());
    }
    let row = kit.list_row(ListRowSpec {
        icon: Some(ui::constant(icon.to_owned())),
        title: ui::constant(title.to_owned()),
        hint,
        trailing: vec![dropdown.clone()],
        on_click: None,
        selected: ui::constant(false),
        enabled,
    });
    RowItems {
        row,
        control: dropdown,
    }
}

/// "Use this display": turns the output on or off; the last one that is on cannot be turned off.
fn use_row(state: &Rc<State>, name: &str, monitor: &Memo<Option<Monitor>>) -> RowItems {
    let on = {
        let monitor = monitor.clone();
        Memo::new(move || monitor.get().is_some_and(|monitor| !monitor.disabled))
    };
    let may_change = {
        let (monitors, name, on) = (state.monitors.clone(), name.to_owned(), on.clone());
        Memo::new(move || !on.get() || rules::can_disable(&monitors.get(), &name))
    };
    let hint = {
        let may_change = may_change.clone();
        Memo::new(move || {
            if may_change.get() {
                String::new()
            } else {
                "The only display that is on cannot be turned off.".to_owned()
            }
        })
    };
    let (state_for_set, name) = (state.clone(), name.to_owned());
    toggle_row(
        state,
        "toggle_on",
        "Use this display",
        hint,
        on,
        may_change,
        Rc::new(move |value| apply(&state_for_set, &name, Change::Enabled(value))),
    )
}

/// Resolution.
fn resolution_row(state: &Rc<State>, name: &str, monitor: &Memo<Option<Monitor>>) -> RowItems {
    let sizes = {
        let monitor = monitor.clone();
        Memo::new(move || {
            monitor
                .get()
                .map_or_else(Vec::new, |monitor| model::sizes(&all_modes(&monitor)))
        })
    };
    let labels = {
        let sizes = sizes.clone();
        Memo::new(move || {
            sizes
                .get()
                .into_iter()
                .map(model::size_label)
                .collect::<Vec<_>>()
        })
    };
    let current = {
        let (sizes, monitor) = (sizes.clone(), monitor.clone());
        Memo::new(move || {
            let monitor = monitor.get()?;
            sizes
                .get()
                .iter()
                .position(|size| *size == (monitor.width as u32, monitor.height as u32))
        })
    };
    let (state_for_pick, name, monitor, sizes) =
        (state.clone(), name.to_owned(), monitor.clone(), sizes);
    dropdown_row(
        state,
        "aspect_ratio",
        "Resolution",
        labels,
        current,
        ui::constant(true),
        Rc::new(move |index| {
            let (Some(monitor), Some(size)) = (
                monitor.get_untracked(),
                sizes.get_untracked().get(index).copied(),
            ) else {
                return;
            };
            let modes = all_modes(&monitor);
            let rate = model::closest_rate(&model::rates(&modes, size), monitor.refresh_rate)
                .unwrap_or(monitor.refresh_rate);
            apply(&state_for_pick, &name, Change::Mode(size, rate));
        }),
    )
}

/// Refresh rate (of the current resolution).
fn rate_row(state: &Rc<State>, name: &str, monitor: &Memo<Option<Monitor>>) -> RowItems {
    let rates = {
        let monitor = monitor.clone();
        Memo::new(move || {
            monitor.get().map_or_else(Vec::new, |monitor| {
                model::rates(
                    &all_modes(&monitor),
                    (monitor.width as u32, monitor.height as u32),
                )
            })
        })
    };
    let labels = {
        let rates = rates.clone();
        Memo::new(move || {
            rates
                .get()
                .into_iter()
                .map(model::rate_label)
                .collect::<Vec<_>>()
        })
    };
    let current = {
        let (rates, monitor) = (rates.clone(), monitor.clone());
        Memo::new(move || {
            let monitor = monitor.get()?;
            index_near(&rates.get(), monitor.refresh_rate, 0.05)
        })
    };
    let (state_for_pick, name, monitor, rates) =
        (state.clone(), name.to_owned(), monitor.clone(), rates);
    dropdown_row(
        state,
        "refresh",
        "Refresh rate",
        labels,
        current,
        ui::constant(true),
        Rc::new(move |index| {
            let (Some(monitor), Some(rate)) = (
                monitor.get_untracked(),
                rates.get_untracked().get(index).copied(),
            ) else {
                return;
            };
            apply(
                &state_for_pick,
                &name,
                Change::Mode((monitor.width as u32, monitor.height as u32), rate),
            );
        }),
    )
}

/// Scale.
fn scale_row(state: &Rc<State>, name: &str, monitor: &Memo<Option<Monitor>>) -> RowItems {
    let scales = {
        let monitor = monitor.clone();
        Memo::new(move || model::scale_options(monitor.get().map_or(1.0, |monitor| monitor.scale)))
    };
    let labels = {
        let scales = scales.clone();
        Memo::new(move || {
            scales
                .get()
                .into_iter()
                .map(model::scale_label)
                .collect::<Vec<_>>()
        })
    };
    let current = {
        let (scales, monitor) = (scales.clone(), monitor.clone());
        Memo::new(move || index_near(&scales.get(), monitor.get()?.scale, 0.001))
    };
    let (state_for_pick, name, scales) = (state.clone(), name.to_owned(), scales);
    dropdown_row(
        state,
        "zoom_in",
        "Scale",
        labels,
        current,
        ui::constant(true),
        Rc::new(move |index| {
            if let Some(scale) = scales.get_untracked().get(index).copied() {
                apply(&state_for_pick, &name, Change::Scale(scale));
            }
        }),
    )
}

/// The entry of the orientation dropdown that opens the mirrored transforms.
pub const MORE_ORIENTATIONS: &str = "More…";

/// The transform the output has now.
fn transform_of(monitor: &Memo<Option<Monitor>>) -> Memo<Option<i64>> {
    let monitor = monitor.clone();
    Memo::new(move || monitor.get().map(|monitor| i64::from(monitor.transform)))
}

/// The entries of the orientation dropdown: the four rotations, the mirrored transform the output has now (when it
/// has one, so that the dropdown shows it), and "More…".
fn orientation_labels(transform: Option<i64>) -> Vec<String> {
    let mut labels: Vec<String> = model::rotations()
        .iter()
        .map(|(_, label)| (*label).to_owned())
        .collect();
    if let Some(number) = transform.filter(|number| model::is_mirrored(*number)) {
        labels.push(model::transform_label(number).to_owned());
    }
    labels.push(MORE_ORIENTATIONS.to_owned());
    labels
}

/// Orientation: the four rotations in the dropdown, the four mirrored transforms under "More…".
fn orientation_row(state: &Rc<State>, name: &str, monitor: &Memo<Option<Monitor>>) -> RowItems {
    let transform = transform_of(monitor);
    let labels = {
        let transform = transform.clone();
        Memo::new(move || orientation_labels(transform.get()))
    };
    let current = {
        let transform = transform.clone();
        Memo::new(move || {
            let number = transform.get()?;
            match model::rotations()
                .iter()
                .position(|(rotation, _)| *rotation == number)
            {
                Some(at) => Some(at),
                None => model::is_mirrored(number).then_some(model::rotations().len()),
            }
        })
    };
    // The dropdown, for the second menu to open under.
    let anchor: Rc<RefCell<Option<hypertk::WeakItem>>> = Rc::default();
    let (state_for_pick, name, anchor_for_pick) = (state.clone(), name.to_owned(), anchor.clone());
    let row = dropdown_row(
        state,
        "screen_rotation",
        "Orientation",
        labels,
        current,
        ui::constant(true),
        Rc::new(move |index| {
            if let Some((number, _)) = model::rotations().get(index) {
                apply(&state_for_pick, &name, Change::Transform(*number));
                return;
            }
            // The entries after the rotations: the current mirrored transform (nothing to change) and "More…".
            let current = transform.get_untracked();
            let entries = orientation_labels(current);
            if entries.get(index).map(String::as_str) != Some(MORE_ORIENTATIONS) {
                return;
            }
            let Some(anchor) = anchor_for_pick
                .borrow()
                .as_ref()
                .and_then(hypertk::WeakItem::upgrade)
            else {
                return;
            };
            let labels: Vec<String> = model::mirrored()
                .iter()
                .map(|(_, label)| (*label).to_owned())
                .collect();
            let selected = model::mirrored()
                .iter()
                .position(|(number, _)| Some(*number) == current);
            let (state, name) = (state_for_pick.clone(), name.clone());
            state_for_pick.context.overlay.menu(
                &anchor,
                labels,
                selected,
                Box::new(move |picked| {
                    if let Some((number, _)) = model::mirrored().get(picked) {
                        apply(&state, &name, Change::Transform(*number));
                    }
                }),
            );
        }),
    );
    *anchor.borrow_mut() = Some(row.control.downgrade());
    row
}

/// Mirror: Off or one of the other outputs.
fn mirror_row(state: &Rc<State>, name: &str, monitor: &Memo<Option<Monitor>>) -> RowItems {
    let others = {
        let (monitors, name) = (state.monitors.clone(), name.to_owned());
        Memo::new(move || {
            monitors
                .get()
                .into_iter()
                .filter(|other| other.name != name)
                .map(|other| other.name)
                .collect::<Vec<String>>()
        })
    };
    let labels = {
        let others = others.clone();
        Memo::new(move || {
            let mut labels = vec!["Off".to_owned()];
            labels.extend(others.get());
            labels
        })
    };
    let current = {
        let (monitors, monitor, others) = (state.monitors.clone(), monitor.clone(), others.clone());
        Memo::new(move || {
            let monitor = monitor.get()?;
            let all = monitors.get();
            match mirror_target(&monitor, &all) {
                None => Some(0),
                Some(target) => others
                    .get()
                    .iter()
                    .position(|other| other == target)
                    .map(|at| at + 1),
            }
        })
    };
    let (state_for_pick, name) = (state.clone(), name.to_owned());
    dropdown_row(
        state,
        "cast",
        "Mirror",
        labels,
        current,
        Memo::new({
            let others = others.clone();
            move || !others.get().is_empty()
        }),
        Rc::new(move |index| {
            let target = if index == 0 {
                None
            } else {
                others.get_untracked().get(index - 1).cloned()
            };
            apply(&state_for_pick, &name, Change::Mirror(target));
        }),
    )
}

/// Variable refresh rate: this output's own setting, or the global default.
fn vrr_row(state: &Rc<State>, name: &str, monitor: &Memo<Option<Monitor>>) -> RowItems {
    let labels = ui::constant(
        VRR_LABELS
            .iter()
            .map(|(_, label)| (*label).to_owned())
            .collect::<Vec<_>>(),
    );
    let stored = {
        let stored = stored_memo(state, name);
        Memo::new(move || {
            stored
                .get()
                .and_then(|rule| rule.vrr)
                .unwrap_or(rules::VRR_DEFAULT)
        })
    };
    let current = Memo::new(move || {
        VRR_LABELS
            .iter()
            .position(|(value, _)| *value == stored.get())
    });
    let capable = {
        let monitor = monitor.clone();
        Memo::new(move || {
            monitor
                .get()
                .is_some_and(|monitor| monitor.hardware_details.vrr_capable)
        })
    };
    let hint = {
        let capable = capable.clone();
        Memo::new(move || {
            if capable.get() {
                String::new()
            } else {
                NO_VRR.to_owned()
            }
        })
    };
    let (state_for_pick, name) = (state.clone(), name.to_owned());
    dropdown_row_with_hint(
        state,
        "animation",
        "Variable refresh rate",
        hint,
        labels,
        current,
        capable,
        Rc::new(move |index| {
            if let Some((value, _)) = VRR_LABELS.get(index) {
                apply(&state_for_pick, &name, Change::Vrr(*value));
            }
        }),
    )
}

/// Ten bits per colour.
fn ten_bit_row(state: &Rc<State>, name: &str, monitor: &Memo<Option<Monitor>>) -> RowItems {
    let on = {
        let monitor = monitor.clone();
        Memo::new(move || monitor.get().is_some_and(|monitor| is_ten_bit(&monitor)))
    };
    let (state_for_set, name) = (state.clone(), name.to_owned());
    toggle_row(
        state,
        "palette",
        "Ten bits per colour",
        ui::constant("Smoother gradients on displays that take ten bits.".to_owned()),
        on,
        ui::constant(true),
        Rc::new(move |value| apply(&state_for_set, &name, Change::TenBit(value))),
    )
}

/// HDR.
fn hdr_row(state: &Rc<State>, name: &str, monitor: &Memo<Option<Monitor>>) -> RowItems {
    let on = {
        let monitor = monitor.clone();
        Memo::new(move || monitor.get().is_some_and(|monitor| hdr_on(&monitor)))
    };
    let capable = {
        let (monitor, stored) = (monitor.clone(), stored_memo(state, name));
        Memo::new(move || {
            let stored = stored.get();
            monitor
                .get()
                .is_some_and(|monitor| hdr_capable(&monitor, stored.as_ref()))
        })
    };
    let hint = {
        let capable = capable.clone();
        Memo::new(move || {
            if capable.get() {
                "High dynamic range colour.".to_owned()
            } else {
                NO_HDR.to_owned()
            }
        })
    };
    let (state_for_set, name) = (state.clone(), name.to_owned());
    toggle_row(
        state,
        "hdr_on",
        "HDR",
        hint,
        on,
        capable,
        Rc::new(move |value| apply(&state_for_set, &name, Change::Hdr(value))),
    )
}

/// Why the HDR switch is off: the display reports no HDR (or the stored rule forces HDR or wide colour off).
pub const NO_HDR: &str = "This display does not report HDR; HDR support below can force it.";

/// A row with a slider of its own at its end.
fn slider_row(state: &Rc<State>, icon: &str, title: &str, hint: &str, slider: Item) -> RowItems {
    slider.accessible().name.set(title.to_owned());
    let row = state.kit.list_row(ListRowSpec {
        icon: Some(ui::constant(icon.to_owned())),
        title: ui::constant(title.to_owned()),
        hint: ui::constant(hint.to_owned()),
        trailing: vec![slider.clone()],
        on_click: None,
        selected: ui::constant(false),
        enabled: ui::constant(true),
    });
    RowItems {
        row,
        control: slider,
    }
}

/// HyperWM's default of a numeric field of the monitor rule (`fallback` when its description has none).
fn numeric_default(field: &str, fallback: f64) -> f64 {
    monitor_field_default(field)
        .as_ref()
        .and_then(number_of)
        .unwrap_or(fallback)
}

/// The colour preset: the two HDR presets while HDR is on (`hdr`, `hdredid`), else the SDR presets.
fn preset_row(
    state: &Rc<State>,
    name: &str,
    monitor: &Memo<Option<Monitor>>,
    stored: &Memo<Option<MonitorRule>>,
    hdr: &Memo<bool>,
) -> RowItems {
    let labels = {
        let hdr = hdr.clone();
        Memo::new(move || {
            rules::presets(hdr.get())
                .iter()
                .map(|(_, label)| (*label).to_owned())
                .collect::<Vec<_>>()
        })
    };
    let current = {
        let (hdr, stored, monitor) = (hdr.clone(), stored.clone(), monitor.clone());
        Memo::new(move || {
            let monitor = monitor.get()?;
            let rule = stored.get();
            rules::preset_index(
                hdr.get(),
                rule.as_ref().and_then(|rule| rule.cm.as_deref()),
                &monitor.color_management_preset,
            )
        })
    };
    let (state_for_pick, name, hdr) = (state.clone(), name.to_owned(), hdr.clone());
    dropdown_row_with_hint(
        state,
        "format_color_fill",
        "Colour preset",
        ui::constant("The colour space the display gets.".to_owned()),
        labels,
        current,
        ui::constant(true),
        Rc::new(move |index| {
            if let Some((cm, _)) = rules::presets(hdr.get_untracked()).get(index) {
                apply(&state_for_pick, &name, Change::Preset((*cm).to_owned()));
            }
        }),
    )
}

/// SDR brightness in HDR mode: a logarithmic slider from 0.1× to 10× (1× in its middle).
fn sdr_brightness_row(
    state: &Rc<State>,
    name: &str,
    monitor: &Memo<Option<Monitor>>,
    stored: &Memo<Option<MonitorRule>>,
) -> RowItems {
    const TITLE: &str = "SDR brightness";
    let default = numeric_default("sdrbrightness", 1.0);
    let value = {
        let (monitor, stored) = (monitor.clone(), stored.clone());
        Memo::new(move || {
            rules::shown(
                stored.get().and_then(|rule| rule.sdrbrightness),
                monitor.get().map(|monitor| monitor.sdr_brightness),
                default,
            )
        })
    };
    let (state_for_commit, name) = (state.clone(), name.to_owned());
    let slider = state.kit.log_slider(
        TITLE,
        value,
        rules::SDR_BRIGHTNESS,
        None,
        ui::constant(true),
        Rc::new(move |factor| apply(&state_for_commit, &name, Change::SdrBrightness(factor))),
    );
    slider_row(
        state,
        "brightness_6",
        TITLE,
        "Ordinary content in HDR; 1× leaves it as it is.",
        slider,
    )
}

/// SDR saturation in HDR mode: a slider from 0 (grey) to 4×.
fn sdr_saturation_row(
    state: &Rc<State>,
    name: &str,
    monitor: &Memo<Option<Monitor>>,
    stored: &Memo<Option<MonitorRule>>,
) -> RowItems {
    let default = numeric_default("sdrsaturation", 1.0);
    let value = {
        let (monitor, stored) = (monitor.clone(), stored.clone());
        Memo::new(move || {
            rules::shown(
                stored.get().and_then(|rule| rule.sdrsaturation),
                monitor.get().map(|monitor| monitor.sdr_saturation),
                default,
            )
        })
    };
    let (state_for_commit, name) = (state.clone(), name.to_owned());
    let slider = state.kit.slider_on_release(
        value,
        rules::SDR_SATURATION,
        ui::constant(true),
        Rc::new(move |factor| apply(&state_for_commit, &name, Change::SdrSaturation(factor))),
    );
    slider_row(
        state,
        "invert_colors",
        "SDR saturation",
        "Ordinary content in HDR; 1× leaves it as it is.",
        slider,
    )
}

/// One of an output's luminances in nits, each a logarithmic slider with its number field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Luminance {
    /// SDR content's white in HDR mode (`sdr_max_luminance`).
    SdrWhite,
    /// SDR content's black in HDR mode (`sdr_min_luminance`).
    SdrBlack,
    /// The peak the display reaches (`max_luminance`).
    Peak,
    /// The peak a whole frame reaches on average (`max_avg_luminance`).
    Average,
    /// The darkest the display gets (`min_luminance`).
    Minimum,
}

impl Luminance {
    /// HyperWM's field of the monitor rule.
    fn field(self) -> &'static str {
        match self {
            Luminance::SdrWhite => "sdr_max_luminance",
            Luminance::SdrBlack => "sdr_min_luminance",
            Luminance::Peak => "max_luminance",
            Luminance::Average => "max_avg_luminance",
            Luminance::Minimum => "min_luminance",
        }
    }

    /// The slider's range and precision.
    fn params(self) -> NumberParams {
        match self {
            Luminance::SdrWhite => rules::SDR_WHITE,
            Luminance::SdrBlack => rules::SDR_BLACK,
            Luminance::Peak | Luminance::Average => rules::PEAK,
            Luminance::Minimum => rules::MINIMUM,
        }
    }

    /// The value below the range: the EDID's value, for the three overrides of the EDID.
    fn special(self) -> Option<SpecialValue> {
        match self {
            Luminance::SdrWhite | Luminance::SdrBlack => None,
            Luminance::Peak | Luminance::Average | Luminance::Minimum => Some(rules::FROM_EDID),
        }
    }

    /// The stored rule's value.
    fn stored(self, rule: &MonitorRule) -> Option<f64> {
        match self {
            Luminance::SdrWhite => rule.sdr_max_luminance.map(|nits| nits as f64),
            Luminance::SdrBlack => rule.sdr_min_luminance,
            Luminance::Peak => rule.max_luminance.map(|nits| nits as f64),
            Luminance::Average => rule.max_avg_luminance.map(|nits| nits as f64),
            Luminance::Minimum => rule.min_luminance,
        }
    }

    /// The value the output reports (`j/monitors` has SDR content's two, not the overrides).
    fn live(self, monitor: &Monitor) -> Option<f64> {
        match self {
            Luminance::SdrWhite => Some(monitor.sdr_max_luminance),
            Luminance::SdrBlack => Some(monitor.sdr_min_luminance),
            Luminance::Peak | Luminance::Average | Luminance::Minimum => None,
        }
    }

    /// The change that writes `nits` (whole nits for HyperWM's integer fields, the doubles as they are).
    fn change(self, nits: f64) -> Change {
        match self {
            Luminance::SdrWhite => Change::SdrMaxLuminance(nits.round() as i64),
            Luminance::SdrBlack => Change::SdrMinLuminance(nits),
            Luminance::Peak => Change::MaxLuminance(nits.round() as i64),
            Luminance::Average => Change::MaxAvgLuminance(nits.round() as i64),
            Luminance::Minimum => Change::MinLuminance(nits),
        }
    }

    /// The row's icon, title and hint.
    fn texts(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Luminance::SdrWhite => (
                "light_mode",
                "SDR white",
                "The brightness of white in ordinary content.",
            ),
            Luminance::SdrBlack => (
                "dark_mode",
                "SDR black",
                "The brightness of black in ordinary content.",
            ),
            Luminance::Peak => (
                "brightness_high",
                "Peak brightness",
                "The brightest the display gets; From EDID: as it reports.",
            ),
            Luminance::Average => (
                "brightness_medium",
                "Average brightness",
                "The brightest a whole frame gets on average.",
            ),
            Luminance::Minimum => (
                "brightness_low",
                "Minimum brightness",
                "The darkest the display gets; 0 is true black.",
            ),
        }
    }
}

/// A luminance of the output: the stored value, else the one the output reports, else HyperWM's default.
fn luminance_row(
    state: &Rc<State>,
    name: &str,
    monitor: &Memo<Option<Monitor>>,
    stored: &Memo<Option<MonitorRule>>,
    luminance: Luminance,
) -> RowItems {
    let params = luminance.params();
    let default = numeric_default(luminance.field(), params.min);
    let value = {
        let (monitor, stored) = (monitor.clone(), stored.clone());
        Memo::new(move || {
            rules::shown(
                stored.get().and_then(|rule| luminance.stored(&rule)),
                monitor.get().and_then(|monitor| luminance.live(&monitor)),
                default,
            )
        })
    };
    let (icon, title, hint) = luminance.texts();
    let (state_for_commit, name) = (state.clone(), name.to_owned());
    let slider = state.kit.log_slider(
        title,
        value,
        params,
        luminance.special(),
        ui::constant(true),
        Rc::new(move |nits| apply(&state_for_commit, &name, luminance.change(nits))),
    );
    slider_row(state, icon, title, hint, slider)
}

/// The transfer function of the output's SDR presets.
fn sdr_eotf_row(state: &Rc<State>, name: &str, stored: &Memo<Option<MonitorRule>>) -> RowItems {
    let default = monitor_field_default("sdr_eotf")
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default();
    let labels = ui::constant(
        rules::SDR_EOTFS
            .iter()
            .map(|(_, label)| (*label).to_owned())
            .collect::<Vec<_>>(),
    );
    let current = {
        let stored = stored.clone();
        Memo::new(move || {
            let value = stored
                .get()
                .and_then(|rule| rule.sdr_eotf)
                .unwrap_or_else(|| default.clone());
            rules::sdr_eotf_index(&value)
        })
    };
    let (state_for_pick, name) = (state.clone(), name.to_owned());
    dropdown_row_with_hint(
        state,
        "gradient",
        "SDR transfer function",
        ui::constant("Used while HDR is off.".to_owned()),
        labels,
        current,
        ui::constant(true),
        Rc::new(move |index| {
            if let Some((eotf, _)) = rules::SDR_EOTFS.get(index) {
                apply(&state_for_pick, &name, Change::SdrEotf((*eotf).to_owned()));
            }
        }),
    )
}

/// HDR support (`hdr`) or wide colour support: as the EDID says, or forced on or off.
fn support_row(
    state: &Rc<State>,
    name: &str,
    stored: &Memo<Option<MonitorRule>>,
    hdr: bool,
) -> RowItems {
    let field = if hdr {
        "supports_hdr"
    } else {
        "supports_wide_color"
    };
    let default = monitor_field_default(field)
        .as_ref()
        .and_then(hypertk::dconf::Variant::as_i64)
        .unwrap_or(0);
    let labels = ui::constant(
        rules::SUPPORT
            .iter()
            .map(|(_, label)| (*label).to_owned())
            .collect::<Vec<_>>(),
    );
    let current = {
        let stored = stored.clone();
        Memo::new(move || {
            let value = stored
                .get()
                .and_then(|rule| {
                    if hdr {
                        rule.supports_hdr
                    } else {
                        rule.supports_wide_color
                    }
                })
                .unwrap_or(default);
            Some(rules::support_index(value))
        })
    };
    let (icon, title, hint) = if hdr {
        (
            "hdr_strong",
            "HDR support",
            "Force it for a display whose EDID does not report HDR.",
        )
    } else {
        (
            "colorize",
            "Wide colour support",
            "BT.2020 colours, which HDR needs too.",
        )
    };
    let (state_for_pick, name) = (state.clone(), name.to_owned());
    dropdown_row_with_hint(
        state,
        icon,
        title,
        ui::constant(hint.to_owned()),
        labels,
        current,
        ui::constant(true),
        Rc::new(move |index| {
            if let Some((value, _)) = rules::SUPPORT.get(index) {
                let change = if hdr {
                    Change::SupportsHdr(*value)
                } else {
                    Change::SupportsWideColor(*value)
                };
                apply(&state_for_pick, &name, change);
            }
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::devices::testkit::monitor;

    #[test]
    fn a_display_is_named_by_make_and_model_else_by_its_connector() {
        let named = monitor("DP-1", "Acme Corp.", "Wide 27", 3840, 2160, 0, 0);
        assert_eq!(display_name(&named), "Acme Corp. Wide 27");
        let bare = monitor("DP-2", "", "", 1920, 1080, 0, 0);
        assert_eq!(display_name(&bare), "DP-2");
    }

    #[test]
    fn the_placed_rectangle_is_the_logical_size_at_the_position() {
        let mut output = monitor("DP-1", "", "", 3840, 2160, 100, -50);
        output.scale = 1.5;
        let rect = placed(&output);
        assert_eq!(
            (rect.x, rect.y, rect.width, rect.height),
            (100, -50, 2560, 1440)
        );
        output.transform = 1;
        let rect = placed(&output);
        assert_eq!((rect.width, rect.height), (1440, 2560));
    }

    #[test]
    fn ten_bits_and_hdr_are_read_from_the_outputs_state() {
        let mut output = monitor("DP-1", "", "", 1920, 1080, 0, 0);
        output.current_format = "XRGB8888".to_owned();
        assert!(!is_ten_bit(&output));
        output.current_format = "XBGR2101010".to_owned();
        assert!(is_ten_bit(&output));
        output.hardware_details.hdr = false;
        output.color_management_preset = "srgb".to_owned();
        assert!(!hdr_capable(&output, None));
        // An HDR block without BT.2020 colorimetry is not enough: HyperWM would resolve `hdr` to `srgb`.
        output.hardware_details.hdr = true;
        output.hardware_details.bt2020 = false;
        assert!(!hdr_capable(&output, None));
        output.hardware_details.bt2020 = true;
        assert!(hdr_capable(&output, None));
        // The stored rule's overrides win over the EDID, and HDR needs wide colour support as well (HyperWM's
        // `Monitor::supports_hdr`): forcing HDR on a display without BT.2020 is not enough, forcing both is.
        output.hardware_details.hdr = false;
        output.hardware_details.bt2020 = false;
        let forced = MonitorRule {
            output: "DP-1".to_owned(),
            supports_hdr: Some(1),
            ..MonitorRule::default()
        };
        assert!(!hdr_capable(&output, Some(&forced)));
        let both = MonitorRule {
            supports_wide_color: Some(1),
            ..forced.clone()
        };
        assert!(hdr_capable(&output, Some(&both)));
        // Forced off, a display that reports HDR cannot switch it on.
        output.hardware_details.hdr = true;
        output.hardware_details.bt2020 = true;
        for off in [
            MonitorRule {
                supports_hdr: Some(-1),
                ..forced.clone()
            },
            MonitorRule {
                supports_hdr: None,
                supports_wide_color: Some(-1),
                ..forced.clone()
            },
        ] {
            assert!(!hdr_capable(&output, Some(&off)), "{off:?}");
        }
        // Anything but 1 and -1 follows the EDID.
        let other = MonitorRule {
            supports_hdr: Some(0),
            supports_wide_color: Some(2),
            ..forced.clone()
        };
        assert!(hdr_capable(&output, Some(&other)));
        // An output in an HDR preset is on, and can be switched off; `hdredid` counts as HDR.
        for preset in ["hdr", "hdredid"] {
            output.color_management_preset = preset.to_owned();
            assert!(hdr_on(&output), "{preset}");
            assert!(hdr_capable(&output, None), "{preset}");
        }
        output.color_management_preset = "edid".to_owned();
        assert!(!hdr_on(&output));
    }

    #[test]
    fn the_mirrored_output_is_found_by_the_id_in_mirror_of() {
        let first = monitor("DP-1", "", "", 1920, 1080, 0, 0);
        let mut second = monitor("DP-2", "", "", 1920, 1080, 0, 0);
        second.id = 1;
        second.mirror_of = "0".to_owned();
        let all = [first.clone(), second.clone()];
        assert_eq!(mirror_target(&second, &all), Some("DP-1"));
        assert_eq!(mirror_target(&first, &all), None);
        second.mirror_of = "9".to_owned();
        assert_eq!(mirror_target(&second, &all), None);
    }

    #[test]
    fn the_running_mode_is_listed_even_when_the_compositor_does_not_offer_it() {
        // A virtual output runs 1280 x 720 and offers 1920 x 1080 only.
        let mut output = monitor("HTK-1", "", "", 1280, 720, 0, 0);
        output.available_modes = vec!["1920x1080@60.00Hz".to_owned()];
        output.refresh_rate = 60.0;
        let modes = all_modes(&output);
        assert_eq!(model::sizes(&modes), [(1920, 1080), (1280, 720)]);
        // A running mode that is offered (59.997 against 59.99) is not added twice.
        let mut offered = monitor("DP-1", "", "", 3840, 2160, 0, 0);
        offered.available_modes = vec!["3840x2160@59.99Hz".to_owned()];
        offered.refresh_rate = 59.997;
        assert_eq!(all_modes(&offered).len(), 1);
    }

    #[test]
    fn the_variable_refresh_labels_cover_the_rules_range() {
        let values: Vec<i64> = VRR_LABELS.iter().map(|(value, _)| *value).collect();
        assert_eq!(values, [-1, 0, 1, 2, 3]);
    }

    #[test]
    fn rates_are_found_within_a_tolerance() {
        assert_eq!(index_near(&[144.0, 59.95], 59.9501, 0.05), Some(1));
        assert_eq!(index_near(&[144.0], 60.0, 0.05), None);
    }
}
