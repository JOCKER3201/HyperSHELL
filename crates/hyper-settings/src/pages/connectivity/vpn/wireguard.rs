// hyper-shell, no QML counterpart: the VPN page's import of a WireGuard configuration file (the `wg-quick` format of
// wg-quick(8) and wg(8)) as a NetworkManager `wireguard` profile, in the settings and keys of nm-settings-dbus(5):
// `connection` (`id`, `type`, `interface-name`, `autoconnect`), `wireguard` (`private-key`, `private-key-flags`,
// `listen-port`, `fwmark`, `mtu`, `peers` as `aa{sv}` with `public-key`, `preshared-key`, `endpoint`, `allowed-ips`,
// `persistent-keepalive`), `ipv4` and `ipv6` (`method`, `address-data`, `dns`, `dns-search`). WireGuard needs no
// NetworkManager plugin, so this is the one VPN kind the page can add without a plugin's editor.
//
// The profile is not switched on by the import (`autoconnect` is false): the page's switch does that. The private key
// is a secret of the settings (wiped with them); the preshared keys sit inside the `peers` value, which `zvariant`
// gives no way to wipe (the same limit hypertk-svc-network documents for `ConnectionSettings::set`).
//
// Owner: settings-connectivity.

use std::collections::BTreeMap;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use hypertk_dbus::Secret;
use hypertk_dbus::zvariant::{Array, Dict, OwnedValue, Signature, Value};
use hypertk_svc_network::ConnectionSettings;

/// Why a file is not imported: a sentence for the snackbar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportError(pub String);

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ImportError {}

fn fail<T>(text: impl Into<String>) -> Result<T, ImportError> {
    Err(ImportError(text.into()))
}

/// A WireGuard key is 32 bytes in base64: 44 characters, the last one `=`.
pub fn is_key(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 44
        && bytes[43] == b'='
        && bytes[..43]
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/'))
        // The last of 43 characters carries 2 bits of padding: only four of the 64 values fit.
        && matches!(bytes[42], b'A' | b'E' | b'I' | b'M' | b'Q' | b'U' | b'Y' | b'c' | b'g' | b'k' | b'o' | b's' | b'w' | b'0' | b'4' | b'8')
}

/// Whether a name can be a network interface's (the kernel's rules: 1 to 15 bytes, not `.` or `..`, no `/`, `:` or
/// white space).
pub fn is_interface_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 15
        && name != "."
        && name != ".."
        && !name
            .chars()
            .any(|c| c == '/' || c == ':' || c.is_whitespace() || c.is_control())
}

/// One `[Section]` of the file with its `key = value` lines (keys in lower case, in file order).
struct Section {
    name: String,
    entries: Vec<(String, String)>,
}

fn sections(text: &str) -> Result<Vec<Section>, ImportError> {
    let mut list: Vec<Section> = Vec::new();
    for (number, raw) in text.lines().enumerate() {
        // wg-quick(8): `#` starts a comment anywhere on a line.
        let line = raw.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            list.push(Section {
                name: name.trim().to_ascii_lowercase(),
                entries: Vec::new(),
            });
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return fail(format!("Line {} is not a setting.", number + 1));
        };
        let Some(section) = list.last_mut() else {
            return fail(format!("Line {} is outside of a section.", number + 1));
        };
        section
            .entries
            .push((key.trim().to_ascii_lowercase(), value.trim().to_owned()));
    }
    Ok(list)
}

fn value<'a>(from: impl Into<Value<'a>>) -> OwnedValue {
    OwnedValue::try_from(from.into()).expect("a plain value has no file descriptors")
}

/// An `a{sv}` from keys and values.
fn dict(entries: Vec<(&str, Value<'static>)>) -> Dict<'static, 'static> {
    let map: BTreeMap<String, Value<'static>> = entries
        .into_iter()
        .map(|(key, entry)| (key.to_owned(), entry))
        .collect();
    Dict::from(map)
}

/// An `aa{sv}`.
fn dict_array(dicts: Vec<Dict<'static, 'static>>) -> OwnedValue {
    let mut array = Array::new(&Signature::dict(Signature::Str, Signature::Variant));
    for entry in dicts {
        array
            .append(Value::from(entry))
            .expect("every entry is an a{sv}");
    }
    value(Value::from(array))
}

/// An address with its prefix length: `a.b.c.d/n`, `a::b/n`; without a prefix the whole address (/32, /128).
fn address(text: &str) -> Result<(IpAddr, u32), ImportError> {
    let (host, prefix) = match text.split_once('/') {
        Some((host, prefix)) => (host.trim(), Some(prefix.trim())),
        None => (text.trim(), None),
    };
    let ip: IpAddr = host
        .parse()
        .or_else(|_| fail(format!("“{text}” is not an IP address.")))?;
    let longest = if ip.is_ipv4() { 32 } else { 128 };
    let prefix = match prefix {
        None => longest,
        Some(prefix) => match prefix.parse::<u32>() {
            Ok(prefix) if prefix <= longest => prefix,
            _ => return fail(format!("“{text}” has no valid prefix length.")),
        },
    };
    Ok((ip, prefix))
}

fn list(text: &str) -> impl Iterator<Item = &str> {
    text.split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
}

fn number(key: &str, text: &str, max: u64) -> Result<u32, ImportError> {
    let parsed = match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16),
        None => text.parse::<u64>(),
    };
    match parsed {
        Ok(number) if number <= max => Ok(number as u32),
        _ => fail(format!("“{text}” is not a valid {key}.")),
    }
}

