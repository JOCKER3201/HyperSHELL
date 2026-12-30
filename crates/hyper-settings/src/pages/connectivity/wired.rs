// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/NetworkEthernetTab.qml (the adapters summary line, the Ethernet devices with their
//   connection state and details)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: the Wired page of docs/SETTINGS.md section 5.9 on hypertk-svc-network: a summary line as DMS's ("1 adapter,
// none connected", "2 connected"), then one card (a group of rows) per Ethernet device: a switch that activates the
// device's best profile or disconnects it, a button for the profile's settings, then the facts NetworkManager reports
// (the addresses only while the device has them, the driver), then DMS's list of saved configurations: every Ethernet
// profile, a tap activates it, a button removes it (GNOME's Wired panel removes a connection profile the same way),
// with a "Connect automatically" switch in each row (`connection.autoconnect`; the settings dialog of a card has it too,
// with 802.1X security: `profile.rs`), without DMS's device cards for bridges and bonds. The summary line sits in a strip with the padding of a row: the
// section's rounded corner would clip it at the card's edge.
//
// Owner: settings-connectivity.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use hypertk::{Column, Item, Memo, Prop};
use hypertk_svc_network::DeviceState;

use crate::controls::{Control, Kit, TextRole};
use crate::page::{Availability, PageContext, PageSpec, RowSpec, SectionSpec};
use crate::style;

use super::list::{Act, ActHandler, RowData, RowList, Trail};
use super::network::{DeviceConfig, NetworkState, WiredProfile, WiredView, state_text};
use super::profile::{self, Link, Target};
use super::support::{ItemControl, state_of};

/// The unavailable text of a page without an Ethernet adapter.
pub const NO_WIRED: &str = "No wired network adapter was found";

/// Whether the device is up or coming up (the switch is on).
fn is_up(state: DeviceState) -> bool {
    state == DeviceState::Activated || state.is_connecting()
}

/// The summary line over the cards, as DMS's: "No adapters", "1 adapter, none connected", "2 adapters, none
/// connected" or "N connected".
pub fn summary_text(devices: &[WiredView]) -> String {
    let connected = devices
        .iter()
        .filter(|device| device.state == DeviceState::Activated)
        .count();
    match (devices.len(), connected) {
        (0, _) => "No adapters".to_owned(),
        (1, 0) => "1 adapter, none connected".to_owned(),
        (count, 0) => format!("{count} adapters, none connected"),
        (_, connected) => format!("{connected} connected"),
    }
}

/// The rows of one device's card; `extra` is what NetworkManager's IP objects add.
pub fn card_rows(device: &WiredView, extra: Option<&DeviceConfig>) -> Vec<RowData> {
    let mut hint = state_text(device.state).to_owned();
    if device.state == DeviceState::Activated
        && let Some(speed) = device.speed
        && speed > 0
    {
        hint.push_str(&format!(" • {speed} Mbit/s"));
    }
    let mut rows = vec![
        RowData::new(
            format!("link:{}", device.path),
            format!("Wired ({})", device.interface),
            hint,
        )
        .icon("settings_ethernet")
        .selected(device.state == DeviceState::Activated)
        .busy(device.state.is_connecting())
        .trail(Trail::Icon {
            id: "settings",
            icon: "settings",
            name: "Connection settings",
            enabled: device.profile.is_some(),
        })
        .trail(Trail::Toggle {
            id: "link",
            on: is_up(device.state),
            enabled: !matches!(
                device.state,
                DeviceState::Unavailable | DeviceState::Unmanaged
            ),
        }),
    ];
    let info = |what: &str, title: &str, value: String| {
        RowData::new(format!("{what}:{}", device.path), title, value)
    };
    // The addresses exist while the device has a connection.
    if device.state == DeviceState::Activated {
        if !device.ip4.is_empty() {
            rows.push(info(
                "ip4",
                "IPv4 address",
                device
                    .ip4
                    .iter()
                    .map(|a| format!("{}/{}", a.address, a.prefix))
                    .collect::<Vec<_>>()
                    .join(", "),
            ));
        }
        if !device.gateway.is_empty() {
            rows.push(info("gateway", "Gateway", device.gateway.clone()));
        }
        if let Some(extra) = extra {
            if !extra.ip6.is_empty() {
                rows.push(info("ip6", "IPv6 address", extra.ip6.join(", ")));
            }
            if !extra.dns.is_empty() {
                rows.push(info("dns", "DNS", extra.dns.join(", ")));
            }
        }
    }
    if !device.hw_address.is_empty() {
        rows.push(info(
            "hardware",
            "Hardware address",
            device.hw_address.clone(),
        ));
    }
    if !device.driver.is_empty() {
        rows.push(info("driver", "Driver", device.driver.clone()));
    }
    rows
}

