// hyper-shell, no QML counterpart: the service adapters, what the shell's QML files read from Quickshell's service
// types (Quickshell.Hyprland, ToplevelManager, DesktopEntries, UPower, Networking, SystemClock; in P2 also Pipewire,
// Bluetooth, Mpris, NotificationServer, SystemTray, PowerProfiles, and the backlight brightnessctl reached; in P4
// PamContext, InputMethod, VirtualKeyboard, AccessibleFocus and logind's session), as tracked props, each bound to a
// HyperTK service by its owner (docs/SHELL.md, "Services"; docs/SHELL-P4.md, "Service adapters"), and the shell's
// three agents.
//
// The module list and `Services`' fields are the contract's (docs/SHELL.md, "Ownership"; docs/SHELL-P4.md for fleet 3);
// the adapters are shell-core's (`agents.rs` and `agents/` the fixes agent's in fleet 3).

use std::rc::Rc;

pub mod accessible_focus;
pub mod agents;
pub mod audio;
pub mod backlight;
pub mod battery;
pub mod bluetooth;
pub mod clock;
pub mod desktop_entries;
pub mod hyperde;
pub mod hyperwm;
pub mod input_method;
pub mod logind;
pub mod mpris;
pub mod network;
pub mod notifications;
pub mod pam;
pub mod power;
pub mod toplevels;
pub mod tray;

#[cfg(test)]
pub(crate) mod fakes;

/// Pixel data (a notification's `image-data`, a tray item's pixmap, a menu entry's `icon-data`) as an image source the
/// toolkit's loader takes: the premultiplied pixmap as straight-alpha RGBA in a PNG. `None` for an empty pixmap or when
/// encoding fails (logged at debug).
pub fn pixmap_source(pixmap: &hypertk::image::Pixmap) -> Option<hypertk::image::ImageSource> {
    if pixmap.width == 0 || pixmap.height == 0 {
        return None;
    }
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, pixmap.width, pixmap.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let written = encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(&pixmap.to_straight_rgba()));
    match written {
        Ok(()) => Some(hypertk::image::ImageSource::Bytes(bytes.into())),
        Err(error) => {
            log::debug!("a pixmap of {}×{}: {error}", pixmap.width, pixmap.height);
            None
        }
    }
}

/// Whether `name` has an owner on `bus` (`org.freedesktop.DBus.NameHasOwner`, D-Bus Specification).
pub(crate) async fn name_has_owner(
    bus: &hypertk_dbus::Bus,
    name: &str,
) -> Result<bool, hypertk_dbus::Error> {
    let reply = bus
        .call(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "NameHasOwner",
            &(name,),
        )
        .await?;
    reply
        .body()
        .deserialize::<bool>()
        .map_err(hypertk_dbus::Error::from)
}

/// The adapters, created once by the shell's context (`ShellContext::new` binds them to the services,
/// `ShellContext::headless` creates them without a backend).
pub struct Services {
    /// `Quickshell.Hyprland`: monitors, the focused monitor, raw events, dispatch, requests.
    pub hyperwm: Rc<hyperwm::HyperwmState>,
    /// `Quickshell.Wayland`'s `ToplevelManager`: the windows of apps.
    pub toplevels: Rc<toplevels::Toplevels>,
    /// `DesktopEntries`: the applications, by id and by heuristics; launching.
    pub desktop_entries: Rc<desktop_entries::DesktopEntries>,
    /// `UPower.displayDevice`: the battery the panel shows.
    pub battery: Rc<battery::Battery>,
    /// `Quickshell.Networking`: devices, Wi-Fi networks (NetworkManager).
    pub network: Rc<network::Network>,
    /// `SystemClock { precision: SystemClock.Minutes }`: the panel's clock.
    pub clock: Rc<clock::SystemClock>,
    /// `Pipewire`: the default sink and source, the nodes (P2).
    pub audio: Rc<audio::Audio>,
    /// `Bluetooth`: the default adapter and its devices (P2).
    pub bluetooth: Rc<bluetooth::Bluetooth>,
    /// `Mpris.players` (P2).
    pub mpris: Rc<mpris::Mpris>,
    /// `NotificationServer` (P2): the session's notification server.
    pub notifications: Rc<notifications::Notifications>,
    /// `SystemTray.items` (P2).
    pub tray: Rc<tray::SystemTray>,
    /// logind's power actions, `PowerProfiles` (P2).
    pub power: Rc<power::Power>,
    /// The screen's backlight (P2; brightnessctl's).
    pub backlight: Rc<backlight::Backlight>,
    /// The polkit, NetworkManager and BlueZ agents (P2).
    pub agents: Rc<agents::Agents>,
    /// `PamContext` (P4): the lock screen's PAM conversation.
    pub pam: Rc<pam::Pam>,
    /// `InputMethod` and `VirtualKeyboard` (P4): what the on-screen keyboard types through.
    pub input_method: Rc<input_method::InputMethod>,
    /// `AccessibleFocus` (P4): the focused field of apps on the accessibility bus.
    pub accessible_focus: Rc<accessible_focus::AccessibleFocus>,
    /// logind's session (P4): its lock request and LockedHint; the idle policy's hints and sleep.
    pub logind: Rc<logind::LogindSession>,
}
