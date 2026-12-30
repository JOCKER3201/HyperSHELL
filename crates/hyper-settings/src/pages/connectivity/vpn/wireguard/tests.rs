// hyper-shell, no QML counterpart: tests of the WireGuard import (docs/SETTINGS.md section 5.9, VPN). The file is the
// format of wg-quick(8) with the example keys of the WireGuard quick start; the expected settings are the keys and D-Bus
// types of nm-settings-dbus(5) (`wireguard.peers` is `aa{sv}`, `ipv4.dns` is `au`, `ipv6.dns` is `aay`).
//
// Owner: settings-connectivity.

use std::collections::HashMap;

use super::*;

const PRIVATE: &str = "YAnz5TF+lXXJte14tji3zlMNq+hd2rYUIgJBgB3fBmk=";
const PUBLIC: &str = "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=";
const PRESHARED: &str = "HIgo9xNzJMWLKASShiTqIybxZ0U3wGLiUeJ1PKf8ykw=";

fn file() -> String {
    format!(
        "# a client\n[Interface]\nPrivateKey = {PRIVATE}\nAddress = 10.0.0.2/32, fd00::2/128\n\
         DNS = 1.1.1.1, 9.9.9.10, 2606:4700:4700::1111, vpn.example\nListenPort = 51820\nMTU = 1420\n\
         \n[Peer]\nPublicKey = {PUBLIC}\nPresharedKey = {PRESHARED}\nAllowedIPs = 0.0.0.0/0, ::/0\n\
         Endpoint = vpn.example.org:51820\nPersistentKeepalive = 25 # keep the NAT open\n"
    )
}

fn text(settings: &ConnectionSettings, setting: &str, key: &str) -> Option<String> {
    settings.get_str(setting, key)
}

fn list_of(
    settings: &ConnectionSettings,
    setting: &str,
    key: &str,
) -> Vec<HashMap<String, OwnedValue>> {
    let value = settings
        .get(setting, key)
        .expect("the key")
        .try_clone()
        .unwrap();
    Vec::<HashMap<String, OwnedValue>>::try_from(value).expect("an aa{sv}")
}

#[test]
fn a_wireguard_file_becomes_the_settings_networkmanager_takes() {
    let settings = import_settings(&file(), "wg-home").expect("the file imports");
    assert_eq!(settings.id().as_deref(), Some("wg-home"));
    assert_eq!(settings.connection_type().as_deref(), Some("wireguard"));
    assert_eq!(settings.interface_name().as_deref(), Some("wg-home"));
    // Importing does not switch the tunnel on.
    assert!(!settings.autoconnect());
    assert_eq!(
        settings
            .get_secret("wireguard", "private-key")
            .unwrap()
            .expose(),
        PRIVATE
    );
    assert_eq!(settings.get_u64("wireguard", "private-key-flags"), Some(0));
    assert_eq!(settings.get_u64("wireguard", "listen-port"), Some(51820));
    assert_eq!(settings.get_u64("wireguard", "mtu"), Some(1420));
    let peers = list_of(&settings, "wireguard", "peers");
    assert_eq!(peers.len(), 1);
    let peer = &peers[0];
    assert_eq!(<&str>::try_from(&peer["public-key"]).unwrap(), PUBLIC);
    assert_eq!(<&str>::try_from(&peer["preshared-key"]).unwrap(), PRESHARED);
    assert_eq!(
        <&str>::try_from(&peer["endpoint"]).unwrap(),
        "vpn.example.org:51820"
    );
    assert_eq!(u32::try_from(&peer["persistent-keepalive"]).unwrap(), 25);
    let allowed = Vec::<String>::try_from(peer["allowed-ips"].try_clone().unwrap()).unwrap();
    assert_eq!(allowed, ["0.0.0.0/0", "::/0"]);
}

