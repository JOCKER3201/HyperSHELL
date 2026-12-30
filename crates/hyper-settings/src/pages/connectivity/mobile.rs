// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/NetworkCellularTab.qml (the adapters with their state and a connect or disconnect
//   button, the saved configurations with their switch)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: the Mobile Network page of docs/SETTINGS.md section 5.9, which also carries GNOME Settings' Mobile Network panel
// (mobile data, data roaming, network mode, network, access point names, SIM lock, device information). The modems and
// what they report come from ModemManager through `modem.rs`; the data connection and its `gsm` profiles are
// NetworkManager's (`network.rs`), which is how GNOME's panel works as well. A modem is linked to its NetworkManager
// device by its primary port. DMS's adapter card (its state and a connect button) is the first row of a modem's card, as
// a switch; its list of saved configurations is the section under the cards (a tap activates one, a button removes it,
// as on the Wired page).
//
// Owner: settings-connectivity.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use hypertk::core::Subscription;
use hypertk::{Memo, Prop};
use hypertk_dbus::{Bus, ObjectManager, Secret};
use hypertk_svc_network::DeviceState;

use crate::controls::{Control, Kit};
use crate::frame::overlay::{PromptField, PromptSpec, PromptValue};
use crate::page::{Availability, PageContext, PageSpec, RowSpec, SectionSpec};
use crate::services::Services;

use super::form::{FormField, FormSpec, FormValue};
use super::list::{Act, ActHandler, RowData, RowList, Trail, TrailStyle};
use super::modem::{self, Lock, MM_NAME, MM_PATH, ModemInfo};
use super::network::{MobileProfile, MobileRequest, ModemDevice, NetworkState};
use super::support::{
    ItemControl, PageState, Ui, describe, form_async, prompt_async, state_of, ui_of, while_showing,
};

/// ModemManager is not on the bus.
pub const NO_MODEM_MANAGER: &str = "ModemManager is not running";
/// ModemManager runs and lists no modem.
pub const NO_MODEM: &str =
    "No modem was found: mobile broadband needs a modem or a phone's SIM adapter";
/// Shown while the connection is made.
pub const CONNECTING: &str = "Connecting to ModemManager";

/// The modem's device of NetworkManager: the one that has a port of the modem as its interface, else (a single modem
/// and a single device) the only one.
pub fn device_of<'a>(
    modem: &ModemInfo,
    devices: &'a [ModemDevice],
    modems: usize,
) -> Option<&'a ModemDevice> {
    devices
        .iter()
        .find(|device| {
            device.interface == modem.primary_port || modem.ports.contains(&device.interface)
        })
        .or_else(|| {
            if devices.len() == 1 && modems == 1 {
                devices.first()
            } else {
                None
            }
        })
}

/// A device that is up or coming up.
fn is_up(state: DeviceState) -> bool {
    state == DeviceState::Activated || state.is_connecting()
}

