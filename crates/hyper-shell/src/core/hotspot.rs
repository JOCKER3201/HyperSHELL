// Ported from hyper-shell (Apache-2.0):
//   Core/Hotspot.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: native: the access point capable Wi-Fi device (`NetworkDevice::ap_capable`), the access point profile
// (hypertk-svc-network's `HotspotState::profile`, `802-11-wireless.mode ap`), `up`/`down` (`set_hotspot_enabled`), adding
// and renaming the profile with its passphrase (`configure_hotspot`, which also brings an active hotspot up again with
// them) through NetworkManager's D-Bus API: the passphrase goes to NetworkManager in the settings call, never on a
// command line, as the QML gave it to nmcli's editor on its standard input. NetworkManager's changes re-read the
// profile at once (a renamed SSID included). Fallback (docs/SHELL.md, "Native replacements"): with `HYPER_SHELL_NMCLI`
// set, or without NetworkManager on the bus, the QML's nmcli commands. Callbacks are boxed closures; `loadSecrets`
// gives the passphrase as a `Secret`. `watched` and `activating` reach NmConnections through `set_watched` and
// `set_hurried`.
//
// Owner: p2-core.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use hyper_shell_logic::core::nmcli_output::{self, ApProfile, Connection};
use hypertk::{Memo, Prop, Subscription};
use hypertk_svc_network::NetworkManager;

use crate::context::Shell;
use crate::core::nm_connections::commands::{self, Command, Finished};
use crate::core::nm_connections::{NmBackend, NmConnections};
use crate::services::agents::Secret;
use crate::services::network::{DeviceType, Network};

/// The hotspot's name and passphrase, as `loadSecrets` gives them.
#[derive(Debug, Default)]
pub struct HotspotSecrets {
    pub ssid: String,
    pub password: Secret,
}

/// What an action does when it ends: `done(ok, stdout)`.
type ActionDone = Box<dyn FnOnce(bool, String)>;

/// The Wi-Fi hotspot, for the Hotspot tile and its details: NetworkManager sharing the connection through an access
/// point profile (the QML file's header has the details).
pub struct Hotspot {
    /// `program`: `HYPER_SHELL_NMCLI`, else `nmcli` (the fallback's program).
    #[allow(
        dead_code,
        reason = "Hotspot.qml's member: no tile reads it (they read `NmConnections`' program)"
    )]
    pub program: String,
    /// `wifiOn`: `Networking.wifiEnabled`.
    pub wifi_on: Memo<bool>,
    /// `apDevice`: the access point capable device's interface, "" for none.
    pub ap_device: Prop<String>,
    /// `profile`: the first access point profile, `None` for none.
    pub profile: Prop<Option<ApProfile>>,
    /// `supported`: a Wi-Fi device that can share (HotspotTile.isAvailable).
    pub supported: Memo<bool>,
    /// `enabled`: the profile is active and activated.
    pub enabled: Memo<bool>,
    /// `activating`.
    pub activating: Memo<bool>,
    /// `configured`: a profile exists.
    pub configured: Memo<bool>,
    /// `ssid`.
    pub ssid: Memo<String>,
    /// `device`.
    #[allow(
        dead_code,
        reason = "Hotspot.qml's member: the tile and details read `ap_device` itself"
    )]
    pub device: Memo<String>,
    /// `lastError`.
    pub last_error: Prop<String>,
    /// `busy`: an action is under way.
    pub busy: Prop<bool>,
    /// `startWhenConfigured`.
    pub start_when_configured: Prop<bool>,
    /// `watched`: set by the tile while a shade shows it.
    pub watched: Prop<bool>,
    nm: Rc<NmConnections>,
    network: Rc<Network>,
    /// `wifiSignature`.
    wifi_signature: Memo<String>,
    /// `modesReadFor`.
    modes_read_for: RefCell<String>,
    /// The mode reader runs; `again`: read once more after it.
    mode_reading: Cell<bool>,
    mode_again: Cell<bool>,
    /// The device reader runs.
    device_reading: Cell<bool>,
    /// `wifiDevice` (its id), kept: its change is `onWifiDeviceChanged`.
    wifi_device: Memo<Option<String>>,
    subscriptions: RefCell<Vec<Subscription>>,
    this: Weak<Hotspot>,
}