#[test]
fn addresses_and_name_servers_go_to_the_ip_settings_in_their_d_bus_types() {
    let settings = import_settings(&file(), "wg0").unwrap();
    assert_eq!(text(&settings, "ipv4", "method").as_deref(), Some("manual"));
    let v4 = list_of(&settings, "ipv4", "address-data");
    assert_eq!(v4.len(), 1);
    assert_eq!(<&str>::try_from(&v4[0]["address"]).unwrap(), "10.0.0.2");
    assert_eq!(u32::try_from(&v4[0]["prefix"]).unwrap(), 32);
    // `au`: network byte order, as the integer's bytes in memory.
    let dns =
        Vec::<u32>::try_from(settings.get("ipv4", "dns").unwrap().try_clone().unwrap()).unwrap();
    assert_eq!(
        dns,
        [
            u32::from_ne_bytes([1, 1, 1, 1]),
            u32::from_ne_bytes([9, 9, 9, 10])
        ]
    );
    assert_eq!(text(&settings, "ipv6", "method").as_deref(), Some("manual"));
    let v6 = list_of(&settings, "ipv6", "address-data");
    assert_eq!(<&str>::try_from(&v6[0]["address"]).unwrap(), "fd00::2");
    assert_eq!(u32::try_from(&v6[0]["prefix"]).unwrap(), 128);
    // `aay`: 16 bytes.
    let dns6 = Vec::<Vec<u8>>::try_from(settings.get("ipv6", "dns").unwrap().try_clone().unwrap())
        .unwrap();
    assert_eq!(dns6.len(), 1);
    assert_eq!(&dns6[0][..4], &[0x26, 0x06, 0x47, 0x00]);
    assert_eq!(dns6[0][15], 0x11);
    // A name that is no address is a search domain.
    let search = settings.get_strings("ipv4", "dns-search").unwrap();
    assert_eq!(search, ["vpn.example"]);
}

#[test]
fn without_an_address_of_a_kind_that_kind_is_disabled() {
    let only_v4 = file().replace("Address = 10.0.0.2/32, fd00::2/128", "Address = 10.0.0.2");
    let settings = import_settings(&only_v4, "wg0").unwrap();
    assert_eq!(
        text(&settings, "ipv6", "method").as_deref(),
        Some("disabled")
    );
    // A bare address is the whole address.
    let v4 = list_of(&settings, "ipv4", "address-data");
    assert_eq!(u32::try_from(&v4[0]["prefix"]).unwrap(), 32);
}

#[test]
fn a_file_that_is_not_a_clients_configuration_says_what_is_wrong() {
    let error = |text: &str, name: &str| import_settings(text, name).unwrap_err().to_string();
    assert!(error("Name = x\n", "wg0").contains("outside of a section"));
    assert!(error("[Peer]\nPublicKey = x\n", "wg0").contains("no [Interface]"));
    assert!(error("[Interface]\nAddress = 10.0.0.2/32\n", "wg0").contains("no PrivateKey"));
    assert!(error("[Interface]\nPrivateKey = short\n", "wg0").contains("not a WireGuard key"));
    let scripted = format!("[Interface]\nPrivateKey = {PRIVATE}\nPostUp = iptables -A FORWARD\n");
    assert!(error(&scripted, "wg0").contains("PostUp"));
    let no_public =
        format!("[Interface]\nPrivateKey = {PRIVATE}\n[Peer]\nAllowedIPs = 10.0.0.1/32\n");
    assert!(error(&no_public, "wg0").contains("no PublicKey"));
    let bad_ip = format!("[Interface]\nPrivateKey = {PRIVATE}\nAddress = 10.0.0.300/32\n");
    assert!(error(&bad_ip, "wg0").contains("not an IP address"));
    let bad_endpoint = format!(
        "[Interface]\nPrivateKey = {PRIVATE}\n[Peer]\nPublicKey = {PUBLIC}\nEndpoint = nowhere\n"
    );
    assert!(error(&bad_endpoint, "wg0").contains("not an endpoint"));
}

#[test]
fn the_name_must_be_an_interface_name() {
    for name in ["", "has space", "a/b", "much-too-long-a-name"] {
        assert!(
            import_settings(&file(), name)
                .unwrap_err()
                .to_string()
                .contains("interface"),
            "{name:?}"
        );
    }
    assert!(import_settings(&file(), "wg0").is_ok());
    assert!(is_interface_name("a-15-chars-name"));
    assert!(!is_interface_name("a-16-chars-name!"));
}

#[test]
fn keys_are_32_bytes_of_base64() {
    assert!(is_key(PRIVATE) && is_key(PUBLIC) && is_key(PRESHARED));
    assert!(is_key("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="));
    // 43 characters carry 258 bits: the last one's low two bits are padding and must be zero.
    assert!(!is_key("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAB="));
    assert!(!is_key("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"));
    assert!(!is_key("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA!="));
}

#[test]
fn the_debug_output_of_the_settings_hides_the_private_key() {
    let settings = import_settings(&file(), "wg0").unwrap();
    assert!(!format!("{settings:?}").contains(PRIVATE));
}
