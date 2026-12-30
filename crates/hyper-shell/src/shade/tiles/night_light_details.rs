// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/NightLightDetails.qml
// See LICENSES/Apache-2.0.txt.
//
// Night Light's details, after Android's Night Light settings (NightDisplaySettings: the intensity and the schedule
// "None", "Turns on at custom time" with its start and end times) and DMS's night mode settings (a temperature slider
// from 1000 to 6000 K in steps of 100). The changes go to the settings; Core/NightLight passes them on while the light
// is on.
//
// PORT: the Loader is made at once (QsDetailsHost gives the profile with `DetailsArgs`). The MouseArea of the slider is
// an exclusive `PointHandler` (with `preventStealing`'s effect) and a `HoverHandler` for the cursor; the WheelHandlers
// take mice and touchpads (`angleDelta.y || angleDelta.x`, a touchpad's angle as Qt's Wayland plugin makes it from its
// pixels). `Keys.on*Pressed` are key handlers; `Accessible.*` the
// items' accessible properties. The `OptionRow` the three details files define is option_row.rs, the `SectionLabel`
// and `TimeRow` components are private types here.
//
// Owner: p2-tiles-display.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use hyper_shell_logic::core::night_light::{self as night, Schedule};
use hypertk::a11y::Role;
use hypertk::core::geom::Color;
use hypertk::focus::is_press;
use hypertk::input::{CursorShape, DeviceClass, DeviceSet, Keysym};
use hypertk::text::Elide;
use hypertk::{
    Column, HAlign, HoverHandler, Item, Memo, PointHandler, Prop, Rectangle, Text, Timer,
    WheelHandler,
};
use serde_json::json;

use crate::context::Shell;
use crate::core::night_light::NightLight;
use crate::core::screen_profile::ScreenProfile;
use crate::shade::tiles::night_light_tile::time_label;
use crate::shade::tiles::qs_tile_def::{DetailsArgs, DetailsFactory, TileDetailsView};
use crate::widgets::icon;
use crate::widgets::round_icon_button::RoundIconButton;

pub(crate) mod option_row;

use option_row::OptionRow;

/// How long the wheel rests before its steps are saved.
const WHEEL_REST: Duration = Duration::from_millis(300);

/// `schedules`.
const SCHEDULES: [(Schedule, &str); 2] = [
    (Schedule::Manual, "None"),
    (Schedule::Custom, "Turns on at custom time"),
];

/// NightLightDetails.qml: the tile's details under QsDetailsHost's title row.
#[allow(
    dead_code,
    reason = "the parts are kept with the view and read by the unit tests"
)]
pub struct NightLightDetails {
    pub item: Item,
    /// `tile`, `profile`, `maxListHeight`.
    pub args: DetailsArgs,
    temperature_label: Rc<SectionLabel>,
    schedule_label: Rc<SectionLabel>,
    slider: Rc<TemperatureSlider>,
    rows: Vec<Rc<OptionRow>>,
    start: Rc<TimeRow>,
    end: Rc<TimeRow>,
}

/// `shifted(time, minutes)`: a time moved by `minutes`, around the clock.
pub(crate) fn shifted(time: &str, minutes: i64) -> String {
    let total = ((night::minutes_of(time) as i64 + minutes) % 1440 + 1440) % 1440;
    format!("{:02}:{:02}", total / 60, total % 60)
}