/// The rows of one modem's card. `device` and `profile` are NetworkManager's side of it; `manager_up` is whether
/// NetworkManager answers (the switch and the access point need it).
pub fn modem_rows(
    modem: &ModemInfo,
    device: Option<&ModemDevice>,
    profile: Option<&MobileProfile>,
    manager_up: bool,
) -> Vec<RowData> {
    let key = |what: &str| format!("{what}:{}", modem.path);
    let info = |what: &str, title: &str, value: String| RowData::new(key(what), title, value);
    let locked = modem.lock.is_unlockable()
        || matches!(modem.lock, Lock::SimPin2 | Lock::SimPuk2 | Lock::Other(_));
    // The first row: the modem and its state, with the switch of the mobile data (DMS's connect button).
    let mut hint = vec![modem.state.text().to_owned()];
    let access = modem::access_text(modem.access);
    if !access.is_empty() && modem.registration.is_registered() {
        hint.push(access.to_owned());
    }
    if let Some(address) = device.and_then(|device| device.ip4.first()) {
        hint.push(address.address.to_string());
    }
    let connected = device.is_some_and(|device| device.state == DeviceState::Activated);
    let (switch_on, switch_enabled, reason) = match device {
        _ if !manager_up => (false, false, Some("NetworkManager is not running")),
        None => (
            false,
            false,
            Some("NetworkManager does not manage this modem"),
        ),
        Some(_) if locked => (false, false, Some("Unlock the SIM card first")),
        Some(device) => (is_up(device.state), true, None),
    };
    if let Some(reason) = reason {
        hint.push(reason.to_owned());
    }
    let mut rows = vec![
        RowData::new(key("data"), modem.name(), hint.join(" • "))
            .icon("network_cell")
            .selected(connected)
            .busy(device.is_some_and(|device| device.state.is_connecting()))
            .trail(Trail::Toggle {
                id: "data",
                on: switch_on,
                enabled: switch_enabled,
            }),
        info("signal", "Signal strength", format!("{} %", modem.signal))
            .icon("signal_cellular_alt"),
        info("network", "Network", modem.network_text())
            .icon("cell_tower")
            .trail(Trail::Button {
                id: "network",
                label: "Choose…".to_owned(),
                style: TrailStyle::Tonal,
                enabled: modem.registration.is_registered()
                    || modem.state == modem::ModemState::Enabled,
            }),
    ];
    let mut sim = info("sim", "SIM card", modem.sim_text()).icon("sim_card");
    if modem.lock.is_unlockable() {
        sim = sim.trail(Trail::Button {
            id: "unlock",
            label: "Unlock…".to_owned(),
            style: TrailStyle::Tonal,
            enabled: true,
        });
    }
    rows.push(sim);
    rows.push(
        RowData::new(
            key("roaming"),
            "Data roaming",
            match profile {
                Some(_) => "Use mobile data when away from the home network",
                None => "Set the access point name first",
            },
        )
        .icon("language")
        .trail(Trail::Toggle {
            id: "roaming",
            on: profile.is_some_and(|profile| !profile.home_only),
            enabled: profile.is_some() && manager_up,
        }),
    );
    rows.push(
        RowData::new(
            key("apn"),
            "Access point name",
            match profile {
                Some(profile) if !profile.apn.is_empty() => profile.apn.clone(),
                Some(_) => "Chosen by NetworkManager".to_owned(),
                None => "Not set".to_owned(),
            },
        )
        .icon("dns")
        .trail(Trail::Button {
            id: "apn",
            label: if profile.is_some() {
                "Change…"
            } else {
                "Set up…"
            }
            .to_owned(),
            style: TrailStyle::Tonal,
            enabled: manager_up && device.is_some(),
        }),
    );
    rows.push(
        info("mode", "Network mode", modem.modes_text())
            .icon("network_check")
            .trail(Trail::Button {
                id: "mode",
                label: "Change…".to_owned(),
                style: TrailStyle::Tonal,
                enabled: modem.supported_modes.len() > 1,
            }),
    );
    if !modem.numbers.is_empty() {
        rows.push(info("number", "Phone number", modem.numbers.join(", ")).icon("call"));
    }
    if !modem.imei.is_empty() {
        rows.push(info("imei", "IMEI", modem.imei.clone()).icon("pin"));
    }
    rows.push(info("device", "Modem", modem.name()).icon("memory"));
    if !modem.revision.is_empty() {
        rows.push(info("firmware", "Firmware", modem.revision.clone()).icon("system_update"));
    }
    rows
}

/// The rows of every modem, one card after the other.
pub fn rows_of(
    modems: &[ModemInfo],
    devices: &[ModemDevice],
    profiles: &[MobileProfile],
    manager_up: bool,
) -> Vec<RowData> {
    modems
        .iter()
        .flat_map(|modem| {
            let device = device_of(modem, devices, modems.len());
            let profile = device
                .and_then(|device| device.profile.as_ref())
                .and_then(|path| profiles.iter().find(|profile| &profile.path == path));
            modem_rows(modem, device, profile, manager_up)
        })
        .collect()
}