impl Hotspot {
    /// The singleton (`ShellContext::hotspot`).
    pub fn new(shell: &Shell) -> Rc<Hotspot> {
        Hotspot::with(shell.nm_connections())
    }

    /// The singleton on a `NmConnections` (tests).
    pub(crate) fn with(nm: Rc<NmConnections>) -> Rc<Hotspot> {
        let network = nm.network().clone();
        let wifi_on = network.wifi_enabled.read_only();
        let ap_device = Prop::new(String::new());
        let profile: Prop<Option<ApProfile>> = Prop::new(None);
        // `profileConnection`: the listing's Wi-Fi connection of the profile.
        let profile_connection: Memo<Option<Connection>> = {
            let (list, profile) = (nm.list.clone(), profile.clone());
            Memo::new(move || {
                let uuid =
                    profile.with(|profile| profile.as_ref().map(|profile| profile.uuid.clone()))?;
                list.with(|list| {
                    nmcli_output::wifi_connections(list)
                        .into_iter()
                        .find(|connection| connection.uuid == uuid)
                        .cloned()
                })
            })
        };
        let supported = {
            let (network, ap_device) = (network.clone(), ap_device.clone());
            Memo::new(move || {
                network.wifi_device().is_some() && ap_device.with(|device| !device.is_empty())
            })
        };
        let enabled = {
            let connection = profile_connection.clone();
            Memo::new(move || {
                connection.with(|connection| {
                    connection.as_ref().is_some_and(|connection| {
                        connection.active && connection.state == "activated"
                    })
                })
            })
        };
        let activating = {
            let connection = profile_connection.clone();
            Memo::new(move || {
                connection.with(|connection| {
                    connection
                        .as_ref()
                        .is_some_and(|connection| connection.state == "activating")
                })
            })
        };
        let configured = {
            let profile = profile.clone();
            Memo::new(move || profile.with(Option::is_some))
        };
        let ssid = {
            let profile = profile.clone();
            Memo::new(move || {
                profile.with(|profile| {
                    profile
                        .as_ref()
                        .map(|profile| profile.ssid.clone())
                        .unwrap_or_default()
                })
            })
        };
        let device = ap_device.read_only();
        let wifi_device = {
            let network = network.clone();
            Memo::new(move || network.wifi_device().map(|device| device.id))
        };
        let wifi_signature = {
            let list = nm.list.clone();
            Memo::new(move || list.with(|list| nmcli_output::wifi_signature(list)))
        };
        let this = Rc::new_cyclic(|this: &Weak<Hotspot>| Hotspot {
            program: nm.program.clone(),
            wifi_on,
            ap_device,
            profile,
            supported,
            enabled,
            activating,
            configured,
            ssid,
            device,
            last_error: Prop::new(String::new()),
            busy: Prop::new(false),
            start_when_configured: Prop::new(false),
            watched: Prop::new(false),
            nm,
            network,
            wifi_signature,
            modes_read_for: RefCell::new(String::new()),
            mode_reading: Cell::new(false),
            mode_again: Cell::new(false),
            device_reading: Cell::new(false),
            wifi_device,
            subscriptions: RefCell::new(Vec::new()),
            this: this.clone(),
        });
        this.wire();
        // `Component.onCompleted: if (wifiDevice !== null) deviceReader.running = true`.
        if this.network.wifi_device().is_some() {
            this.read_device();
        }
        this
    }