impl NightLightDetails {
    pub fn new(args: &DetailsArgs) -> Rc<NightLightDetails> {
        let shell = args.shell.clone();
        let profile = args.profile.clone();
        let light = shell.night_light();
        let item = Item::new();
        let column = Column::new();
        item.add_child(&column);
        {
            let width = item.width.clone();
            column.width.bind(move || width.get());
        }
        {
            let profile = profile.clone();
            column.spacing.bind(move || profile.dp(2.0) as f32);
        }
        {
            let height = column.implicit_height.clone();
            item.implicit_height.bind(move || height.get());
        }
        let full_width = |child: &Item| {
            let width = column.width.clone();
            child.width.bind(move || width.get());
        };

        let slider = TemperatureSlider::new(&shell, &profile, &light);
        let temperature_label = SectionLabel::new(&shell, &profile);
        temperature_label
            .label
            .text
            .set("Color temperature".to_owned());
        {
            let shown = slider.shown.clone();
            temperature_label
                .value
                .text
                .bind(move || format!("{} K", js_number(shown.get())));
        }
        column.add_child(&temperature_label.item);
        full_width(&temperature_label.item);
        column.add_child(&slider.item);
        full_width(&slider.item);

        let schedule_label = SectionLabel::new(&shell, &profile);
        schedule_label.label.text.set("Schedule".to_owned());
        column.add_child(&schedule_label.item);
        full_width(&schedule_label.item);

        let rows: Vec<Rc<OptionRow>> = SCHEDULES
            .iter()
            .enumerate()
            .map(|(index, (schedule, title))| {
                let row = OptionRow::new(&shell, &profile);
                row.title.set((*title).to_owned());
                {
                    let (light, name) = (light.clone(), schedule.name());
                    row.selected.bind(move || light.schedule.get() == name);
                }
                row.first.set(index == 0);
                {
                    let light = light.clone();
                    let last = index == SCHEDULES.len() - 1;
                    row.last
                        .bind(move || last && light.schedule.get() != "custom");
                }
                {
                    let (light, schedule) = (light.clone(), *schedule);
                    row.clicked
                        .connect(move |_| light.update(&|value| value.schedule = schedule))
                        .detach();
                }
                column.add_child(&row.item);
                full_width(&row.item);
                row
            })
            .collect();

        // Android's start and end time rows, as steppers of 15 minutes (a finger needs no keyboard for them).
        let time_row = |title: &str, last: bool, start: bool| {
            let row = TimeRow::new(&shell, &profile);
            {
                let light = light.clone();
                row.item
                    .visible
                    .bind(move || light.schedule.get() == "custom");
            }
            row.title.set(title.to_owned());
            row.last.set(last);
            {
                let light = light.clone();
                row.time.bind(move || {
                    light.settings.with(|value| {
                        if start {
                            value.start.clone()
                        } else {
                            value.end.clone()
                        }
                    })
                });
            }
            {
                let light = light.clone();
                row.shift
                    .connect(move |&minutes| {
                        let current = light.settings.get_untracked();
                        let time =
                            shifted(if start { &current.start } else { &current.end }, minutes);
                        light.update(&|value| {
                            if start {
                                value.start = time.clone();
                            } else {
                                value.end = time.clone();
                            }
                        });
                    })
                    .detach();
            }
            column.add_child(&row.item);
            full_width(&row.item);
            row
        };
        let start = time_row("Start time", false, true);
        let end = time_row("End time", true, false);

        Rc::new(NightLightDetails {
            item,
            args: args.clone(),
            temperature_label,
            schedule_label,
            slider,
            rows,
            start,
            end,
        })
    }
}

impl TileDetailsView for NightLightDetails {
    fn item(&self) -> &Item {
        &self.item
    }
}

/// The tile's `details` factory.
pub fn factory() -> DetailsFactory {
    Rc::new(|args: &DetailsArgs| NightLightDetails::new(args) as Rc<dyn TileDetailsView>)
}

/// QML's `angleDelta.y || angleDelta.x` of a HyperTK wheel event (eighths of a degree, positive upwards or to the left;
/// Qt keeps natural scrolling's signs): a wheel's notches, else a touchpad's pixels times 12, as Qt's Wayland plugin
/// makes them (the conversion recents_window.rs documents).
fn qt_wheel_delta(event: &hypertk::handlers::WheelEvent) -> f64 {
    let (mut x, mut y) = if event.angle_delta != (0, 0) {
        (
            -f64::from(event.angle_delta.0),
            f64::from(event.angle_delta.1),
        )
    } else {
        (
            -12.0 * f64::from(event.pixel_delta.x),
            12.0 * f64::from(event.pixel_delta.y),
        )
    };
    if event.inverted {
        x = -x;
        y = -y;
    }
    if y != 0.0 { y } else { x }
}

/// A whole kelvin value as JS prints a number.
fn js_number(value: f64) -> String {
    hyper_shell_logic::js::number_to_string(value)
}

/// `SectionLabel`: a section's title with an optional value at the end.
struct SectionLabel {
    item: Item,
    label: Text,
    value: Text,
}

