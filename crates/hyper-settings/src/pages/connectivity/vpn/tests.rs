// hyper-shell, no QML counterpart: tests of the VPN page's rows (docs/SETTINGS.md section 5.9), from profiles written
// by hand; connecting and disconnecting are tested with the shared state (`network/tests.rs`).
//
// Owner: settings-connectivity.

use super::*;
use hypertk_svc_network::VpnState;

fn profile(name: &str, kind: &str, state: ActiveState) -> VpnProfile {
    VpnProfile {
        name: name.to_owned(),
        uuid: format!("uuid-{name}"),
        connection_type: kind.to_owned(),
        service_type: String::new(),
        active_connection: (state != ActiveState::Deactivated).then(|| format!("/active/{name}")),
        state,
        vpn_state: (state == ActiveState::Activated).then_some(VpnState::Activated),
        timestamp: 0,
    }
}

#[test]
fn profiles_are_rows_with_a_switch_their_kind_and_their_state() {
    let rows = vpn_rows(&[
        profile("Work", "vpn", ActiveState::Activated),
        profile("wg0", "wireguard", ActiveState::Deactivated),
        profile("Trip", "vpn", ActiveState::Activating),
        profile("Closing", "vpn", ActiveState::Deactivating),
    ]);
    let hints: Vec<_> = rows.iter().map(|row| row.hint.as_str()).collect();
    assert_eq!(
        hints,
        [
            "Connected • VPN",
            "Off • WireGuard",
            "Connecting • VPN",
            "Disconnecting • VPN"
        ]
    );
    assert_eq!(rows[0].key, "uuid-Work");
    let delete = Trail::Icon {
        id: "delete",
        icon: "delete",
        name: "Delete VPN",
        enabled: true,
    };
    assert_eq!(
        rows[0].trailing,
        [
            delete.clone(),
            Trail::Toggle {
                id: "link",
                on: true,
                enabled: true
            }
        ]
    );
    assert_eq!(
        rows[1].trailing,
        [
            delete,
            Trail::Toggle {
                id: "link",
                on: false,
                enabled: true
            }
        ]
    );
    assert!(rows[2].busy && matches!(rows[2].trailing[1], Trail::Toggle { on: true, .. }));
    assert!(rows[3].busy && matches!(rows[3].trailing[1], Trail::Toggle { enabled: false, .. }));
    assert!(rows[0].selected && !rows[1].selected);
}

#[test]
fn without_profiles_a_row_says_where_to_add_one() {
    let rows = vpn_rows(&[]);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title, "No VPN connections");
    assert!(rows[0].hint.contains("Import a WireGuard configuration"));
    assert!(rows[0].trailing.is_empty());
    assert!(!rows[0].enabled);
}

#[test]
fn the_page_has_the_list_the_import_and_the_note() {
    let page = page();
    assert_eq!(
        (page.id, page.category, page.title),
        ("network/vpn", "network", "VPN")
    );
    let ids: Vec<_> = page.rows().map(|row| row.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "network/vpn/profiles",
            "network/vpn/import",
            "network/vpn/note"
        ]
    );
    assert!(matches!(
        &page.row("network/vpn/note").unwrap().kind,
        crate::page::RowKind::Note(text) if text.contains("OpenVPN") && text.contains("NetworkManager's own tools")
    ));
    assert!(matches!(
        &page.row("network/vpn/import").unwrap().kind,
        crate::page::RowKind::Action { .. }
    ));
}
