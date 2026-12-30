// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/Widgets/SettingsSliderRow.qml (and SettingsSliderControl.qml, DCommon/Widgets/DSlider.qml)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: the slider of a ranged number with its value label; dragging writes at most every 100 ms and on release. Kept from the build of 26 December (its slider.rs).
// The logarithmic slider (`ControlKind::LogSlider`) is ours: the same track and handle on a logarithmic scale
// (`log_scale.rs`) with a number field at the end instead of the label (DMS has no such slider); the kit's sliders for
// an output's monitor rule write when a drag ends instead of while it lasts.
//
// Owner: settings-core.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use hypertk::a11y::{NumericValue, Role};
use hypertk::core::geom::Color;
use hypertk::focus::is_press;
use hypertk::input::{CursorShape, Keysym};
use hypertk::text::Weight;
use hypertk::{HAlign, HoverHandler, Item, Memo, PointHandler, Prop, Rectangle, VAlign};

use super::log_scale::LogScale;
use super::{
    Control, ControlContext, NumberParams, Placement, SpecialValue, format_number, number_of,
    number_variant, snap,
};
use crate::style;
use crate::theme::{Theme, roles};

/// While dragging, writes are at most this often (docs/SETTINGS.md section 6.3); the release always writes.
pub const DRAG_WRITE_INTERVAL: Duration = Duration::from_millis(100);
/// The value label's width at the slider's end (dp).
const LABEL_WIDTH: f32 = 64.0;
/// The number field's width at a logarithmic slider's end (dp): `0.0005 nits` and `From EDID` fit.
const FIELD_WIDTH: f32 = 120.0;
/// A logarithmic slider's natural width (dp): its track, the gap and the field.
const LOG_WIDTH: f32 = 320.0;

/// How a slider maps its track to its values, and what it shows at its end.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Scale {
    /// Even steps from the minimum to the maximum; the value label at the end (`DSlider`).
    Linear,
    /// A logarithmic track; a number field at the end.
    Log(LogScale),
}

impl Scale {
    /// The value's place on the track, 0 to 1.
    fn fraction(&self, value: f64, params: &NumberParams) -> f32 {
        match self {
            Scale::Linear => {
                let span = params.max - params.min;
                if span > 0.0 {
                    (((value - params.min) / span).clamp(0.0, 1.0)) as f32
                } else {
                    0.0
                }
            }
            Scale::Log(scale) => scale.fraction(value) as f32,
        }
    }

    /// The value at a place of the track, 0 to 1.
    fn value_at(&self, fraction: f64, params: &NumberParams) -> f64 {
        match self {
            Scale::Linear => snap(params.min + fraction * (params.max - params.min), params),
            Scale::Log(scale) => scale.value_at(fraction),
        }
    }

    /// The value `steps` key presses from `value` (negative: down).
    fn stepped(&self, value: f64, steps: f64, params: &NumberParams) -> f64 {
        match self {
            Scale::Linear => snap(value + steps * params.step, params),
            Scale::Log(scale) => scale.stepped(value, steps),
        }
    }

    /// The value at the track's start (Home): the minimum, or a logarithmic slider's special value.
    pub(crate) fn first(&self, params: &NumberParams) -> f64 {
        match self {
            Scale::Linear => params.min,
            Scale::Log(scale) => scale.first(),
        }
    }

    /// The value as text (the label, the field and the accessible value).
    fn text(&self, value: f64, params: &NumberParams) -> String {
        match self {
            Scale::Linear => format_number(value, params),
            Scale::Log(scale) => scale.text(value),
        }
    }
}

/// When a slider writes its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Commit {
    /// While dragging (at most every [`DRAG_WRITE_INTERVAL`]) and on release.
    Live,
    /// When the drag ends, never while it lasts (key presses and typed numbers write at once).
    OnRelease,
}

/// A Material 3 slider with its value label for a ranged number, or with a number field on a logarithmic track.
pub struct SliderControl {
    root: Item,
    track: Item,
    field: Option<Item>,
    text: Memo<String>,
}

impl SliderControl {
    /// Builds the control on the context's key.
    pub fn new(context: &ControlContext, params: NumberParams) -> Rc<SliderControl> {
        SliderControl::build(context, params, Scale::Linear, Commit::Live)
    }

