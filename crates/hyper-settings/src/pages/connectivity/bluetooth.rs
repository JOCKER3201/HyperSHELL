// hyper-shell, no QML counterpart: the Bluetooth page (docs/SETTINGS.md section 5.10) on hypertk-svc-bluetooth (BlueZ):
// the adapter's switch and name, the paired devices (a tap connects or disconnects; the details dialog names, types,
// trusts and forgets), and the devices nearby (pair, trust, connect) while the page shows; the adapter is discoverable
// only while the page shows. Pairing prompts (PIN, passkey, confirmation) are the shell's pairing agent's: it is
// registered at the shell's start. A connected audio device's details also hold its audio profile (A2DP, HSP/HFP): the
// profile of its PipeWire card, through `sound/cards.rs`. A device that takes files (the Object Push profile) has a
// "Send file…" button in its details: a file chooser, then `obex.rs` sends it through BlueZ's OBEX daemon.
//
// Owner: settings-connectivity.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::future::Future;
use std::rc::{Rc, Weak};

use hypertk::core::Subscription;
use hypertk::{Memo, Prop};
use hypertk_dbus::Bus;
use hypertk_svc_bluetooth::{Adapter, Bluetooth, BluetoothChange, BluetoothDevice, DeviceState};

use crate::controls::{ButtonStyle, Control, ControlKind, Kit};
use crate::data::StoreError;
use crate::frame::overlay::{DialogButton, PromptField, PromptSpec, PromptValue};
use crate::page::{Availability, PageContext, PageSpec, RowSpec, SectionSpec};
use crate::services::Services;

use super::form::{FormField, FormSpec};
use super::list::{Act, ActHandler, RowData, RowList, Trail, TrailStyle};
use super::obex;
use super::sound::cards::{self, Card, CardTools};
use super::support::{
    ItemControl, PageState, Runner, Ui, bool_source, describe, file_async, form_async,
    prompt_async, runner_of, state_of, string_source, ui_of, while_showing,
};

/// The unavailable text without BlueZ.
pub const NO_BLUEZ: &str = "Bluetooth is not available: the bluetooth service is not running";
/// The unavailable text without an adapter.
pub const NO_ADAPTER: &str = "No Bluetooth adapter was found";
/// Shown while the connection is made.
pub const CONNECTING: &str = "Connecting to the Bluetooth service";

/// What the page shows.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct BtView {
    /// The default adapter.
    pub adapter: Option<Adapter>,
    /// The paired devices (paired or bonded), by name.
    pub paired: Vec<BluetoothDevice>,
    /// The devices nearby that are not paired: the named ones first, by signal.
    pub nearby: Vec<BluetoothDevice>,
}

/// Whether a device has a name of its own (BlueZ falls back to the address with dashes for the alias).
fn is_named(device: &BluetoothDevice) -> bool {
    device.name.is_some() && device.alias != device.address.replace(':', "-")
}

/// Reads the page's view.
pub fn read_view(bt: &Bluetooth) -> BtView {
    let adapter = bt.default_adapter();
    let devices = adapter
        .as_ref()
        .map(|adapter| bt.adapter_devices(&adapter.path))
        .unwrap_or_default();
    let (mut paired, mut nearby): (Vec<_>, Vec<_>) = devices
        .into_iter()
        .filter(|device| !device.blocked)
        .partition(|device| device.paired || device.bonded);
    paired.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then_with(|| a.alias.to_lowercase().cmp(&b.alias.to_lowercase()))
    });
    nearby.sort_by(|a, b| {
        is_named(b)
            .cmp(&is_named(a))
            .then_with(|| b.rssi.unwrap_or(i16::MIN).cmp(&a.rssi.unwrap_or(i16::MIN)))
            .then_with(|| a.alias.to_lowercase().cmp(&b.alias.to_lowercase()))
    });
    BtView {
        adapter,
        paired,
        nearby,
    }
}