impl SectionLabel {
    fn new(shell: &Shell, profile: &Rc<ScreenProfile>) -> Rc<SectionLabel> {
        let theme = shell.theme.clone();
        let item = Item::new();
        {
            let profile = profile.clone();
            item.height.bind(move || profile.dp(40.0) as f32);
        }
        let label = icon::text(shell);
        item.add_child(&label);
        label.anchors().left(Some(item.left()));
        {
            let profile = profile.clone();
            label
                .anchors()
                .left_margin
                .bind(move || profile.group_radius(false) as f32);
        }
        label.anchors().bottom(Some(item.bottom()));
        {
            let profile = profile.clone();
            label
                .anchors()
                .bottom_margin
                .bind(move || profile.dp(8.0) as f32);
        }
        {
            let theme = theme.clone();
            label.color.bind(move || theme.surface_variant_text.get());
        }
        {
            let profile = profile.clone();
            label
                .font_size
                .bind(move || icon::pixel_size(profile.dp(14.0)));
        }
        label.font_weight.set(icon::MEDIUM);
        let value = icon::text(shell);
        item.add_child(&value);
        value.anchors().right(Some(item.right()));
        {
            let profile = profile.clone();
            value
                .anchors()
                .right_margin
                .bind(move || profile.group_radius(false) as f32);
        }
        value.anchors().baseline(Some(label.baseline()));
        {
            let theme = theme.clone();
            value.color.bind(move || theme.surface_variant_text.get());
        }
        {
            let profile = profile.clone();
            value
                .font_size
                .bind(move || icon::pixel_size(profile.dp(14.0)));
        }
        Rc::new(SectionLabel { item, label, value })
    }
}

/// `TemperatureSlider`: the temperature, warm at the start: a thick track filled with the primary colour up to a thin
/// thumb, like the shade's sliders (QsSlider); dragged, clicked, wheeled or stepped with the arrow keys. It shows the
/// value while dragged and saves it when let go.
pub(crate) struct TemperatureSlider {
    pub item: Item,
    /// `dragged`: the value shown while dragged or wheeled, -1 for none.
    pub dragged: Prop<f64>,
    /// `shown`.
    pub shown: Memo<f64>,
    /// `thumbX`.
    #[allow(dead_code, reason = "read by the unit tests")]
    pub thumb_x: Memo<f64>,
    light: Rc<NightLight>,
    thumb_width: Memo<f64>,
    travel: Memo<f64>,
    _parts: Vec<Rectangle>,
    _area: PointHandler,
    _hover: HoverHandler,
    _wheel: WheelHandler,
    _rest: Timer,
}