    /// Builds the logarithmic slider with its number field on the context's key (`ControlKind::LogSlider`).
    pub fn logarithmic(
        context: &ControlContext,
        params: NumberParams,
        special: Option<SpecialValue>,
    ) -> Rc<SliderControl> {
        let scale = Scale::Log(LogScale::new(params.clone(), special));
        SliderControl::build(context, params, scale, Commit::Live)
    }

    /// Builds a slider on its scale, writing as `commit` says.
    pub(crate) fn build(
        context: &ControlContext,
        params: NumberParams,
        scale: Scale,
        commit: Commit,
    ) -> Rc<SliderControl> {
        let kit = context.parts();
        let logarithmic = matches!(scale, Scale::Log(_));
        let root = Item::new();
        {
            let enabled = context.enabled.clone();
            root.enabled.bind(move || enabled.get());
        }
        kit.bind_px(&root.implicit_height, 48.0);
        kit.bind_px(
            &root.implicit_width,
            if logarithmic { LOG_WIDTH } else { 240.0 },
        );
        let stored = {
            let value = context.value.value();
            Memo::new(move || number_of(&value.get()).unwrap_or(0.0))
        };
        // The value shown: the dragged one while dragging, else the key's.
        let preview: Prop<Option<f64>> = Prop::new(None);
        let shown = {
            let (stored, preview) = (stored.clone(), preview.clone());
            Memo::new(move || preview.get().unwrap_or_else(|| stored.get()))
        };
        let fraction = {
            let (shown, params, scale) = (shown.clone(), params.clone(), scale.clone());
            Memo::new(move || scale.fraction(shown.get(), &params))
        };
        let text = {
            let (shown, params, scale) = (shown.clone(), params.clone(), scale.clone());
            Memo::new(move || scale.text(shown.get(), &params))
        };
        let end_width = if logarithmic {
            FIELD_WIDTH
        } else {
            LABEL_WIDTH
        };

        // The track area: the row less the value label or the field at the end.
        let track = Item::new();
        root.add_child(&track);
        {
            let (width, end) = (root.width.clone(), kit.px(end_width + 8.0));
            track.width.bind(move || (width.get() - end.get()).max(0.0));
        }
        {
            let height = root.height.clone();
            track.height.bind(move || height.get());
        }
        let handle_width = kit.px(style::SLIDER_HANDLE.0);
        let gap = kit.px(6.0);
        // The handle's centre: half a handle in from both ends.
        let center = {
            let (width, fraction, handle_width) =
                (track.width.clone(), fraction.clone(), handle_width.clone());
            Memo::new(move || {
                let usable = (width.get() - handle_width.get()).max(0.0);
                handle_width.get() / 2.0 + usable * fraction.get()
            })
        };
        let bar_height = kit.px(style::SLIDER_TRACK);
        let active = Rectangle::new();
        let inactive = Rectangle::new();
        for (bar, role) in [
            (&active, roles::PRIMARY),
            (&inactive, roles::SECONDARY_CONTAINER),
        ] {
            track.add_child(bar);
            {
                let height = bar_height.clone();
                bar.height.bind(move || height.get());
            }
            bar.anchors().vertical_center(Some(track.vertical_center()));
            let (color, enabled, muted) = (
                kit.theme.color(role),
                context.enabled.clone(),
                kit.theme.color(roles::ON_SURFACE),
            );
            bar.color.bind(move || {
                if enabled.get() {
                    color.get()
                } else {
                    Theme::with_alpha(muted.get(), style::DISABLED_CONTAINER)
                }
            });
            kit.bind_pill(bar);
        }
        {
            let (center, handle_width, gap) = (center.clone(), handle_width.clone(), gap.clone());
            active
                .width
                .bind(move || (center.get() - handle_width.get() / 2.0 - gap.get()).max(0.0));
        }
        {
            let (center, handle_width, gap) = (center.clone(), handle_width.clone(), gap.clone());
            inactive
                .x
                .bind(move || center.get() + handle_width.get() / 2.0 + gap.get());
        }
        {
            let (x, width) = (inactive.x.clone(), track.width.clone());
            inactive
                .width
                .bind(move || (width.get() - x.get()).max(0.0));
        }
        let handle = Rectangle::new();
        track.add_child(&handle);
        {
            let handle_width = handle_width.clone();
            handle.width.bind(move || handle_width.get());
        }
        kit.bind_px(&handle.height, style::SLIDER_HANDLE.1);
        handle
            .anchors()
            .vertical_center(Some(track.vertical_center()));
        {
            let (center, width) = (center.clone(), handle.width.clone());
            handle.x.bind(move || center.get() - width.get() / 2.0);
        }
        kit.bind_shape(&handle, 2.0);
        {
            let (color, enabled, muted) = (
                kit.theme.color(roles::PRIMARY),
                context.enabled.clone(),
                kit.theme.color(roles::ON_SURFACE),
            );
            handle.color.bind(move || {
                if enabled.get() {
                    color.get()
                } else {
                    Theme::with_alpha(muted.get(), style::DISABLED_CONTENT)
                }
            });
        }
        // The focus ring around the handle.
        let ring = Rectangle::new();
        track.add_child(&ring);
        ring.color.set(Color::TRANSPARENT);
        {
            let (x, width, two) = (handle.x.clone(), handle.width.clone(), kit.px(3.0));
            ring.x.bind(move || x.get() - two.get());
            let (width2, two2) = (width.clone(), kit.px(3.0));
            ring.width.bind(move || width2.get() + 2.0 * two2.get());
        }
        {
            let (height, three) = (handle.height.clone(), kit.px(3.0));
            ring.height.bind(move || height.get() + 2.0 * three.get());
        }
        ring.anchors()
            .vertical_center(Some(track.vertical_center()));
        kit.bind_px(&ring.border_width, 2.0);
        kit.bind_color(&ring.border_color, roles::SECONDARY, None);
        kit.bind_shape(&ring, 4.0);
        {
            let focus = root.active_focus();
            ring.visible.bind(move || focus.get());
        }

        // Writing: the key's type, snapped to the step.
        let write: Rc<dyn Fn(f64)> = {
            let key = context.value.clone();
            Rc::new(move |number| {
                if let Some(variant) = number_variant(key.info(), number) {
                    let _ = key.set(variant);
                }
            })
        };

        // The end: the value label, or the number field of a logarithmic slider.
        let field = if logarithmic {
            let field = kit.field(false, None);
            root.add_child(&field.item);
            field.input.horizontal_alignment.set(HAlign::Center);
            field
                .input
                .font_weight
                .set(Weight(style::LABEL_DRAWN_WEIGHT));
            kit.bind_px(&field.frame.width, FIELD_WIDTH);
            {
                let (width, own) = (root.width.clone(), field.item.width.clone());
                field.item.x.bind(move || width.get() - own.get());
            }
            {
                let (height, own) = (root.height.clone(), field.item.height.clone());
                field
                    .item
                    .y
                    .bind(move || ((height.get() - own.get()) / 2.0).round());
            }
            {
                let enabled = context.enabled.clone();
                field.input.read_only.bind(move || !enabled.get());
            }
            field.input.accessible().name.set(context.label.clone());
            // The text follows the value while the field is not being edited.
            let input = field.input.clone();
            {
                let (shown, params, scale, input) =
                    (shown.clone(), params.clone(), scale.clone(), input.clone());
                let focus = input.active_focus();
                field.item.scope().effect(move || {
                    let text = scale.text(shown.get(), &params);
                    if !focus.get() {
                        input.text.set(text);
                    }
                });
            }
            if let Scale::Log(log) = &scale {
                let (log, stored, write, text) = (
                    log.clone(),
                    stored.clone(),
                    write.clone(),
                    input.text.clone(),
                );
                input
                    .editing_finished
                    .connect(move |()| {
                        if let Some(number) = log.parse(&text.get_untracked())
                            && number != stored.get_untracked()
                        {
                            write(number);
                        }
                        text.set(log.text(stored.get_untracked()));
                    })
                    .detach();
            }
            Some(field.item.clone())
        } else {
            let label = kit.text(style::LABEL_LARGE, roles::ON_SURFACE_VARIANT, "");
            root.add_child(&label);
            label.horizontal_alignment.set(HAlign::Right);
            label.vertical_alignment.set(VAlign::Center);
            {
                let text = text.clone();
                label.text.bind(move || text.get());
            }
            kit.bind_px(&label.width, LABEL_WIDTH);
            {
                let (width, own) = (root.width.clone(), label.width.clone());
                label.x.bind(move || width.get() - own.get());
            }
            {
                let height = root.height.clone();
                label.height.bind(move || height.get());
            }
            None
        };

        let value_at = {
            let (track, params, handle_width, scale) = (
                track.clone(),
                params.clone(),
                handle_width.clone(),
                scale.clone(),
            );
            move |x: f32| -> f64 {
                let usable = (track.width.get_untracked() - handle_width.get_untracked()).max(1.0);
                let fraction = ((x - handle_width.get_untracked() / 2.0) / usable).clamp(0.0, 1.0);
                scale.value_at(f64::from(fraction), &params)
            }
        };
        let live = commit == Commit::Live;
        let pointer = PointHandler::new(&track);
        pointer.exclusive.set(true);
        let hover = HoverHandler::new(&track);
        hover.cursor_shape.set(Some(CursorShape::Pointer));
        let last_write: Rc<Cell<Option<Duration>>> = Rc::new(Cell::new(None));
        {
            let (preview, write, value_at, last_write, root) = (
                preview.clone(),
                write.clone(),
                value_at.clone(),
                last_write.clone(),
                root.downgrade(),
            );
            pointer
                .pressed
                .connect(move |point| {
                    if let Some(root) = root.upgrade() {
                        root.force_active_focus();
                    }
                    let value = value_at(point.position.x);
                    preview.set(Some(value));
                    if live {
                        write(value);
                        last_write.set(Some(point.time));
                    }
                })
                .detach();
        }
        {
            let (preview, write, value_at, last_write) = (
                preview.clone(),
                write.clone(),
                value_at.clone(),
                last_write.clone(),
            );
            pointer
                .moved
                .connect(move |point| {
                    let value = value_at(point.position.x);
                    preview.set(Some(value));
                    let due = last_write
                        .get()
                        .is_none_or(|last| point.time.saturating_sub(last) >= DRAG_WRITE_INTERVAL);
                    if live && due {
                        write(value);
                        last_write.set(Some(point.time));
                    }
                })
                .detach();
        }
        {
            let (preview, write, value_at, last_write) = (
                preview.clone(),
                write.clone(),
                value_at.clone(),
                last_write.clone(),
            );
            pointer
                .released
                .connect(move |point| {
                    write(value_at(point.position.x));
                    preview.set(None);
                    last_write.set(None);
                })
                .detach();
        }
        {
            let preview = preview.clone();
            pointer
                .canceled
                .connect(move |()| preview.set(None))
                .detach();
        }

        // Keys: arrows one step, PageUp/PageDown ten, Home/End the ends.
        root.active_focus_on_tab().set(true);
        {
            let (stored, params, write, enabled, scale) = (
                stored.clone(),
                params.clone(),
                write.clone(),
                context.enabled.clone(),
                scale.clone(),
            );
            root.on_key(move |event| {
                let current = stored.get_untracked();
                let target = match event.keysym {
                    Keysym::RIGHT | Keysym::UP => scale.stepped(current, 1.0, &params),
                    Keysym::LEFT | Keysym::DOWN => scale.stepped(current, -1.0, &params),
                    Keysym::PAGE_UP => scale.stepped(current, 10.0, &params),
                    Keysym::PAGE_DOWN => scale.stepped(current, -10.0, &params),
                    Keysym::HOME => scale.first(&params),
                    Keysym::END => params.max,
                    _ => return false,
                };
                if is_press(event) && enabled.get_untracked() {
                    write(target);
                }
                true
            })
            .detach();
        }
        let accessible = root.accessible();
        accessible.role.set(Role::Slider);
        accessible.name.set(context.label.clone());
        {
            let (shown, params, low) = (shown.clone(), params.clone(), scale.first(&params));
            accessible.numeric.bind(move || {
                Some(NumericValue {
                    value: shown.get(),
                    min: Some(low.min(params.min)),
                    max: Some(params.max),
                    step: Some(params.step),
                })
            });
        }
        {
            let text = text.clone();
            accessible.value.bind(move || Some(text.get()));
        }
        Rc::new(SliderControl {
            root,
            track,
            field,
            text,
        })
    }
}

impl Control for SliderControl {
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
        let mut parts = vec![("track", self.track.clone())];
        if let Some(field) = &self.field {
            parts.push(("field", field.clone()));
        }
        parts
    }
}