/// The page's icon of a BlueZ icon name.
pub fn device_icon(icon: Option<&str>) -> &'static str {
    match icon.unwrap_or("") {
        "audio-headset" => "headset",
        "audio-headphones" => "headphones",
        "audio-card" | "audio-speakers" => "speaker",
        "input-keyboard" => "keyboard",
        "input-mouse" => "mouse",
        "input-tablet" => "tablet",
        "input-gaming" => "sports_esports",
        "phone" => "smartphone",
        "computer" => "computer",
        "printer" => "print",
        "camera-photo" | "camera-video" => "photo_camera",
        "video-display" => "tv",
        _ => "bluetooth",
    }
}

/// The state words of a device.
fn state_words(device: &BluetoothDevice) -> &'static str {
    match device.state {
        DeviceState::Connected => "Connected",
        DeviceState::Connecting => "Connecting…",
        DeviceState::Disconnecting => "Disconnecting…",
        DeviceState::Disconnected => "Not connected",
    }
}

/// A device's kind in words, from BlueZ's icon name.
pub fn device_type_text(icon: Option<&str>) -> &'static str {
    match icon.unwrap_or("") {
        "audio-headset" => "Headset",
        "audio-headphones" => "Headphones",
        "audio-card" | "audio-speakers" => "Speaker",
        "input-keyboard" => "Keyboard",
        "input-mouse" => "Mouse",
        "input-tablet" => "Tablet",
        "input-gaming" => "Game controller",
        "phone" => "Phone",
        "computer" => "Computer",
        "printer" => "Printer",
        "camera-photo" | "camera-video" => "Camera",
        "video-display" => "Display",
        _ => "Bluetooth device",
    }
}

/// The rows of a device's details dialog: the name with its Rename button, the type, the state, the battery, the
/// address, and the Trusted switch (trusted devices may connect on their own).
pub fn detail_rows(device: &BluetoothDevice, card: Option<&Card>) -> Vec<RowData> {
    let info = |key: &str, title: &str, value: String| RowData::new(key, title, value);
    let mut rows = vec![
        RowData::new("name", "Name", device.alias.clone()).trail(Trail::Button {
            id: "rename",
            label: "Rename…".to_owned(),
            style: TrailStyle::Tonal,
            enabled: true,
        }),
        info(
            "type",
            "Type",
            device_type_text(device.icon.as_deref()).to_owned(),
        ),
        info("status", "Status", state_words(device).to_owned()),
    ];
    if let Some(battery) = device.battery_percentage {
        rows.push(info("battery", "Battery", format!("{battery} %")));
    }
    rows.push(info("address", "Hardware address", device.address.clone()));
    // A connected audio device has a card whose profile is the choice between high quality playback (A2DP) and a
    // headset with a microphone (HSP/HFP).
    if let Some(card) = card {
        let current = card
            .profiles
            .iter()
            .find(|profile| Some(profile.index) == card.current)
            .map_or("Not set", |profile| profile.description.as_str());
        rows.push(
            RowData::new("audio", "Audio profile", current).trail(Trail::Button {
                id: "audio",
                label: "Change…".to_owned(),
                style: TrailStyle::Tonal,
                enabled: card.choices().len() > 1,
            }),
        );
    }
    rows.push(
        RowData::new("trusted", "Trusted", "May connect without asking").trail(Trail::Toggle {
            id: "trusted",
            on: device.trusted,
            enabled: true,
        }),
    );
    rows
}

/// The rows of the paired devices.
pub fn paired_rows(view: &BtView, enabled: bool) -> Vec<RowData> {
    if !enabled {
        return vec![
            RowData::new("off", "Bluetooth is off", "")
                .icon("bluetooth_disabled")
                .enabled(false),
        ];
    }
    if view.paired.is_empty() {
        return vec![
            RowData::new(
                "none",
                "No paired devices",
                "Pair a device from the list below",
            )
            .icon("bluetooth")
            .enabled(false),
        ];
    }
    view.paired
        .iter()
        .map(|device| {
            let mut hint = state_words(device).to_owned();
            if let Some(battery) = device.battery_percentage {
                hint.push_str(&format!(" • Battery {battery} %"));
            }
            let busy = matches!(
                device.state,
                DeviceState::Connecting | DeviceState::Disconnecting
            );
            RowData::new(device.path.clone(), device.alias.clone(), hint)
                .icon(device_icon(device.icon.as_deref()))
                .selected(device.connected)
                .busy(busy)
                .clickable()
                .trail(Trail::Icon {
                    id: "details",
                    icon: "info",
                    name: "Device details",
                    enabled: true,
                })
        })
        .collect()
}

