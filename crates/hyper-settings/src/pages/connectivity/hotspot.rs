// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/NetworkWifiTab.qml (the hotspot card: the switch, the network name, the password, the
//   band, and the warning that starting the hotspot disconnects Wi-Fi)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: the Hotspot page (docs/SETTINGS.md section 5.9) as rows over hypertk-svc-network: a NetworkManager Wi-Fi
// profile in access point mode with shared IPv4, made and started through the service (the shell's own hotspot tile
// uses the same profile) with the band and the channel (`802-11-wireless.band` and `channel`: a channel needs its
// band), an Open switch (the profile loses its security setting; switching it off asks for a password) and DMS's "Show
// QR Code" (`qr.rs`: a code another device scans to join, made from the profile's stored password when the user asks).
// DMS's device override and its own backend are not ported. The password is a `Secret` from the field to
// NetworkManager: the page never shows it, the layout report prints it as bullets.
//
// Owner: settings-connectivity.

use std::rc::Rc;
use std::sync::Arc;

use hypertk::image::ImageSource;
use hypertk::{Column, Image, Item, Memo};

use crate::controls::{ButtonStyle, ControlKind, Kit, TextRole, Unit};
use crate::data::BoundValue;
use crate::frame::overlay::DialogButton;
use crate::page::{Availability, PageContext, PageSpec, RowSpec, SectionSpec};
use crate::style;

use super::network::NetworkState;
use super::qr::Qr;
use super::support::{bool_source, double_source, secret_source, state_of, string_source, ui_of};

/// The unavailable text of a Wi-Fi adapter that cannot make a network.
pub const NO_AP: &str = "This Wi-Fi adapter cannot create a hotspot";

fn availability(page: &Rc<PageContext>) -> Memo<Availability> {
    let state = state_of::<NetworkState>(page);
    Memo::new(move || match state.availability.get() {
        Availability::Available => {
            let wifi = state.view.with(|view| view.wifi.is_some());
            let supported = state.view.with(|view| view.hotspot.supported);
            if !wifi {
                Availability::Unavailable(super::wifi::NO_WIFI.to_owned())
            } else if !supported {
                Availability::Unavailable(NO_AP.to_owned())
            } else {
                Availability::Available
            }
        }
        unavailable => unavailable,
    })
}

fn enabled(page: &Rc<PageContext>) -> Option<BoundValue> {
    let state = state_of::<NetworkState>(page);
    let (read, writable, write) = (state.clone(), state.clone(), state);
    Some(bool_source(
        "network/hotspot/enabled",
        move || {
            read.view
                .with(|view| view.hotspot.enabled || view.hotspot.activating)
        },
        move || writable.view.with(|view| view.hotspot.supported),
        move |on| {
            write.hotspot_toggle(on);
            Ok(())
        },
    ))
}

fn name(page: &Rc<PageContext>) -> Option<BoundValue> {
    let state = state_of::<NetworkState>(page);
    let (read, writable, write) = (state.clone(), state.clone(), state);
    Some(string_source(
        "network/hotspot/name",
        false,
        move || {
            let from_profile = read.view.with(|view| {
                view.hotspot
                    .profile
                    .is_some()
                    .then(|| view.hotspot.ssid.clone())
            });
            from_profile.unwrap_or_else(|| read.draft_name.get())
        },
        move || writable.view.with(|view| view.hotspot.supported),
        move |name| write.hotspot_set_name(name),
    ))
}

fn password(page: &Rc<PageContext>) -> Option<BoundValue> {
    let state = state_of::<NetworkState>(page);
    let (writable, write) = (state.clone(), state);
    Some(secret_source(
        "network/hotspot/password",
        move || writable.view.with(|view| view.hotspot.supported),
        move |password| write.hotspot_set_password(password),
    ))
}

fn band(page: &Rc<PageContext>) -> Option<BoundValue> {
    let state = state_of::<NetworkState>(page);
    let (read, writable, write) = (state.clone(), state.clone(), state);
    Some(string_source(
        "network/hotspot/band",
        false,
        move || read.view.with(|view| view.hotspot_band.clone()),
        move || {
            writable
                .view
                .with(|view| view.hotspot.supported && view.hotspot.profile.is_some())
        },
        move |band| {
            write.set_hotspot_band(match band.as_str() {
                "bg" => "bg",
                "a" => "a",
                _ => "",
            });
            Ok(())
        },
    ))
}

