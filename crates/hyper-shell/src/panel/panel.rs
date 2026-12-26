// Ported from hyper-shell (Apache-2.0):
//   Modules/Panel/Panel.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: `RowLayout` is a `Row` with a filler between the start and end groups; the clock's pattern is Qt's short time
// pattern of the locale filtered as the QML does (`clock_pattern`); the battery is the `Battery` adapter (UPower), the
// network icons the `Network` adapter. The notification icons (the QML's `OptionalLoader` of
// Modules/Notifications/NotificationIcons.qml, which always loads in this shell: the Notifications files are part of
// it) are `NotificationIcons`, made after the clock with its `maxWidth` and `color` bound as the QML's `Binding`s bind
// them; the tray is `PanelTray` at the start of the end group. The pull is a `TouchDragHandler`
// (Widgets/TouchDragHandler.qml): `lifted` gives the speed of the last moves in px per ms, which `ShadeControl::end_drag`
// takes in px per s (× 1000, as the QML).
//
// Owner: shell-surfaces (P1); p2-osd-power-tray-dialogs (P2: the notification icons and the tray); next-frame-dock
// (fleet 3, docs/NEXT-PORT.md: the tray's fade and the pull).

use std::rc::Rc;

use hyper_shell_logic::js;
use hyper_shell_logic::shade::shade_layout;
use hypertk::input::CursorShape;
use hypertk::{HoverHandler, Item, Memo, Prop, Row, TapHandler, Text};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::notifications::notification_icons::NotificationIcons;
use crate::panel::panel_tray::PanelTray;
use crate::services::battery::BatteryState;
use crate::widgets::icon::{self, Icon};
use crate::widgets::touch_drag_handler::TouchDragHandler;

/// The panel in the frame's top band, laid out like Android's status bar: the clock and the notification icons at the
/// start, the tray's icons (while the shade is not all the way open: they fade out as it comes in), the
/// do-not-disturb, network and battery icons at the end. A finger or a pen dragging down pulls the shade
/// (`ShadeControl`); a click or a tap toggles it.
#[allow(dead_code)] // Contract members that later phases read.
pub struct Panel {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `startInset`: 5 logical px.
    pub start_inset: Prop<f64>,
    /// `endInset`: 5 logical px.
    pub end_inset: Prop<f64>,
    /// `iconSize`: `dp(17)`.
    pub icon_size: Memo<f64>,
    /// `textSize`: `dp(14)`.
    pub text_size: Memo<f64>,
    /// `screenName`.
    pub screen_name: String,
    /// `shadeOpen`.
    pub shade_open: Memo<bool>,
    /// The clock's text.
    pub clock_text: Memo<String>,
    parts: PanelParts,
    shell: Shell,
}

/// The panel's children and handlers.
#[allow(dead_code)] // The children are kept with the panel.
struct PanelParts {
    start_group: Row,
    end_group: Row,
    clock: Text,
    notification_icons: Rc<NotificationIcons>,
    tray: Rc<PanelTray>,
    do_not_disturb: Rc<Icon>,
    lan: Rc<Icon>,
    wifi: Rc<Icon>,
    battery: Rc<Icon>,
    _hover: HoverHandler,
    tap: TapHandler,
    drag: Rc<TouchDragHandler>,
}

/// The locale the clock follows: `LC_ALL`, else `LC_TIME`, else `LANG` (empty values count as unset).
fn locale_from_env() -> String {
    ["LC_ALL", "LC_TIME", "LANG"]
        .iter()
        .find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()))
        .unwrap_or_default()
}

impl Panel {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>) -> Rc<Panel> {
        let theme = shell.theme.clone();
        let item = Item::new();
        let screen_name = profile.screen.name.clone();
        let start_inset = Prop::new(5.0);
        let end_inset = Prop::new(5.0);
        let icon_size = {
            let profile = profile.clone();
            Memo::new(move || profile.dp(17.0))
        };
        let text_size = {
            let profile = profile.clone();
            Memo::new(move || profile.dp(14.0))
        };
        let shade_open = {
            let (state, screen) = (shell.shell_state.clone(), screen_name.clone());
            Memo::new(move || state.shade_screen.with(|shade| *shade == screen))
        };
        let pattern = clock_pattern(&locale_from_env());
        let clock_text = {
            let clock = shell.services.clock.clone();
            Memo::new(move || {
                let time = clock.time.get();
                format_time(&pattern, time.hour, time.minute)
            })
        };