/// The rows of the devices nearby.
pub fn nearby_rows(view: &BtView, enabled: bool, pending: &BTreeSet<String>) -> Vec<RowData> {
    if !enabled {
        return vec![
            RowData::new("off", "Bluetooth is off", "")
                .icon("bluetooth_disabled")
                .enabled(false),
        ];
    }
    let discovering = view
        .adapter
        .as_ref()
        .is_some_and(|adapter| adapter.discovering);
    if view.nearby.is_empty() {
        return vec![
            RowData::new(
                "none",
                if discovering {
                    "Looking for devices"
                } else {
                    "No devices found"
                },
                "Make sure the device is in pairing mode",
            )
            .icon("bluetooth_searching")
            .busy(discovering)
            .enabled(false),
        ];
    }
    view.nearby
        .iter()
        .map(|device| {
            let working = device.pairing || pending.contains(&device.path);
            let hint = if working {
                "Pairing…".to_owned()
            } else {
                match device.rssi {
                    Some(rssi) => format!("Tap to pair • {rssi} dBm"),
                    None => "Tap to pair".to_owned(),
                }
            };
            let row = RowData::new(device.path.clone(), device.alias.clone(), hint)
                .icon(device_icon(device.icon.as_deref()))
                .busy(working);
            if working { row } else { row.clickable() }
        })
        .collect()
}

/// The Bluetooth page's connection to BlueZ.
pub struct BluetoothState {
    ui: Rc<dyn Ui>,
    services: Rc<Services>,
    bt: RefCell<Option<Bluetooth>>,
    subscription: RefCell<Option<Subscription>>,
    /// Whether BlueZ and an adapter are there.
    pub availability: Prop<Availability>,
    /// What the page shows.
    pub view: Prop<BtView>,
    /// The device paths a pairing started here is under way for.
    pub pending: Prop<BTreeSet<String>>,
    showing: Cell<bool>,
    /// `Discoverable` before the page made it true.
    restore_discoverable: Cell<Option<bool>>,
    discovery_asked: Cell<bool>,
    /// The programs that read and switch sound cards (`None`: `pw-dump` and `wpctl` through the hub).
    card_tools: RefCell<Option<(Rc<dyn Runner>, CardTools)>>,
    obex_limits: Cell<obex::Limits>,
    this: Weak<BluetoothState>,
}

impl BluetoothState {
    /// A state that is not connected yet.
    pub fn new(services: Rc<Services>, ui: Rc<dyn Ui>) -> Rc<BluetoothState> {
        Rc::new_cyclic(|this| BluetoothState {
            ui,
            services,
            bt: RefCell::new(None),
            subscription: RefCell::new(None),
            availability: Prop::new(Availability::Unavailable(CONNECTING.to_owned())),
            view: Prop::new(BtView::default()),
            pending: Prop::new(BTreeSet::new()),
            showing: Cell::new(false),
            restore_discoverable: Cell::new(None),
            discovery_asked: Cell::new(false),
            card_tools: RefCell::new(None),
            obex_limits: Cell::new(obex::Limits::default()),
            this: this.clone(),
        })
    }

    /// Reads and switches cards with these programs (tests: stand-ins).
    #[cfg(test)]
    pub fn set_card_tools(&self, runner: Rc<dyn Runner>, tools: CardTools) {
        *self.card_tools.borrow_mut() = Some((runner, tools));
    }

    /// Polls a file transfer this often and gives up after this long (tests).
    #[cfg(test)]
    pub fn set_obex_limits(&self, limits: obex::Limits) {
        self.obex_limits.set(limits);
    }