    /// The QML's change handlers.
    fn wire(self: &Rc<Self>) {
        let mut subscriptions = Vec::new();
        let weak = Rc::downgrade(self);
        let with = move |f: fn(&Hotspot)| {
            let weak = weak.clone();
            move || {
                if let Some(this) = weak.upgrade() {
                    f(&this);
                }
            }
        };
        {
            let run = with(|this| {
                if this.configured.get_untracked() && this.start_when_configured.get_untracked() {
                    this.set_enabled(true);
                }
            });
            subscriptions.push(self.configured.on_change(move |_| run()));
        }
        {
            // `onWifiDeviceChanged`: the device is read again.
            let run = with(|this| {
                this.ap_device.set(String::new());
                if this.network.wifi_device().is_some() {
                    this.read_device();
                }
            });
            subscriptions.push(self.wifi_device.on_change(move |_| run()));
        }
        {
            // `Component.onCompleted`'s read, once it is known whether NetworkManager is there (nothing is read
            // before).
            let run = with(|this| {
                if this.network.settled.get_untracked() && this.network.wifi_device().is_some() {
                    this.read_device();
                }
            });
            subscriptions.push(self.network.settled.on_change(move |_| run()));
        }
        {
            // The native device answers at once: its capability follows the devices.
            let run = with(|this| {
                if matches!(this.nm.backend(), NmBackend::Native(_))
                    && this.network.wifi_device().is_some()
                {
                    this.read_device();
                }
            });
            subscriptions.push(self.network.devices.on_change(move |_| run()));
        }
        {
            let run = with(|this| this.read_modes(false));
            subscriptions.push(self.wifi_signature.on_change(move |_| run()));
        }
        {
            let run = with(|this| this.read_modes(true));
            subscriptions.push(self.ap_device.on_change(move |_| run()));
        }
        {
            let run = with(|this| this.read_modes(true));
            subscriptions.push(self.nm.known.on_change(move |_| run()));
        }
        {
            // NetworkManager's changes: the profile read again at once (a renamed SSID does not change the listing).
            let run = with(|this| {
                if matches!(this.nm.backend(), NmBackend::Native(_)) {
                    this.read_modes(true);
                }
            });
            subscriptions.push(self.network.revision.on_change(move |_| run()));
        }
        {
            let weak = Rc::downgrade(self);
            subscriptions.push(self.watched.on_change(move |&watched| {
                if let Some(this) = weak.upgrade() {
                    this.nm.set_watched("hotspot", watched);
                    if watched {
                        this.refresh();
                    }
                }
            }));
        }
        {
            let weak = Rc::downgrade(self);
            subscriptions.push(self.activating.on_change(move |&activating| {
                if let Some(this) = weak.upgrade() {
                    this.nm.set_hurried("hotspot", activating);
                }
            }));
        }
        *self.subscriptions.borrow_mut() = subscriptions;
    }

    /// `refresh()`: `NmConnections.refresh()`.
    pub fn refresh(&self) {
        self.nm.refresh();
    }

    /// `fail(what, error)`.
    fn fail(&self, what: &str, error: &str) {
        self.last_error.set(error.to_owned());
        log::warn!("quick settings: the hotspot could not {what}: {error}");
    }

    /// `deviceReader`: the access point capable device.
    fn read_device(&self) {
        match self.nm.backend() {
            NmBackend::Unsettled => {}
            NmBackend::Native(_) => {
                let device = self.network.devices.with(|devices| {
                    devices
                        .iter()
                        .find(|device| device.kind == DeviceType::Wifi && device.ap_capable)
                        .map(|device| device.interface.clone())
                        .unwrap_or_default()
                });
                self.ap_device.set(device);
            }
            NmBackend::Nmcli(program) => {
                if self.device_reading.replace(true) {
                    return;
                }
                let weak = self.this.clone();
                let started = commands::run(
                    Command::new(commands::guarded(nmcli_output::device_command(&program))),
                    move |finished| {
                        if let Some(this) = weak.upgrade() {
                            this.device_reading.set(false);
                            this.ap_device
                                .set(nmcli_output::ap_capable(&finished.stdout_text()));
                        }
                    },
                );
                if let Err(error) = started {
                    log::debug!("quick settings: nmcli: {error}");
                    self.device_reading.set(false);
                }
            }
        }
    }