fn open_source(page: &Rc<PageContext>) -> Option<BoundValue> {
    let state = state_of::<NetworkState>(page);
    let (read, writable, write) = (state.clone(), state.clone(), state);
    Some(bool_source(
        "network/hotspot/open",
        move || read.view.with(|view| view.hotspot_open),
        move || {
            writable
                .view
                .with(|view| view.hotspot.supported && view.hotspot.profile.is_some())
        },
        move |open| {
            write.set_hotspot_open(open);
            Ok(())
        },
    ))
}

fn channel_source(page: &Rc<PageContext>) -> Option<BoundValue> {
    let state = state_of::<NetworkState>(page);
    let (read, writable, write) = (state.clone(), state.clone(), state);
    Some(double_source(
        "network/hotspot/channel",
        (0.0, 196.0),
        move || read.view.with(|view| f64::from(view.hotspot_channel)),
        move || {
            writable.view.with(|view| {
                view.hotspot.supported
                    && view.hotspot.profile.is_some()
                    && !view.hotspot_band.is_empty()
            })
        },
        move |channel| {
            // The stepper drops a refusal quietly: the sentence goes to the snackbar.
            let result = write.set_hotspot_channel(channel.round().max(0.0) as u32);
            if let Err(error) = &result {
                write.ui().toast(&error.to_string());
            }
            result
        },
    ))
}

/// The channel is a setting of a band.
fn channel_availability(page: &Rc<PageContext>) -> Memo<Availability> {
    let state = state_of::<NetworkState>(page);
    Memo::new(move || {
        let (profile, band) = state
            .view
            .with(|view| (view.hotspot.profile.is_some(), view.hotspot_band.clone()));
        if !profile {
            Availability::Unavailable("Set a network name and a password first".to_owned())
        } else if band.is_empty() {
            Availability::Unavailable("Choose a band first: a channel belongs to a band".to_owned())
        } else {
            Availability::Available
        }
    })
}

/// An open hotspot has no password to set.
fn password_availability(page: &Rc<PageContext>) -> Memo<Availability> {
    let state = state_of::<NetworkState>(page);
    Memo::new(move || {
        if state.view.with(|view| view.hotspot_open) {
            Availability::Unavailable(
                "This hotspot is open. Switch Open network off to protect it with a password"
                    .to_owned(),
            )
        } else {
            Availability::Available
        }
    })
}

/// The "Show QR code" action: reads what the code holds and shows it.
fn show_code(page: &Rc<PageContext>) {
    let state = state_of::<NetworkState>(page);
    let (ui, weak) = (ui_of(page), Rc::downgrade(page));
    page.services.spawn(async move {
        match state.hotspot_join_code().await {
            Ok(Some((name, payload))) => {
                if let Some(page) = weak.upgrade() {
                    open_code_dialog(&page, &name, &payload);
                }
            }
            Ok(None) => ui.toast("Set a network name and a password first."),
            Err(message) => ui.toast(&format!("Could not make the code: {message}")),
        }
    });
}

/// The width and height of the code in the dialog (dp).
const CODE_SIZE: f32 = 240.0;