    fn card_tools(&self, page: &Rc<PageContext>) -> (Rc<dyn Runner>, CardTools) {
        self.card_tools.borrow().clone().unwrap_or_else(|| {
            (
                runner_of(page),
                CardTools::for_config(page.services.config()),
            )
        })
    }

    /// Connects to the system bus, then to BlueZ.
    pub fn start(&self) {
        let weak = self.this.clone();
        let services = self.services.clone();
        self.services.spawn(async move {
            let result: Result<Bus, _> = services.system_bus().await;
            let Some(state) = weak.upgrade() else { return };
            match result
                .map_err(|error| error.to_string())
                .and_then(|bus| Bluetooth::new(&bus).map_err(|error| error.to_string()))
            {
                Ok(bt) => state.attach(bt),
                Err(error) => {
                    log::debug!("settings: bluetooth: {error}");
                    state
                        .availability
                        .set(Availability::Unavailable(NO_BLUEZ.to_owned()));
                }
            }
        });
    }

    /// Follows a BlueZ connection.
    pub fn attach(&self, bt: Bluetooth) {
        let weak = self.this.clone();
        let subscription = bt.subscribe(move |_: &BluetoothChange| {
            if let Some(state) = weak.upgrade() {
                state.refresh();
            }
        });
        *self.bt.borrow_mut() = Some(bt);
        *self.subscription.borrow_mut() = Some(subscription);
        self.refresh();
    }

    /// The service.
    pub fn service(&self) -> Option<Bluetooth> {
        self.bt.borrow().clone()
    }

    /// Reads BlueZ again; starts discovery when the page shows and the adapter is on.
    pub fn refresh(&self) {
        let Some(bt) = self.service() else { return };
        if !bt.is_available() {
            self.availability
                .set(Availability::Unavailable(NO_BLUEZ.to_owned()));
            self.view.set(BtView::default());
            return;
        }
        let view = read_view(&bt);
        self.availability.set(if view.adapter.is_some() {
            Availability::Available
        } else {
            Availability::Unavailable(NO_ADAPTER.to_owned())
        });
        self.view.set(view);
        self.apply_showing();
    }