fn one<'a>(key: &str, entries: &'a [(String, String)]) -> Result<Option<&'a str>, ImportError> {
    let mut found = entries.iter().filter(|(name, _)| name == key);
    let first = found.next().map(|(_, text)| text.as_str());
    if found.next().is_some() {
        return fail(format!("{key} is set twice in one section."));
    }
    Ok(first)
}

fn peer(entries: &[(String, String)]) -> Result<Dict<'static, 'static>, ImportError> {
    let mut keys: Vec<(&str, Value<'static>)> = Vec::new();
    let mut allowed: Vec<String> = Vec::new();
    for (key, text) in entries {
        match key.as_str() {
            "publickey" | "presharedkey" | "endpoint" | "persistentkeepalive" => {}
            "allowedips" => allowed.extend(list(text).map(str::to_owned)),
            other => return fail(format!("The peer setting {other} is not supported.")),
        }
    }
    let Some(public) = one("publickey", entries)? else {
        return fail("A peer has no PublicKey.");
    };
    if !is_key(public) {
        return fail("A peer's PublicKey is not a WireGuard key.");
    }
    keys.push(("public-key", Value::from(public.to_owned())));
    if let Some(preshared) = one("presharedkey", entries)? {
        if !is_key(preshared) {
            return fail("A peer's PresharedKey is not a WireGuard key.");
        }
        keys.push(("preshared-key", Value::from(preshared.to_owned())));
        // 0: the key is saved with the profile.
        keys.push(("preshared-key-flags", Value::from(0u32)));
    }
    if let Some(endpoint) = one("endpoint", entries)? {
        match endpoint.rsplit_once(':') {
            Some((host, port)) if !host.is_empty() && port.parse::<u16>().is_ok() => {}
            _ => return fail(format!("“{endpoint}” is not an endpoint (host:port).")),
        }
        keys.push(("endpoint", Value::from(endpoint.to_owned())));
    }
    for text in &allowed {
        address(text)?;
    }
    keys.push(("allowed-ips", Value::from(allowed)));
    if let Some(keepalive) = one("persistentkeepalive", entries)? {
        let seconds = if keepalive == "off" {
            0
        } else {
            number("PersistentKeepalive", keepalive, 65535)?
        };
        keys.push(("persistent-keepalive", Value::from(seconds)));
    }
    Ok(dict(keys))
}

/// The NetworkManager settings of the WireGuard configuration `text`, named `name` (the profile's name and the tunnel's
/// interface).
pub fn import_settings(text: &str, name: &str) -> Result<ConnectionSettings, ImportError> {
    let name = name.trim();
    if !is_interface_name(name) {
        return fail(
            "The name becomes the tunnel's interface: use up to 15 characters, without spaces or slashes.",
        );
    }
    let parsed = sections(text)?;
    let mut interfaces = parsed.iter().filter(|section| section.name == "interface");
    let Some(interface) = interfaces.next() else {
        return fail("The file has no [Interface] section: it is not a WireGuard configuration.");
    };
    if interfaces.next().is_some() {
        return fail("The file has more than one [Interface] section.");
    }
    let entries = &interface.entries;
    for (key, text) in entries {
        match key.as_str() {
            "privatekey" | "address" | "dns" | "listenport" | "mtu" | "fwmark" | "saveconfig" => {}
            "table" if text == "auto" => {}
            "preup" | "postup" | "predown" | "postdown" => {
                return fail(
                    "The file runs commands when the tunnel changes (PreUp, PostUp, PreDown, PostDown): NetworkManager cannot.",
                );
            }
            other => return fail(format!("The setting {other} is not supported.")),
        }
    }
    for section in &parsed {
        if section.name != "interface" && section.name != "peer" {
            return fail(format!("The section [{}] is not known.", section.name));
        }
    }
    let Some(private) = one("privatekey", entries)? else {
        return fail("The [Interface] section has no PrivateKey.");
    };
    if !is_key(private) {
        return fail("The PrivateKey is not a WireGuard key.");
    }
    let peers = parsed
        .iter()
        .filter(|section| section.name == "peer")
        .map(|section| peer(&section.entries))
        .collect::<Result<Vec<_>, _>>()?;
    let mut settings = ConnectionSettings::default();
    settings.set("connection", "id", value(name.to_owned()));
    settings.set("connection", "type", value("wireguard".to_owned()));
    settings.set("connection", "interface-name", value(name.to_owned()));
    // Importing a tunnel does not switch it on: the page's switch does.
    settings.set("connection", "autoconnect", value(false));
    settings.set_secret("wireguard", "private-key", &Secret::copy_from(private));
    settings.set("wireguard", "private-key-flags", value(0u32));
    if let Some(port) = one("listenport", entries)? {
        settings.set(
            "wireguard",
            "listen-port",
            value(number("ListenPort", port, 65535)?),
        );
    }
    if let Some(mtu) = one("mtu", entries)? {
        settings.set("wireguard", "mtu", value(number("MTU", mtu, 65535)?));
    }
    if let Some(mark) = one("fwmark", entries)?
        && mark != "off"
    {
        settings.set(
            "wireguard",
            "fwmark",
            value(number("FwMark", mark, u64::from(u32::MAX))?),
        );
    }
    if !peers.is_empty() {
        settings.set("wireguard", "peers", dict_array(peers));
    }
    let mut v4: Vec<(Ipv4Addr, u32)> = Vec::new();
    let mut v6: Vec<(Ipv6Addr, u32)> = Vec::new();
    for (_, text) in entries.iter().filter(|(key, _)| key == "address") {
        for part in list(text) {
            match address(part)? {
                (IpAddr::V4(ip), prefix) => v4.push((ip, prefix)),
                (IpAddr::V6(ip), prefix) => v6.push((ip, prefix)),
            }
        }
    }
    let mut dns4: Vec<Ipv4Addr> = Vec::new();
    let mut dns6: Vec<Ipv6Addr> = Vec::new();
    let mut search: Vec<String> = Vec::new();
    for (_, text) in entries.iter().filter(|(key, _)| key == "dns") {
        for part in list(text) {
            match part.parse::<IpAddr>() {
                Ok(IpAddr::V4(ip)) => dns4.push(ip),
                Ok(IpAddr::V6(ip)) => dns6.push(ip),
                Err(_) => search.push(part.to_owned()),
            }
        }
    }
    let addresses = |list: Vec<(String, u32)>| -> OwnedValue {
        dict_array(
            list.into_iter()
                .map(|(ip, prefix)| {
                    dict(vec![
                        ("address", Value::from(ip)),
                        ("prefix", Value::from(prefix)),
                    ])
                })
                .collect(),
        )
    };
    if v4.is_empty() {
        settings.set("ipv4", "method", value("disabled".to_owned()));
    } else {
        settings.set("ipv4", "method", value("manual".to_owned()));
        settings.set(
            "ipv4",
            "address-data",
            addresses(
                v4.iter()
                    .map(|(ip, prefix)| (ip.to_string(), *prefix))
                    .collect(),
            ),
        );
        // `dns` is `au`: each address as the four bytes in network order, read as one native integer.
        let dns: Vec<u32> = dns4
            .iter()
            .map(|ip| u32::from_ne_bytes(ip.octets()))
            .collect();
        if !dns.is_empty() {
            settings.set("ipv4", "dns", value(dns));
        }
        if !search.is_empty() {
            settings.set("ipv4", "dns-search", value(search.clone()));
        }
    }
    if v6.is_empty() {
        settings.set("ipv6", "method", value("disabled".to_owned()));
    } else {
        settings.set("ipv6", "method", value("manual".to_owned()));
        settings.set(
            "ipv6",
            "address-data",
            addresses(
                v6.iter()
                    .map(|(ip, prefix)| (ip.to_string(), *prefix))
                    .collect(),
            ),
        );
        // `dns` is `aay`: 16 bytes each.
        let dns: Vec<Vec<u8>> = dns6.iter().map(|ip| ip.octets().to_vec()).collect();
        if !dns.is_empty() {
            settings.set("ipv6", "dns", value(dns));
        }
        if !search.is_empty() {
            settings.set("ipv6", "dns-search", value(search));
        }
    }
    Ok(settings)
}

#[cfg(test)]
mod tests;
