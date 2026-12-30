// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/ShadeToolbar.qml
// See LICENSES/Apache-2.0.txt.
//
// The row above quick settings, after Android's toolbar (SystemUI qs/panels/ui/compose/toolbar, toolbar_* and
// overlay_qs_layout_toolbar_height in res/values/shade_dimens.xml): the date at the start; at the end the system tray
// (TrayButtons), the edit button (EditModeButton, qs_edit_tiles; while all of quick settings show) and the power menu.
// In the edit mode, as AOSP's edit mode's top bar (EditMode.kt's EditModeTopBar): the title "Edit tiles", Remove while
// a tile is selected, Done.
//
// PORT: SystemClock's date is `SystemClock::date`; `toLocaleDateString(Qt.locale(), "dddd, d MMMM")` and `"ddd, d
// MMM"` with the day and month names Qt 6.12.1 prints for the locales docs/SHELL.md section 13 lists (observed with
// `qml`), the C locale's (English) for C, POSIX, unset and any other locale (docs/SHELL.md, "Quick settings and the
// shade"). The two TextMetrics are
// hidden `Text`s in the date's font (their implicit width is the advance width). The inline `ToolbarButton` component
// is a private struct.
//
// Owner: p2-shade.

use std::rc::Rc;

use hyper_shell_logic::shade::shade_layout::Dimensions;
use hypertk::a11y::Role;
use hypertk::core::geom::Color;
use hypertk::focus::is_press;
use hypertk::input::{CursorShape, Keysym};
use hypertk::text::Elide;
use hypertk::{HoverHandler, Item, Memo, Prop, Rectangle, Row, Signal, TapHandler, Text};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::services::clock::LocalDate;
use crate::shade::qs_edit_state::QsEditState;
use crate::shade::tiles::night_light_tile::locale_from_env;
use crate::shade::tray_buttons::TrayButtons;
use crate::widgets::icon::{self, Icon};

/// `cloned!(a, b => expr)`: `expr` evaluated with clones of the named handles in scope (for closures that keep them).
macro_rules! cloned {
    ($($name:ident),+ => $body:expr) => {{
        $(let $name = $name.clone();)+
        $body
    }};
}

/// The toolbar at the top of the shade: the date, the tray, the edit and power buttons; in the edit mode "Edit
/// tiles", Remove and Done.
#[allow(
    dead_code,
    reason = "members of ShadeToolbar.qml's interface, read by the shade's tests and the dev IPC"
)]
pub struct ShadeToolbar {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `dims`.
    pub dims: Memo<Dimensions>,
    /// `showEdit`.
    pub show_edit: Prop<bool>,
    /// `editing`.
    pub editing: Memo<bool>,
    /// `buttonTarget`.
    pub button_target: Memo<f64>,
    /// `longDate`.
    pub long_date: Memo<String>,
    /// `shortDate`.
    pub short_date: Memo<String>,
    /// `Qt.locale()`'s name, whose names the dates take (`LC_ALL`, else `LC_TIME`, else `LANG`; tests set it).
    pub locale: Prop<String>,
    /// The tray's buttons.
    pub tray: Rc<TrayButtons>,
    parts: ToolbarParts,
}

/// The toolbar's children, kept with it.
#[allow(dead_code, reason = "the children are kept with the toolbar")]
struct ToolbarParts {
    date_text: Text,
    long_metrics: Text,
    short_metrics: Text,
    end_buttons: Row,
    remove: Rc<ToolbarButton>,
    done: Rc<ToolbarButton>,
    edit: Rc<ToolbarButton>,
    /// HyperDE's settings (docs/SETTINGS.md section 3.3).
    settings: Rc<ToolbarButton>,
    power: Rc<ToolbarButton>,
}