/// The rows of the saved mobile configurations: the active one selected, the others activate on a tap, each can be
/// removed.
pub fn profile_rows(profiles: &[MobileProfile]) -> Vec<RowData> {
    if profiles.is_empty() {
        return vec![
            RowData::new(
                "none",
                "No saved configurations",
                "Set the access point name of a modem to make one",
            )
            .icon("sim_card")
            .enabled(false),
        ];
    }
    profiles
        .iter()
        .map(|profile| {
            let mut parts = Vec::new();
            if profile.active {
                parts.push("Active".to_owned());
            }
            parts.push(if profile.apn.is_empty() {
                "Access point chosen by NetworkManager".to_owned()
            } else {
                profile.apn.clone()
            });
            if profile.home_only {
                parts.push("Home network only".to_owned());
            }
            let row = RowData::new(
                profile.path.clone(),
                profile.name.clone(),
                parts.join(" • "),
            )
            .icon("sim_card")
            .selected(profile.active)
            .trail(Trail::Icon {
                id: "remove",
                icon: "delete",
                name: "Remove configuration",
                enabled: true,
            });
            if profile.active { row } else { row.clickable() }
        })
        .collect()
}

// ---- the form of the access point ---------------------------------------------------------------------------------

/// The access point form, started from the profile's own values.
pub fn apn_form(modem: &ModemInfo, profile: Option<&MobileProfile>) -> FormSpec {
    let (apn, user) = profile.map_or((String::new(), String::new()), |profile| {
        (profile.apn.clone(), profile.username.clone())
    });
    FormSpec {
        title: format!("Access point of {}", modem.name()),
        text: "The name your operator gives for mobile data, with a user name and password if it asks for them."
            .to_owned(),
        fields: vec![
            FormField::text("Access point name", &apn, "internet"),
            FormField::text("User name", &user, "Optional"),
            FormField::secret("Password"),
        ],
        accept: "Save".to_owned(),
    }
}

/// The form's answers as a request, or the sentence that says what is missing.
pub fn apn_request(
    device: &str,
    profile: Option<&MobileProfile>,
    modem: &ModemInfo,
    answers: Vec<FormValue>,
) -> Result<MobileRequest, &'static str> {
    let mut answers = answers.into_iter();
    let apn = answers
        .next()
        .map(|answer| answer.text().trim().to_owned())
        .unwrap_or_default();
    let username = answers
        .next()
        .map(|answer| answer.text().trim().to_owned())
        .unwrap_or_default();
    let password = answers.next().and_then(FormValue::into_secret);
    if apn.is_empty() {
        return Err("Enter the access point name.");
    }
    Ok(MobileRequest {
        device: device.to_owned(),
        profile: profile.map(|profile| profile.path.clone()),
        name: if modem.operator.is_empty() {
            "Mobile broadband".to_owned()
        } else {
            modem.operator.clone()
        },
        apn,
        username,
        password,
    })
}

/// The form of the allowed network modes: one choice per mode pair the modem supports, the current one first selected.
pub fn mode_form(modem: &ModemInfo) -> FormSpec {
    let labels: Vec<String> = modem
        .supported_modes
        .iter()
        .map(|(allowed, preferred)| modem::modes_text(*allowed, *preferred))
        .collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let selected = modem
        .supported_modes
        .iter()
        .position(|pair| *pair == modem.current_modes)
        .unwrap_or(0);
    FormSpec {
        title: "Network mode".to_owned(),
        text: "Newer generations are faster; older ones reach further. A mode that is not available where you are \
               leaves the modem without a network."
            .to_owned(),
        fields: vec![FormField::choice("Mode", &labels, selected)],
        accept: "Save".to_owned(),
    }
}