    /// `readModes(force)`: the access point profile among the Wi-Fi profiles.
    fn read_modes(&self, force: bool) {
        let signature = self.wifi_signature.get_untracked();
        if self.ap_device.with(String::is_empty)
            || !self.nm.known.get_untracked()
            || (!force && *self.modes_read_for.borrow() == signature)
        {
            return;
        }
        if self.mode_reading.get() {
            self.mode_again.set(true);
            return;
        }
        *self.modes_read_for.borrow_mut() = signature;
        let uuids: Vec<String> = self.nm.list.with(|list| {
            nmcli_output::wifi_connections(list)
                .into_iter()
                .map(|connection| connection.uuid.clone())
                .collect()
        });
        if uuids.is_empty() {
            self.profile.set(None);
            return;
        }
        match self.nm.backend() {
            NmBackend::Unsettled => {}
            NmBackend::Native(service) => self.profile.set(native_profile(&service)),
            NmBackend::Nmcli(program) => {
                self.mode_reading.set(true);
                let uuids: Vec<&str> = uuids.iter().map(String::as_str).collect();
                let weak = self.this.clone();
                let started = commands::run(
                    Command::new(commands::guarded(nmcli_output::mode_command(
                        &program, &uuids,
                    ))),
                    move |finished| {
                        let Some(this) = weak.upgrade() else {
                            return;
                        };
                        this.profile
                            .set(nmcli_output::ap_profile(&finished.stdout_text()));
                        this.mode_reading.set(false);
                        if this.mode_again.replace(false) {
                            this.read_modes(true);
                        }
                    },
                );
                if let Err(error) = started {
                    log::debug!("quick settings: nmcli: {error}");
                    self.mode_reading.set(false);
                }
            }
        }
    }

    /// `setEnabled(on)`: on (made first with `nmcliOutput.defaultHotspot()` when there is none) or off. Called from the
    /// tile's `run()`.
    pub fn set_enabled(&self, on: bool) {
        hypertk::batch(|| {
            self.last_error.set(String::new());
            self.start_when_configured.set(false);
        });
        if on && !self.configured.get_untracked() {
            if self.busy.get_untracked() {
                return;
            }
            let config = nmcli_output::default_hotspot(None);
            let weak = self.this.clone();
            self.configure(
                &config.ssid,
                Secret::new(config.password),
                Some(Box::new(move |ok| {
                    let Some(this) = weak.upgrade() else {
                        return;
                    };
                    if !ok {
                        return;
                    }
                    if this.configured.get_untracked() {
                        this.set_enabled(true);
                    } else {
                        this.start_when_configured.set(true);
                    }
                })),
            );
            return;
        }
        let Some(profile) = self.profile.get_untracked() else {
            return;
        };
        let what = if on { "start" } else { "stop" };
        match self.nm.backend() {
            NmBackend::Unsettled => {}
            NmBackend::Native(service) => self.run_native(what, None, async move {
                service
                    .set_hotspot_enabled(on)
                    .await
                    .map(|()| String::new())
            }),
            NmBackend::Nmcli(program) => {
                let command = if on {
                    nmcli_output::up_command(&program, &profile.uuid)
                } else {
                    nmcli_output::down_command(&program, &profile.uuid)
                };
                self.run_action(command, what, None, None);
            }
        }
    }