        // The RowLayout: the start group at the left margin, the end group at the right one.
        let start_group = Row::new();
        item.add_child(&start_group);
        {
            let profile = profile.clone();
            start_group.spacing.bind(move || profile.dp(6.0) as f32);
        }
        {
            let start_inset = start_inset.clone();
            start_group.x.bind(move || start_inset.get() as f32);
        }
        {
            let (height, group) = (item.height.clone(), start_group.height.clone());
            start_group
                .y
                .bind(move || (height.get() - group.get()) / 2.0);
        }

        let clock = icon::text(shell);
        start_group.add_child(&clock);
        clock
            .anchors()
            .vertical_center(Some(start_group.vertical_center()));
        {
            let clock_text = clock_text.clone();
            clock.text.bind(move || clock_text.get());
        }
        {
            let theme = theme.clone();
            clock.color.bind(move || theme.surface_text.get());
        }
        {
            let text_size = text_size.clone();
            clock
                .font_size
                .bind(move || icon::pixel_size(text_size.get()));
        }
        clock.font_weight.set(icon::MEDIUM);

        // The notifications' app icons, in the room the start part leaves after the clock (making them makes the
        // notification store, and with it the notification server's subscription, as the QML panel's loader does).
        let notification_icons =
            NotificationIcons::new(shell, profile.clone(), icon_size.get_untracked());
        start_group.add_child(&notification_icons.item);
        notification_icons
            .item
            .anchors()
            .vertical_center(Some(start_group.vertical_center()));
        {
            let icon_size = icon_size.clone();
            notification_icons.icon_size.bind(move || icon_size.get());
        }
        {
            let (width, start_inset, clock_width, profile) = (
                item.width.clone(),
                start_inset.clone(),
                clock.width.clone(),
                profile.clone(),
            );
            notification_icons.max_width.bind(move || {
                (f64::from(width.get()) * 0.75
                    - start_inset.get()
                    - f64::from(clock_width.get())
                    - profile.dp(24.0))
                .max(0.0)
            });
        }
        {
            let clock_color = clock.color.clone();
            notification_icons.color.bind(move || clock_color.get());
        }

        let end_group = Row::new();
        item.add_child(&end_group);
        {
            let profile = profile.clone();
            end_group.spacing.bind(move || profile.dp(4.0) as f32);
        }
        // The system icons' glyphs keep 2/24 of their size free on each side (Material Symbols' live area is 20 of
        // 24): without it, the icon itself stands at endInset.
        {
            let (width, end_inset, icon_size, group) = (
                item.width.clone(),
                end_inset.clone(),
                icon_size.clone(),
                end_group.width.clone(),
            );
            end_group.x.bind(move || {
                let right_margin = end_inset.get() - js::round(icon_size.get() * 2.0 / 24.0);
                (f64::from(width.get()) - right_margin - f64::from(group.get())) as f32
            });
        }
        {
            let (height, group) = (item.height.clone(), end_group.height.clone());
            end_group.y.bind(move || (height.get() - group.get()) / 2.0);
        }
        let end_icon = |name: &str, filled: bool| {
            let icon = Icon::new(shell);
            end_group.add_child(&icon.item);
            icon.item
                .anchors()
                .vertical_center(Some(end_group.vertical_center()));
            icon.name.set(name.to_owned());
            {
                let icon_size = icon_size.clone();
                icon.size.bind(move || icon_size.get());
            }
            {
                let theme = theme.clone();
                icon.color.bind(move || theme.surface_text.get());
            }
            icon.filled.set(filled);
            icon
        };
        // The system tray's icons, while the shade is not all the way open here (open, they are in its toolbar): they
        // fade out as it comes in and are gone the moment it is open, and come back as it goes.
        let tray = PanelTray::new(shell, icon_size.get_untracked());
        end_group.add_child(&tray.item);
        tray.item
            .anchors()
            .vertical_center(Some(end_group.vertical_center()));
        {
            let (shade, screen) = (shell.shade_control.clone(), screen_name.clone());
            tray.item.opacity.bind(move || {
                let expansion = shade
                    .expansion
                    .with(|expansion| expansion.get(&screen).copied().unwrap_or(0.0));
                shade_layout::tray_alpha(expansion) as f32
            });
        }
        {
            let opacity = tray.item.opacity.clone();
            tray.item.visible.bind(move || opacity.get() > 0.0);
        }
        {
            let icon_size = icon_size.clone();
            tray.icon_size.bind(move || icon_size.get());
        }
        {
            let width = item.width.clone();
            tray.max_width.bind(move || f64::from(width.get()) * 0.2);
        }
        {
            let theme = theme.clone();
            tray.color.bind(move || theme.surface_text.get());
        }
        let do_not_disturb = end_icon("do_not_disturb_on", false);
        {
            let settings = shell.settings.clone();
            do_not_disturb
                .item
                .visible
                .bind(move || settings.do_not_disturb.get());
        }
        let network = shell.services.network.clone();
        let lan = end_icon("lan", true);
        {
            let network = network.clone();
            lan.item.visible.bind(move || network.wired_connected.get());
        }
        let wifi = end_icon("", true);
        {
            let network = network.clone();
            wifi.item
                .visible
                .bind(move || !network.wired_connected.get() && network.wifi_present.get());
        }
        {
            let network = network.clone();
            wifi.name
                .bind(move || wifi_icon(network.wifi_strength.get()).to_owned());
        }
        let battery_state = shell.services.battery.clone();
        let battery = end_icon("", true);
        {
            let battery_state = battery_state.clone();
            battery
                .item
                .visible
                .bind(move || battery_state.is_laptop_battery.get());
        }
        {
            let battery_state = battery_state.clone();
            battery.name.bind(move || {
                battery_icon(battery_state.percentage.get(), battery_state.state.get())
            });
        }
        battery.item.rotation.set(90.0);

