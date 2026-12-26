// Ported from hyper-shell (Apache-2.0):
//   Core/js/nmcliOutput.js
//   tests/qml/tst_nmcli_output.qml (the tests, below)
// See LICENSES/Apache-2.0.txt.
//
// PORT: a connection's and a profile's `type` is `kind` (a Rust keyword); records are `BTreeMap`s; `default_hotspot`
// takes the random source as an `Option` (None is `Math.random`, which a hasher seeded by the operating system
// stands in for); the regular expressions are written out.

use std::collections::BTreeMap;
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};

use crate::js::{number_to_string, string_to_number};

// NetworkManager's nmcli in terse mode (`-t`: fields joined by ":", a ":" or "\" inside a field escaped with "\"), run
// under LC_ALL=C, for what the runtime's Networking service does not give: VPN profiles (DankMaterialShell's VpnWidget)
// and the Wi-Fi hotspot (SystemUI's HotspotTile). The commands are built here too, so the tests see exactly what runs.
// Pure functions, tested in tests/qml/tst_nmcli_output.qml.

// The fields of the connection listing, in this order.
pub const CONNECTION_FIELDS: &str = "NAME,UUID,TYPE,ACTIVE,STATE,TIMESTAMP";
// The connection types that are VPN profiles: NetworkManager's VPN plugins and WireGuard (DMS's VPNProfile list holds
// both).
pub const VPN_TYPES: [&str; 2] = ["vpn", "wireguard"];
// Android's default hotspot name (WifiApConfigStore: "AndroidAP_" and four random digits), here "Hotspot_".
pub const HOTSPOT_PREFIX: &str = "Hotspot_";
// The connection name nmcli gives a hotspot (`nmcli device wifi hotspot`), used for one made here too.
pub const HOTSPOT_CONNECTION: &str = "Hotspot";

// One terse line as its fields: "a\:b:c" -> ["a:b", "c"].
pub fn split_terse(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && chars.peek().is_some() {
            current.extend(chars.next());
        } else if c == ':' {
            fields.push(std::mem::take(&mut current));
        } else {
            current.push(c);
        }
    }
    fields.push(current);
    fields
}

fn lines(text: &str) -> Vec<&str> {
    text.split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .filter(|line| !line.is_empty())
        .collect()
}

/// A connection of the listing.
#[derive(Debug, Clone, PartialEq)]
pub struct Connection {
    pub name: String,
    pub uuid: String,
    pub kind: String,
    /// "yes" in the listing.
    pub active: bool,
    /// "activating", "activated", ... or "".
    pub state: String,
    /// Seconds of the last activation.
    pub timestamp: f64,
}

// `nmcli -t -f NAME,UUID,TYPE,ACTIVE,STATE,TIMESTAMP connection show` as [{name, uuid, type, active, state,
// timestamp}]; active: "yes"; state: "activating", "activated", ... or ""; timestamp: seconds of the last activation.
pub fn connections(text: &str) -> Vec<Connection> {
    lines(text)
        .into_iter()
        .map(split_terse)
        .filter(|fields| fields.len() >= 3 && !fields[1].is_empty())
        .map(|fields| {
            // `Number(fields[5] ?? 0) || 0`
            let timestamp = fields.get(5).map_or(0.0, |text| string_to_number(text));
            Connection {
                name: fields[0].clone(),
                uuid: fields[1].clone(),
                kind: fields[2].clone(),
                active: fields.get(3).is_some_and(|field| field == "yes"),
                state: fields.get(4).cloned().unwrap_or_default(),
                timestamp: if timestamp.is_nan() { 0.0 } else { timestamp },
            }
        })
        .collect()
}

/// A VPN profile.
#[derive(Debug, Clone, PartialEq)]
pub struct VpnProfile {
    pub name: String,
    pub uuid: String,
    pub kind: String,
    pub active: bool,
    pub activating: bool,
    pub timestamp: f64,
}