impl ShadeToolbar {
    pub fn new(
        shell: &Shell,
        profile: Rc<ScreenProfile>,
        dims: Memo<Dimensions>,
        edit_state: Rc<QsEditState>,
    ) -> Rc<ShadeToolbar> {
        let theme = shell.theme.clone();
        let item = Item::new();
        let show_edit = Prop::new(false);
        let screen_name = profile.screen.name.clone();
        let editing = cloned!(edit_state, screen_name => Memo::new(move || {
            edit_state.editing.get() && edit_state.screen.with(|screen| *screen == screen_name)
        }));
        let button_target = cloned!(profile, dims => Memo::new(move || {
            profile.dp(if profile.touch_first.get() { 48.0 } else { dims.get().toolbar_button })
        }));
        cloned!(profile, dims => item.implicit_height.bind(move || profile.dp(dims.get().toolbar_height) as f32));

        let date = shell.services.clock.date.clone();
        // `Qt.locale()`: the locale the process runs in.
        let locale = Prop::new(locale_from_env());
        let long_date = cloned!(date, locale => Memo::new(move || {
            format_date_in(&locale.get(), "dddd, d MMMM", &date.get())
        }));
        let short_date = cloned!(date, locale => Memo::new(move || {
            format_date_in(&locale.get(), "ddd, d MMM", &date.get())
        }));

        let date_text = icon::text(shell);
        item.add_child(&date_text);
        // The TextMetrics: hidden texts in the date's font.
        let metrics_of = |text: &Memo<String>| {
            let metrics = icon::text(shell);
            item.add_child(&metrics);
            metrics.visible.set(false);
            cloned!(text => metrics.text.bind(move || text.get()));
            let font_size = date_text.font_size.clone();
            metrics.font_size.bind(move || font_size.get());
            metrics.font_weight.set(icon::MEDIUM);
            metrics
        };
        let long_metrics = metrics_of(&long_date);
        let short_metrics = metrics_of(&short_date);

        let end_buttons = Row::new();
        item.add_child(&end_buttons);
        end_buttons.anchors().right(Some(item.right()));
        end_buttons
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        cloned!(profile => end_buttons.spacing.bind(move || profile.dp(8.0) as f32));

        date_text.anchors().left(Some(item.left()));
        cloned!(profile => date_text.anchors().left_margin.bind(move || profile.dp(4.0) as f32));
        date_text.anchors().right(Some(end_buttons.left()));
        cloned!(profile => date_text.anchors().right_margin.bind(move || profile.dp(8.0) as f32));
        date_text
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        {
            let (editing, long_date, short_date, width, advance) = (
                editing.clone(),
                long_date.clone(),
                short_date.clone(),
                date_text.width.clone(),
                long_metrics.implicit_width.clone(),
            );
            date_text.text.bind(move || {
                if editing.get() {
                    "Edit tiles".to_owned()
                } else if f64::from(width.get()) >= f64::from(advance.get()).ceil() {
                    long_date.get()
                } else {
                    short_date.get()
                }
            });
        }
        cloned!(theme => date_text.color.bind(move || theme.surface_text.get()));
        date_text.elide.set(Elide::End);
        cloned!(profile, editing => date_text.font_size.bind(move || {
            icon::pixel_size(profile.dp(if editing.get() { 18.0 } else { 14.0 }))
        }));
        date_text.font_weight.set(icon::MEDIUM);

        let button = |icon_name: &str, text: &str, accessible_name: &str, style: ButtonStyle| {
            let button = ToolbarButton::new(
                shell,
                profile.clone(),
                dims.clone(),
                button_target.clone(),
                style,
            );
            button.icon.set(icon_name.to_owned());
            button.text.set(text.to_owned());
            button.accessible_name.set(accessible_name.to_owned());
            end_buttons.add_child(&button.item);
            button
        };

        // AOSP's RemoveButton: a tonal button while a tile is selected.
        let remove = button("delete", "Remove", "Remove tile", ButtonStyle::Tonal);
        cloned!(editing, edit_state => remove.item.visible.bind(move || {
            editing.get() && edit_state.selected_key.with(|key| !key.is_empty())
        }));
        cloned!(edit_state => remove.clicked.connect(move |()| {
            let key = edit_state.selected_key.get_untracked();
            edit_state.remove(&key);
        }))
        .detach();

        let done = button("check", "Done", "Done", ButtonStyle::Filled);
        cloned!(editing => done.item.visible.bind(move || editing.get()));
        cloned!(edit_state => done.clicked.connect(move |()| edit_state.done())).detach();

        // The system tray, in every mode, in the room that the date leaves in its short form (with the date's margins,
        // the edit button and the power menu).
        let tray = TrayButtons::new(
            shell,
            profile.clone(),
            dims.clone(),
            button_target.get_untracked(),
        );
        end_buttons.add_child(&tray.item);
        cloned!(button_target => tray.button_target.bind(move || button_target.get()));
        cloned!(editing => tray.item.visible.bind(move || !editing.get()));
        tray.item
            .anchors()
            .vertical_center(Some(end_buttons.vertical_center()));
        {
            let (width, profile, advance, button_target, spacing) = (
                item.width.clone(),
                profile.clone(),
                short_metrics.implicit_width.clone(),
                button_target.clone(),
                end_buttons.spacing.clone(),
            );
            tray.max_width.bind(move || {
                (f64::from(width.get())
                    - profile.dp(12.0)
                    - f64::from(advance.get()).ceil()
                    // The edit, settings (docs/SETTINGS.md section 3.3) and power buttons.
                    - 3.0 * button_target.get()
                    - 3.0 * f64::from(spacing.get()))
                .max(0.0)
            });
        }

        let edit = button("edit", "", "Edit tiles", ButtonStyle::Plain);
        cloned!(editing, show_edit => edit.item.visible.bind(move || !editing.get() && show_edit.get()));
        cloned!(edit_state, screen_name => edit.clicked.connect(move |()| edit_state.begin(&screen_name))).detach();

        // HyperDE's settings (docs/SETTINGS.md section 3.3, settings-core's lines): closes the shade and opens or
        // raises the settings application, hidden in the edit mode like the power button.
        let settings = button("settings", "", "Settings", ButtonStyle::Plain);
        cloned!(editing => settings.item.visible.bind(move || !editing.get()));
        {
            let shell = shell.clone();
            settings
                .clicked
                .connect(move |()| {
                    shell.shell_state.close_all();
                    if let Err(error) = shell.settings_app().open(None, None) {
                        log::warn!("settings: {error}");
                    }
                })
                .detach();
        }

        let power = button(
            "power_settings_new",
            "",
            "Power menu",
            ButtonStyle::PrimaryContainer,
        );
        cloned!(editing => power.item.visible.bind(move || !editing.get()));
        {
            let state = shell.shell_state.clone();
            let screen_name = screen_name.clone();
            power
                .clicked
                .connect(move |()| state.toggle_power_menu(&screen_name))
                .detach();
        }

        Rc::new(ShadeToolbar {
            item,
            profile,
            dims,
            show_edit,
            editing,
            button_target,
            long_date,
            short_date,
            locale,
            tray,
            parts: ToolbarParts {
                date_text,
                long_metrics,
                short_metrics,
                end_buttons,
                remove,
                done,
                edit,
                settings,
                power,
            },
        })
    }