        let hover = HoverHandler::new(&item);
        hover.cursor_shape.set(Some(CursorShape::Pointer));
        let tap = TapHandler::new(&item);
        // A finger or a pen dragging down: the shade on this screen follows it (ShadeControl), and settles open or
        // closed when it lets go, by the speed of its last moves; a cancelled touch closes it again (TouchDragHandler).
        // A mouse clicks instead (a drag is a touch's). While the shade is open here, the panel only takes clicks.
        let drag = TouchDragHandler::new(&item, &shell.services.hyprland);
        drag.drag.x_axis.update(|axis| axis.enabled = false);

        let panel = Rc::new(Panel {
            item,
            profile,
            start_inset,
            end_inset,
            icon_size,
            text_size,
            screen_name,
            shade_open,
            clock_text,
            parts: PanelParts {
                start_group,
                end_group,
                clock,
                notification_icons,
                tray,
                do_not_disturb,
                lan,
                wifi,
                battery,
                _hover: hover,
                tap,
                drag,
            },
            shell: shell.clone(),
        });
        {
            let weak = Rc::downgrade(&panel);
            panel
                .parts
                .tap
                .tapped
                .connect(move |_| {
                    if let Some(panel) = weak.upgrade() {
                        panel.clicked();
                    }
                })
                .detach();
        }
        let drag = &panel.parts.drag;
        {
            let weak = Rc::downgrade(&panel);
            panel
                .item
                .scope()
                .add(drag.drag.active.on_change(move |&active| {
                    let Some(panel) = weak.upgrade() else {
                        return;
                    };
                    if active && !panel.shade_open.get_untracked() {
                        panel.shell.shade_control.begin_drag(&panel.screen_name);
                    }
                }));
        }
        {
            let weak = Rc::downgrade(&panel);
            panel
                .item
                .scope()
                .add(drag.lifted.connect(move |&(_, velocity_y)| {
                    let Some(panel) = weak.upgrade() else {
                        return;
                    };
                    // ShadeControl takes logical pixels per second.
                    let shade = &panel.shell.shade_control;
                    if shade.drag_screen.get_untracked() == panel.screen_name {
                        shade.end_drag(velocity_y * 1000.0);
                    }
                }));
        }
        {
            let weak = Rc::downgrade(&panel);
            panel.item.scope().add(drag.cancelled.connect(move |()| {
                let Some(panel) = weak.upgrade() else {
                    return;
                };
                let shade = &panel.shell.shade_control;
                if shade.drag_screen.get_untracked() == panel.screen_name {
                    shade.cancel_drag();
                }
            }));
        }
        {
            let weak = Rc::downgrade(&panel);
            panel
                .item
                .scope()
                .add(drag.drag.active_translation.on_change(move |translation| {
                    let Some(panel) = weak.upgrade() else {
                        return;
                    };
                    let shade = &panel.shell.shade_control;
                    if panel.parts.drag.drag.active.get_untracked()
                        && shade.drag_screen.get_untracked() == panel.screen_name
                    {
                        shade.move_drag(f64::from(translation.y));
                    }
                }));
        }
        panel
    }

    /// `clicked()`: the shade opens, or closes when it is open here.
    pub fn clicked(&self) {
        if self.shade_open.get_untracked() {
            self.shell.shell_state.close_all();
        } else {
            self.shell
                .shell_state
                .open_shade(&self.screen_name, "notifications");
        }
    }
}