// The VPN profiles among the connections, in nmcli's order (by name), with `activating` while one comes up.
pub fn vpn_profiles(list: &[Connection]) -> Vec<VpnProfile> {
    list.iter()
        .filter(|connection| VPN_TYPES.contains(&connection.kind.as_str()))
        .map(|connection| VpnProfile {
            name: connection.name.clone(),
            uuid: connection.uuid.clone(),
            kind: connection.kind.clone(),
            active: connection.active
                && connection.state != "activating"
                && connection.state != "deactivating",
            activating: connection.state == "activating",
            timestamp: connection.timestamp,
        })
        .collect()
}

// The names of the active profiles (DMS's activeNames).
pub fn active_names(profiles: &[VpnProfile]) -> Vec<String> {
    profiles
        .iter()
        .filter(|profile| profile.active)
        .map(|profile| profile.name.clone())
        .collect()
}

// The uuid of the profile used last (the highest activation time), else the first, else "" (DMS's VpnWidget toggles
// the last connected profile, else the first).
pub fn last_used(profiles: &[VpnProfile]) -> String {
    let Some(first) = profiles.first() else {
        return String::new();
    };
    profiles
        .iter()
        .fold(first, |best, profile| {
            if profile.timestamp > best.timestamp {
                profile
            } else {
                best
            }
        })
        .uuid
        .clone()
}

/// What the VPN tile's secondary label says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SummaryKind {
    Connecting,
    Disconnected,
    Connected,
}

/// The tile's secondary label parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    pub kind: SummaryKind,
    pub name: String,
    pub more: usize,
}

// The tile's secondary label parts: {kind: "connecting" | "disconnected" | "connected", name, more} (DMS VpnWidget:
// "Connecting...", "Disconnected", the active name, "name +N" for several).
pub fn summary(profiles: &[VpnProfile]) -> Summary {
    if profiles.iter().any(|profile| profile.activating) {
        return Summary {
            kind: SummaryKind::Connecting,
            name: String::new(),
            more: 0,
        };
    }
    let names = active_names(profiles);
    match names.split_first() {
        None => Summary {
            kind: SummaryKind::Disconnected,
            name: String::new(),
            more: 0,
        },
        Some((first, rest)) => Summary {
            kind: SummaryKind::Connected,
            name: first.clone(),
            more: rest.len(),
        },
    }
}

/// A `key:value` record.
pub type Record = BTreeMap<String, String>;

// `key:value` lines (nmcli's -t output of `connection show <id>...` or `device show`) as records: a new record starts
// at every `first` key. Values keep their ":" (only the first one separates).
pub fn records(text: &str, first: &str) -> Vec<Record> {
    let mut result: Vec<Record> = Vec::new();
    for line in lines(text) {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        if key == first || result.is_empty() {
            result.push(Record::new());
        }
        if let Some(current) = result.last_mut() {
            current.insert(key.to_string(), value.to_string());
        }
    }
    result
}

pub fn wifi_connections(list: &[Connection]) -> Vec<&Connection> {
    list.iter()
        .filter(|connection| connection.kind == "802-11-wireless")
        .collect()
}

// What decides whether the Wi-Fi profiles must be read again for their mode (Hotspot): their uuids and names, in order.
// The connection listing is read often; the profiles' modes only when this changes.
pub fn wifi_signature(list: &[Connection]) -> String {
    wifi_connections(list)
        .iter()
        .map(|connection| format!("{}={}", connection.uuid, connection.name))
        .collect::<Vec<_>>()
        .join("\n")
}

/// An access point profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApProfile {
    pub name: String,
    pub uuid: String,
    pub ssid: String,
}

fn value_of<'a>(record: &'a Record, key: &str) -> &'a str {
    record.get(key).map_or("", String::as_str)
}

// The first access point profile of `nmcli -t -f connection.id,connection.uuid,802-11-wireless.mode,
// 802-11-wireless.ssid connection show <uuid>...` as {name, uuid, ssid}, or null.
pub fn ap_profile(text: &str) -> Option<ApProfile> {
    let found = records(text, "connection.id").into_iter().find(|record| {
        record
            .get("802-11-wireless.mode")
            .is_some_and(|mode| mode == "ap")
    })?;
    Some(ApProfile {
        name: value_of(&found, "connection.id").to_string(),
        uuid: value_of(&found, "connection.uuid").to_string(),
        ssid: value_of(&found, "802-11-wireless.ssid").to_string(),
    })
}