/// The rows of the saved Ethernet profiles: the active one selected, the others activate on a tap, each can be removed.
pub fn profile_rows(profiles: &[WiredProfile]) -> Vec<RowData> {
    if profiles.is_empty() {
        return vec![
            RowData::new(
                "none",
                "No saved configurations",
                "A connection is saved when you first connect a cable that needs settings",
            )
            .icon("lan")
            .enabled(false),
        ];
    }
    profiles
        .iter()
        .map(|profile| {
            let mut parts = Vec::new();
            if profile.active {
                parts.push("Active".to_owned());
            }
            parts.push(if profile.interface.is_empty() {
                "Any adapter".to_owned()
            } else {
                profile.interface.clone()
            });
            if profile.autoconnect {
                parts.push("Connects automatically".to_owned());
            }
            let row = RowData::new(
                profile.path.clone(),
                profile.name.clone(),
                parts.join(" • "),
            )
            .icon("lan")
            .selected(profile.active)
            .trail(Trail::Toggle {
                id: "autoconnect",
                on: profile.autoconnect,
                enabled: true,
            })
            .trail(Trail::Icon {
                id: "remove",
                icon: "delete",
                name: "Remove configuration",
                enabled: true,
            });
            if profile.active { row } else { row.clickable() }
        })
        .collect()
}

fn availability(page: &Rc<PageContext>) -> Memo<Availability> {
    let state = state_of::<NetworkState>(page);
    Memo::new(move || match state.availability.get() {
        Availability::Available => {
            if state.view.with(|view| view.wired.is_empty()) {
                Availability::Unavailable(NO_WIRED.to_owned())
            } else {
                Availability::Available
            }
        }
        unavailable => unavailable,
    })
}

fn build_wired(page: &Rc<PageContext>, _: &RowSpec) -> Rc<dyn Control> {
    let state = state_of::<NetworkState>(page);
    let extras: Prop<BTreeMap<String, DeviceConfig>> = Prop::new(BTreeMap::new());
    let devices = {
        let state = state.clone();
        Memo::new(move || state.view.with(|view| view.wired.clone()))
    };
    let kit = Kit::new(page);
    let column = Column::new();
    {
        let gap = page.style.px(style::SPACING_M);
        column.spacing.bind(move || gap.get());
    }
    let summary = {
        let devices = devices.clone();
        kit.text(
            Memo::new(move || summary_text(&devices.get())),
            TextRole::Hint,
            false,
        )
    };
    // The strip gives the line a row's padding: it sits clear of the section's rounded corner and of the cards.
    let strip = Item::new();
    strip.add_child(&summary);
    column.add_child(&strip);
    {
        let width = column.width.clone();
        strip.width.bind(move || width.get());
    }
    {
        let (side, top, bottom) = (
            page.style.px(style::ROW_PADDING_H),
            page.style.px(style::ROW_PADDING_V),
            page.style.px(style::SPACING_S),
        );
        {
            let side = side.clone();
            summary.x.bind(move || side.get());
        }
        {
            let top = top.clone();
            summary.y.bind(move || top.get());
        }
        {
            let (width, side) = (strip.width.clone(), side.clone());
            summary
                .width
                .bind(move || (width.get() - 2.0 * side.get()).max(0.0));
        }
        let height = summary.height.clone();
        strip
            .implicit_height
            .bind(move || height.get() + top.get() + bottom.get());
    }
    // One card per device, rebuilt when the set of devices changes (each card's rows follow its device).
    let cards: Rc<RefCell<Vec<(String, Item)>>> = Rc::new(RefCell::new(Vec::new()));
    let sync = {
        let (state, extras, devices, column, cards, weak) = (
            state.clone(),
            extras.clone(),
            devices.clone(),
            column.clone(),
            cards.clone(),
            Rc::downgrade(page),
        );
        move |list: &[WiredView]| {
            let Some(page) = weak.upgrade() else { return };
            let paths: Vec<String> = list.iter().map(|device| device.path.clone()).collect();
            if cards.borrow().iter().map(|(path, _)| path).eq(paths.iter()) {
                return;
            }
            for (_, card) in cards.borrow_mut().drain(..) {
                card.destroy();
            }
            for path in paths {
                let rows = {
                    let (devices, extras, path) = (devices.clone(), extras.clone(), path.clone());
                    Memo::new(move || {
                        let extras = extras.get();
                        devices
                            .get()
                            .iter()
                            .find(|device| device.path == path)
                            .map(|device| card_rows(device, extras.get(&path)))
                            .unwrap_or_default()
                    })
                };
                let act: ActHandler = {
                    let (state, devices, weak, path) = (
                        state.clone(),
                        devices.clone(),
                        Rc::downgrade(&page),
                        path.clone(),
                    );
                    Rc::new(move |key, act| {
                        if key != format!("link:{path}") {
                            return;
                        }
                        match act {
                            Act::Toggle("link", on) => state.set_wired(&path, on),
                            Act::Button("settings") => {
                                let device = devices
                                    .get_untracked()
                                    .into_iter()
                                    .find(|device| device.path == path);
                                let (Some(device), Some(page)) = (device, weak.upgrade()) else {
                                    return;
                                };
                                if let Some(profile) = device.profile {
                                    profile::open_dialog(
                                        &page,
                                        &state,
                                        &format!("Wired ({})", device.interface),
                                        Target {
                                            path: profile,
                                            link: Link::Ethernet,
                                        },
                                    );
                                }
                            }
                            _ => {}
                        }
                    })
                };
                let card = RowList::build(&Kit::new(&page), rows, act);
                column.add_child(&card);
                {
                    let width = column.width.clone();
                    card.width.bind(move || width.get());
                }
                cards.borrow_mut().push((path, card));
            }
        }
    };
    let item = column.item.clone();
    // The facts the model leaves out are read for every connected device whenever the devices change.
    let fetch = {
        let (state, extras, services) = (state.clone(), extras.clone(), page.services.clone());
        move |devices: &[WiredView]| {
            for device in devices.iter().filter(|d| d.state == DeviceState::Activated) {
                let (state, extras, path) = (state.clone(), extras.clone(), device.path.clone());
                services.spawn(async move {
                    let config = state.device_config(&path).await;
                    extras.update(|all| {
                        all.insert(path, config);
                    });
                });
            }
        }
    };
    item.scope().effect(move || {
        let devices = devices.get();
        hypertk::untracked(|| {
            sync(&devices);
            fetch(&devices);
        });
    });
    ItemControl::list(page, item)
}

