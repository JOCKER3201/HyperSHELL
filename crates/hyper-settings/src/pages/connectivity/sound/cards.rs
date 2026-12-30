// hyper-shell, no QML counterpart: a sound card's profile (GNOME Settings' Sound panel: "Configuration" of an output or
// input device; a Bluetooth headset's A2DP or HSP/HFP profile is the same thing on its Bluetooth card). hypertk-pipewire's
// audio model has no card objects, so the page asks PipeWire's own tools: `pw-dump ID` prints one object as JSON
// (pw-dump(1)), a `PipeWire:Interface:Device` with `info.params.EnumProfile` (the profiles: `index`, `name`,
// `description`, `available`) and `info.params.Profile` (the current one), and `wpctl set-profile ID INDEX` (wpctl(1))
// switches it through WirePlumber, which also remembers the choice. A request to the owner (docs/SETTINGS.md section 14)
// names the native replacement: card objects with their `EnumProfile` and `Profile` params in hypertk-pipewire.
//
// Owner: settings-connectivity.

use serde_json::Value;

use super::super::support::{Runner, describe, run_async};

/// The interface type of a card in `pw-dump`'s output.
const DEVICE_TYPE: &str = "PipeWire:Interface:Device";

/// The program names (looked up in `PATH`), replaced by stand-ins in tests, and the environment they need to find the
/// daemon (the hub runs programs with a cleared environment).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardTools {
    /// `pw-dump`.
    pub pw_dump: String,
    /// `wpctl`.
    pub wpctl: String,
    /// Extra environment: where PipeWire's socket is.
    pub env: Vec<(String, String)>,
}

impl Default for CardTools {
    fn default() -> Self {
        CardTools {
            pw_dump: "pw-dump".to_owned(),
            wpctl: "wpctl".to_owned(),
            env: Vec::new(),
        }
    }
}

impl CardTools {
    /// The tools of a session: they find PipeWire where the page's own connection does (`PIPEWIRE_REMOTE` when the
    /// configuration names a remote, the runtime directory otherwise).
    pub fn for_config(config: &crate::services::ServiceConfig) -> CardTools {
        let mut env = Vec::new();
        if let Some(dir) = &config.runtime_dir {
            env.push(("XDG_RUNTIME_DIR".to_owned(), dir.display().to_string()));
        }
        if let Some(remote) = &config.pipewire.remote {
            env.push(("PIPEWIRE_REMOTE".to_owned(), remote.clone()));
        }
        CardTools {
            env,
            ..CardTools::default()
        }
    }

    fn env(&self) -> Vec<(&str, &str)> {
        self.env
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect()
    }
}

/// One profile of a card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardProfile {
    /// The profile's index (what `wpctl set-profile` takes).
    pub index: u32,
    /// Its name (`output:analog-stereo`, `a2dp-sink`).
    pub name: String,
    /// What the user reads (`Analog Stereo Output`).
    pub description: String,
    /// The hardware can use it now (`available` is not `no`).
    pub available: bool,
}

/// A card and its profiles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    /// The card's global id.
    pub id: u32,
    /// `device.description`, else `device.name`.
    pub label: String,
    /// `api.bluez5.address` of a Bluetooth card.
    pub bluetooth_address: Option<String>,
    /// The profiles, in the card's order.
    pub profiles: Vec<CardProfile>,
    /// The index of the current profile.
    pub current: Option<u32>,
}

impl Card {
    /// Whether this is the card of the Bluetooth device with this address (compared without regard to case).
    pub fn is_for(&self, address: &str) -> bool {
        self.bluetooth_address
            .as_deref()
            .is_some_and(|own| own.eq_ignore_ascii_case(address))
    }

    /// The profiles the user may pick: the available ones and the current one.
    pub fn choices(&self) -> Vec<&CardProfile> {
        self.profiles
            .iter()
            .filter(|profile| profile.available || Some(profile.index) == self.current)
            .collect()
    }

    /// The position of the current profile among [`Card::choices`].
    pub fn current_choice(&self) -> Option<usize> {
        self.choices()
            .iter()
            .position(|profile| Some(profile.index) == self.current)
    }
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key)?.as_str()
}

/// The cards of `pw-dump`'s JSON (an array of objects): every device that has profiles.
pub fn parse_cards(json: &str) -> Vec<Card> {
    let Ok(Value::Array(objects)) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    objects
        .iter()
        .filter(|object| text(object, "type") == Some(DEVICE_TYPE))
        .filter_map(|object| {
            let id = u32::try_from(object.get("id")?.as_u64()?).ok()?;
            let info = object.get("info")?;
            let params = info.get("params")?;
            let profiles: Vec<CardProfile> = params
                .get("EnumProfile")?
                .as_array()?
                .iter()
                .filter_map(|profile| {
                    Some(CardProfile {
                        index: u32::try_from(profile.get("index")?.as_u64()?).ok()?,
                        name: text(profile, "name")?.to_owned(),
                        description: text(profile, "description")
                            .or_else(|| text(profile, "name"))?
                            .to_owned(),
                        available: text(profile, "available") != Some("no"),
                    })
                })
                .collect();
            if profiles.is_empty() {
                return None;
            }
            let props = info.get("props");
            let prop = |key: &str| props.and_then(|props| text(props, key));
            let current = params
                .get("Profile")
                .and_then(Value::as_array)
                .and_then(|list| list.first())
                .and_then(|profile| profile.get("index")?.as_u64())
                .and_then(|index| u32::try_from(index).ok());
            Some(Card {
                id,
                label: prop("device.description")
                    .or_else(|| prop("device.name"))
                    .unwrap_or("Sound card")
                    .to_owned(),
                bluetooth_address: prop("api.bluez5.address").map(str::to_owned),
                profiles,
                current,
            })
        })
        .collect()
}

/// Reads the card with this id (`pw-dump ID`), or every card (`None`: `pw-dump`).
pub async fn read_cards(
    runner: &dyn Runner,
    tools: &CardTools,
    id: Option<u32>,
) -> Result<Vec<Card>, String> {
    let id_text = id.map(|id| id.to_string());
    let args: Vec<&str> = id_text.iter().map(String::as_str).collect();
    let output = run_async(runner, &tools.pw_dump, &args, &tools.env())
        .await
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                "pw-dump is not installed".to_owned()
            } else {
                describe(&error)
            }
        })?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if said.is_empty() {
            "pw-dump failed".to_owned()
        } else {
            said
        });
    }
    Ok(parse_cards(&String::from_utf8_lossy(&output.stdout)))
}

/// Switches a card to a profile (`wpctl set-profile ID INDEX`).
pub async fn set_profile(
    runner: &dyn Runner,
    tools: &CardTools,
    card: u32,
    index: u32,
) -> Result<(), String> {
    let (card, index) = (card.to_string(), index.to_string());
    let output = run_async(
        runner,
        &tools.wpctl,
        &["set-profile", &card, &index],
        &tools.env(),
    )
    .await
    .map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            "wpctl is not installed".to_owned()
        } else {
            describe(&error)
        }
    })?;
    if output.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    Err(if said.is_empty() {
        "wpctl failed".to_owned()
    } else {
        said
    })
}

#[cfg(test)]
pub(crate) mod tests;