impl TemperatureSlider {
    fn new(
        shell: &Shell,
        profile: &Rc<ScreenProfile>,
        light: &Rc<NightLight>,
    ) -> Rc<TemperatureSlider> {
        let theme = shell.theme.clone();
        let item = Item::new();
        let dragged = Prop::new(-1.0_f64);
        let shown = {
            let (dragged, light) = (dragged.clone(), light.clone());
            Memo::new(move || {
                let dragged = dragged.get();
                if dragged >= 0.0 {
                    dragged
                } else {
                    light.settings.with(|value| value.temperature)
                }
            })
        };
        let fraction = {
            let shown = shown.clone();
            Memo::new(move || {
                (shown.get() - night::MIN_TEMPERATURE)
                    / (night::MAX_TEMPERATURE - night::MIN_TEMPERATURE)
            })
        };
        let track_height = {
            let profile = profile.clone();
            Memo::new(move || profile.dp(32.0))
        };
        let thumb_width = {
            let profile = profile.clone();
            Memo::new(move || profile.dp(4.0))
        };
        let travel = {
            let (width, thumb_width) = (item.width.clone(), thumb_width.clone());
            Memo::new(move || (f64::from(width.get()) - thumb_width.get()).max(1.0))
        };
        let thumb_x = {
            let (fraction, travel) = (fraction.clone(), travel.clone());
            Memo::new(move || fraction.get() * travel.get())
        };
        {
            let profile = profile.clone();
            item.height.bind(move || profile.dp(56.0) as f32);
        }
        item.active_focus_on_tab().set(true);
        let accessible = item.accessible();
        accessible.role.set(Role::Slider);
        accessible.name.set("Color temperature".to_owned());
        {
            let shown = shown.clone();
            accessible
                .description
                .bind(move || format!("{} K", js_number(shown.get())));
        }

        let active = Rectangle::new();
        item.add_child(&active);
        active
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        {
            let (track_height, thumb_x, profile) =
                (track_height.clone(), thumb_x.clone(), profile.clone());
            active
                .width
                .bind(move || track_height.get().max(thumb_x.get() - profile.dp(4.0)) as f32);
        }
        {
            let track_height = track_height.clone();
            active.height.bind(move || track_height.get() as f32);
        }
        {
            let theme = theme.clone();
            active.color.bind(move || theme.primary.get());
        }
        {
            let half = {
                let (track_height, profile) = (track_height.clone(), profile.clone());
                move || profile.pill(track_height.get()) as f32
            };
            let small = {
                let profile = profile.clone();
                move || profile.group_radius(false) as f32
            };
            active.top_left_radius.bind(half.clone());
            active.bottom_left_radius.bind(half);
            active.top_right_radius.bind(small.clone());
            active.bottom_right_radius.bind(small);
        }

        let rest = Rectangle::new();
        item.add_child(&rest);
        rest.anchors().vertical_center(Some(item.vertical_center()));
        {
            let (thumb_x, thumb_width, profile) =
                (thumb_x.clone(), thumb_width.clone(), profile.clone());
            rest.x
                .bind(move || (thumb_x.get() + thumb_width.get() + profile.dp(4.0)) as f32);
        }
        {
            let (width, x) = (item.width.clone(), rest.x.clone());
            rest.width.bind(move || (width.get() - x.get()).max(0.0));
        }
        {
            let track_height = track_height.clone();
            rest.height.bind(move || track_height.get() as f32);
        }
        {
            let theme = theme.clone();
            rest.color.bind(move || theme.secondary_container.get());
        }
        {
            let half = {
                let (track_height, profile) = (track_height.clone(), profile.clone());
                move || profile.pill(track_height.get()) as f32
            };
            let small = {
                let profile = profile.clone();
                move || profile.group_radius(false) as f32
            };
            rest.top_right_radius.bind(half.clone());
            rest.bottom_right_radius.bind(half);
            rest.top_left_radius.bind(small.clone());
            rest.bottom_left_radius.bind(small);
        }

        let thumb = Rectangle::new();
        item.add_child(&thumb);
        {
            let thumb_x = thumb_x.clone();
            thumb.x.bind(move || thumb_x.get() as f32);
        }
        thumb
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        {
            let thumb_width = thumb_width.clone();
            thumb.width.bind(move || thumb_width.get() as f32);
        }
        {
            let profile = profile.clone();
            thumb.height.bind(move || profile.dp(44.0) as f32);
        }
        {
            let width = thumb.width.clone();
            thumb.radius.bind(move || width.get() / 2.0);
        }
        {
            let theme = theme.clone();
            thumb.color.bind(move || theme.primary.get());
        }

        let ring = Rectangle::new();
        item.add_child(&ring);
        ring.anchors().fill(Some(&item));
        {
            let profile = profile.clone();
            ring.anchors().margins.bind(move || profile.dp(2.0) as f32);
        }
        {
            let height = ring.height.clone();
            ring.radius.bind(move || height.get() / 2.0);
        }
        ring.color.set(Color::TRANSPARENT);
        {
            let profile = profile.clone();
            ring.border_width.bind(move || profile.dp(2.0) as f32);
        }
        {
            let theme = theme.clone();
            ring.border_color.bind(move || theme.secondary.get());
        }
        {
            let focus = item.active_focus();
            ring.visible.bind(move || focus.get());
        }

        let area = PointHandler::new(&item);
        area.exclusive.set(true);
        let hover = HoverHandler::new(&item);
        hover.cursor_shape.set(Some(CursorShape::Pointer));
        let wheel = WheelHandler::new(&item);
        wheel
            .accepted_devices
            .set(DeviceSet::of(DeviceClass::Mouse) | DeviceSet::of(DeviceClass::TouchPad));
        let rest_timer = Timer::with_interval(WHEEL_REST);

        let slider = Rc::new(TemperatureSlider {
            item: item.clone(),
            dragged,
            shown,
            thumb_x,
            light: light.clone(),
            thumb_width,
            travel,
            _parts: vec![active, rest, thumb, ring],
            _area: area.clone(),
            _hover: hover,
            _wheel: wheel.clone(),
            _rest: rest_timer.clone(),
        });

        {
            let weak = Rc::downgrade(&slider);
            item.on_key(move |event| {
                if !is_press(event) {
                    return false;
                }
                let direction = match event.keysym {
                    Keysym::LEFT | Keysym::DOWN => -1.0,
                    Keysym::RIGHT | Keysym::UP => 1.0,
                    _ => return false,
                };
                if let Some(slider) = weak.upgrade() {
                    slider.step(direction);
                }
                true
            })
            .detach();
        }
        let press_x = Rc::new(Cell::new(0.0_f64));
        let moving = Rc::new(Cell::new(false));
        {
            let (press_x, moving) = (press_x.clone(), moving.clone());
            area.pressed
                .connect(move |event| {
                    press_x.set(f64::from(event.position.x));
                    moving.set(false);
                })
                .detach();
        }
        {
            let (press_x, moving, profile, weak) = (
                press_x.clone(),
                moving.clone(),
                profile.clone(),
                Rc::downgrade(&slider),
            );
            area.moved
                .connect(move |event| {
                    let Some(slider) = weak.upgrade() else {
                        return;
                    };
                    let x = f64::from(event.position.x);
                    if !moving.get() && (x - press_x.get()).abs() > profile.dp(4.0) {
                        moving.set(true);
                    }
                    if moving.get() {
                        slider.dragged.set(slider.value_at(x));
                    }
                })
                .detach();
        }
        {
            let weak = Rc::downgrade(&slider);
            area.released
                .connect(move |event| {
                    if let Some(slider) = weak.upgrade() {
                        slider.save(slider.value_at(f64::from(event.position.x)));
                    }
                })
                .detach();
        }
        {
            let weak = Rc::downgrade(&slider);
            area.canceled
                .connect(move |_| {
                    if let Some(slider) = weak.upgrade() {
                        slider.dragged.set(-1.0);
                    }
                })
                .detach();
        }
        // A step per wheel notch (120 of angleDelta, as QsSlider counts; a touchpad's small deltas add up), shown at
        // once and saved once the wheel rests: each save changes the tint.
        let wheel_rest = Rc::new(Cell::new(0.0_f64));
        {
            let (weak, wheel_rest, rest_timer) = (
                Rc::downgrade(&slider),
                wheel_rest.clone(),
                rest_timer.clone(),
            );
            wheel
                .wheel
                .connect(move |event| {
                    let Some(slider) = weak.upgrade() else {
                        return;
                    };
                    let turned = night::wheel_steps(wheel_rest.get(), qt_wheel_delta(event));
                    wheel_rest.set(turned.rest);
                    if turned.steps == 0.0 {
                        return;
                    }
                    let value =
                        slider.shown.get_untracked() + turned.steps * night::TEMPERATURE_STEP;
                    slider.dragged.set(night::clamp_temperature(&json!(value)));
                    rest_timer.restart();
                })
                .detach();
        }
        {
            let (weak, wheel_rest) = (Rc::downgrade(&slider), wheel_rest.clone());
            rest_timer
                .triggered
                .connect(move |_| {
                    wheel_rest.set(0.0);
                    if let Some(slider) = weak.upgrade() {
                        let dragged = slider.dragged.get_untracked();
                        if dragged >= 0.0 {
                            slider.save(dragged);
                        }
                    }
                })
                .detach();
        }
        slider
    }