fn build_profiles(page: &Rc<PageContext>, _: &RowSpec) -> Rc<dyn Control> {
    let state = state_of::<NetworkState>(page);
    let rows = {
        let state = state.clone();
        Memo::new(move || state.view.with(|view| profile_rows(&view.wired_profiles)))
    };
    let act: ActHandler = {
        let state = state.clone();
        Rc::new(move |key, act| match act {
            Act::Tap => state.activate_wired_profile(key),
            Act::Toggle("autoconnect", on) => state.set_autoconnect(key.to_owned(), on),
            Act::Button("remove") => {
                let name = state.view.with(|view| {
                    view.wired_profiles
                        .iter()
                        .find(|profile| profile.path == key)
                        .map(|profile| profile.name.clone())
                });
                let Some(name) = name else { return };
                let (confirmed, path) = (state.clone(), key.to_owned());
                state.ui().confirm(
                    "Remove configuration",
                    &format!("Remove “{name}”? Its settings are deleted."),
                    "Remove",
                    true,
                    Box::new(move || {
                        confirmed.delete_profile(path, "remove the configuration");
                    }),
                );
            }
            _ => {}
        })
    };
    ItemControl::list(page, RowList::build(&Kit::new(page), rows, act))
}

/// The Wired page (docs/SETTINGS.md section 5.9).
pub fn page() -> PageSpec {
    PageSpec::new("network/wired", "network", "Wired", "settings_ethernet")
        .hint("Ethernet connections")
        .keywords(&[
            "ethernet",
            "cable",
            "lan",
            "ip address",
            "dns",
            "gateway",
            "driver",
            "saved configurations",
            "remove connection",
        ])
        .available(availability)
        .section(SectionSpec::untitled(vec![RowSpec::custom(
            "network/wired/devices",
            "",
            &[],
            build_wired,
        )]))
        .section(SectionSpec::new(
            "Saved configurations",
            vec![RowSpec::custom(
                "network/wired/profiles",
                "",
                &[],
                build_profiles,
            )],
        ))
}

#[cfg(test)]
mod tests;