// The first Wi-Fi device that can be an access point, from `nmcli -t -f GENERAL.DEVICE,GENERAL.TYPE,
// WIFI-PROPERTIES.AP device show`, or "" (HotspotTile is offered only where tethering is possible).
pub fn ap_capable(text: &str) -> String {
    records(text, "GENERAL.DEVICE")
        .into_iter()
        .find(|record| {
            value_of(record, "GENERAL.TYPE") == "wifi"
                && value_of(record, "WIFI-PROPERTIES.AP") == "yes"
        })
        .map_or(String::new(), |found| {
            value_of(&found, "GENERAL.DEVICE").to_string()
        })
}

/// A hotspot's name and passphrase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Secrets {
    pub ssid: String,
    pub password: String,
}

// The SSID and password of a hotspot profile from `nmcli -s -t -f 802-11-wireless.ssid,802-11-wireless-security.psk
// connection show <uuid>`: {ssid, password}.
pub fn hotspot_secrets(text: &str) -> Secrets {
    let record = records(text, "802-11-wireless.ssid")
        .into_iter()
        .next()
        .unwrap_or_default();
    Secrets {
        ssid: value_of(&record, "802-11-wireless.ssid").to_string(),
        password: value_of(&record, "802-11-wireless-security.psk").to_string(),
    }
}

// The uuid of a profile `nmcli connection add` made ("Connection 'Hotspot' (<uuid>) successfully added."), or "".
pub fn added_uuid(text: &str) -> String {
    // `/\(([0-9a-fA-F-]{36})\) successfully added/`
    const TAIL: &[u8] = b") successfully added";
    let bytes = text.as_bytes();
    for at in 0..bytes.len() {
        if bytes[at] != b'(' || at + 1 + 36 + TAIL.len() > bytes.len() {
            continue;
        }
        let uuid = &bytes[at + 1..at + 37];
        if uuid
            .iter()
            .all(|byte| byte.is_ascii_hexdigit() || *byte == b'-')
            && &bytes[at + 37..at + 37 + TAIL.len()] == TAIL
        {
            return text[at + 1..at + 37].to_string();
        }
    }
    String::new()
}

// A WPA2 passphrase is 8 to 63 printable ASCII characters (IEEE 802.11i; Android's SoftApConfiguration checks the
// same; the hotspot is always secured, Android's default WPA2-Personal). Printable only, so it is one line of the
// editor script (hotspotSecretScript).
pub fn valid_password(password: &str) -> bool {
    (8..=63).contains(&password.len()) && password.bytes().all(|byte| (0x20..=0x7e).contains(&byte))
}

// The length of a text in UTF-8 bytes (an SSID is counted so: 2 bytes for a Polish letter, 4 for an emoji).
pub fn utf8_length(text: &str) -> usize {
    text.chars()
        .map(|character| match character as u32 {
            0..0x80 => 1,
            0x80..0x800 => 2,
            0x800..0x10000 => 3,
            _ => 4,
        })
        .sum()
}

// An SSID is 1 to 32 bytes (IEEE 802.11; SoftApConfiguration.Builder.setSsid checks its UTF-8 length).
pub fn valid_ssid(ssid: &str) -> bool {
    (1..=32).contains(&utf8_length(ssid))
}

/// A new hotspot's name and passphrase.
pub type Hotspot = Secrets;

// `Math.random()`: a number in [0, 1) from the operating system's randomness (the keys of a `RandomState`).
fn math_random() -> f64 {
    let bits = RandomState::new().build_hasher().finish() >> 11;
    bits as f64 / (1u64 << 53) as f64
}

// A new hotspot's name and passphrase: "Hotspot_" with four digits, twelve letters and digits. `random` returns
// numbers in [0, 1) (Math.random in the shell, fixed in tests).
pub fn default_hotspot(random: Option<&mut dyn FnMut() -> f64>) -> Hotspot {
    let mut fallback = math_random;
    let next: &mut dyn FnMut() -> f64 = match random {
        Some(random) => random,
        None => &mut fallback,
    };
    let digits = number_to_string((next() * 10000.0).floor());
    let digits = format!("{digits:0>4}");
    let alphabet: Vec<char> = "abcdefghijkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789"
        .chars()
        .collect();
    let mut password = String::new();
    for _ in 0..12 {
        let index = (next() * alphabet.len() as f64).floor() as usize % alphabet.len();
        password.push(alphabet[index]);
    }
    Hotspot {
        ssid: format!("{HOTSPOT_PREFIX}{digits}"),
        password,
    }
}