    /// The date's text as shown ("Edit tiles" in the edit mode).
    #[allow(dead_code, reason = "read by the tests")]
    pub(crate) fn date_shown(&self) -> String {
        self.parts.date_text.text.get_untracked()
    }

    /// The buttons at the end, in their order, with whether each is visible: (accessible name, visible).
    #[allow(dead_code, reason = "read by the tests")]
    pub(crate) fn buttons_shown(&self) -> Vec<(String, bool)> {
        [
            &self.parts.remove,
            &self.parts.done,
            &self.parts.edit,
            &self.parts.settings,
            &self.parts.power,
        ]
        .iter()
        .map(|button| {
            (
                button.accessible_name.get_untracked(),
                button.item.visible.get_untracked(),
            )
        })
        .collect()
    }

    /// A click on the button named `accessible_name` (the tests' stand-in for a tap).
    #[allow(dead_code, reason = "read by the tests")]
    pub(crate) fn click(&self, accessible_name: &str) {
        for button in [
            &self.parts.remove,
            &self.parts.done,
            &self.parts.edit,
            &self.parts.settings,
            &self.parts.power,
        ] {
            if button.accessible_name.get_untracked() == accessible_name {
                button.clicked.emit(());
            }
        }
    }
}

/// How a toolbar button is filled.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ButtonStyle {
    Plain,
    /// `primaryContainer`.
    PrimaryContainer,
    /// `tonal`.
    Tonal,
    /// `filledButton`.
    Filled,
}

/// `ToolbarButton`: a round icon button of the toolbar (36 dp, toolbar_button_colored_background_size, in a 48 dp
/// target for fingers), or a pill with a label when `text` is set.
#[allow(dead_code, reason = "the children are kept with the button")]
struct ToolbarButton {
    item: Item,
    icon: Prop<String>,
    text: Prop<String>,
    accessible_name: Prop<String>,
    clicked: Signal<()>,
    face_rect: Rectangle,
    state_layer: Rectangle,
    ring: Rectangle,
    content: Row,
    glyph: Rc<Icon>,
    label: Text,
    hover: HoverHandler,
    tap: TapHandler,
}

impl ToolbarButton {
    fn new(
        shell: &Shell,
        profile: Rc<ScreenProfile>,
        dims: Memo<Dimensions>,
        button_target: Memo<f64>,
        style: ButtonStyle,
    ) -> Rc<ToolbarButton> {
        let theme = shell.theme.clone();
        let item = Item::new();
        let icon_name = Prop::new(String::new());
        let text = Prop::new(String::new());
        let accessible_name = Prop::new(String::new());
        let clicked: Signal<()> = Signal::new();
        let fill = cloned!(theme => Memo::new(move || match style {
            ButtonStyle::Filled => theme.primary.get(),
            ButtonStyle::Tonal => theme.secondary_container.get(),
            ButtonStyle::PrimaryContainer => theme.primary_container.get(),
            ButtonStyle::Plain => Color::TRANSPARENT,
        }));
        let ink = cloned!(theme => Memo::new(move || match style {
            ButtonStyle::Filled => theme.primary_text.get(),
            ButtonStyle::Tonal => theme.secondary_container_text.get(),
            ButtonStyle::PrimaryContainer => theme.primary_container_text.get(),
            ButtonStyle::Plain => theme.surface_text.get(),
        }));
        let face =
            cloned!(profile, dims => Memo::new(move || profile.dp(dims.get().toolbar_button)));

        item.active_focus_on_tab().set(true);
        let accessible = item.accessible();
        accessible.role.set(Role::Button);
        cloned!(accessible_name => accessible.name.bind(move || accessible_name.get()));
        cloned!(clicked => item.on_key(move |event| {
            if is_press(event) && (event.keysym == Keysym::SPACE || event.keysym == Keysym::RETURN) {
                clicked.emit(());
                return true;
            }
            false
        }))
        .detach();

        let face_rect = Rectangle::new();
        item.add_child(&face_rect);
        face_rect.anchors().center_in(Some(&item));
        let content = Row::new();
        let glyph = Icon::new(shell);
        let label = icon::text(shell);
        {
            let (text, width, face) = (text.clone(), item.width.clone(), face.clone());
            face_rect.width.bind(move || {
                if text.with(String::is_empty) {
                    face.get() as f32
                } else {
                    width.get()
                }
            });
        }
        cloned!(face => face_rect.height.bind(move || face.get() as f32));
        {
            let height = face_rect.height.clone();
            face_rect.radius.bind(move || height.get() / 2.0);
        }
        cloned!(fill => face_rect.color.bind(move || fill.get()));

        let state_layer = Rectangle::new();
        face_rect.add_child(&state_layer);
        state_layer.anchors().fill(Some(&face_rect));
        {
            let radius = face_rect.radius.clone();
            state_layer.radius.bind(move || radius.get());
        }
        cloned!(ink => state_layer.color.bind(move || ink.get()));

        face_rect.add_child(&content);
        content.anchors().center_in(Some(&face_rect));
        cloned!(profile => content.spacing.bind(move || profile.dp(6.0) as f32));
        content.add_child(&glyph.item);
        glyph
            .item
            .anchors()
            .vertical_center(Some(content.vertical_center()));
        cloned!(icon_name => glyph.name.bind(move || icon_name.get()));
        cloned!(profile, dims, text => glyph.size.bind(move || {
            profile.dp(if text.with(String::is_empty) { dims.get().toolbar_icon } else { 18.0 })
        }));
        cloned!(ink => glyph.color.bind(move || ink.get()));
        content.add_child(&label);
        label
            .anchors()
            .vertical_center(Some(content.vertical_center()));
        cloned!(text => label.visible.bind(move || !text.with(String::is_empty)));
        cloned!(text => label.text.bind(move || text.get()));
        cloned!(ink => label.color.bind(move || ink.get()));
        cloned!(profile => label.font_size.bind(move || icon::pixel_size(profile.dp(14.0))));
        label.font_weight.set(icon::MEDIUM);

        {
            let (text, label_width, face, profile, button_target) = (
                text.clone(),
                label.implicit_width.clone(),
                face.clone(),
                profile.clone(),
                button_target.clone(),
            );
            item.width.bind(move || {
                if text.with(String::is_empty) {
                    button_target.get() as f32
                } else {
                    (f64::from(label_width.get()) + face.get() + profile.dp(20.0)) as f32
                }
            });
        }
        cloned!(button_target => item.height.bind(move || button_target.get() as f32));

        let ring = Rectangle::new();
        item.add_child(&ring);
        ring.anchors().center_in(Some(&item));
        {
            let (width, profile) = (face_rect.width.clone(), profile.clone());
            ring.width
                .bind(move || width.get() + profile.dp(6.0) as f32);
        }
        {
            let (height, profile) = (face_rect.height.clone(), profile.clone());
            ring.height
                .bind(move || height.get() + profile.dp(6.0) as f32);
        }
        {
            let height = ring.height.clone();
            ring.radius.bind(move || height.get() / 2.0);
        }
        ring.color.set(Color::TRANSPARENT);
        cloned!(profile => ring.border_width.bind(move || profile.dp(2.0) as f32));
        cloned!(theme => ring.border_color.bind(move || theme.secondary.get()));
        {
            let focus = item.active_focus();
            ring.visible.bind(move || focus.get());
        }

        let hover = HoverHandler::new(&item);
        hover.cursor_shape.set(Some(CursorShape::Pointer));
        let tap = TapHandler::new(&item);
        cloned!(clicked => tap.tapped.connect(move |_| clicked.emit(()))).detach();
        {
            let (pressed, hovered) = (tap.pressed.clone(), hover.hovered.clone());
            state_layer.opacity.bind(move || {
                if pressed.get() {
                    0.12
                } else if hovered.get() {
                    0.08
                } else {
                    0.0
                }
            });
        }

        Rc::new(ToolbarButton {
            item,
            icon: icon_name,
            text,
            accessible_name,
            clicked,
            face_rect,
            state_layer,
            ring,
            content,
            glyph,
            label,
            hover,
            tap,
        })
    }
}