/// `batteryIcon()` of a percentage (0 to 1) and state.
pub fn battery_icon(percentage: f64, state: BatteryState) -> String {
    let level = js::round(percentage * 7.0);
    if matches!(state, BatteryState::Charging | BatteryState::FullyCharged) {
        return "battery_charging_full".to_owned();
    }
    if level >= 7.0 {
        "battery_full".to_owned()
    } else {
        format!("battery_{}_bar", js::number_to_string(level.max(0.0)))
    }
}

/// `wifiIcon()` of the connected network's signal strength (`None`: connected to none).
pub fn wifi_icon(strength: Option<f64>) -> &'static str {
    let Some(strength) = strength else {
        return "signal_wifi_off";
    };
    if strength > 0.75 {
        "signal_wifi_4_bar"
    } else if strength > 0.5 {
        "network_wifi_3_bar"
    } else if strength > 0.25 {
        "network_wifi_2_bar"
    } else {
        "network_wifi_1_bar"
    }
}

/// Qt's `QLocale(name).timeFormat(QLocale::ShortFormat)` for the locales hyper-shell knows, as Qt 6.12.1 reports them
/// (observed with `qml`, offscreen; docs/SHELL.md, "Panel details"); `None`: a locale not listed.
fn qt_short_time_format(locale: &str) -> Option<&'static str> {
    Some(match locale {
        "" | "C" | "POSIX" => "HH:mm",
        "en_US" | "en_CA" | "en_AU" | "es_US" => "h:mm\u{202f}Ap",
        "en_GB" | "de_DE" | "fr_FR" | "pl_PL" | "zh_CN" => "HH:mm",
        "ja_JP" => "H:mm",
        "ko_KR" => "Ap h:mm",
        "zh_TW" => "Aph:mm",
        "hi_IN" | "ar_EG" => "h:mm Ap",
        _ => return None,
    })
}

