// hyper-shell, no QML counterpart: sending files to a Bluetooth device (GNOME Settings' "Send Files" of a device,
// docs/SETTINGS.md section 5.10) through BlueZ's OBEX daemon, `obexd`, on the session bus: `Client1.CreateSession` with the
// target `opp` (the Object Push profile), `ObjectPush1.SendFile`, then the transfer object's `Status` until it says
// `complete` or `error`. The daemon is started by D-Bus activation and needs no administrator rights.
//
// Written from BlueZ's `org.bluez.obex.Client`, `.ObjectPush` and `.Transfer` interface descriptions (the OBEX
// manual pages: method signatures, the session target, the transfer's status values). No BlueZ code is used.
//
// Owner: settings-connectivity.

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use hypertk_dbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use hypertk_dbus::{Bus, Error};

use hypertk_svc_bluetooth::BluetoothDevice;

/// obexd's bus name.
pub const OBEX_NAME: &str = "org.bluez.obex";
/// The client object.
pub const CLIENT_PATH: &str = "/org/bluez/obex";
/// `org.bluez.obex.Client1`.
pub const CLIENT: &str = "org.bluez.obex.Client1";
/// `org.bluez.obex.ObjectPush1`.
pub const OBJECT_PUSH: &str = "org.bluez.obex.ObjectPush1";
/// `org.bluez.obex.Transfer1`.
pub const TRANSFER: &str = "org.bluez.obex.Transfer1";
/// The service class of the Object Push profile (Bluetooth Assigned Numbers: 0x1105): what a device lists in its UUIDs
/// when it takes files.
pub const OPP_UUID: &str = "00001105-0000-1000-8000-00805f9b34fb";

/// How often the transfer is asked and how long it may take before the page gives up.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Between two reads of the transfer's status.
    pub poll: Duration,
    /// After this long without the end the transfer is cancelled (the other device never answered the question).
    pub give_up: Duration,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            poll: Duration::from_millis(500),
            give_up: Duration::from_secs(300),
        }
    }
}

/// Whether the device takes files through the Object Push profile.
pub fn accepts_files(device: &BluetoothDevice) -> bool {
    device
        .uuids
        .iter()
        .any(|uuid| uuid.eq_ignore_ascii_case(OPP_UUID))
}

/// A transfer's `Status` and what the page does with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    /// `queued`, `active` or `suspended`: keep waiting.
    Going,
    /// `complete`.
    Done,
    /// `error`.
    Failed,
}

impl Progress {
    /// From the status text of `Transfer1`.
    pub fn of(status: &str) -> Progress {
        match status {
            "complete" => Progress::Done,
            "error" => Progress::Failed,
            _ => Progress::Going,
        }
    }
}

async fn status_of(bus: &Bus, transfer: &str) -> Result<String, Error> {
    let reply = bus
        .call(
            OBEX_NAME,
            transfer,
            "org.freedesktop.DBus.Properties",
            "Get",
            &(TRANSFER, "Status"),
        )
        .await?;
    let (value,): (OwnedValue,) = reply
        .body()
        .deserialize()
        .map_err(|error| Error::wrong_type("Status", "v", &error.to_string()))?;
    String::try_from(value).map_err(|_| Error::wrong_type("Status", "s", "another type"))
}

/// Sends `file` to the device at `address` and waits for the end. The error is a sentence for the snackbar.
pub async fn send_file(
    bus: &Bus,
    address: &str,
    file: &Path,
    limits: Limits,
) -> Result<(), String> {
    let Some(source) = file.to_str() else {
        return Err("the file's name is not text".to_owned());
    };
    if !file.is_file() {
        return Err("there is no such file".to_owned());
    }
    // The session: a connection to the device's Object Push service.
    let args: HashMap<&str, Value<'_>> = HashMap::from([("Target", Value::from("opp"))]);
    let reply = bus
        .call(
            OBEX_NAME,
            CLIENT_PATH,
            CLIENT,
            "CreateSession",
            &(address, args),
        )
        .await
        .map_err(describe)?;
    let (session,): (OwnedObjectPath,) = reply
        .body()
        .deserialize()
        .map_err(|error| error.to_string())?;
    let result = push(bus, session.as_str(), source, limits).await;
    // Whatever happened, the session is closed (best effort: obexd closes an idle one itself).
    let _ = bus
        .call(OBEX_NAME, CLIENT_PATH, CLIENT, "RemoveSession", &(session,))
        .await;
    result
}

/// An error as a sentence: obexd's own message when it sent one.
fn describe(error: Error) -> String {
    match error {
        Error::Method {
            message: Some(message),
            ..
        } if !message.is_empty() => message.to_lowercase(),
        Error::Method { .. } if error.is_no_owner() => {
            "the Bluetooth file service (obexd) is not available".to_owned()
        }
        other => other.to_string(),
    }
}

async fn push(bus: &Bus, session: &str, source: &str, limits: Limits) -> Result<(), String> {
    let reply = bus
        .call(OBEX_NAME, session, OBJECT_PUSH, "SendFile", &(source,))
        .await
        .map_err(describe)?;
    let (transfer, _properties): (OwnedObjectPath, HashMap<String, OwnedValue>) = reply
        .body()
        .deserialize()
        .map_err(|error| error.to_string())?;
    let started = Instant::now();
    loop {
        match status_of(bus, transfer.as_str())
            .await
            .map(|s| Progress::of(&s))
        {
            Ok(Progress::Done) => return Ok(()),
            Ok(Progress::Failed) => {
                return Err("the device refused the file or the connection was lost".to_owned());
            }
            Ok(Progress::Going) => {}
            // The transfer object is gone: obexd removes it after the end, and the last status was not seen.
            Err(error) if error.is_unknown() => return Ok(()),
            Err(error) => return Err(describe(error)),
        }
        if started.elapsed() >= limits.give_up {
            let _ = bus
                .call(OBEX_NAME, transfer.as_str(), TRANSFER, "Cancel", &())
                .await;
            return Err("the device did not accept the file in time".to_owned());
        }
        hypertk::core::sleep(limits.poll).await;
    }
}

#[cfg(test)]
mod tests;