/// Shows the join code of `payload` in a dialog titled with the network's `name`. The text holds the password: it is
/// made for this dialog and not kept.
pub fn open_code_dialog(page: &Rc<PageContext>, name: &str, payload: &str) {
    let ui = ui_of(page);
    let code = match Qr::encode(payload) {
        Ok(code) => code,
        Err(_) => {
            ui.toast("Could not make the code: the network's name and password are too long.");
            return;
        }
    };
    let kit = Kit::new(page);
    let column = Column::new();
    {
        let gap = page.style.px(style::SPACING_M);
        column.spacing.bind(move || gap.get());
    }
    let holder = Item::new();
    column.add_child(&holder);
    {
        let (width, height) = (page.style.px(CODE_SIZE), page.style.px(CODE_SIZE));
        holder.implicit_height.bind({
            let height = height.clone();
            move || height.get()
        });
        let outer = column.width.clone();
        holder.width.bind(move || outer.get());
        let image = Image::new();
        holder.add_child(&image);
        image.source.set(Some(ImageSource::Bytes(Arc::from(
            code.to_svg().into_bytes(),
        ))));
        {
            let (width, height) = (width.clone(), height.clone());
            image.source_size.bind(move || {
                Some(hypertk::core::geom::Size::new(
                    width.get() * 2.0,
                    height.get() * 2.0,
                ))
            });
        }
        image
            .fill_mode
            .set(hypertk::scene::FillMode::PreserveAspectFit);
        {
            let width = width.clone();
            image.width.bind(move || width.get());
            let height = height.clone();
            image.height.bind(move || height.get());
        }
        {
            let (outer, own) = (holder.width.clone(), image.width.clone());
            image
                .x
                .bind(move || ((outer.get() - own.get()) / 2.0).round());
        }
        image
            .accessible()
            .name
            .set("QR code to join the network".to_owned());
    }
    let hint = kit.text(
        Memo::new(|| "Scan it with a phone's camera to join the network.".to_owned()),
        TextRole::Hint,
        true,
    );
    column.add_child(&hint);
    {
        let width = column.width.clone();
        hint.width.bind(move || width.get());
    }
    page.overlay.dialog(
        name,
        column.item.clone(),
        vec![DialogButton {
            label: "Close".to_owned(),
            style: ButtonStyle::Text,
            on_click: Rc::new(|| {}),
        }],
    );
}

/// The band is a setting of the hotspot's profile: it exists once the name and the password were saved.
fn band_availability(page: &Rc<PageContext>) -> Memo<Availability> {
    let state = state_of::<NetworkState>(page);
    Memo::new(move || {
        if state.view.with(|view| view.hotspot.profile.is_some()) {
            Availability::Available
        } else {
            Availability::Unavailable("Set a network name and a password first".to_owned())
        }
    })
}

/// The Hotspot page (docs/SETTINGS.md section 5.9).
pub fn page() -> PageSpec {
    PageSpec::new("network/hotspot", "network", "Hotspot", "wifi_tethering")
        .hint("Share this device's connection over Wi-Fi")
        .keywords(&[
            "tethering",
            "access point",
            "share",
            "wifi hotspot",
            "ssid",
            "password",
            "channel",
            "open network",
            "qr code",
        ])
        .available(availability)
        .section(SectionSpec::untitled(vec![
            RowSpec::source("network/hotspot/enabled", "Hotspot", enabled)
                .icon("wifi_tethering")
                .summary(
                    "Other devices can join through this device's Wi-Fi. Starting it disconnects the Wi-Fi network this device is on",
                )
                .control(ControlKind::TOGGLE),
            RowSpec::source("network/hotspot/name", "Network name", name)
                .icon("badge")
                .control(ControlKind::Text {
                    placeholder: "Name others see".to_owned(),
                }),
            RowSpec::source("network/hotspot/password", "Password", password)
                .icon("password")
                .summary("At least 8 characters; it is saved with the network and not shown again")
                .control(ControlKind::Password {
                    placeholder: "Set a new password".to_owned(),
                })
                .secret()
                .available(password_availability),
            RowSpec::source("network/hotspot/open", "Open network", open_source)
                .icon("lock_open")
                .summary("Anyone in range can join without a password")
                .control(ControlKind::TOGGLE)
                .available(band_availability),
            RowSpec::source("network/hotspot/band", "Band", band)
                .icon("network_wifi")
                .control(ControlKind::button_group(&[
                    ("", "Automatic"),
                    ("bg", "2.4 GHz"),
                    ("a", "5 GHz"),
                ]))
                .available(band_availability),
            RowSpec::source("network/hotspot/channel", "Channel", channel_source)
                .icon("tune")
                .summary("Automatic, or a channel of the chosen band: 1 to 14 on 2.4 GHz, 32 and up on 5 GHz")
                .control(ControlKind::stepper(0.0, 196.0, 1.0, Unit::None))
                .keywords(&["frequency"])
                .available(channel_availability),
            RowSpec::action(
                "network/hotspot/code",
                "QR code",
                "Show QR code…",
                show_code,
            )
            .icon("qr_code_2")
            .summary("A code another device scans to join this hotspot")
            .keywords(&["share", "scan", "join"]),
        ]))
}

#[cfg(test)]
mod tests;