/// The clock's pattern for a locale name (`LC_ALL`, else `LC_TIME`, else `LANG`; "" for none):
/// `Qt.locale().timeFormat(Locale.ShortFormat).replace(/[^Hhm: ap]/g, "").trim() || "HH:mm"` (docs/SHELL.md, "Panel").
pub fn clock_pattern(locale: &str) -> String {
    // The name before the codeset and the modifier (`pl_PL.UTF-8`, `sr_RS@latin`).
    let name = locale.split(['.', '@']).next().unwrap_or_default();
    let format = qt_short_time_format(name).unwrap_or("HH:mm");
    let kept: String = format
        .chars()
        .filter(|c| matches!(c, 'H' | 'h' | 'm' | ':' | ' ' | 'a' | 'p'))
        .collect();
    let trimmed = js::trim(&kept);
    if trimmed.is_empty() {
        "HH:mm".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// `Qt.formatTime` of a time of day with a filtered pattern, by Qt's rules for the characters the filter keeps:
/// `H`/`HH` the hour 0-23 (unpadded/padded), `h`/`hh` the hour 1-12 when the pattern has an am/pm marker (`a` or `ap`,
/// which become "am"/"pm") and 0-23 otherwise, `m`/`mm` the minutes, every other character (a lone `p`, `:`, spaces)
/// as it is.
pub fn format_time(pattern: &str, hour: u32, minute: u32) -> String {
    let chars: Vec<char> = pattern.chars().collect();
    let am_pm = chars.contains(&'a');
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            'H' | 'h' | 'm' => {
                let run = if chars.get(i + 1) == Some(&c) { 2 } else { 1 };
                let value = match c {
                    'H' => hour,
                    'h' if am_pm => match hour % 12 {
                        0 => 12,
                        h => h,
                    },
                    'h' => hour,
                    _ => minute,
                };
                if run == 2 {
                    out.push_str(&format!("{value:02}"));
                } else {
                    out.push_str(&value.to_string());
                }
                i += run;
            }
            'a' => {
                out.push_str(if hour < 12 { "am" } else { "pm" });
                i += if chars.get(i + 1) == Some(&'p') { 2 } else { 1 };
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

    use hyper_shell_logic::core::drawer;
    use hypertk::core::geom::{Point, Size};
    use hypertk::input::{DeviceClass, MotionAction};
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;
    use crate::services::clock::LocalTime;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    #[test]
    fn battery_icons() {
        assert_eq!(
            battery_icon(0.5, BatteryState::Charging),
            "battery_charging_full"
        );
        assert_eq!(
            battery_icon(1.0, BatteryState::FullyCharged),
            "battery_charging_full"
        );
        assert_eq!(battery_icon(1.0, BatteryState::Discharging), "battery_full");
        // round(0.93 × 7) = round(6.51) = 7.
        assert_eq!(
            battery_icon(0.93, BatteryState::Discharging),
            "battery_full"
        );
        // round(0.5 × 7) = round(3.5) = 4 (JS rounds .5 up).
        assert_eq!(
            battery_icon(0.5, BatteryState::Discharging),
            "battery_4_bar"
        );
        assert_eq!(
            battery_icon(0.0, BatteryState::Discharging),
            "battery_0_bar"
        );
        assert_eq!(battery_icon(0.07, BatteryState::Unknown), "battery_0_bar");
        assert_eq!(
            battery_icon(0.15, BatteryState::Discharging),
            "battery_1_bar"
        );
    }

    #[test]
    fn wifi_icons() {
        assert_eq!(wifi_icon(None), "signal_wifi_off");
        assert_eq!(wifi_icon(Some(0.8)), "signal_wifi_4_bar");
        assert_eq!(wifi_icon(Some(0.75)), "network_wifi_3_bar");
        assert_eq!(wifi_icon(Some(0.5)), "network_wifi_2_bar");
        assert_eq!(wifi_icon(Some(0.25)), "network_wifi_1_bar");
        assert_eq!(wifi_icon(Some(0.0)), "network_wifi_1_bar");
    }

    #[test]
    fn clock_patterns() {
        for (locale, pattern) in [
            ("", "HH:mm"),
            ("C", "HH:mm"),
            ("POSIX", "HH:mm"),
            ("C.UTF-8", "HH:mm"),
            ("en_US.UTF-8", "h:mmp"),
            ("en_CA", "h:mmp"),
            ("en_AU.UTF-8", "h:mmp"),
            ("es_US", "h:mmp"),
            ("en_GB.UTF-8", "HH:mm"),
            ("de_DE.UTF-8", "HH:mm"),
            ("fr_FR", "HH:mm"),
            ("pl_PL.UTF-8", "HH:mm"),
            ("zh_CN.UTF-8", "HH:mm"),
            ("ja_JP.UTF-8", "H:mm"),
            ("ko_KR.UTF-8", "p h:mm"),
            ("zh_TW.UTF-8", "ph:mm"),
            ("hi_IN", "h:mm p"),
            ("ar_EG.UTF-8", "h:mm p"),
            ("sv_SE.UTF-8", "HH:mm"),
            ("sr_RS@latin", "HH:mm"),
        ] {
            assert_eq!(clock_pattern(locale), pattern, "{locale}");
        }
    }

    #[test]
    fn formatting() {
        // No am/pm marker remains: h is 0-23, the lone p is literal (observed).
        assert_eq!(format_time("h:mmp", 14, 35), "14:35p");
        assert_eq!(format_time("h:mmp", 9, 5), "9:05p");
        assert_eq!(format_time("HH:mm", 9, 5), "09:05");
        assert_eq!(format_time("H:mm", 0, 7), "0:07");
        assert_eq!(format_time("p h:mm", 21, 0), "p 21:00");
        assert_eq!(format_time("h:mm p", 0, 30), "0:30 p");
        // With a marker: 12-hour clock.
        assert_eq!(format_time("h:mm ap", 0, 30), "12:30 am");
        assert_eq!(format_time("hh:mm a", 13, 4), "01:04 pm");
    }

    struct Fixture {
        shell: Shell,
        window: HeadlessWindow,
        panel: Rc<Panel>,
    }

    fn fixture() -> Fixture {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
        let window = HeadlessWindow::new(Size::new(1280.0, 720.0));
        let panel = Panel::new(&shell, profile.clone());
        window.content_item().add_child(&panel.item);
        panel.item.width.set(1280.0);
        panel.item.height.set(profile.top_band.get() as f32);
        window.frame(ms(1000));
        Fixture {
            shell,
            window,
            panel,
        }
    }

    #[test]
    fn the_clock_renders_at_a_whole_pixel_size() {
        // The rig's scale 1.5 output: 0.667 px/dp, the clock's dp(14) is 9.33 px; QML's int `font.pixelSize` makes it 9.
        let shell = ShellContext::headless(HeadlessOptions::default());
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.5));
        let panel = Panel::new(&shell, profile);
        assert!(
            (panel.text_size.get() - 28.0 / 3.0).abs() < 1e-9,
            "{}",
            panel.text_size.get()
        );
        assert_eq!(panel.parts.clock.font_size.get(), 9.0);
    }

    #[test]
    fn sizes_and_clock() {
        let f = fixture();
        let profile = &f.panel.profile;
        assert_eq!(f.panel.icon_size.get(), profile.dp(17.0));
        assert_eq!(f.panel.text_size.get(), profile.dp(14.0));
        assert_eq!(f.panel.parts.start_group.x.get(), 5.0);
        assert_eq!(
            f.panel.parts.start_group.spacing.get() as f64,
            profile.dp(6.0)
        );
        assert_eq!(
            f.panel.parts.end_group.spacing.get() as f64,
            profile.dp(4.0)
        );
        f.shell
            .services
            .clock
            .time
            .set(LocalTime { hour: 7, minute: 3 });
        let expected = format_time(&clock_pattern(&locale_from_env()), 7, 3);
        assert_eq!(f.panel.clock_text.get(), expected);
        assert_eq!(f.panel.parts.clock.text.get(), expected);
        // Without devices nothing shows at the end; a laptop battery shows, rotated.
        assert!(!f.panel.parts.battery.item.visible.get());
        assert!(!f.panel.parts.lan.item.visible.get());
        assert!(!f.panel.parts.wifi.item.visible.get());
        assert!(!f.panel.parts.do_not_disturb.item.visible.get());
        let battery = &f.shell.services.battery;
        battery.is_laptop_battery.set(true);
        battery.percentage.set(0.5);
        battery.state.set(BatteryState::Discharging);
        assert!(f.panel.parts.battery.item.visible.get());
        assert_eq!(f.panel.parts.battery.name.get(), "battery_4_bar");
        assert_eq!(f.panel.parts.battery.item.rotation.get(), 90.0);
        // The end group's right edge: endInset − round(iconSize × 2 / 24) from the panel's right edge.
        f.window.frame(ms(1016));
        let right =
            f64::from(f.panel.parts.end_group.x.get() + f.panel.parts.end_group.width.get());
        let margin = 5.0 - js::round(f.panel.icon_size.get() * 2.0 / 24.0);
        assert_eq!(right, 1280.0 - margin);
        f.shell.settings.do_not_disturb.set(true);
        assert!(f.panel.parts.do_not_disturb.item.visible.get());
    }

    #[test]
    fn the_notification_icons_and_the_tray_are_placed_and_bound() {
        let f = fixture();
        let profile = &f.panel.profile;
        let parts = &f.panel.parts;
        // The icons after the clock in the start group, the tray first in the end group (Panel.qml).
        let start: Vec<_> = parts.start_group.children();
        assert_eq!(start.len(), 2);
        assert!(start[0] == parts.clock.item);
        assert!(start[1] == parts.notification_icons.item);
        let end: Vec<_> = parts.end_group.children();
        assert!(end[0] == parts.tray.item);
        assert!(end[1] == parts.do_not_disturb.item);
        // maxWidth: max(0, width × 0.75 − startInset − clock width − dp(24)); the clock's colour.
        let expected =
            (1280.0 * 0.75 - 5.0 - f64::from(parts.clock.width.get()) - profile.dp(24.0)).max(0.0);
        assert!((parts.notification_icons.max_width.get() - expected).abs() < 1e-6);
        assert_eq!(parts.notification_icons.icon_size.get(), profile.dp(17.0));
        assert_eq!(
            parts.notification_icons.color.get(),
            parts.clock.color.get()
        );
        f.panel.item.width.set(400.0);
        let expected =
            (400.0 * 0.75 - 5.0 - f64::from(parts.clock.width.get()) - profile.dp(24.0)).max(0.0);
        assert!((parts.notification_icons.max_width.get() - expected).abs() < 1e-6);
        // The tray: width × 0.2, the icon size, surfaceText.
        assert_eq!(parts.tray.max_width.get(), 400.0 * 0.2);
        assert_eq!(parts.tray.icon_size.get(), profile.dp(17.0));
        assert_eq!(parts.tray.color.get(), f.shell.theme.surface_text.get());
    }

    #[test]
    fn the_tray_fades_out_as_the_shade_opens() {
        let f = fixture();
        let tray = &f.panel.parts.tray.item;
        let shade = &f.shell.shade_control;
        // Closed: all there. shadeLayout.js trayAlpha: 1 − constrainedMap(0, 1, 0, 1, expansion).
        assert_eq!(tray.opacity.get(), 1.0);
        assert!(tray.visible.get());
        for expansion in [0.0, 0.25, 0.5, 0.75] {
            shade.set_expansion("HEADLESS-1", expansion);
            assert_eq!(
                tray.opacity.get(),
                shade_layout::tray_alpha(expansion) as f32,
                "at {expansion}"
            );
            assert!(tray.visible.get(), "still there at {expansion}");
        }
        assert_eq!(shade_layout::tray_alpha(0.5), 0.5);
        // Gone the moment the shade is all the way open, back as it goes.
        shade.set_expansion("HEADLESS-1", 1.0);
        assert_eq!(tray.opacity.get(), 0.0);
        assert!(!tray.visible.get());
        shade.set_expansion("HEADLESS-1", 0.9);
        assert!(tray.visible.get());
        assert!((tray.opacity.get() - 0.1).abs() < 1e-6);
        shade.set_expansion("HEADLESS-1", 0.0);
        assert_eq!(tray.opacity.get(), 1.0);
        // The shade on another screen leaves the tray here.
        shade.set_expansion("HEADLESS-2", 1.0);
        assert_eq!(tray.opacity.get(), 1.0);
        assert!(tray.visible.get());
    }

    #[test]
    fn tap_toggles_the_shade() {
        let f = fixture();
        let at = Point::new(640.0, 5.0);
        f.window
            .motion(MotionAction::Down, DeviceClass::Mouse, at, ms(1100));
        f.window
            .motion(MotionAction::Up, DeviceClass::Mouse, at, ms(1150));
        assert_eq!(f.shell.shell_state.shade_screen.get(), "HEADLESS-1");
        assert!(f.panel.shade_open.get());
        f.window
            .motion(MotionAction::Down, DeviceClass::TouchScreen, at, ms(1400));
        f.window
            .motion(MotionAction::Up, DeviceClass::TouchScreen, at, ms(1450));
        assert_eq!(f.shell.shell_state.shade_screen.get(), "");
    }

    #[test]
    fn touch_drag_pulls_the_shade() {
        let f = fixture();
        let shade = &f.shell.shade_control;
        let released = Rc::new(std::cell::RefCell::new(Vec::new()));
        {
            let released = released.clone();
            shade
                .drag_released
                .connect(move |event| released.borrow_mut().push(event.clone()))
                .detach();
        }
        let mut y = 5.0;
        let mut t = 2000;
        f.window.motion(
            MotionAction::Down,
            DeviceClass::TouchScreen,
            Point::new(600.0, y),
            ms(t),
        );
        let mut distances = Vec::new();
        for _ in 0..10 {
            y += 20.0;
            t += 16;
            f.window.motion(
                MotionAction::Move,
                DeviceClass::TouchScreen,
                Point::new(600.0, y),
                ms(t),
            );
            distances.push(shade.drag_distance.get());
            if shade.drag_screen.get() == "HEADLESS-1" {
                assert!(f.panel.parts.drag.drag.active.get());
            }
        }
        assert_eq!(shade.drag_screen.get(), "HEADLESS-1");
        // The distance follows this drag's own translation (activeTranslation): from the first move, where the drag
        // turned active (20 px is past the 8 dp slop).
        assert_eq!(*distances.last().unwrap(), f64::from(y - 25.0));
        f.window.motion(
            MotionAction::Up,
            DeviceClass::TouchScreen,
            Point::new(600.0, y),
            ms(t + 16),
        );
        assert_eq!(shade.drag_screen.get(), "");
        let released = released.borrow();
        assert_eq!(released.len(), 1);
        assert_eq!(released[0].0, "HEADLESS-1");
        // The speed of the last moves (TouchDragHandler: 20 px per 16 ms, then a rest of 16 ms at the lift), px per s.
        assert!(released[0].1 > 0.0, "moving down: {}", released[0].1);
        // A mouse drags nothing (it clicks).
        f.window.motion(
            MotionAction::Down,
            DeviceClass::Mouse,
            Point::new(600.0, 5.0),
            ms(3000),
        );
        f.window.motion(
            MotionAction::Move,
            DeviceClass::Mouse,
            Point::new(600.0, 105.0),
            ms(3016),
        );
        assert_eq!(shade.drag_screen.get(), "");
        f.window.motion(
            MotionAction::Up,
            DeviceClass::Mouse,
            Point::new(600.0, 105.0),
            ms(3032),
        );
    }

    #[test]
    fn a_cancelled_pull_closes_the_shade_again() {
        let f = fixture();
        let shade = &f.shell.shade_control;
        let cancelled = Rc::new(std::cell::RefCell::new(Vec::new()));
        {
            let cancelled = cancelled.clone();
            shade
                .drag_cancelled
                .connect(move |screen| cancelled.borrow_mut().push(screen.clone()))
                .detach();
        }
        let released = Rc::new(std::cell::Cell::new(0));
        {
            let released = released.clone();
            shade
                .drag_released
                .connect(move |_| released.set(released.get() + 1))
                .detach();
        }
        let mut t = 2000;
        f.window.motion(
            MotionAction::Down,
            DeviceClass::TouchScreen,
            Point::new(600.0, 5.0),
            ms(t),
        );
        for step in 1..=5 {
            t += 16;
            f.window.motion(
                MotionAction::Move,
                DeviceClass::TouchScreen,
                Point::new(600.0, 5.0 + 30.0 * step as f32),
                ms(t),
            );
        }
        assert_eq!(shade.drag_screen.get(), "HEADLESS-1");
        assert!(shade.drag_distance.get() > 0.0);
        // The compositor takes the touch: nothing is decided, ShadeControl.cancelDrag.
        f.window.motion(
            MotionAction::Cancel,
            DeviceClass::TouchScreen,
            Point::new(600.0, 155.0),
            ms(t + 16),
        );
        assert_eq!(*cancelled.borrow(), ["HEADLESS-1"]);
        assert_eq!(released.get(), 0, "a cancel is no release");
        assert_eq!(shade.drag_screen.get(), "");
        assert_eq!(shade.drag_distance.get(), 0.0);
    }

    #[test]
    fn the_pulls_release_takes_the_speed_in_px_per_s() {
        let f = fixture();
        let shade = &f.shell.shade_control;
        let released = Rc::new(std::cell::RefCell::new(Vec::new()));
        {
            let released = released.clone();
            shade
                .drag_released
                .connect(move |event| released.borrow_mut().push(event.clone()))
                .detach();
        }
        let clock = Rc::new(std::cell::Cell::new(0.0));
        {
            let clock = clock.clone();
            f.panel.parts.drag.set_clock(move || clock.get());
        }
        let touch = |action, y: f32, t: u64| {
            clock.set(t as f64);
            f.window.motion(
                action,
                DeviceClass::TouchScreen,
                Point::new(600.0, y),
                ms(t),
            );
        };
        touch(MotionAction::Down, 5.0, 2000);
        for step in 1..=4u64 {
            touch(
                MotionAction::Move,
                5.0 + 24.0 * step as f32,
                2000 + 16 * step,
            );
        }
        touch(MotionAction::Up, 101.0, 2080);
        // The samples: the activation point, the moves, the lift (TouchDragHandler.qml); ShadeControl gets × 1000.
        let mut samples = drawer::add_sample(&[], 2016.0, 600.0, 29.0);
        for step in 2..=4u64 {
            samples = drawer::add_sample(
                &samples,
                (2000 + 16 * step) as f64,
                600.0,
                5.0 + 24.0 * step as f64,
            );
        }
        samples = drawer::add_sample(&samples, 2080.0, 600.0, 101.0);
        let expected = drawer::velocity(&samples, drawer::Axis::Y) * 1000.0;
        let released = released.borrow();
        assert_eq!(released.len(), 1);
        assert_eq!(released[0], ("HEADLESS-1".to_owned(), expected));
    }
}