fn command(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| word.to_string()).collect()
}

// The commands. `nmcli` is the program to run (HYPER_SHELL_NMCLI or "nmcli").
pub fn list_command(nmcli: &str) -> Vec<String> {
    command(&[nmcli, "-t", "-f", CONNECTION_FIELDS, "connection", "show"])
}

pub fn mode_command(nmcli: &str, uuids: &[&str]) -> Vec<String> {
    let mut argv = command(&[
        nmcli,
        "-t",
        "-f",
        "connection.id,connection.uuid,802-11-wireless.mode,802-11-wireless.ssid",
        "connection",
        "show",
    ]);
    argv.extend(uuids.iter().map(|uuid| uuid.to_string()));
    argv
}

pub fn device_command(nmcli: &str) -> Vec<String> {
    command(&[
        nmcli,
        "-t",
        "-f",
        "GENERAL.DEVICE,GENERAL.TYPE,WIFI-PROPERTIES.AP",
        "device",
        "show",
    ])
}

pub fn secrets_command(nmcli: &str, uuid: &str) -> Vec<String> {
    command(&[
        nmcli,
        "-s",
        "-t",
        "-f",
        "802-11-wireless.ssid,802-11-wireless-security.psk",
        "connection",
        "show",
        "uuid",
        uuid,
    ])
}

pub fn up_command(nmcli: &str, uuid: &str) -> Vec<String> {
    command(&[nmcli, "connection", "up", "uuid", uuid])
}

pub fn down_command(nmcli: &str, uuid: &str) -> Vec<String> {
    command(&[nmcli, "connection", "down", "uuid", uuid])
}

// A hotspot profile made the way `nmcli device wifi hotspot` makes one (an access point sharing the connection over
// IPv4), but not started and without its passphrase: a passphrase on nmcli's command line could be read by any local
// user from /proc/<pid>/cmdline, so it is set afterwards through the editor's standard input (hotspotSecretScript).
// The profile does not connect by itself (autoconnect no) in the moment it has no passphrase yet.
pub fn hotspot_add_command(nmcli: &str, device: &str, ssid: &str) -> Vec<String> {
    command(&[
        nmcli,
        "connection",
        "add",
        "type",
        "wifi",
        "ifname",
        if device.is_empty() { "*" } else { device },
        "con-name",
        HOTSPOT_CONNECTION,
        "autoconnect",
        "no",
        "ssid",
        ssid,
        "802-11-wireless.mode",
        "ap",
        "ipv4.method",
        "shared",
    ])
}

// An existing hotspot profile given a new name (the passphrase goes through hotspotSecretScript).
pub fn hotspot_modify_command(nmcli: &str, uuid: &str, ssid: &str) -> Vec<String> {
    command(&[
        nmcli,
        "connection",
        "modify",
        "uuid",
        uuid,
        "802-11-wireless.ssid",
        ssid,
    ])
}

// nmcli's interactive editor on a profile, which reads its commands from standard input.
pub fn edit_command(nmcli: &str, uuid: &str) -> Vec<String> {
    command(&[nmcli, "connection", "edit", "uuid", uuid])
}

// What the editor is given to secure a profile with a WPA2 passphrase (validPassword: one printable line) and save it.
pub fn hotspot_secret_script(password: &str) -> String {
    [
        "set 802-11-wireless-security.key-mgmt wpa-psk",
        &format!("set 802-11-wireless-security.psk {password}"),
        "save persistent",
        "quit",
    ]
    .join("\n")
        + "\n"
}

#[cfg(test)]
mod tests {
    use super as nmcli;
    use super::{ApProfile, Secrets, Summary, SummaryKind, VpnProfile};
    use crate::test_util::assert_close;

