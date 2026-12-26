// Ported from hyper-shell (Apache-2.0):
//   Modules/Lock/LockStatusBar.qml
// See LICENSES/Apache-2.0.txt.
//
// The status bar over the lock screen, as Android's keyguard shows it (SystemUI KeyguardStatusBarView): no clock, as
// the lock screen has its own, and the system icons with the battery's percentage at the end. Sizes like the panel's.
//
// PORT: `UPower.displayDevice` is the battery adapter (`services::battery`), `Networking` the network adapter's
// `wifi_present`, `wifi_strength` and `wired_connected` (`services::network`), as the panel reads them;
// `batteryIcon()` and `wifiIcon()` are the panel's `panel::battery_icon` and `panel::wifi_icon` (the same functions in
// the QML files); the `RowLayout` with a filler is a right-aligned row (`row_places`): the visible items from the end,
// `spacing` between them, a `Layout.leftMargin` before its item, each centred vertically.
//
// Owner: p4-lock (docs/SHELL-P4.md).

use std::rc::Rc;

use hyper_shell_logic::js;
use hypertk::{Item, Memo, Prop, Text};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::panel::panel::{battery_icon, wifi_icon};
use crate::widgets::icon::{self, Icon, MEDIUM, pixel_size};

/// The x of each item of a right-aligned row ending at `end`: `items` are (visible, width, left margin) in the row's
/// order; invisible items take no room and keep x 0.
pub(crate) fn row_places(end: f64, spacing: f64, items: &[(bool, f64, f64)]) -> Vec<f64> {
    let mut places = vec![0.0; items.len()];
    let mut right = end;
    let mut first = true;
    for (slot, &(visible, width, left_margin)) in items.iter().enumerate().rev() {
        if !visible {
            continue;
        }
        if !first {
            right -= spacing;
        }
        first = false;
        places[slot] = right - width;
        right -= width + left_margin;
    }
    places
}

/// The lock screen's status bar (`LockStatusBar.qml`).
#[allow(
    dead_code,
    reason = "members of the QML file's interface (docs/SHELL-P4.md), read by its tests and later phases"
)]
pub struct LockStatusBar {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `sideInset`.
    pub side_inset: Prop<f64>,
    /// `hasBattery`.
    pub has_battery: Memo<bool>,
    /// The battery's text: `round(percentage * 100)` and "%".
    pub battery_text: Memo<String>,
    /// `batteryIcon()`.
    pub battery_icon: Memo<String>,
    /// `wifiIcon()`, shown while a Wi-Fi device is there and no wired one is connected.
    pub wifi_icon: Memo<String>,
    lan: Rc<Icon>,
    wifi: Rc<Icon>,
    percentage: Text,
    battery: Rc<Icon>,
}

impl LockStatusBar {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>, parent: &Item) -> Rc<LockStatusBar> {
        let item = Item::new();
        parent.add_child(&item);
        let side_inset = Prop::new(0.0);
        let services = &shell.services;
        let has_battery = {
            let battery = services.battery.clone();
            Memo::new(move || battery.is_laptop_battery.get())
        };
        let battery_text = {
            let battery = services.battery.clone();
            Memo::new(move || {
                format!(
                    "{}%",
                    js::number_to_string(js::round(battery.percentage.get() * 100.0))
                )
            })
        };
        let battery_icon_name = {
            let battery = services.battery.clone();
            Memo::new(move || battery_icon(battery.percentage.get(), battery.state.get()))
        };
        let wifi_icon_name = {
            let network = services.network.clone();
            Memo::new(move || wifi_icon(network.wifi_strength.get()).to_owned())
        };
        let icon_size = {
            let profile = profile.clone();
            Memo::new(move || profile.dp(17.0))
        };

        let make_icon = |name: &Memo<String>| {
            let icon = Icon::new(shell);
            item.add_child(&icon.item);
            {
                let name = name.clone();
                icon.name.bind(move || name.get());
            }
            {
                let size = icon_size.clone();
                icon.size.bind(move || size.get());
            }
            icon.filled.set(true);
            icon.item
                .anchors()
                .vertical_center(Some(item.vertical_center()));
            icon
        };
        let lan = make_icon(&Prop::new("lan".to_owned()).read_only());
        {
            let network = services.network.clone();
            lan.item.visible.bind(move || network.wired_connected.get());
        }
        let wifi = make_icon(&wifi_icon_name);
        {
            let network = services.network.clone();
            wifi.item
                .visible
                .bind(move || !network.wired_connected.get() && network.wifi_present.get());
        }
        let percentage = icon::text(shell);
        item.add_child(&percentage);
        percentage
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        {
            let has_battery = has_battery.clone();
            percentage.visible.bind(move || has_battery.get());
        }
        {
            let text = battery_text.clone();
            percentage.text.bind(move || text.get());
        }
        {
            let theme = shell.theme.clone();
            percentage.color.bind(move || theme.surface_text.get());
        }
        {
            let profile = profile.clone();
            percentage
                .font_size
                .bind(move || pixel_size(profile.dp(14.0)));
        }
        percentage.font_weight.set(MEDIUM);
        let battery = make_icon(&battery_icon_name);
        {
            let has_battery = has_battery.clone();
            battery.item.visible.bind(move || has_battery.get());
        }
        battery.item.rotation.set(90.0);