/// The form of the operators a scan found; the first choice is automatic selection.
pub fn network_form(operators: &[modem::Operator]) -> FormSpec {
    let mut labels = vec!["Automatic".to_owned()];
    labels.extend(operators.iter().map(modem::Operator::label));
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    FormSpec {
        title: "Network".to_owned(),
        text: "Choose the operator this modem registers with, or let it choose.".to_owned(),
        fields: vec![FormField::choice("Operator", &labels, 0)],
        accept: "Register".to_owned(),
    }
}

// ---- the state ----------------------------------------------------------------------------------------------------

/// The state of the Mobile Network page: ModemManager's modems and the calls to it.
pub struct MobileState {
    ui: Rc<dyn Ui>,
    services: Rc<Services>,
    net: Rc<NetworkState>,
    manager: RefCell<Option<ObjectManager>>,
    bus: RefCell<Option<Bus>>,
    subscription: RefCell<Option<Subscription>>,
    owner_answered: RefCell<bool>,
    /// What the page can use.
    pub availability: Prop<Availability>,
    /// The modems.
    pub modems: Prop<Vec<ModemInfo>>,
    this: Weak<MobileState>,
}

impl MobileState {
    /// A state that is not connected yet, over the window's NetworkManager state.
    pub fn new(services: Rc<Services>, ui: Rc<dyn Ui>, net: Rc<NetworkState>) -> Rc<MobileState> {
        Rc::new_cyclic(|this| MobileState {
            ui,
            services,
            net,
            manager: RefCell::new(None),
            bus: RefCell::new(None),
            subscription: RefCell::new(None),
            owner_answered: RefCell::new(false),
            availability: Prop::new(Availability::Unavailable(CONNECTING.to_owned())),
            modems: Prop::new(Vec::new()),
            this: this.clone(),
        })
    }

    /// Connects to the system bus, then to ModemManager.
    pub fn start(&self) {
        let weak = self.this.clone();
        let services = self.services.clone();
        self.services.spawn(async move {
            let bus = match services.system_bus().await {
                Ok(bus) => bus,
                Err(error) => {
                    log::debug!("settings: mobile: system bus: {error}");
                    if let Some(state) = weak.upgrade() {
                        state
                            .availability
                            .set(Availability::Unavailable(NO_MODEM_MANAGER.to_owned()));
                    }
                    return;
                }
            };
            let Some(state) = weak.upgrade() else { return };
            // ModemManager is not started by a request here: the page says when it is not running.
            let owned = name_has_owner(&bus).await;
            *state.owner_answered.borrow_mut() = true;
            match ObjectManager::new(&bus, MM_NAME, MM_PATH) {
                Ok(manager) => state.attach(manager, bus, owned),
                Err(error) => {
                    log::debug!("settings: mobile: {error}");
                    state
                        .availability
                        .set(Availability::Unavailable(NO_MODEM_MANAGER.to_owned()));
                }
            }
        });
    }

    /// Follows a ModemManager connection.
    pub fn attach(&self, manager: ObjectManager, bus: Bus, owned: bool) {
        let weak = self.this.clone();
        let subscription = manager.subscribe(move |_| {
            if let Some(state) = weak.upgrade() {
                state.refresh();
            }
        });
        *self.manager.borrow_mut() = Some(manager);
        *self.bus.borrow_mut() = Some(bus);
        *self.subscription.borrow_mut() = Some(subscription);
        if !owned {
            self.availability
                .set(Availability::Unavailable(NO_MODEM_MANAGER.to_owned()));
        }
        self.refresh();
    }

