// hyper-shell, no QML counterpart: a Material 3 slider with its value label for a ranged number (docs/SETTINGS.md section 9.4).
//
// Owner: settings-core.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use hypertk::a11y::{NumericValue, Role};
use hypertk::core::geom::Color;
use hypertk::focus::is_press;
use hypertk::input::{CursorShape, Keysym};
use hypertk::{HAlign, HoverHandler, Item, Memo, PointHandler, Prop, Rectangle, VAlign};

use super::{
    Control, ControlContext, NumberParams, Placement, format_number, number_of, number_variant,
    snap,
};
use crate::style;
use crate::theme::{Theme, roles};

/// While dragging, writes are at most this often (docs/SETTINGS.md section 6.3); the release always writes.
pub const DRAG_WRITE_INTERVAL: Duration = Duration::from_millis(100);
/// The value label's width at the slider's end (dp).
const LABEL_WIDTH: f32 = 64.0;

/// A Material 3 slider with its value label for a ranged number.
pub struct SliderControl {
    root: Item,
    track: Item,
    text: Memo<String>,
}

impl SliderControl {
    /// Builds the control on the context's key.
    pub fn new(context: &ControlContext, params: NumberParams) -> Rc<SliderControl> {
        let kit = context.kit();
        let root = Item::new();
        {
            let enabled = context.enabled.clone();
            root.enabled.bind(move || enabled.get());
        }
        kit.bind_px(&root.implicit_height, 48.0);
        kit.bind_px(&root.implicit_width, 240.0);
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
            let (shown, params) = (shown.clone(), params.clone());
            Memo::new(move || {
                let span = params.max - params.min;
                if span > 0.0 {
                    (((shown.get() - params.min) / span).clamp(0.0, 1.0)) as f32
                } else {
                    0.0
                }
            })
        };
        let text = {
            let (shown, params) = (shown.clone(), params.clone());
            Memo::new(move || format_number(shown.get(), &params))
        };

        // The track area: the row less the value label at the end.
        let track = Item::new();
        root.add_child(&track);
        {
            let (width, label) = (root.width.clone(), kit.px(LABEL_WIDTH + 8.0));
            track
                .width
                .bind(move || (width.get() - label.get()).max(0.0));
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
            let height = bar.height.clone();
            bar.radius.bind(move || height.get() / 2.0);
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
        kit.bind_px(&handle.radius, 2.0);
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
        kit.bind_px(&ring.radius, 4.0);
        {
            let focus = root.active_focus();
            ring.visible.bind(move || focus.get());
        }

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

        // Writing: the key's type, snapped to the step.
        let write: Rc<dyn Fn(f64)> = {
            let key = context.value.clone();
            Rc::new(move |number| {
                if let Some(variant) = number_variant(key.info(), number) {
                    let _ = key.set(variant);
                }
            })
        };
        let value_at = {
            let (track, params, handle_width) =
                (track.clone(), params.clone(), handle_width.clone());
            move |x: f32| -> f64 {
                let usable = (track.width.get_untracked() - handle_width.get_untracked()).max(1.0);
                let fraction = ((x - handle_width.get_untracked() / 2.0) / usable).clamp(0.0, 1.0);
                snap(
                    params.min + f64::from(fraction) * (params.max - params.min),
                    &params,
                )
            }
        };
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
                    write(value);
                    last_write.set(Some(point.time));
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
                    if due {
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
            let (stored, params, write, enabled) = (
                stored.clone(),
                params.clone(),
                write.clone(),
                context.enabled.clone(),
            );
            root.on_key(move |event| {
                let current = stored.get_untracked();
                let target = match event.keysym {
                    Keysym::RIGHT | Keysym::UP => current + params.step,
                    Keysym::LEFT | Keysym::DOWN => current - params.step,
                    Keysym::PAGE_UP => current + 10.0 * params.step,
                    Keysym::PAGE_DOWN => current - 10.0 * params.step,
                    Keysym::HOME => params.min,
                    Keysym::END => params.max,
                    _ => return false,
                };
                if is_press(event) && enabled.get_untracked() {
                    write(snap(target, &params));
                }
                true
            })
            .detach();
        }
        let accessible = root.accessible();
        accessible.role.set(Role::Slider);
        accessible.name.set(context.label.clone());
        {
            let (shown, params) = (shown.clone(), params.clone());
            accessible.numeric.bind(move || {
                Some(NumericValue {
                    value: shown.get(),
                    min: Some(params.min),
                    max: Some(params.max),
                    step: Some(params.step),
                })
            });
        }
        {
            let text = text.clone();
            accessible.value.bind(move || Some(text.get()));
        }
        Rc::new(SliderControl { root, track, text })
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
        vec![("track", self.track.clone())]
    }
}