    /// `configure(ssid, password, done)`: rename (or make), then the passphrase, then while on a restart; `done(ok)`
    /// follows. Called from the details' `run()`. Invalid values: `lastError` "invalid name or passphrase",
    /// `done(false)`.
    pub fn configure(&self, ssid: &str, password: Secret, done: Option<Box<dyn FnOnce(bool)>>) {
        self.last_error.set(String::new());
        if !nmcli_output::valid_ssid(ssid) || !nmcli_output::valid_password(password.expose()) {
            self.fail("be set up", "invalid name or passphrase");
            if let Some(done) = done {
                done(false);
            }
            return;
        }
        let restart = self.enabled.get_untracked() || self.activating.get_untracked();
        let weak = self.this.clone();
        let finish = Rc::new(RefCell::new(Some(move |ok: bool| {
            if let Some(this) = weak.upgrade() {
                this.read_modes(true);
            }
            if let Some(done) = done {
                done(ok);
            }
        })));
        let finish_with = {
            let finish = finish.clone();
            move |ok: bool| {
                if let Some(finish) = finish.borrow_mut().take() {
                    finish(ok);
                }
            }
        };
        let profile = self.profile.get_untracked();
        match self.nm.backend() {
            NmBackend::Unsettled => finish_with(false),
            NmBackend::Native(service) => {
                let what = if profile.is_some() {
                    "be renamed"
                } else {
                    "be set up"
                };
                let new_ssid = ssid.to_owned();
                let wanted = ssid.to_owned();
                let weak = self.this.clone();
                self.run_native(
                    what,
                    Some(Box::new(move |ok, uuid| {
                        if ok
                            && let Some(this) = weak.upgrade()
                            && this.profile.with(Option::is_none)
                        {
                            this.profile.set(Some(ApProfile {
                                name: nmcli_output::HOTSPOT_CONNECTION.to_owned(),
                                uuid,
                                ssid: new_ssid,
                            }));
                        }
                        finish_with(ok);
                    })),
                    async move {
                        let result = service.configure_hotspot(&wanted, &password).await;
                        drop(password);
                        result
                    },
                );
            }
            NmBackend::Nmcli(program) => {
                let password = Rc::new(RefCell::new(Some(password)));
                let weak = self.this.clone();
                let program_for_secure = program.clone();
                let finish_secure = finish_with.clone();
                // `secure(uuid)`: the passphrase through the editor's standard input, then a restart while it is on.
                let secure = Rc::new(move |uuid: String| {
                    let Some(this) = weak.upgrade() else {
                        return;
                    };
                    let script = password.borrow_mut().take().map(|password| {
                        nmcli_output::hotspot_secret_script(password.expose()).into_bytes()
                    });
                    let (program, finish_with) =
                        (program_for_secure.clone(), finish_secure.clone());
                    let weak = this.this.clone();
                    this.run_action(
                        nmcli_output::edit_command(&program, &uuid),
                        "be given its password",
                        Some(Box::new(move |ok, _output| {
                            if !ok || !restart {
                                finish_with(ok);
                                return;
                            }
                            if let Some(this) = weak.upgrade() {
                                let finish_with = finish_with.clone();
                                this.run_action(
                                    nmcli_output::up_command(&program, &uuid),
                                    "restart",
                                    Some(Box::new(move |up, _| finish_with(up))),
                                    None,
                                );
                            }
                        })),
                        script,
                    );
                });
                match profile {
                    Some(profile) => {
                        let uuid = profile.uuid.clone();
                        let (secure, finish_with) = (secure.clone(), finish_with.clone());
                        self.run_action(
                            nmcli_output::hotspot_modify_command(&program, &uuid, ssid),
                            "be renamed",
                            Some(Box::new(move |ok, _| {
                                if ok {
                                    secure(uuid);
                                } else {
                                    finish_with(false);
                                }
                            })),
                            None,
                        );
                    }
                    None => {
                        let new_ssid = ssid.to_owned();
                        let weak = self.this.clone();
                        let device = self.ap_device.get_untracked();
                        self.run_action(
                            nmcli_output::hotspot_add_command(&program, &device, ssid),
                            "be set up",
                            Some(Box::new(move |ok, output| {
                                let uuid = if ok {
                                    nmcli_output::added_uuid(&output)
                                } else {
                                    String::new()
                                };
                                let Some(this) = weak.upgrade() else {
                                    return;
                                };
                                if uuid.is_empty() {
                                    if ok {
                                        this.fail(
                                            "be set up",
                                            "nmcli did not name the new profile",
                                        );
                                    }
                                    finish_with(false);
                                    return;
                                }
                                this.profile.set(Some(ApProfile {
                                    name: nmcli_output::HOTSPOT_CONNECTION.to_owned(),
                                    uuid: uuid.clone(),
                                    ssid: new_ssid,
                                }));
                                secure(uuid);
                            })),
                            None,
                        );
                    }
                }
            }
        }
    }