    fn run<F>(&self, what: &'static str, future: F)
    where
        F: Future<Output = Result<(), hypertk_svc_bluetooth::Error>> + 'static,
    {
        let ui = self.ui.clone();
        let weak = self.this.clone();
        self.services.spawn(async move {
            if let Err(error) = future.await {
                log::warn!("settings: bluetooth: could not {what}: {error}");
                ui.toast(&format!("Could not {what}: {}", describe(&error)));
            }
            if let Some(state) = weak.upgrade() {
                state.refresh();
            }
        });
    }

    /// The window's messages and dialogs.
    pub fn ui(&self) -> &Rc<dyn Ui> {
        &self.ui
    }

    fn adapter_path(&self) -> Option<String> {
        self.view
            .with(|view| view.adapter.as_ref().map(|adapter| adapter.path.clone()))
    }

    /// Switches the adapter.
    pub fn set_powered(&self, on: bool) {
        let (Some(bt), Some(path)) = (self.service(), self.adapter_path()) else {
            return;
        };
        self.run("switch Bluetooth", async move {
            bt.set_powered(&path, on).await
        });
    }

    /// Renames the adapter (`Alias`).
    pub fn set_alias(&self, alias: String) -> Result<(), StoreError> {
        let alias = alias.trim().to_owned();
        if alias.is_empty() {
            return Err(StoreError::Invalid("The name cannot be empty".to_owned()));
        }
        if let (Some(bt), Some(path)) = (self.service(), self.adapter_path()) {
            self.run("rename the adapter", async move {
                bt.set_adapter_alias(&path, &alias).await
            });
        }
        Ok(())
    }

    /// The page shows or not: discoverable and discovering exactly while it does.
    pub fn set_showing(&self, showing: bool) {
        self.showing.set(showing);
        self.apply_showing();
    }

    fn apply_showing(&self) {
        let (Some(bt), Some(adapter)) =
            (self.service(), self.view.with(|view| view.adapter.clone()))
        else {
            return;
        };
        let path = adapter.path.clone();
        if self.showing.get() && adapter.powered {
            if self.restore_discoverable.get().is_none() {
                self.restore_discoverable.set(Some(adapter.discoverable));
                if !adapter.discoverable {
                    let (bt, path) = (bt.clone(), path.clone());
                    self.run("make the adapter visible", async move {
                        bt.set_discoverable(&path, true).await
                    });
                }
            }
            if !adapter.discovering && !self.discovery_asked.replace(true) {
                self.run("look for devices", async move {
                    bt.start_discovery(&path).await
                });
            }
        } else {
            if self.discovery_asked.replace(false) && adapter.discovering {
                let (bt, path) = (bt.clone(), path.clone());
                self.run("stop looking for devices", async move {
                    bt.stop_discovery(&path).await
                });
            }
            if let Some(before) = self.restore_discoverable.take()
                && !before
                && adapter.discoverable
            {
                self.run("hide the adapter", async move {
                    bt.set_discoverable(&path, false).await
                });
            }
        }
    }

    /// Connects a disconnected paired device, disconnects a connected one.
    pub fn toggle_connection(&self, path: &str) {
        let Some(bt) = self.service() else { return };
        let connected = self.view.with(|view| {
            view.paired
                .iter()
                .find(|device| device.path == path)
                .map(|device| device.connected)
        });
        let path = path.to_owned();
        match connected {
            Some(true) => self.run("disconnect the device", async move {
                bt.disconnect(&path).await
            }),
            Some(false) => self.run("connect the device", async move { bt.connect(&path).await }),
            None => {}
        }
    }

    /// Removes a paired device.
    pub fn forget(&self, path: &str) {
        if let Some(bt) = self.service() {
            let path = path.to_owned();
            self.run(
                "forget the device",
                async move { bt.remove_device(&path).await },
            );
        }
    }

    /// Trusts a device or not (`Trusted`).
    pub fn set_trusted(&self, path: &str, trusted: bool) {
        if let Some(bt) = self.service() {
            let path = path.to_owned();
            self.run("change the device", async move {
                bt.set_trusted(&path, trusted).await
            });
        }
    }

    /// Renames a device (its `Alias`).
    pub fn rename(&self, path: &str, alias: &str) {
        let alias = alias.trim().to_owned();
        if alias.is_empty() {
            self.ui.toast("The name cannot be empty.");
            return;
        }
        if let Some(bt) = self.service() {
            let path = path.to_owned();
            self.run("rename the device", async move {
                bt.set_device_alias(&path, &alias).await
            });
        }
    }

    /// Asks for a file and sends it to the paired device `path` (the device's own Object Push service takes it: its
    /// own question on the other side decides). The messages say what happens.
    pub fn send_file(&self, path: &str) {
        let device = self.view.with(|view| {
            view.paired
                .iter()
                .find(|device| device.path == path)
                .cloned()
        });
        let Some(device) = device else { return };
        let (ui, services, limits) = (
            self.ui.clone(),
            self.services.clone(),
            self.obex_limits.get(),
        );
        self.services.spawn(async move {
            let Some(file) = file_async(&*ui, &format!("Send a file to {}", device.alias)).await
            else {
                return;
            };
            let name = file.file_name().map_or_else(
                || file.display().to_string(),
                |name| name.to_string_lossy().into_owned(),
            );
            let bus = match services.session_bus().await {
                Ok(bus) => bus,
                Err(error) => {
                    log::debug!("settings: bluetooth: session bus: {error}");
                    ui.toast(&format!(
                        "Could not send “{name}”: there is no session bus."
                    ));
                    return;
                }
            };
            ui.toast(&format!("Sending “{name}” to {}…", device.alias));
            match obex::send_file(&bus, &device.address, &file, limits).await {
                Ok(()) => ui.toast(&format!("Sent “{name}” to {}.", device.alias)),
                Err(message) => {
                    log::warn!("settings: bluetooth: could not send a file: {message}");
                    ui.toast(&format!("Could not send “{name}”: {message}."));
                }
            }
        });
    }

    /// Pairs a device nearby, then trusts it and connects it.
    pub fn pair(&self, path: &str) {
        let Some(bt) = self.service() else { return };
        let path = path.to_owned();
        let weak = self.this.clone();
        let tracked = path.clone();
        self.pending.update(|pending| {
            pending.insert(tracked.clone());
        });
        self.run("pair the device", async move {
            let result = async {
                bt.pair(&path).await?;
                bt.set_trusted(&path, true).await?;
                bt.connect(&path).await
            }
            .await;
            if let Some(state) = weak.upgrade() {
                state.pending.update(|pending| {
                    pending.remove(&path);
                });
            }
            result
        });
    }
}

impl PageState for BluetoothState {
    fn create(page: &Rc<PageContext>) -> Rc<BluetoothState> {
        let state = BluetoothState::new(page.services.clone(), ui_of(page));
        state.start();
        state
    }
}

// ---- the page ---------------------------------------------------------------------------------------------------

fn availability(page: &Rc<PageContext>) -> Memo<Availability> {
    state_of::<BluetoothState>(page).availability.read_only()
}

fn powered(state: &BluetoothState) -> bool {
    state
        .view
        .with(|view| view.adapter.as_ref().is_some_and(|adapter| adapter.powered))
}

/// The adapter's name can be changed while the adapter is on.
fn alias_availability(page: &Rc<PageContext>) -> Memo<Availability> {
    let state = state_of::<BluetoothState>(page);
    Memo::new(move || {
        if powered(&state) {
            Availability::Available
        } else {
            Availability::Unavailable("Turn Bluetooth on to change this name".to_owned())
        }
    })
}

fn power_switch(page: &Rc<PageContext>) -> Option<crate::data::BoundValue> {
    let state = state_of::<BluetoothState>(page);
    let (read, writable, write) = (state.clone(), state.clone(), state);
    Some(bool_source(
        "bluetooth/powered",
        move || powered(&read),
        move || writable.view.with(|view| view.adapter.is_some()),
        move |on| {
            write.set_powered(on);
            Ok(())
        },
    ))
}

fn alias(page: &Rc<PageContext>) -> Option<crate::data::BoundValue> {
    let state = state_of::<BluetoothState>(page);
    let (read, writable, write) = (state.clone(), state.clone(), state);
    Some(string_source(
        "bluetooth/alias",
        false,
        move || {
            read.view.with(|view| {
                view.adapter
                    .as_ref()
                    .map(|adapter| adapter.alias.clone())
                    .unwrap_or_default()
            })
        },
        move || powered(&writable),
        move |text| write.set_alias(text),
    ))
}

/// Asks for the confirmation, then forgets the device.
fn confirm_forget(state: &Rc<BluetoothState>, path: &str) {
    let name = state.view.with(|view| {
        view.paired
            .iter()
            .find(|device| device.path == path)
            .map(|device| device.alias.clone())
    });
    let Some(name) = name else { return };
    let (confirmed, path) = (state.clone(), path.to_owned());
    state.ui().confirm(
        "Forget device",
        &format!("Forget “{name}”? You will have to pair it again."),
        "Forget",
        true,
        Box::new(move || confirmed.forget(&path)),
    );
}

/// The form that picks an audio profile of a card.
pub fn audio_profile_form(card: &Card) -> FormSpec {
    let labels: Vec<&str> = card
        .choices()
        .iter()
        .map(|profile| profile.description.as_str())
        .collect();
    FormSpec {
        title: "Audio profile".to_owned(),
        text: "High fidelity playback has no microphone; the headset profile has one and sounds worse.".to_owned(),
        fields: vec![FormField::choice(
            "Profile",
            &labels,
            card.current_choice().unwrap_or(0),
        )],
        accept: "Switch".to_owned(),
    }
}

/// Opens the details dialog of the paired device `path`: its facts, Rename, the Trusted switch and Forget.
fn open_details(page: &Rc<PageContext>, state: &Rc<BluetoothState>, path: &str) {
    // The device's PipeWire card, read while the dialog is open (only a connected device has one).
    let card: Prop<Option<Card>> = Prop::new(None);
    {
        let device = state.view.with(|view| {
            view.paired
                .iter()
                .find(|device| device.path == path && device.connected)
                .cloned()
        });
        if let Some(device) = device {
            let (runner, tools) = state.card_tools(page);
            let card = card.clone();
            page.services.spawn(async move {
                if let Ok(cards) = cards::read_cards(&*runner, &tools, None).await {
                    card.set(cards.into_iter().find(|card| card.is_for(&device.address)));
                }
            });
        }
    }
    let rows = {
        let (state, path, card) = (state.clone(), path.to_owned(), card.clone());
        Memo::new(move || {
            let card = card.get();
            state.view.with(|view| {
                view.paired
                    .iter()
                    .find(|device| device.path == path)
                    .map(|device| detail_rows(device, card.as_ref()))
                    .unwrap_or_default()
            })
        })
    };
    let act: ActHandler = {
        let (state, path, services, card, weak) = (
            state.clone(),
            path.to_owned(),
            page.services.clone(),
            card.clone(),
            Rc::downgrade(page),
        );
        Rc::new(move |_, act| match act {
            Act::Toggle("trusted", on) => state.set_trusted(&path, on),
            Act::Button("audio") => {
                let Some(card) = card.get_untracked() else {
                    return;
                };
                // The form comes on the next turn of the loop (the dialog closes first) and the dialog is shown
                // again afterwards, with the profile read again.
                let (state, path, weak) = (state.clone(), path.clone(), weak.clone());
                services.spawn(async move {
                    let Some(page) = weak.upgrade() else { return };
                    let ui = state.ui().clone();
                    let answers = form_async(&*ui, audio_profile_form(&card)).await;
                    let choice = answers
                        .as_ref()
                        .and_then(|answers| answers.first())
                        .and_then(|answer| card.choices().get(answer.choice()).map(|p| p.index));
                    if let Some(index) = choice {
                        let (runner, tools) = state.card_tools(&page);
                        if let Err(message) =
                            cards::set_profile(&*runner, &tools, card.id, index).await
                        {
                            ui.toast(&format!("Could not switch the audio profile: {message}"));
                        }
                    }
                    open_details(&page, &state, &path);
                });
            }
            Act::Button("rename") => {
                // The dialog stays under the prompt until it answers: ask on the next turn of the loop.
                let (state, path) = (state.clone(), path.clone());
                let current = state.view.with(|view| {
                    view.paired
                        .iter()
                        .find(|device| device.path == path)
                        .map(|device| device.alias.clone())
                        .unwrap_or_default()
                });
                services.spawn(async move {
                    let ui = state.ui().clone();
                    let spec = PromptSpec {
                        title: "Rename device".to_owned(),
                        text: String::new(),
                        fields: vec![PromptField {
                            label: "Name".to_owned(),
                            initial: current,
                            placeholder: String::new(),
                            secret: false,
                        }],
                        accept: "Rename".to_owned(),
                    };
                    if let Some(answers) = prompt_async(&*ui, spec).await
                        && let Some(PromptValue::Text(name)) = answers.into_iter().next()
                    {
                        state.rename(&path, &name);
                    }
                });
            }
            _ => {}
        })
    };
    let content = RowList::build(&Kit::new(page), rows, act);
    let title = state
        .view
        .with(|view| {
            view.paired
                .iter()
                .find(|device| device.path == path)
                .map(|device| device.alias.clone())
        })
        .unwrap_or_default();
    let forget = {
        let (state, path, services) = (state.clone(), path.to_owned(), page.services.clone());
        DialogButton {
            label: "Forget".to_owned(),
            style: ButtonStyle::Danger,
            on_click: Rc::new(move || {
                // The dialog closes after this click: ask on the next turn of the loop.
                let (state, path) = (state.clone(), path.clone());
                services.spawn(async move { confirm_forget(&state, &path) });
            }),
        }
    };
    let mut buttons = Vec::new();
    // A device that takes files (the Object Push profile) is sent one from here.
    let takes_files = state.view.with(|view| {
        view.paired
            .iter()
            .find(|device| device.path == path)
            .is_some_and(obex::accepts_files)
    });
    if takes_files {
        let (state, path, services) = (state.clone(), path.to_owned(), page.services.clone());
        buttons.push(DialogButton {
            label: "Send file…".to_owned(),
            style: ButtonStyle::Text,
            on_click: Rc::new(move || {
                // The dialog closes after this click: the chooser comes on the next turn of the loop.
                let (state, path) = (state.clone(), path.clone());
                services.spawn(async move { state.send_file(&path) });
            }),
        });
    }
    buttons.push(forget);
    buttons.push(DialogButton {
        label: "Close".to_owned(),
        style: ButtonStyle::Text,
        on_click: Rc::new(|| {}),
    });
    page.overlay.dialog(&title, content, buttons);
}

fn build_paired(page: &Rc<PageContext>, _: &RowSpec) -> Rc<dyn Control> {
    let state = state_of::<BluetoothState>(page);
    let rows = {
        let state = state.clone();
        Memo::new(move || {
            let on = powered(&state);
            state.view.with(|view| paired_rows(view, on))
        })
    };
    let act: ActHandler = {
        let (state, page) = (state.clone(), Rc::downgrade(page));
        Rc::new(move |key, act| match act {
            Act::Tap => state.toggle_connection(key),
            Act::Button("details") => {
                if let Some(page) = page.upgrade() {
                    open_details(&page, &state, key);
                }
            }
            _ => {}
        })
    };
    let item = RowList::build(&Kit::new(page), rows, act);
    ItemControl::list(page, item)
}

fn build_nearby(page: &Rc<PageContext>, _: &RowSpec) -> Rc<dyn Control> {
    let state = state_of::<BluetoothState>(page);
    let rows = {
        let state = state.clone();
        Memo::new(move || {
            let on = powered(&state);
            let pending = state.pending.get();
            state.view.with(|view| nearby_rows(view, on, &pending))
        })
    };
    let act: ActHandler = {
        let state = state.clone();
        Rc::new(move |key, act| {
            if act == Act::Tap {
                state.pair(key);
            }
        })
    };
    let item = RowList::build(&Kit::new(page), rows, act);
    {
        let shown = state.clone();
        while_showing(&item, move |showing| shown.set_showing(showing));
        let stop = state.clone();
        item.scope().on_drop(move || stop.set_showing(false));
    }
    ItemControl::list(page, item)
}

/// The Bluetooth page (docs/SETTINGS.md section 5.10).
pub fn page() -> PageSpec {
    PageSpec::new("bluetooth", "bluetooth", "Bluetooth", "bluetooth")
        .hint("Devices, visibility")
        .keywords(&[
            "pair",
            "headphones",
            "keyboard",
            "mouse",
            "speaker",
            "bluez",
            "discoverable",
            "wireless",
        ])
        .available(availability)
        // DMS's toggle card (docs/SETTINGS.md section 5.10): the power switch heads the card, the name shows under it
        // while the adapter is on.
        .section(
            SectionSpec::untitled(vec![
                RowSpec::source("bluetooth/powered", "Bluetooth", power_switch)
                    .icon("bluetooth")
                    .control(ControlKind::TOGGLE),
                RowSpec::source("bluetooth/alias", "Visible as", alias)
                    .icon("badge")
                    .summary("Other devices see this name while this page is open")
                    .control(ControlKind::Text {
                        placeholder: String::new(),
                    })
                    .available(alias_availability),
            ])
            .toggle_card(),
        )
        .section(SectionSpec::new(
            "Devices",
            vec![RowSpec::custom("bluetooth/paired", "", &[], build_paired)],
        ))
        .section(SectionSpec::new(
            "Nearby devices",
            vec![RowSpec::custom("bluetooth/nearby", "", &[], build_nearby)],
        ))
}

#[cfg(test)]
mod tests;