    /// `valueAt(x)`.
    pub(crate) fn value_at(&self, x: f64) -> f64 {
        let position = ((x - self.thumb_width.get_untracked() / 2.0) / self.travel.get_untracked())
            .clamp(0.0, 1.0);
        let value =
            night::MIN_TEMPERATURE + position * (night::MAX_TEMPERATURE - night::MIN_TEMPERATURE);
        night::clamp_temperature(&json!(value))
    }

    /// `save(value)`.
    pub(crate) fn save(&self, value: f64) {
        self.dragged.set(-1.0);
        if value != self.light.settings.get_untracked().temperature {
            self.light.update(&|settings| settings.temperature = value);
        }
    }

    /// `step(direction)`.
    pub(crate) fn step(&self, direction: f64) {
        let value =
            self.light.settings.get_untracked().temperature + direction * night::TEMPERATURE_STEP;
        self.save(night::clamp_temperature(&json!(value)));
    }
}

/// `TimeRow`: a time with a step back and forward (15 minutes), the wheel and the arrow keys stepping too.
#[allow(
    dead_code,
    reason = "the parts are kept with the row and read by the unit tests"
)]
pub(crate) struct TimeRow {
    pub item: Item,
    pub title: Prop<String>,
    pub time: Prop<String>,
    pub last: Prop<bool>,
    /// `pending`: minutes the wheel has moved the time and not yet saved (shown at once, saved once the wheel rests).
    pub pending: Prop<i64>,
    /// `shownTime`.
    pub shown_time: Memo<String>,
    /// `shift(minutes)`.
    pub shift: hypertk::Signal<i64>,
    pub earlier: Rc<RoundIconButton>,
    pub later: Rc<RoundIconButton>,
    time_text: Text,
    _background: Rectangle,
    _ring: Rectangle,
    _title_text: Text,
    _wheel: WheelHandler,
    _rest: Timer,
}