/// A locale's names as `toLocaleDateString(locale, pattern)` prints them in a pattern with the day of the month (the
/// toolbar's two: Polish months are in the genitive there, "24 grudnia"), Sunday and January first; whether the numbers
/// take the Arabic-Indic digits.
struct DateNames {
    long_days: [&'static str; 7],
    short_days: [&'static str; 7],
    long_months: [&'static str; 12],
    short_months: [&'static str; 12],
    arabic_digits: bool,
}

// Qt 6.12.1's names for the locales docs/SHELL.md section 13 lists, observed with `qml` (offscreen) as
// `new Date(y, m, d).toLocaleDateString(Qt.locale(name), "dddd, d MMMM")` and `"ddd, d MMM"` for 20 to 26 December
// 2026 and the 15th of every month of 2027.
/// C, en_US, en_CA.
const C_LOCALE: DateNames = DateNames {
    long_days: [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ],
    short_days: ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"],
    long_months: [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ],
    short_months: [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ],
    arabic_digits: false,
};

/// en_AU.
const EN_AU: DateNames = DateNames {
    long_days: [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ],
    short_days: ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"],
    long_months: [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ],
    short_months: [
        "Jan", "Feb", "Mar", "Apr", "May", "June", "July", "Aug", "Sept", "Oct", "Nov", "Dec",
    ],
    arabic_digits: false,
};

/// es_US.
const ES_US: DateNames = DateNames {
    long_days: [
        "domingo",
        "lunes",
        "martes",
        "miércoles",
        "jueves",
        "viernes",
        "sábado",
    ],
    short_days: ["dom", "lun", "mar", "mié", "jue", "vie", "sáb"],
    long_months: [
        "enero",
        "febrero",
        "marzo",
        "abril",
        "mayo",
        "junio",
        "julio",
        "agosto",
        "septiembre",
        "octubre",
        "noviembre",
        "diciembre",
    ],
    short_months: [
        "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic",
    ],
    arabic_digits: false,
};

/// en_GB.
const EN_GB: DateNames = DateNames {
    long_days: [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ],
    short_days: ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"],
    long_months: [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ],
    short_months: [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sept", "Oct", "Nov", "Dec",
    ],
    arabic_digits: false,
};

/// de_DE.
const DE_DE: DateNames = DateNames {
    long_days: [
        "Sonntag",
        "Montag",
        "Dienstag",
        "Mittwoch",
        "Donnerstag",
        "Freitag",
        "Samstag",
    ],
    short_days: ["So.", "Mo.", "Di.", "Mi.", "Do.", "Fr.", "Sa."],
    long_months: [
        "Januar",
        "Februar",
        "März",
        "April",
        "Mai",
        "Juni",
        "Juli",
        "August",
        "September",
        "Oktober",
        "November",
        "Dezember",
    ],
    short_months: [
        "Jan.", "Feb.", "März", "Apr.", "Mai", "Juni", "Juli", "Aug.", "Sept.", "Okt.", "Nov.",
        "Dez.",
    ],
    arabic_digits: false,
};

/// fr_FR.
const FR_FR: DateNames = DateNames {
    long_days: [
        "dimanche", "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi",
    ],
    short_days: ["dim.", "lun.", "mar.", "mer.", "jeu.", "ven.", "sam."],
    long_months: [
        "janvier",
        "février",
        "mars",
        "avril",
        "mai",
        "juin",
        "juillet",
        "août",
        "septembre",
        "octobre",
        "novembre",
        "décembre",
    ],
    short_months: [
        "janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.",
        "déc.",
    ],
    arabic_digits: false,
};

/// pl_PL.
const PL_PL: DateNames = DateNames {
    long_days: [
        "niedziela",
        "poniedziałek",
        "wtorek",
        "środa",
        "czwartek",
        "piątek",
        "sobota",
    ],
    short_days: ["niedz.", "pon.", "wt.", "śr.", "czw.", "pt.", "sob."],
    long_months: [
        "stycznia",
        "lutego",
        "marca",
        "kwietnia",
        "maja",
        "czerwca",
        "lipca",
        "sierpnia",
        "września",
        "października",
        "listopada",
        "grudnia",
    ],
    short_months: [
        "sty", "lut", "mar", "kwi", "maj", "cze", "lip", "sie", "wrz", "paź", "lis", "gru",
    ],
    arabic_digits: false,
};

/// zh_CN.
const ZH_CN: DateNames = DateNames {
    long_days: [
        "星期日",
        "星期一",
        "星期二",
        "星期三",
        "星期四",
        "星期五",
        "星期六",
    ],
    short_days: ["周日", "周一", "周二", "周三", "周四", "周五", "周六"],
    long_months: [
        "一月",
        "二月",
        "三月",
        "四月",
        "五月",
        "六月",
        "七月",
        "八月",
        "九月",
        "十月",
        "十一月",
        "十二月",
    ],
    short_months: [
        "1月", "2月", "3月", "4月", "5月", "6月", "7月", "8月", "9月", "10月", "11月", "12月",
    ],
    arabic_digits: false,
};

/// ja_JP.
const JA_JP: DateNames = DateNames {
    long_days: [
        "日曜日",
        "月曜日",
        "火曜日",
        "水曜日",
        "木曜日",
        "金曜日",
        "土曜日",
    ],
    short_days: ["日", "月", "火", "水", "木", "金", "土"],
    long_months: [
        "1月", "2月", "3月", "4月", "5月", "6月", "7月", "8月", "9月", "10月", "11月", "12月",
    ],
    short_months: [
        "1月", "2月", "3月", "4月", "5月", "6月", "7月", "8月", "9月", "10月", "11月", "12月",
    ],
    arabic_digits: false,
};

/// ko_KR.
const KO_KR: DateNames = DateNames {
    long_days: [
        "일요일",
        "월요일",
        "화요일",
        "수요일",
        "목요일",
        "금요일",
        "토요일",
    ],
    short_days: ["일", "월", "화", "수", "목", "금", "토"],
    long_months: [
        "1월", "2월", "3월", "4월", "5월", "6월", "7월", "8월", "9월", "10월", "11월", "12월",
    ],
    short_months: [
        "1월", "2월", "3월", "4월", "5월", "6월", "7월", "8월", "9월", "10월", "11월", "12월",
    ],
    arabic_digits: false,
};

/// zh_TW.
const ZH_TW: DateNames = DateNames {
    long_days: [
        "星期日",
        "星期一",
        "星期二",
        "星期三",
        "星期四",
        "星期五",
        "星期六",
    ],
    short_days: ["週日", "週一", "週二", "週三", "週四", "週五", "週六"],
    long_months: [
        "1月", "2月", "3月", "4月", "5月", "6月", "7月", "8月", "9月", "10月", "11月", "12月",
    ],
    short_months: [
        "1月", "2月", "3月", "4月", "5月", "6月", "7月", "8月", "9月", "10月", "11月", "12月",
    ],
    arabic_digits: false,
};

/// hi_IN.
const HI_IN: DateNames = DateNames {
    long_days: [
        "रविवार",
        "सोमवार",
        "मंगलवार",
        "बुधवार",
        "गुरुवार",
        "शुक्रवार",
        "शनिवार",
    ],
    short_days: ["रवि", "सोम", "मंगल", "बुध", "गुरु", "शुक्र", "शनि"],
    long_months: [
        "जनवरी",
        "फ़रवरी",
        "मार्च",
        "अप्रैल",
        "मई",
        "जून",
        "जुलाई",
        "अगस्त",
        "सितंबर",
        "अक्टूबर",
        "नवंबर",
        "दिसंबर",
    ],
    short_months: [
        "जन॰",
        "फ़र॰",
        "मार्च",
        "अप्रैल",
        "मई",
        "जून",
        "जुल॰",
        "अग॰",
        "सित॰",
        "अक्टू॰",
        "नव॰",
        "दिस॰",
    ],
    arabic_digits: false,
};

/// ar_EG.
const AR_EG: DateNames = DateNames {
    long_days: [
        "الأحد",
        "الاثنين",
        "الثلاثاء",
        "الأربعاء",
        "الخميس",
        "الجمعة",
        "السبت",
    ],
    short_days: [
        "الأحد",
        "الاثنين",
        "الثلاثاء",
        "الأربعاء",
        "الخميس",
        "الجمعة",
        "السبت",
    ],
    long_months: [
        "يناير",
        "فبراير",
        "مارس",
        "أبريل",
        "مايو",
        "يونيو",
        "يوليو",
        "أغسطس",
        "سبتمبر",
        "أكتوبر",
        "نوفمبر",
        "ديسمبر",
    ],
    short_months: [
        "يناير",
        "فبراير",
        "مارس",
        "أبريل",
        "مايو",
        "يونيو",
        "يوليو",
        "أغسطس",
        "سبتمبر",
        "أكتوبر",
        "نوفمبر",
        "ديسمبر",
    ],
    arabic_digits: true,
};

/// The names of a locale (`pl_PL.UTF-8`, `sr_RS@latin`, `C`, "" for none): the listed locales by their name before the
/// codeset and the modifier; C, POSIX, unset and any other locale the C locale's (English), as the panel's clock falls
/// back to its default for a locale it does not list.
fn date_names(locale: &str) -> &'static DateNames {
    let name = locale.split(['.', '@']).next().unwrap_or_default();
    match name {
        "en_US" => &C_LOCALE,
        "en_CA" => &C_LOCALE,
        "en_AU" => &EN_AU,
        "es_US" => &ES_US,
        "en_GB" => &EN_GB,
        "de_DE" => &DE_DE,
        "fr_FR" => &FR_FR,
        "pl_PL" => &PL_PL,
        "zh_CN" => &ZH_CN,
        "ja_JP" => &JA_JP,
        "ko_KR" => &KO_KR,
        "zh_TW" => &ZH_TW,
        "hi_IN" => &HI_IN,
        "ar_EG" => &AR_EG,
        _ => &C_LOCALE,
    }
}

/// A number in the locale's digits.
fn digits(names: &DateNames, text: String) -> String {
    if !names.arabic_digits {
        return text;
    }
    text.chars()
        .map(|c| match c.to_digit(10) {
            Some(digit) => char::from_u32(0x0660 + digit).unwrap_or(c),
            None => c,
        })
        .collect()
}

/// `toLocaleDateString(locale, pattern)` for the toolbar's two patterns (`dddd, d MMMM`, `ddd, d MMM`).
///
/// Qt's date pattern letters as `QLocale::toString(QDate, format)` reads them: `d` the day (1-31), `dd` with a leading
/// zero, `ddd` the short day name, `dddd` the long one; `M`, `MM`, `MMM`, `MMMM` the same for the month; `yy` the
/// year's last two digits, `yyyy` the year; text in single quotes as it is (`''` a quote); any other character as it
/// is. Names (and digits) are those of the locale the process runs in (`LC_ALL`, else `LC_TIME`, else `LANG`, as Qt's
/// system locale reads its date names), for the locales docs/SHELL.md section 13 lists; any other locale's are the C
/// locale's (English).
#[allow(
    dead_code,
    reason = "the contract's function (docs/SHELL.md section 31); the toolbar formats in its own `locale`"
)]
pub fn format_date(pattern: &str, date: &LocalDate) -> String {
    format_date_in(&locale_from_env(), pattern, date)
}

/// [`format_date`] in a given locale (`pl_PL.UTF-8`, `C`, "" for none).
pub(crate) fn format_date_in(locale: &str, pattern: &str, date: &LocalDate) -> String {
    let names = date_names(locale);
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            // Quoted text; '' is one quote.
            if chars.get(i + 1) == Some(&'\'') {
                out.push('\'');
                i += 2;
                continue;
            }
            i += 1;
            while i < chars.len() {
                if chars[i] == '\'' {
                    if chars.get(i + 1) == Some(&'\'') {
                        out.push('\'');
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                out.push(chars[i]);
                i += 1;
            }
            continue;
        }
        let run = chars[i..].iter().take_while(|&&next| next == c).count();
        match c {
            'd' => {
                let run = run.min(4);
                let weekday = (date.weekday as usize).min(6);
                match run {
                    1 => out.push_str(&digits(names, date.day.to_string())),
                    2 => out.push_str(&digits(names, format!("{:02}", date.day))),
                    3 => out.push_str(names.short_days[weekday]),
                    _ => out.push_str(names.long_days[weekday]),
                }
                i += run;
            }
            'M' => {
                let run = run.min(4);
                let month = (date.month.clamp(1, 12) - 1) as usize;
                match run {
                    1 => out.push_str(&digits(names, date.month.to_string())),
                    2 => out.push_str(&digits(names, format!("{:02}", date.month))),
                    3 => out.push_str(names.short_months[month]),
                    _ => out.push_str(names.long_months[month]),
                }
                i += run;
            }
            'y' if run >= 4 => {
                out.push_str(&digits(names, format!("{:04}", date.year)));
                i += 4;
            }
            'y' if run >= 2 => {
                out.push_str(&digits(names, format!("{:02}", date.year.rem_euclid(100))));
                i += 2;
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hypertk::core::geom::Size;
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;

    const POINTER: &str =
        r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;

    struct Fixture {
        shell: Shell,
        _window: HeadlessWindow,
        edit_state: Rc<QsEditState>,
        toolbar: Rc<ShadeToolbar>,
    }

    fn fixture() -> Fixture {
        let shell = ShellContext::headless(HeadlessOptions {
            input: Some(POINTER.to_owned()),
            screen_names: vec!["DP-1".to_owned()],
            ..HeadlessOptions::default()
        });
        shell.services.clock.date.set(date(2026, 12, 24, 4));
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed("DP-1", 1280.0, 720.0, 1.0));
        let dims = Prop::new(hyper_shell_logic::shade::shade_layout::dimensions(true)).read_only();
        let edit_state = QsEditState::new(&shell);
        let window = HeadlessWindow::new(Size::new(1280.0, 720.0));
        let toolbar = ShadeToolbar::new(&shell, profile, dims, edit_state.clone());
        // The tests' expected dates are the C locale's, whatever locale they run in.
        toolbar.locale.set("C".to_owned());
        window.content_item().add_child(&toolbar.item);
        toolbar.item.width.set(600.0);
        window.frame(Duration::from_millis(16));
        Fixture {
            shell,
            _window: window,
            edit_state,
            toolbar,
        }
    }

    #[test]
    fn the_date_is_long_where_it_fits_and_short_where_not() {
        let f = fixture();
        assert_eq!(f.toolbar.long_date.get(), "Thursday, 24 December");
        assert_eq!(f.toolbar.short_date.get(), "Thu, 24 Dec");
        let advance = f.toolbar.parts.long_metrics.implicit_width.get();
        if advance <= 0.0 {
            println!("skipped: no fonts to measure the date with");
            return;
        }
        f.toolbar.item.width.set(4000.0);
        assert_eq!(f.toolbar.date_shown(), "Thursday, 24 December");
        // The date's width is the toolbar's less its margins and the buttons: narrower than the long form.
        let buttons = f.toolbar.parts.end_buttons.width.get();
        f.toolbar.item.width.set(buttons + advance / 2.0);
        assert_eq!(f.toolbar.date_shown(), "Thu, 24 Dec");
    }

    #[test]
    fn the_buttons_of_each_mode() {
        let f = fixture();
        let shown = |toolbar: &ShadeToolbar| {
            toolbar
                .buttons_shown()
                .into_iter()
                .filter(|(_, visible)| *visible)
                .map(|(name, _)| name)
                .collect::<Vec<_>>()
        };
        assert_eq!(shown(&f.toolbar), ["Settings", "Power menu"]);
        assert!(f.toolbar.tray.item.visible.get());
        f.toolbar.show_edit.set(true);
        assert_eq!(shown(&f.toolbar), ["Edit tiles", "Settings", "Power menu"]);
        // Editing on this screen: the title, Done, and Remove while a tile is selected.
        f.edit_state.screen.set("DP-1".to_owned());
        f.edit_state.editing.set(true);
        assert!(f.toolbar.editing.get());
        assert_eq!(f.toolbar.date_shown(), "Edit tiles");
        assert_eq!(shown(&f.toolbar), ["Done"]);
        assert!(!f.toolbar.tray.item.visible.get());
        f.edit_state.select("wifi");
        assert_eq!(shown(&f.toolbar), ["Remove tile", "Done"]);
        f.toolbar.click("Done");
        assert!(!f.edit_state.editing.get());
        assert_eq!(f.edit_state.selected_key.get(), "");
        // Editing on another screen: this toolbar stays as it was.
        f.edit_state.screen.set("HDMI-A-1".to_owned());
        f.edit_state.editing.set(true);
        assert!(!f.toolbar.editing.get());
    }

    #[test]
    fn the_settings_button_closes_the_shade_and_opens_the_settings() {
        let f = fixture();
        f.shell.shell_state.toggle_power_menu("DP-1");
        f.toolbar.click("Settings");
        // docs/SETTINGS.md section 3.3: the shade closes (close_all) and the headless launcher records the request.
        assert_eq!(f.shell.shell_state.power_menu_screen.get(), "");
        assert_eq!(f.shell.settings_app().requests(), ["open "]);
    }

    #[test]
    fn the_power_button_toggles_the_power_menu_on_this_screen() {
        let f = fixture();
        f.toolbar.click("Power menu");
        assert_eq!(f.shell.shell_state.power_menu_screen.get(), "DP-1");
        f.toolbar.click("Power menu");
        assert_eq!(f.shell.shell_state.power_menu_screen.get(), "");
    }

    #[test]
    fn the_sizes_follow_the_dimensions() {
        let f = fixture();
        // Desktop sizing: a 36 dp toolbar and 36 dp buttons for a pointer.
        let profile = &f.toolbar.profile;
        assert_eq!(
            f.toolbar.item.implicit_height.get(),
            profile.dp(36.0) as f32
        );
        assert_eq!(f.toolbar.button_target.get(), profile.dp(36.0));
    }

    fn date(year: i32, month: u32, day: u32, weekday: u32) -> LocalDate {
        LocalDate {
            year,
            month,
            day,
            weekday,
        }
    }

    #[test]
    fn both_patterns_print_the_c_locales_names() {
        // 24 December 2026 is a Thursday (Zeller's congruence: h = (24 + 13·13/5 + 26 + 26/4 + 20/4 + 5·20) mod 7
        // = (24 + 33 + 26 + 6 + 5 + 100) mod 7 = 194 mod 7 = 5, Thursday in Zeller's Saturday-first numbering).
        let christmas_eve = date(2026, 12, 24, 4);
        assert_eq!(
            format_date_in("C", "dddd, d MMMM", &christmas_eve),
            "Thursday, 24 December"
        );
        assert_eq!(
            format_date_in("C", "ddd, d MMM", &christmas_eve),
            "Thu, 24 Dec"
        );
        // 1 March 2027 is a Monday (365 days after 1 March 2026, a Sunday: 365 mod 7 = 1).
        let first = date(2027, 3, 1, 1);
        assert_eq!(
            format_date_in("C", "dddd, d MMMM", &first),
            "Monday, 1 March"
        );
        assert_eq!(format_date_in("C", "ddd, d MMM", &first), "Mon, 1 Mar");
        // 6 September 2026: a Sunday.
        let sunday = date(2026, 9, 6, 0);
        assert_eq!(
            format_date_in("C", "dddd, d MMMM", &sunday),
            "Sunday, 6 September"
        );
        assert_eq!(format_date_in("C", "ddd, d MMM", &sunday), "Sun, 6 Sep");
    }

    #[test]
    fn every_letter_run_follows_qts_rules() {
        let d = date(2009, 5, 7, 4);
        assert_eq!(format_date_in("C", "dd.MM.yyyy", &d), "07.05.2009");
        assert_eq!(format_date_in("C", "d/M/yy", &d), "7/5/09");
        assert_eq!(format_date_in("C", "'day' d", &d), "day 7");
        assert_eq!(format_date_in("C", "d 'o''clock'", &d), "7 o'clock");
    }

    #[test]
    fn the_dates_follow_the_locale_as_qt_prints_them() {
        // Expected texts: Qt 6.12.1's `toLocaleDateString(Qt.locale(name), pattern)` for 24 December 2026 (a
        // Thursday) and 15 May 2027 (a Saturday), observed with `qml`.
        let christmas_eve = date(2026, 12, 24, 4);
        let may = date(2027, 5, 15, 6);
        let cases: [(&str, [&str; 4]); 12] = [
            (
                "pl_PL.UTF-8",
                [
                    "czwartek, 24 grudnia",
                    "czw., 24 gru",
                    "sobota, 15 maja",
                    "sob., 15 maj",
                ],
            ),
            (
                "de_DE.UTF-8",
                [
                    "Donnerstag, 24 Dezember",
                    "Do., 24 Dez.",
                    "Samstag, 15 Mai",
                    "Sa., 15 Mai",
                ],
            ),
            (
                "fr_FR",
                [
                    "jeudi, 24 décembre",
                    "jeu., 24 déc.",
                    "samedi, 15 mai",
                    "sam., 15 mai",
                ],
            ),
            (
                "es_US",
                [
                    "jueves, 24 diciembre",
                    "jue, 24 dic",
                    "sábado, 15 mayo",
                    "sáb, 15 may",
                ],
            ),
            (
                "en_AU",
                [
                    "Thursday, 24 December",
                    "Thu, 24 Dec",
                    "Saturday, 15 May",
                    "Sat, 15 May",
                ],
            ),
            (
                "zh_CN",
                [
                    "星期四, 24 十二月",
                    "周四, 24 12月",
                    "星期六, 15 五月",
                    "周六, 15 5月",
                ],
            ),
            (
                "zh_TW",
                [
                    "星期四, 24 12月",
                    "週四, 24 12月",
                    "星期六, 15 5月",
                    "週六, 15 5月",
                ],
            ),
            (
                "ja_JP",
                [
                    "木曜日, 24 12月",
                    "木, 24 12月",
                    "土曜日, 15 5月",
                    "土, 15 5月",
                ],
            ),
            (
                "ko_KR",
                [
                    "목요일, 24 12월",
                    "목, 24 12월",
                    "토요일, 15 5월",
                    "토, 15 5월",
                ],
            ),
            (
                "hi_IN",
                [
                    "गुरुवार, 24 दिसंबर",
                    "गुरु, 24 दिस॰",
                    "शनिवार, 15 मई",
                    "शनि, 15 मई",
                ],
            ),
            (
                "ar_EG",
                [
                    "الخميس, ٢٤ ديسمبر",
                    "الخميس, ٢٤ ديسمبر",
                    "السبت, ١٥ مايو",
                    "السبت, ١٥ مايو",
                ],
            ),
            // Not listed: the C locale's names.
            (
                "sv_SE.UTF-8",
                [
                    "Thursday, 24 December",
                    "Thu, 24 Dec",
                    "Saturday, 15 May",
                    "Sat, 15 May",
                ],
            ),
        ];
        for (locale, [long, short, may_long, may_short]) in cases {
            assert_eq!(
                format_date_in(locale, "dddd, d MMMM", &christmas_eve),
                long,
                "{locale}"
            );
            assert_eq!(
                format_date_in(locale, "ddd, d MMM", &christmas_eve),
                short,
                "{locale}"
            );
            assert_eq!(
                format_date_in(locale, "dddd, d MMMM", &may),
                may_long,
                "{locale}"
            );
            assert_eq!(
                format_date_in(locale, "ddd, d MMM", &may),
                may_short,
                "{locale}"
            );
        }
        // Australian and British English shorten some months differently (observed: "June", "Sept").
        let september = date(2027, 9, 15, 3);
        assert_eq!(
            format_date_in("en_AU", "ddd, d MMM", &september),
            "Wed, 15 Sept"
        );
        assert_eq!(
            format_date_in("en_GB", "ddd, d MMM", &september),
            "Wed, 15 Sept"
        );
        assert_eq!(
            format_date_in("en_US", "ddd, d MMM", &september),
            "Wed, 15 Sep"
        );
        assert_eq!(format_date_in("", "ddd, d MMM", &september), "Wed, 15 Sep");
        assert_eq!(
            format_date_in("POSIX", "ddd, d MMM", &september),
            "Wed, 15 Sep"
        );
    }

    #[test]
    fn the_toolbar_writes_the_date_in_its_locale() {
        let f = fixture();
        f.toolbar.locale.set("pl_PL.UTF-8".to_owned());
        assert_eq!(f.toolbar.long_date.get(), "czwartek, 24 grudnia");
        assert_eq!(f.toolbar.short_date.get(), "czw., 24 gru");
        f.toolbar.item.width.set(4000.0);
        assert_eq!(f.toolbar.date_shown(), "czwartek, 24 grudnia");
    }
}