    /// Reads the modems again.
    pub fn refresh(&self) {
        let manager = self.manager.borrow().clone();
        let Some(manager) = manager else { return };
        if !manager.is_loaded() {
            self.modems.set(Vec::new());
            // Before the first answer the page is still connecting; after it ModemManager is not there.
            if *self.owner_answered.borrow() {
                self.availability
                    .set(Availability::Unavailable(NO_MODEM_MANAGER.to_owned()));
            }
            return;
        }
        let modems = modem::read_modems(&manager);
        self.availability.set(if modems.is_empty() {
            Availability::Unavailable(NO_MODEM.to_owned())
        } else {
            Availability::Available
        });
        self.modems.set(modems);
    }

    /// The window's NetworkManager state.
    pub fn net(&self) -> &Rc<NetworkState> {
        &self.net
    }

    fn modem(&self, path: &str) -> Option<ModemInfo> {
        self.modems
            .with(|modems| modems.iter().find(|modem| modem.path == path).cloned())
    }

    /// The modem's NetworkManager device and profile.
    fn link(&self, modem: &ModemInfo) -> (Option<ModemDevice>, Option<MobileProfile>) {
        let count = self.modems.with(Vec::len);
        self.net.view.with(|view| {
            let device = device_of(modem, &view.modems, count).cloned();
            let profile = device
                .as_ref()
                .and_then(|device| device.profile.as_ref())
                .and_then(|path| view.mobile_profiles.iter().find(|p| &p.path == path))
                .cloned();
            (device, profile)
        })
    }