    // nmcli's terse output (fields joined by ":", escaped with "\"): VPN profiles for the VPN tile, the hotspot's
    // access point profile and device for the Hotspot tile, and the commands they run.

    fn listing() -> String {
        [
            "Wired connection 1:0f8c1b2a-1111-4222-8333-000000000001:802-3-ethernet:yes:activated:1700000300",
            "Office\\: VPN:0f8c1b2a-1111-4222-8333-000000000002:vpn:no::1700000100",
            "wg-home:0f8c1b2a-1111-4222-8333-000000000003:wireguard:yes:activated:1700000200",
            "Cafe:0f8c1b2a-1111-4222-8333-000000000004:802-11-wireless:no::0",
            "",
        ]
        .join("\n")
    }

    #[test]
    fn split_terse() {
        assert_eq!(nmcli::split_terse("a:b:c"), ["a", "b", "c"]);
        assert_eq!(nmcli::split_terse("a\\:b:c"), ["a:b", "c"]);
        assert_eq!(nmcli::split_terse("back\\\\slash:"), ["back\\slash", ""]);
        assert_eq!(nmcli::split_terse(""), [""]);
    }

    #[test]
    fn connections() {
        let list = nmcli::connections(&listing());
        assert_eq!(list.len(), 4);
        assert_eq!(
            list[1],
            nmcli::Connection {
                name: "Office: VPN".to_string(),
                uuid: "0f8c1b2a-1111-4222-8333-000000000002".to_string(),
                kind: "vpn".to_string(),
                active: false,
                state: String::new(),
                timestamp: 1700000100.0
            }
        );
        assert!(list[0].active);
        assert_eq!(list[0].state, "activated");
        // a line without fields is skipped
        assert_eq!(nmcli::connections("garbage"), []);
        assert_eq!(nmcli::connections(""), []);
    }

