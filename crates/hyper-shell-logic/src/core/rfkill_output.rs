// Ported from hyper-shell (Apache-2.0):
//   Core/js/rfkillOutput.js
//   tests/qml/tst_rfkill_output.qml (the tests, below)
// See LICENSES/Apache-2.0.txt.
//
// PORT: JS `parse` takes a JSON text or an already parsed object: `parse` takes the text, `parse_value` the value; a
// device is a `Device` (its `type` is `kind`, a Rust keyword).

use serde_json::Value;

use crate::js::{string_of, to_number};

// util-linux rfkill's JSON listing (`LC_ALL=C rfkill -J`: {"rfkilldevices": [{"id", "type", "device", "soft",
// "hard"}]}, the words "blocked" and "unblocked" untranslated only under the C locale) and Android's airplane mode on
// top of it, as DankMaterialShell decides it (the rfkill manager's computeState in DMS's core: on while every
// wireless radio is blocked, softly or by its switch). Pure functions, tested in
// tests/qml/tst_rfkill_output.qml.

// The radio types that airplane mode covers (computeState's isWirelessType); "gps" and "fm" are not radios to it.
pub const WIRELESS_TYPES: [&str; 6] = ["wlan", "bluetooth", "uwb", "wimax", "wwan", "nfc"];

/// A radio of the listing; `soft` and `hard` are true when blocked.
#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    pub id: f64,
    pub kind: String,
    pub device: String,
    pub soft: bool,
    pub hard: bool,
}

// The devices of a listing as [{id, type, device, soft, hard}] with soft and hard as booleans (true = blocked); [] for
// anything that is not a listing.
pub fn parse(json: &str) -> Vec<Device> {
    match serde_json::from_str::<Value>(json) {
        Ok(data) => parse_value(&data),
        Err(_) => Vec::new(),
    }
}

// `value ?? undefined`: JSON null reads as missing.
fn present(value: Option<&Value>) -> Option<&Value> {
    value.filter(|value| !value.is_null())
}

// The same for a listing that is already an object.
pub fn parse_value(data: &Value) -> Vec<Device> {
    let devices = present(data.get("rfkilldevices"))
        .or_else(|| present(data.get("")))
        .and_then(Value::as_array);
    let Some(devices) = devices else {
        return Vec::new();
    };
    let blocked = |value: Option<&Value>| {
        matches!(value, Some(Value::String(s)) if s == "blocked")
            || value == Some(&Value::Bool(true))
    };
    devices
        .iter()
        .filter_map(|device| {
            let kind = device.get("type")?.as_str()?;
            Some(Device {
                id: present(device.get("id")).map_or(-1.0, to_number),
                kind: kind.to_string(),
                device: present(device.get("device")).map_or(String::new(), string_of),
                soft: blocked(device.get("soft")),
                hard: blocked(device.get("hard")),
            })
        })
        .collect()
}

fn wireless(devices: &[Device]) -> impl Iterator<Item = &Device> {
    devices
        .iter()
        .filter(|device| WIRELESS_TYPES.contains(&device.kind.as_str()))
}

// Whether there is a wireless radio at all (AirplaneModeTile's isAvailable).
pub fn has_radios(devices: &[Device]) -> bool {
    wireless(devices).next().is_some()
}

// Airplane mode: there are wireless radios and every one is blocked.
pub fn airplane_mode(devices: &[Device]) -> bool {
    has_radios(devices) && wireless(devices).all(|device| device.soft || device.hard)
}

// The command that turns airplane mode on or off: every radio blocked or unblocked at once, as DMS writes one
// RFKILL_OP_CHANGE_ALL event (buildChangeAllEvent). `program` is the rfkill to run.
pub fn command(program: &str, on: bool) -> Vec<String> {
    vec![
        if program.is_empty() {
            "rfkill"
        } else {
            program
        }
        .to_string(),
        if on { "block" } else { "unblock" }.to_string(),
        "all".to_string(),
    ]
}

#[cfg(test)]
mod tests {
    use super as rfkill;
    use super::Device;
    use serde_json::json;

    // rfkill's JSON listing and airplane mode on top of it (DankMaterialShell's rfkill computeState): every wireless
    // radio blocked, softly or by its switch; GPS and FM do not count.

    fn listing() -> String {
        json!({
            "rfkilldevices": [
                { "id": 0, "type": "bluetooth", "device": "hci0", "soft": "unblocked", "hard": "unblocked" },
                { "id": 1, "type": "wlan", "device": "phy0", "soft": "blocked", "hard": "unblocked" }
            ]
        })
        .to_string()
    }

    fn device(id: f64, kind: &str, device: &str, soft: bool, hard: bool) -> Device {
        Device {
            id,
            kind: kind.to_string(),
            device: device.to_string(),
            soft,
            hard,
        }
    }

    #[test]
    fn parse() {
        assert_eq!(
            rfkill::parse(&listing()),
            [
                device(0.0, "bluetooth", "hci0", false, false),
                device(1.0, "wlan", "phy0", true, false)
            ]
        );
        assert_eq!(rfkill::parse("{\"rfkilldevices\": []}"), []);
        // rfkill printed nothing
        assert_eq!(rfkill::parse(""), []);
        assert_eq!(rfkill::parse("rfkill: cannot open /dev/rfkill"), []);
        // an object is taken as it is
        assert_eq!(
            rfkill::parse_value(
                &json!({ "rfkilldevices": [{ "id": 2, "type": "wwan", "soft": "blocked", "hard": "blocked" }] })
            )[0],
            device(2.0, "wwan", "", true, true)
        );
        assert_eq!(rfkill::parse("{\"rfkilldevices\": {}}"), []);
    }

    #[test]
    fn airplane_mode() {
        let mut devices = rfkill::parse(&listing());
        assert!(rfkill::has_radios(&devices));
        assert!(!rfkill::airplane_mode(&devices), "Bluetooth is still on");
        devices[0].soft = true;
        assert!(rfkill::airplane_mode(&devices));
        devices[0].soft = false;
        devices[0].hard = true;
        assert!(
            rfkill::airplane_mode(&devices),
            "a radio off by its switch counts as blocked"
        );
    }

    #[test]
    fn only_wireless_radios_count() {
        let gps = vec![device(0.0, "gps", "g", false, false)];
        assert!(!rfkill::has_radios(&gps));
        assert!(!rfkill::airplane_mode(&gps), "no radio, no airplane mode");
        assert!(!rfkill::airplane_mode(&[]));
        let mut mixed = gps;
        mixed.push(device(1.0, "wlan", "w", true, false));
        assert!(
            rfkill::airplane_mode(&mixed),
            "an unblocked GPS does not hold airplane mode back"
        );
    }

    #[test]
    fn command() {
        assert_eq!(rfkill::command("rfkill", true), ["rfkill", "block", "all"]);
        assert_eq!(
            rfkill::command("/mock/rfkill", false),
            ["/mock/rfkill", "unblock", "all"]
        );
        assert_eq!(rfkill::command("", true)[0], "rfkill");
    }
}