    /// Runs a ModemManager call: its failure ends up in the snackbar as "Could not `what`: ...".
    fn run<F>(&self, what: &'static str, future: F)
    where
        F: std::future::Future<Output = Result<(), hypertk_dbus::Error>> + 'static,
    {
        let ui = self.ui.clone();
        let weak = self.this.clone();
        self.services.spawn(async move {
            if let Err(error) = future.await {
                log::warn!("settings: mobile: could not {what}: {error}");
                ui.toast(&format!("Could not {what}: {}", describe(&error)));
            }
            if let Some(state) = weak.upgrade() {
                state.refresh();
            }
        });
    }

    /// Asks for the SIM's PIN (or PUK and a new PIN) and sends it. The codes are `Secret`s from the field to the call.
    pub fn unlock(&self, modem_path: &str) {
        let (Some(modem), Some(bus)) = (self.modem(modem_path), self.bus.borrow().clone()) else {
            return;
        };
        let Some(sim) = modem.sim.clone() else { return };
        let ui = self.ui.clone();
        let puk = modem.lock == Lock::SimPuk;
        self.run("unlock the SIM card", async move {
            let spec = PromptSpec {
                title: if puk { "Unlock with the PUK" } else { "Unlock the SIM card" }.to_owned(),
                text: if puk {
                    "The SIM card is blocked. Enter the PUK your operator gave you and choose a new PIN.".to_owned()
                } else {
                    modem.sim_text()
                },
                fields: if puk {
                    vec![
                        PromptField {
                            label: "PUK".to_owned(),
                            initial: String::new(),
                            placeholder: String::new(),
                            secret: true,
                        },
                        PromptField {
                            label: "New PIN".to_owned(),
                            initial: String::new(),
                            placeholder: String::new(),
                            secret: true,
                        },
                    ]
                } else {
                    vec![PromptField {
                        label: "PIN".to_owned(),
                        initial: String::new(),
                        placeholder: String::new(),
                        secret: true,
                    }]
                },
                accept: "Unlock".to_owned(),
            };
            let Some(answers) = prompt_async(&*ui, spec).await else {
                return Ok(());
            };
            let mut codes = answers.into_iter().map(|answer| match answer {
                PromptValue::Secret(secret) => secret,
                PromptValue::Text(text) => Secret::new(text),
            });
            let first = codes.next().unwrap_or_else(Secret::empty);
            if first.is_empty() {
                ui.toast("Enter the code.");
                return Ok(());
            }
            if puk {
                let pin = codes.next().unwrap_or_else(Secret::empty);
                if pin.is_empty() {
                    ui.toast("Choose a new PIN.");
                    return Ok(());
                }
                modem::send_puk(&bus, &sim.path, &first, &pin).await
            } else {
                modem::send_pin(&bus, &sim.path, &first).await
            }
        });
    }

    /// Asks for the network mode and sets it.
    pub fn choose_mode(&self, modem_path: &str) {
        let (Some(modem), Some(bus)) = (self.modem(modem_path), self.bus.borrow().clone()) else {
            return;
        };
        let ui = self.ui.clone();
        self.run("set the network mode", async move {
            let Some(answers) = form_async(&*ui, mode_form(&modem)).await else {
                return Ok(());
            };
            let index = answers.first().map_or(0, FormValue::choice);
            let Some((allowed, preferred)) = modem.supported_modes.get(index).copied() else {
                return Ok(());
            };
            modem::set_modes(&bus, &modem.path, allowed, preferred).await
        });
    }

    /// Scans for operators, asks which one and registers with it (or automatically).
    pub fn choose_network(&self, modem_path: &str) {
        let (Some(modem), Some(bus)) = (self.modem(modem_path), self.bus.borrow().clone()) else {
            return;
        };
        let ui = self.ui.clone();
        self.run("choose the network", async move {
            ui.toast("Searching for networks. This can take a minute.");
            let operators = modem::scan(&bus, &modem.path).await?;
            let Some(answers) = form_async(&*ui, network_form(&operators)).await else {
                return Ok(());
            };
            let code = match answers.first().map_or(0, FormValue::choice) {
                0 => "",
                index => operators
                    .get(index - 1)
                    .map_or("", |operator| operator.code.as_str()),
            };
            modem::register(&bus, &modem.path, code).await
        });
    }

    /// Asks the access point and saves it (a new profile, activated, when the modem has none).
    pub fn set_access_point(&self, modem_path: &str) {
        let Some(modem) = self.modem(modem_path) else {
            return;
        };
        let (Some(device), profile) = self.link(&modem) else {
            return;
        };
        let (net, ui) = (self.net.clone(), self.ui.clone());
        self.services.spawn(async move {
            let Some(answers) = form_async(&*ui, apn_form(&modem, profile.as_ref())).await else {
                return;
            };
            match apn_request(&device.path, profile.as_ref(), &modem, answers) {
                Ok(request) => net.save_mobile_profile(request),
                Err(message) => ui.toast(message),
            }
        });
    }

    /// The switch of the mobile data (`on`: a modem without a profile asks for its access point first).
    pub fn set_data(&self, modem_path: &str, on: bool) {
        let Some(modem) = self.modem(modem_path) else {
            return;
        };
        let (Some(device), profile) = self.link(&modem) else {
            return;
        };
        if on && profile.is_none() {
            self.set_access_point(modem_path);
        } else {
            self.net.set_mobile_data(&device.path, on);
        }
    }

    /// Allows or forbids data while roaming for the modem's profile.
    pub fn set_roaming(&self, modem_path: &str, allowed: bool) {
        let Some(modem) = self.modem(modem_path) else {
            return;
        };
        if let (_, Some(profile)) = self.link(&modem) {
            self.net.set_mobile_roaming(profile.path, allowed);
        }
    }
}

/// Whether ModemManager owns its name now.
async fn name_has_owner(bus: &Bus) -> bool {
    let reply = bus
        .call(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "NameHasOwner",
            &(MM_NAME,),
        )
        .await;
    reply
        .ok()
        .and_then(|message| message.body().deserialize::<(bool,)>().ok())
        .is_some_and(|(owned,)| owned)
}

impl PageState for MobileState {
    fn create(page: &Rc<PageContext>) -> Rc<MobileState> {
        let state = MobileState::new(
            page.services.clone(),
            ui_of(page),
            state_of::<NetworkState>(page),
        );
        state.start();
        state
    }
}

// ---- the page -----------------------------------------------------------------------------------------------------

fn availability(page: &Rc<PageContext>) -> Memo<Availability> {
    state_of::<MobileState>(page).availability.read_only()
}

fn build_modems(page: &Rc<PageContext>, _: &RowSpec) -> Rc<dyn Control> {
    let state = state_of::<MobileState>(page);
    let net = state.net().clone();
    let rows = {
        let (state, net) = (state.clone(), net.clone());
        Memo::new(move || {
            let manager_up = net.availability.get() == Availability::Available;
            let modems = state.modems.get();
            net.view
                .with(|view| rows_of(&modems, &view.modems, &view.mobile_profiles, manager_up))
        })
    };
    let act: ActHandler = {
        let state = state.clone();
        Rc::new(move |key, act| {
            let Some((what, path)) = key.split_once(':') else {
                return;
            };
            match (what, act) {
                ("data", Act::Toggle(_, on)) => state.set_data(path, on),
                ("roaming", Act::Toggle(_, on)) => state.set_roaming(path, on),
                ("sim", Act::Button("unlock")) => state.unlock(path),
                ("network", Act::Button(_)) => state.choose_network(path),
                ("apn", Act::Button(_)) => state.set_access_point(path),
                ("mode", Act::Button(_)) => state.choose_mode(path),
                _ => {}
            }
        })
    };
    let item = RowList::build(&Kit::new(page), rows, act);
    // The modems' facts change without a signal for every one (the signal quality), but ModemManager announces what
    // changes; the page asks again when it shows, in case an announcement was missed while it did not.
    {
        let state = state.clone();
        while_showing(&item, move |showing| {
            if showing {
                state.refresh();
            }
        });
    }
    ItemControl::list(page, item)
}

fn build_profiles(page: &Rc<PageContext>, _: &RowSpec) -> Rc<dyn Control> {
    let state = state_of::<MobileState>(page);
    let net = state.net().clone();
    let rows = {
        let net = net.clone();
        Memo::new(move || net.view.with(|view| profile_rows(&view.mobile_profiles)))
    };
    let act: ActHandler = {
        let net = net.clone();
        Rc::new(move |key, act| match act {
            Act::Tap => net.activate_mobile_profile(key),
            Act::Button("remove") => {
                let name = net.view.with(|view| {
                    view.mobile_profiles
                        .iter()
                        .find(|profile| profile.path == key)
                        .map(|profile| profile.name.clone())
                });
                let Some(name) = name else { return };
                let (confirmed, path) = (net.clone(), key.to_owned());
                net.ui().confirm(
                    "Remove configuration",
                    &format!("Remove “{name}”? Its settings are deleted."),
                    "Remove",
                    true,
                    Box::new(move || {
                        confirmed.delete_profile(path, "remove the configuration");
                    }),
                );
            }
            _ => {}
        })
    };
    ItemControl::list(page, RowList::build(&Kit::new(page), rows, act))
}

/// The Mobile Network page (docs/SETTINGS.md section 5.9).
pub fn page() -> PageSpec {
    PageSpec::new("network/mobile", "network", "Mobile", "signal_cellular_alt")
        .hint("Mobile data, SIM card, network")
        .keywords(&[
            "mobile network",
            "mobile broadband",
            "cellular",
            "modem",
            "sim",
            "pin",
            "puk",
            "apn",
            "access point name",
            "lte",
            "5g",
            "4g",
            "3g",
            "2g",
            "roaming",
            "mobile data",
            "imei",
            "operator",
            "carrier",
            "network mode",
            "wwan",
        ])
        .available(availability)
        .section(SectionSpec::untitled(vec![RowSpec::custom(
            "network/mobile/modems",
            "",
            &[],
            build_modems,
        )]))
        .section(SectionSpec::new(
            "Saved configurations",
            vec![RowSpec::custom(
                "network/mobile/profiles",
                "",
                &[],
                build_profiles,
            )],
        ))
}

#[cfg(test)]
mod tests;