    #[test]
    fn vpn_profiles() {
        let profiles = nmcli::vpn_profiles(&nmcli::connections(&listing()));
        let names: Vec<&str> = profiles.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            names,
            ["Office: VPN", "wg-home"],
            "VPN plugins and WireGuard"
        );
        assert_eq!(nmcli::active_names(&profiles), ["wg-home"]);
        assert_eq!(
            nmcli::last_used(&profiles),
            "0f8c1b2a-1111-4222-8333-000000000003",
            "the latest activation"
        );
        assert_eq!(nmcli::last_used(&[]), "");
        let profile = |uuid: &str| VpnProfile {
            name: String::new(),
            uuid: uuid.to_string(),
            kind: String::new(),
            active: false,
            activating: false,
            timestamp: 0.0,
        };
        let fresh = [profile("a"), profile("b")];
        assert_eq!(nmcli::last_used(&fresh), "a", "never used: the first");
    }

    #[test]
    fn vpn_summary() {
        assert_eq!(
            nmcli::summary(&[]),
            Summary {
                kind: SummaryKind::Disconnected,
                name: String::new(),
                more: 0
            }
        );
        let one = nmcli::vpn_profiles(&nmcli::connections(&listing()));
        assert_eq!(
            nmcli::summary(&one),
            Summary {
                kind: SummaryKind::Connected,
                name: "wg-home".to_string(),
                more: 0
            }
        );
        let two: Vec<VpnProfile> = one
            .iter()
            .map(|p| VpnProfile {
                active: true,
                ..p.clone()
            })
            .collect();
        assert_eq!(
            nmcli::summary(&two),
            Summary {
                kind: SummaryKind::Connected,
                name: "Office: VPN".to_string(),
                more: 1
            }
        );
        let activating = nmcli::vpn_profiles(&nmcli::connections("Work:u1:vpn:yes:activating:5"));
        assert!(!activating[0].active, "not active while it comes up");
        assert_eq!(nmcli::summary(&activating).kind, SummaryKind::Connecting);
    }

    #[test]
    fn ap_profile() {
        let shown = [
            "connection.id:Cafe",
            "connection.uuid:0f8c1b2a-1111-4222-8333-000000000004",
            "802-11-wireless.mode:infrastructure",
            "802-11-wireless.ssid:Cafe",
            "",
            "connection.id:Hotspot",
            "connection.uuid:0f8c1b2a-1111-4222-8333-000000000005",
            "802-11-wireless.mode:ap",
            "802-11-wireless.ssid:Hotspot_1234",
        ]
        .join("\n");
        assert_eq!(
            nmcli::ap_profile(&shown),
            Some(ApProfile {
                name: "Hotspot".to_string(),
                uuid: "0f8c1b2a-1111-4222-8333-000000000005".to_string(),
                ssid: "Hotspot_1234".to_string()
            })
        );
        assert_eq!(
            nmcli::ap_profile(
                "connection.id:Cafe\nconnection.uuid:x\n802-11-wireless.mode:infrastructure\n"
            ),
            None
        );
        assert_eq!(nmcli::ap_profile(""), None);
    }

    #[test]
    fn ap_capable() {
        let devices = [
            "GENERAL.DEVICE:eth0",
            "GENERAL.TYPE:ethernet",
            "",
            "GENERAL.DEVICE:wlan0",
            "GENERAL.TYPE:wifi",
            "WIFI-PROPERTIES.AP:yes",
            "",
            "GENERAL.DEVICE:p2p-dev-wlan0",
            "GENERAL.TYPE:wifi-p2p",
        ]
        .join("\n");
        assert_eq!(nmcli::ap_capable(&devices), "wlan0");
        assert_eq!(
            nmcli::ap_capable("GENERAL.DEVICE:wlan0\nGENERAL.TYPE:wifi\nWIFI-PROPERTIES.AP:no\n"),
            ""
        );
        assert_eq!(nmcli::ap_capable(""), "");
    }

    #[test]
    fn hotspot_secrets() {
        let secrets = |ssid: &str, password: &str| Secrets {
            ssid: ssid.to_string(),
            password: password.to_string(),
        };
        // only the first colon separates
        assert_eq!(
            nmcli::hotspot_secrets(
                "802-11-wireless.ssid:Hotspot_1234\n802-11-wireless-security.psk:pass:word99\n"
            ),
            secrets("Hotspot_1234", "pass:word99")
        );
        assert_eq!(nmcli::hotspot_secrets(""), secrets("", ""));
    }

    #[test]
    fn added_uuid() {
        assert_eq!(
            nmcli::added_uuid(
                "Connection 'Hotspot' (0f8c1b2a-1111-4222-8333-000000000005) successfully added.\n"
            ),
            "0f8c1b2a-1111-4222-8333-000000000005"
        );
        assert_eq!(nmcli::added_uuid("Error: failed"), "");
    }

    #[test]
    fn validation() {
        assert!(nmcli::valid_password("12345678"));
        assert!(nmcli::valid_password("pass with spaces"));
        assert!(
            !nmcli::valid_password("1234567"),
            "WPA2 needs eight characters"
        );
        assert!(!nmcli::valid_password(""));
        assert!(!nmcli::valid_password(&"x".repeat(64)));
        assert!(
            !nmcli::valid_password("secret12\nquit"),
            "one line of the editor script"
        );
        assert!(!nmcli::valid_password("zażółćgęśl"), "printable ASCII only");
        assert!(nmcli::valid_ssid("Hotspot_1234"));
        assert!(!nmcli::valid_ssid(""));
        assert!(!nmcli::valid_ssid(&"x".repeat(33)));
    }

    // An SSID is counted in UTF-8 bytes: 16 Polish letters are 32 bytes, 17 are too many; an emoji takes 4.
    #[test]
    fn ssid_counts_bytes() {
        assert_eq!(nmcli::utf8_length("abc"), 3);
        assert_eq!(nmcli::utf8_length("ż"), 2);
        assert_eq!(nmcli::utf8_length("€"), 3);
        assert_eq!(nmcli::utf8_length("\u{1F600}"), 4);
        assert!(nmcli::valid_ssid(&"ż".repeat(16)));
        assert!(
            !nmcli::valid_ssid(&"ż".repeat(17)),
            "34 bytes in 17 characters"
        );
        assert!(
            !nmcli::valid_ssid(&format!("Gość {}", "\u{1F600}".repeat(7))),
            "33 bytes in 12 characters"
        );
        assert!(nmcli::valid_ssid(&format!("{}\u{1F600}", "x".repeat(28))));
    }

    #[test]
    fn wifi_signature() {
        let list = nmcli::connections(
            "Home:u1:802-11-wireless:yes:activated:5\nVPN:u2:vpn:::0\nCafe:u3:802-11-wireless:::3",
        );
        assert_eq!(nmcli::wifi_signature(&list), "u1=Home\nu3=Cafe");
        let active = nmcli::connections(
            "Home:u1:802-11-wireless:::5\nVPN:u2:vpn:yes:activated:9\nCafe:u3:802-11-wireless:::3",
        );
        assert_eq!(
            nmcli::wifi_signature(&active),
            nmcli::wifi_signature(&list),
            "activations do not change it"
        );
    }

    #[test]
    fn default_hotspot() {
        let mut n = 0;
        let mut fixed = || {
            let value = [0.1234, 0.0, 0.5, 0.99][n % 4];
            n += 1;
            value
        };
        let config = nmcli::default_hotspot(Some(&mut fixed));
        assert_eq!(config.ssid, "Hotspot_1234");
        assert_eq!(config.password.len(), 12);
        assert!(nmcli::valid_password(&config.password));
        assert!(config.password.chars().all(|c| c.is_ascii_alphanumeric()));
        assert!(nmcli::valid_ssid(&nmcli::default_hotspot(None).ssid));
        assert_close(nmcli::default_hotspot(None).password.len() as f64, 12.0);
    }

    #[test]
    fn commands() {
        assert_eq!(
            nmcli::list_command("nmcli"),
            [
                "nmcli",
                "-t",
                "-f",
                "NAME,UUID,TYPE,ACTIVE,STATE,TIMESTAMP",
                "connection",
                "show"
            ]
        );
        let modes = nmcli::mode_command("nmcli", &["a", "b"]);
        assert_eq!(modes[modes.len() - 4..], ["connection", "show", "a", "b"]);
        assert_eq!(nmcli::device_command("/mock/nmcli")[0], "/mock/nmcli");
        assert_eq!(nmcli::secrets_command("nmcli", "u")[1], "-s");
        assert_eq!(
            nmcli::up_command("nmcli", "u"),
            ["nmcli", "connection", "up", "uuid", "u"]
        );
        assert_eq!(
            nmcli::down_command("nmcli", "u"),
            ["nmcli", "connection", "down", "uuid", "u"]
        );
        assert_eq!(
            nmcli::hotspot_add_command("nmcli", "wlan0", "Net"),
            [
                "nmcli",
                "connection",
                "add",
                "type",
                "wifi",
                "ifname",
                "wlan0",
                "con-name",
                "Hotspot",
                "autoconnect",
                "no",
                "ssid",
                "Net",
                "802-11-wireless.mode",
                "ap",
                "ipv4.method",
                "shared"
            ]
        );
        assert_eq!(
            nmcli::hotspot_add_command("nmcli", "", "Net")[6],
            "*",
            "any Wi-Fi device"
        );
        assert_eq!(
            nmcli::hotspot_modify_command("nmcli", "u", "Net"),
            [
                "nmcli",
                "connection",
                "modify",
                "uuid",
                "u",
                "802-11-wireless.ssid",
                "Net"
            ]
        );
        assert_eq!(
            nmcli::edit_command("nmcli", "u"),
            ["nmcli", "connection", "edit", "uuid", "u"]
        );
    }

    // The passphrase never goes on a command line: it is a line of the editor's standard input.
    #[test]
    fn secret_through_stdin() {
        for command in [
            nmcli::hotspot_add_command("nmcli", "wlan0", "Net"),
            nmcli::hotspot_modify_command("nmcli", "u", "Net"),
        ] {
            assert!(
                !command
                    .iter()
                    .any(|argument| argument.contains("psk") || argument.contains("secret")),
                "{}",
                command.join(" ")
            );
        }
        assert_eq!(
            nmcli::hotspot_secret_script("pass with spaces"),
            "set 802-11-wireless-security.key-mgmt wpa-psk\nset 802-11-wireless-security.psk pass with spaces\nsave persistent\nquit\n"
        );
    }
}