impl TimeRow {
    fn new(shell: &Shell, profile: &Rc<ScreenProfile>) -> Rc<TimeRow> {
        let theme = shell.theme.clone();
        let title = Prop::new(String::new());
        let time = Prop::new(String::new());
        let last = Prop::new(false);
        let pending = Prop::new(0_i64);
        let shift: hypertk::Signal<i64> = hypertk::Signal::new();
        let shown_time = {
            let (time, pending) = (time.clone(), pending.clone());
            Memo::new(move || {
                let pending = pending.get();
                if pending == 0 {
                    time.get()
                } else {
                    shifted(&time.get(), pending)
                }
            })
        };
        let row_height = {
            let profile = profile.clone();
            Memo::new(move || {
                profile.dp(if profile.touch_first.get() {
                    56.0
                } else {
                    48.0
                })
            })
        };

        let background = Rectangle::new();
        let item = background.item.clone();
        {
            let (row_height, visible) = (row_height.clone(), item.visible.clone());
            item.height.bind(move || {
                if visible.get() {
                    row_height.get() as f32
                } else {
                    0.0
                }
            });
        }
        {
            let small = {
                let profile = profile.clone();
                move || profile.group_radius(false) as f32
            };
            background.top_left_radius.bind(small.clone());
            background.top_right_radius.bind(small);
            let bottom = {
                let (profile, last) = (profile.clone(), last.clone());
                move || profile.group_radius(last.get()) as f32
            };
            background.bottom_left_radius.bind(bottom.clone());
            background.bottom_right_radius.bind(bottom);
        }
        {
            let theme = theme.clone();
            background
                .color
                .bind(move || theme.surface_container_highest.get());
        }
        {
            let visible = item.visible.clone();
            item.active_focus_on_tab().bind(move || visible.get());
        }
        let accessible = item.accessible();
        accessible.role.set(Role::SpinButton);
        {
            let (title, shown_time) = (title.clone(), shown_time.clone());
            accessible
                .name
                .bind(move || format!("{}, {}", title.get(), time_label(&shown_time.get())));
        }
        {
            let shift = shift.clone();
            item.on_key(move |event| {
                if !is_press(event) {
                    return false;
                }
                match event.keysym {
                    Keysym::LEFT | Keysym::DOWN => shift.emit(-15),
                    Keysym::RIGHT | Keysym::UP => shift.emit(15),
                    _ => return false,
                }
                true
            })
            .detach();
        }

        let ring = Rectangle::new();
        item.add_child(&ring);
        ring.anchors().fill(Some(&item));
        {
            let profile = profile.clone();
            ring.radius.bind(move || profile.dp(8.0) as f32);
        }
        ring.color.set(Color::TRANSPARENT);
        {
            let profile = profile.clone();
            ring.border_width.bind(move || profile.dp(2.0) as f32);
        }
        {
            let theme = theme.clone();
            ring.border_color.bind(move || theme.secondary.get());
        }
        {
            let focus = item.active_focus();
            ring.visible.bind(move || focus.get());
        }

        let later = RoundIconButton::new(shell, profile.clone());
        item.add_child(&later.item);
        later.item.anchors().right(Some(item.right()));
        {
            let profile = profile.clone();
            later
                .item
                .anchors()
                .right_margin
                .bind(move || profile.group_radius(false) as f32);
        }
        later
            .item
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        later.icon.set("add".to_owned());
        later.label.set("Later".to_owned());
        {
            let shift = shift.clone();
            later.clicked.connect(move |_| shift.emit(15)).detach();
        }

        let time_text = icon::text(shell);
        item.add_child(&time_text);
        time_text.anchors().right(Some(later.item.left()));
        time_text
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        {
            let profile = profile.clone();
            time_text.width.bind(move || profile.dp(72.0) as f32);
        }
        time_text.horizontal_alignment.set(HAlign::Center);
        {
            let shown_time = shown_time.clone();
            time_text.text.bind(move || time_label(&shown_time.get()));
        }
        {
            let theme = theme.clone();
            time_text.color.bind(move || theme.surface_text.get());
        }
        {
            let profile = profile.clone();
            time_text
                .font_size
                .bind(move || icon::pixel_size(profile.dp(16.0)));
        }
        time_text.font_weight.set(icon::MEDIUM);

        let earlier = RoundIconButton::new(shell, profile.clone());
        item.add_child(&earlier.item);
        earlier.item.anchors().right(Some(time_text.left()));
        earlier
            .item
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        earlier.icon.set("remove".to_owned());
        earlier.label.set("Earlier".to_owned());
        {
            let shift = shift.clone();
            earlier.clicked.connect(move |_| shift.emit(-15)).detach();
        }

        let title_text = icon::text(shell);
        item.add_child(&title_text);
        title_text.anchors().left(Some(item.left()));
        {
            let profile = profile.clone();
            title_text
                .anchors()
                .left_margin
                .bind(move || profile.dp(16.0) as f32);
        }
        title_text.anchors().right(Some(earlier.item.left()));
        title_text
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        {
            let title = title.clone();
            title_text.text.bind(move || title.get());
        }
        {
            let theme = theme.clone();
            title_text.color.bind(move || theme.surface_text.get());
        }
        title_text.elide.set(Elide::End);
        {
            let profile = profile.clone();
            title_text
                .font_size
                .bind(move || icon::pixel_size(profile.dp(15.0)));
        }

        // 15 minutes a wheel notch, as the temperature slider counts them.
        let wheel = WheelHandler::new(&item);
        wheel
            .accepted_devices
            .set(DeviceSet::of(DeviceClass::Mouse) | DeviceSet::of(DeviceClass::TouchPad));
        let rest_timer = Timer::with_interval(WHEEL_REST);
        let wheel_rest = Rc::new(Cell::new(0.0_f64));
        {
            let (wheel_rest, pending, rest_timer) =
                (wheel_rest.clone(), pending.clone(), rest_timer.clone());
            wheel
                .wheel
                .connect(move |event| {
                    let turned = night::wheel_steps(wheel_rest.get(), qt_wheel_delta(event));
                    wheel_rest.set(turned.rest);
                    if turned.steps == 0.0 {
                        return;
                    }
                    pending.set(pending.get_untracked() + turned.steps as i64 * 15);
                    rest_timer.restart();
                })
                .detach();
        }
        {
            let (wheel_rest, pending, shift) = (wheel_rest.clone(), pending.clone(), shift.clone());
            rest_timer
                .triggered
                .connect(move |_| {
                    let minutes = pending.get_untracked();
                    pending.set(0);
                    wheel_rest.set(0.0);
                    if minutes % 1440 != 0 {
                        shift.emit(minutes);
                    }
                })
                .detach();
        }

        Rc::new(TimeRow {
            item,
            title,
            time,
            last,
            pending,
            shown_time,
            shift,
            earlier,
            later,
            time_text,
            _background: background,
            _ring: ring,
            _title_text: title_text,
            _wheel: wheel,
            _rest: rest_timer,
        })
    }
}

#[cfg(test)]
mod tests;