        // The row: the filler, then the icons and the text from the end.
        let places = {
            let (width, side_inset, profile) =
                (item.width.clone(), side_inset.clone(), profile.clone());
            let row: Vec<(Item, f64)> = vec![
                (lan.item.clone(), 0.0),
                (wifi.item.clone(), 0.0),
                (percentage.item.clone(), 4.0),
                (battery.item.clone(), 0.0),
            ];
            Memo::new(move || {
                let items: Vec<(bool, f64, f64)> = row
                    .iter()
                    .map(|(item, margin_dp)| {
                        (
                            item.visible.get(),
                            f64::from(item.width.get()),
                            profile.dp(*margin_dp),
                        )
                    })
                    .collect();
                row_places(
                    f64::from(width.get()) - side_inset.get(),
                    profile.dp(4.0),
                    &items,
                )
            })
        };
        for (slot, row_item) in [&lan.item, &wifi.item, &percentage.item, &battery.item]
            .into_iter()
            .enumerate()
        {
            let places = places.clone();
            row_item
                .x
                .bind(move || places.with(|places| places[slot]) as f32);
        }

        Rc::new(LockStatusBar {
            item,
            profile,
            side_inset,
            has_battery,
            battery_text,
            battery_icon: battery_icon_name,
            wifi_icon: wifi_icon_name,
            lan,
            wifi,
            percentage,
            battery,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;
    use crate::services::battery::BatteryState;

    #[test]
    fn a_right_aligned_row() {
        // From the end: 17 wide at 983; 4 spacing, 30 wide text at 949 with a 4 margin before it; 4 spacing; 17 wide.
        assert_eq!(
            row_places(
                1000.0,
                4.0,
                &[
                    (true, 17.0, 0.0),
                    (false, 17.0, 0.0),
                    (true, 30.0, 4.0),
                    (true, 17.0, 0.0)
                ]
            ),
            [945.0 - 17.0 - 4.0, 0.0, 949.0, 983.0]
        );
        assert_eq!(row_places(100.0, 4.0, &[(false, 10.0, 0.0)]), [0.0]);
    }

    #[test]
    fn icons_of_the_battery_and_the_network() {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 800.0, 1.0));
        let parent = Item::new();
        let bar = LockStatusBar::new(&shell, profile.clone(), &parent);
        // No battery, no network.
        assert!(!bar.has_battery.get());
        assert!(!bar.percentage.visible.get());
        assert!(!bar.battery.item.visible.get());
        assert!(!bar.lan.item.visible.get());
        assert!(!bar.wifi.item.visible.get());
        // A laptop's battery at 57 %, discharging: round(0.57 * 7) = 4 bars.
        let battery = &shell.services.battery;
        battery.is_laptop_battery.set(true);
        battery.percentage.set(0.57);
        battery.state.set(BatteryState::Discharging);
        assert_eq!(bar.battery_text.get(), "57%");
        assert_eq!(bar.battery_icon.get(), "battery_4_bar");
        assert_eq!(bar.battery.name.get(), "battery_4_bar");
        assert!(bar.battery.item.visible.get());
        assert_eq!(bar.battery.item.rotation.get(), 90.0);
        battery.state.set(BatteryState::Charging);
        assert_eq!(bar.battery_icon.get(), "battery_charging_full");
        battery.state.set(BatteryState::Discharging);
        battery.percentage.set(1.0);
        assert_eq!(bar.battery_icon.get(), "battery_full");
        assert_eq!(bar.battery_text.get(), "100%");
        // Wi-Fi without a connected network, then at 60 %; a wired connection hides it behind "lan".
        let network = &shell.services.network;
        network.wifi_present.set(true);
        assert!(bar.wifi.item.visible.get());
        assert_eq!(bar.wifi_icon.get(), "signal_wifi_off");
        network.wifi_strength.set(Some(0.6));
        assert_eq!(bar.wifi_icon.get(), "network_wifi_3_bar");
        network.wired_connected.set(true);
        assert!(!bar.wifi.item.visible.get());
        assert!(bar.lan.item.visible.get());
        assert_eq!(bar.lan.name.get(), "lan");
        // Sizes like the panel's: 17 dp icons.
        assert_eq!(bar.battery.size.get(), profile.dp(17.0));
        // The battery icon ends the row at the side inset.
        bar.item.width.set(1280.0);
        bar.side_inset.set(profile.dp(16.0));
        let end = 1280.0 - profile.dp(16.0);
        assert!(
            (f64::from(bar.battery.item.x.get()) - (end - profile.dp(17.0))).abs() < 1e-3,
            "{}",
            bar.battery.item.x.get()
        );
    }
}
