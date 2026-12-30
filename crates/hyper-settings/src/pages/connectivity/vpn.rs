// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/NetworkVpnTab.qml (the list of VPN profiles with their state and a switch)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: the VPN page of docs/SETTINGS.md section 5.9 on hypertk-svc-network: NetworkManager's `vpn` and `wireguard`
// profiles can be switched on and off and deleted (`Connection.Delete`, DMS's "Delete VPN" with its confirmation), and
// a WireGuard configuration file can be imported (`wireguard.rs`; WireGuard needs no plugin, DMS's "Import VPN" runs
// its Go backend for the same). Other kinds (OpenVPN and the like) need their NetworkManager plugin's editor: the page
// says so.
//
// Owner: settings-connectivity.

use std::rc::Rc;

use hypertk::Memo;
use hypertk_svc_network::{ActiveState, VpnProfile};

use crate::controls::{Control, Kit};
use crate::page::{Availability, PageContext, PageSpec, RowSpec, SectionSpec};

use crate::frame::overlay::{PromptField, PromptSpec, PromptValue};

use super::list::{Act, ActHandler, RowData, RowList, Trail};
use super::network::{NetworkState, vpn_state_text};
use super::support::{ItemControl, prompt_async, state_of};

pub mod wireguard;

/// The rows of the VPN profiles.
pub fn vpn_rows(profiles: &[VpnProfile]) -> Vec<RowData> {
    if profiles.is_empty() {
        return vec![
            RowData::new(
                "none",
                "No VPN connections",
                "Import a WireGuard configuration below",
            )
            .icon("vpn_key_off")
            .enabled(false),
        ];
    }
    profiles
        .iter()
        .map(|profile| {
            let kind = if profile.connection_type == "wireguard" {
                "WireGuard"
            } else {
                "VPN"
            };
            RowData::new(
                profile.uuid.clone(),
                profile.name.clone(),
                format!("{} • {kind}", vpn_state_text(profile)),
            )
            .icon("vpn_key")
            .selected(profile.is_active())
            .busy(profile.is_activating() || profile.state == ActiveState::Deactivating)
            .trail(Trail::Icon {
                id: "delete",
                icon: "delete",
                name: "Delete VPN",
                enabled: true,
            })
            .trail(Trail::Toggle {
                id: "link",
                on: profile.is_active() || profile.is_activating(),
                enabled: profile.state != ActiveState::Deactivating,
            })
        })
        .collect()
}

fn availability(page: &Rc<PageContext>) -> Memo<Availability> {
    state_of::<NetworkState>(page).availability.read_only()
}

fn build_vpns(page: &Rc<PageContext>, _: &RowSpec) -> Rc<dyn Control> {
    let state = state_of::<NetworkState>(page);
    let rows = {
        let state = state.clone();
        Memo::new(move || state.view.with(|view| vpn_rows(&view.vpns)))
    };
    let act: ActHandler = {
        let state = state.clone();
        Rc::new(move |key, act| match act {
            Act::Toggle("link", on) => state.set_vpn(key.to_owned(), on),
            Act::Button("delete") => {
                let name = state.view.with(|view| {
                    view.vpns
                        .iter()
                        .find(|profile| profile.uuid == key)
                        .map(|profile| profile.name.clone())
                });
                let Some(name) = name else { return };
                let (confirmed, uuid) = (state.clone(), key.to_owned());
                state.ui().confirm(
                    "Delete VPN",
                    &format!("Delete “{name}”? The connection's settings and keys are removed."),
                    "Delete",
                    true,
                    Box::new(move || confirmed.delete_vpn(&uuid)),
                );
            }
            _ => {}
        })
    };
    ItemControl::list(page, RowList::build(&Kit::new(page), rows, act))
}

/// The import dialog: the file's path and, optionally, the name of the tunnel.
pub fn import_prompt() -> PromptSpec {
    PromptSpec {
        title: "Import a WireGuard configuration".to_owned(),
        text: "Enter the path of a WireGuard .conf file. The name is the tunnel's network interface: up to \
               15 characters."
            .to_owned(),
        fields: vec![
            PromptField {
                label: "Configuration file".to_owned(),
                initial: String::new(),
                placeholder: "/path/to/wg0.conf".to_owned(),
                secret: false,
            },
            PromptField {
                label: "Name".to_owned(),
                initial: String::new(),
                placeholder: "Optional: the file's name".to_owned(),
                secret: false,
            },
        ],
        accept: "Import".to_owned(),
    }
}

/// The "Import" action.
fn import(page: &Rc<PageContext>) {
    let state = state_of::<NetworkState>(page);
    let ui = state.ui().clone();
    page.services.spawn(async move {
        let Some(answers) = prompt_async(&*ui, import_prompt()).await else {
            return;
        };
        let mut texts = answers.into_iter().map(|answer| match answer {
            PromptValue::Text(text) => text,
            PromptValue::Secret(_) => String::new(),
        });
        let file = texts.next().unwrap_or_default();
        let name = texts.next().unwrap_or_default();
        state.import_wireguard(file, name);
    });
}

/// The VPN page (docs/SETTINGS.md section 5.9).
pub fn page() -> PageSpec {
    PageSpec::new("network/vpn", "network", "VPN", "vpn_key")
        .hint("Switch, import and delete VPN connections")
        .keywords(&[
            "vpn",
            "wireguard",
            "openvpn",
            "tunnel",
            "import",
            "delete vpn",
        ])
        .available(availability)
        .section(SectionSpec::untitled(vec![
            RowSpec::custom("network/vpn/profiles", "", &[], build_vpns),
            RowSpec::action(
                "network/vpn/import",
                "Import WireGuard configuration",
                "Import…",
                import,
            )
            .icon("upload_file")
            .summary("Add a tunnel from a wg-quick .conf file")
            .keywords(&["wg-quick", "conf", "add vpn"]),
            RowSpec::note(
                "network/vpn/note",
                "Other kinds of VPN (OpenVPN and the like) need their NetworkManager plugin's editor: add them with NetworkManager's own tools.",
            ),
        ]))
}

#[cfg(test)]
mod tests;
