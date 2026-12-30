// hyper-shell, no QML counterpart: GNOME Settings' Wi-Fi, Network (wired, VPN, mobile broadband, hotspot, proxy, status,
// airplane mode), Bluetooth, Sound and Printers on this system (docs/SETTINGS.md sections 5.4, 5.9, 5.10, 5.11), on
// HyperTK's services (NetworkManager, BlueZ, rfkill, PipeWire's audio model), ModemManager and BlueZ's OBEX daemon
// (their own small clients: `modem.rs`, `obex.rs`) and CUPS's user programs.
//
// Owner: settings-connectivity. `pages()` returns the pages of section 4.1 in this order: `sound`, `network/wifi`,
// `network/wired`, `network/vpn`, `network/mobile`, `network/hotspot`, `network/proxy`, `network/status`, `bluetooth`,
// `printers`.

use crate::compositor::LiveEffect;
use crate::page::PageSpec;
use crate::services::BackgroundTask;

mod bluetooth;
mod enterprise;
mod form;
mod hotspot;
mod list;
mod mobile;
mod modem;
mod network;
mod obex;
mod printers;
mod profile;
mod proxy;
mod qr;
mod radios;
mod sound;
mod status;
mod support;
mod vpn;
mod wifi;
mod wired;

#[cfg(test)]
mod dialog_tests;
#[cfg(test)]
#[path = "../../../../hyper-shell/src/services/fakes/bluez.rs"]
mod fake_bluez;
#[cfg(test)]
mod fake_modem;
#[cfg(test)]
#[path = "../../../../hyper-shell/src/services/fakes/nm.rs"]
mod fake_nm;
#[cfg(test)]
mod fake_obex;
#[cfg(test)]
#[path = "../../../../hyper-shell/tests/p2_core_support/pipewire.rs"]
mod fake_pipewire;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod view_tests;

/// The pages of this module, in order (called at the shell's start: data only).
pub fn pages() -> Vec<PageSpec> {
    vec![
        sound::page(),
        wifi::page(),
        wired::page(),
        vpn::page(),
        mobile::page(),
        hotspot::page(),
        proxy::page(),
        status::page(),
        bluetooth::page(),
        printers::page(),
    ]
}

/// This module's live effects (none).
pub fn effects() -> Vec<LiveEffect> {
    Vec::new()
}

/// This module's background tasks (none).
pub fn background() -> Vec<BackgroundTask> {
    Vec::new()
}