    /// `loadSecrets(callback)`: the profile's SSID and passphrase (empty without a profile). Reading only.
    pub fn load_secrets(&self, callback: Box<dyn FnOnce(HotspotSecrets)>) {
        let Some(profile) = self.profile.get_untracked() else {
            callback(HotspotSecrets::default());
            return;
        };
        match self.nm.backend() {
            NmBackend::Unsettled => callback(HotspotSecrets::default()),
            NmBackend::Native(service) => {
                let Some(event_loop) = hypertk::core::EventLoop::current() else {
                    callback(HotspotSecrets::default());
                    return;
                };
                event_loop
                    .spawn_local(async move {
                        match service.hotspot_secrets().await {
                            Ok(Some((ssid, password))) => {
                                callback(HotspotSecrets { ssid, password })
                            }
                            Ok(None) => callback(HotspotSecrets::default()),
                            Err(error) => {
                                log::debug!("quick settings: the hotspot's secrets: {error}");
                                callback(HotspotSecrets::default());
                            }
                        }
                    })
                    .detach();
            }
            NmBackend::Nmcli(program) => {
                let callback = Rc::new(RefCell::new(Some(callback)));
                let on_exit = callback.clone();
                let mut command =
                    Command::new(nmcli_output::secrets_command(&program, &profile.uuid));
                command.env = vec![("LC_ALL".to_owned(), "C".to_owned())];
                let started = commands::run(command, move |mut finished: Finished| {
                    // The text holds the passphrase: a `Secret`, zeroed when dropped, as what was collected is.
                    let text = Secret::new(finished.stdout_text());
                    let secrets = nmcli_output::hotspot_secrets(text.expose());
                    drop(text);
                    finished.clear();
                    if let Some(callback) = on_exit.borrow_mut().take() {
                        callback(HotspotSecrets {
                            ssid: secrets.ssid,
                            password: Secret::new(secrets.password),
                        });
                    }
                });
                if let Err(error) = started {
                    log::debug!("quick settings: nmcli: {error}");
                    if let Some(callback) = callback.borrow_mut().take() {
                        callback(HotspotSecrets::default());
                    }
                }
            }
        }
    }

    /// `runAction(command, what, done, input)`: an nmcli action; `input` is written to its standard input.
    fn run_action(
        &self,
        argv: Vec<String>,
        what: &str,
        done: Option<ActionDone>,
        input: Option<Vec<u8>>,
    ) {
        self.busy.set(true);
        let weak = self.this.clone();
        let what_owned = what.to_owned();
        let done = Rc::new(RefCell::new(done));
        let on_exit = done.clone();
        let mut command = Command::new(argv);
        command.stdin = input.filter(|input| !input.is_empty());
        let started = commands::run(command, move |finished| {
            let Some(this) = weak.upgrade() else {
                return;
            };
            this.busy.set(false);
            if finished.code != 0 {
                let said = finished.stderr_text().trim().to_owned();
                let error = if said.is_empty() {
                    format!("exit status {}", finished.code)
                } else {
                    said
                };
                this.fail(&what_owned, &error);
            }
            if let Some(done) = on_exit.borrow_mut().take() {
                done(finished.code == 0, finished.stdout_text());
            }
            this.refresh();
        });
        if let Err(error) = started {
            self.busy.set(false);
            self.fail(what, &error.to_string());
            if let Some(done) = done.borrow_mut().take() {
                done(false, String::new());
            }
            self.refresh();
        }
    }

    /// An action through NetworkManager's D-Bus API: `busy` while it runs, its failure logged as the nmcli action's,
    /// `done(ok, result)` after, then the listing read again.
    fn run_native(
        &self,
        what: &'static str,
        done: Option<ActionDone>,
        action: impl std::future::Future<Output = Result<String, hypertk_svc_network::Error>> + 'static,
    ) {
        let Some(event_loop) = hypertk::core::EventLoop::current() else {
            self.fail(what, "no event loop");
            if let Some(done) = done {
                done(false, String::new());
            }
            return;
        };
        self.busy.set(true);
        let weak = self.this.clone();
        event_loop
            .spawn_local(async move {
                let result = action.await;
                let Some(this) = weak.upgrade() else {
                    return;
                };
                this.busy.set(false);
                let (ok, value) = match result {
                    Ok(value) => (true, value),
                    Err(error) => {
                        this.fail(what, &error.to_string());
                        (false, String::new())
                    }
                };
                if let Some(done) = done {
                    done(ok, value);
                }
                this.refresh();
            })
            .detach();
    }
}

/// The access point profile NetworkManager has (`None` for none).
fn native_profile(service: &NetworkManager) -> Option<ApProfile> {
    let state = service.hotspot();
    let uuid = state.profile?;
    let name = service.connection_by_uuid(&uuid).map_or_else(
        || nmcli_output::HOTSPOT_CONNECTION.to_owned(),
        |connection| connection.id(),
    );
    Some(ApProfile {
        name,
        uuid,
        ssid: state.ssid,
    })
}

#[cfg(test)]
mod tests;
