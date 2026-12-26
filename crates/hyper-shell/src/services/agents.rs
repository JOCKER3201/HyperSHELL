// hyper-shell, no QML counterpart: the shell's three agents (phase P2): polkit's authentication agent
// (hypertk-svc-polkit), NetworkManager's secret agent (hypertk-svc-network) and BlueZ's pairing agent
// (hypertk-svc-bluetooth), registered when the shell starts; their questions reach the shell's dialogs (src/dialogs/)
// as requests, which the dialogs answer (docs/SHELL.md, "Agents and dialogs"). The QML shell has none of them (its
// VpnConnections.qml says so); the interface facts are polkit's org.freedesktop.PolicyKit1.AuthenticationAgent,
// NetworkManager's org.freedesktop.NetworkManager.SecretAgent and BlueZ's org.bluez.Agent1 descriptions, as the HyperTK
// services implement them.
//
// Secrets (passwords, PINs, keys) are `Secret`s (hypertk-dbus'): cleared from memory when dropped, never in logs, IPC
// answers, debug text or panic messages.
//
// The services register "now when the daemon is on the bus, else when it appears"; a daemon that is not on the bus at
// all is not a failure to them. The shell asks the bus first (`NameHasOwner`) and logs such a daemon with the same
// line as a failed registration (docs/SHELL.md section 30: the rig, without the three daemons, logs the three lines),
// and keeps the agent waiting for it. The full name of a polkit identity (the passwd entry's GECOS field) is read from
// /etc/passwd (local users; another user database gives the user name).
//
// Owner: p2-core (the dialogs are p2-osd-power-tray-dialogs').

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use hypertk::{App, Prop, Signal};
use hypertk_dbus::Bus;
use hypertk_svc_polkit::{AuthEvent, AuthRequest, Identity, PolkitAgent, PolkitAgentOptions};

use crate::context::DevHooks;

/// A password, PIN, passphrase or VPN secret: HyperTK's (`hypertk_dbus::Secret`, zeroed when dropped, printed as
/// `Secret(..)`, neither `Clone` nor comparable), the type the HyperTK agents take and give.
pub use hypertk_dbus::Secret;

/// The identifier of the NetworkManager secret agent.
pub const SECRET_AGENT_IDENTIFIER: &str = "org.hyperde.shell";

/// The text of a wrong answer when PAM gave none.
const AUTHENTICATION_FAILED: &str = "Authentication failed";

// ---------------------------------------------------------------------------------------------------------------------
// polkit

/// Whom polkit offers to authenticate as (`BeginAuthentication`'s identities).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IdentityKind {
    /// `unix-user` with its uid.
    UnixUser(u32),
    /// `unix-group` with its gid.
    UnixGroup(u32),
    /// Another kind, as polkit names it.
    Other(String),
}

/// An identity as the dialog shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PolkitIdentity {
    pub kind: IdentityKind,
    /// The user's or group's name (the passwd or group entry), else the number as text.
    pub name: String,
    /// The user's full name (the passwd entry's GECOS field up to its first comma) when it has one, else `name`.
    pub display_name: String,
}

/// The helper's question (a PAM prompt).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PolkitPrompt {
    /// The text PAM gives ("Password: "), as given.
    pub text: String,
    /// The answer may be shown while typed (PAM_PROMPT_ECHO_ON); else it is hidden (PAM_PROMPT_ECHO_OFF).
    pub echo: bool,
}

/// How an authentication ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolkitOutcome {
    /// The helper reported success; polkit has the answer.
    Authenticated,
    /// The user cancelled, or the authority cancelled (`CancelAuthentication`).
    Cancelled,
    /// The conversation could not go on (the helper could not be run: hypertk-svc-polkit's `AuthEvent::HelperError`);
    /// the error text says why. A helper that dies or fails counts an attempt and is started again (`error` says so):
    /// that does not end the request.
    Failed,
}

/// The service's request behind a `PolkitRequest`.
struct PolkitBackend {
    request: AuthRequest,
    /// The service's identities in the order of `PolkitRequest::identities`.
    identities: Vec<Identity>,
    _subscription: hypertk_svc_polkit::Subscription,
}

/// One `BeginAuthentication`, from the call until it ends. Wrong answers do not end it: the error text says so and
/// the helper asks again (a new conversation for the same identity), as polkit's agents retry.
pub struct PolkitRequest {
    /// The action's id (`org.freedesktop.policykit.exec`, ...).
    #[allow(
        dead_code,
        reason = "the request's description; the polkit dialog shows the message only (docs/SHELL.md section 30)"
    )]
    pub action_id: String,
    /// The action's message, translated by polkit for the session's locale ("Authentication is needed to ...").
    pub message: String,
    /// The action's icon name ("" for none).
    #[allow(
        dead_code,
        reason = "the polkit dialog's icon is `lock` (docs/SHELL.md section 30)"
    )]
    pub icon_name: String,
    /// `details`, in polkit's order.
    #[allow(
        dead_code,
        reason = "the request's description; the polkit dialog shows the message only"
    )]
    pub details: Vec<(String, String)>,
    /// The identities offered, in polkit's order (the session's user first when it is among them): the request's
    /// `unix-user` identities with a name (hypertk-svc-polkit's `AuthRequest::start` refuses others:
    /// `UnsupportedIdentity`), so every row of the dialog can be selected.
    pub identities: Vec<PolkitIdentity>,
    /// The identity being authenticated (an index into `identities`).
    pub identity: Prop<usize>,
    /// The helper's current question; `None` while it asks none (starting, checking an answer).
    pub prompt: Prop<Option<PolkitPrompt>>,
    /// The last informational text PAM sent (PAM_TEXT_INFO), "" for none.
    pub info: Prop<String>,
    /// The last error: PAM's (PAM_ERROR_MSG), or the agent's after a wrong answer ("Authentication failed"); "" for none.
    pub error: Prop<String>,
    /// An answer is being checked.
    pub busy: Prop<bool>,
    /// The request ended (emitted once; the dialog closes).
    pub finished: Signal<PolkitOutcome>,
    backend: RefCell<Option<PolkitBackend>>,
    recorded: RefCell<Vec<String>>,
    ended: Cell<bool>,
}

impl PolkitRequest {
    /// A request without backend (tests): its answers are recorded (`recorded`), the test drives the props and
    /// `finish`.
    #[allow(
        dead_code,
        reason = "the headless adapters and requests serve the unit tests (docs/SHELL.md section 22)"
    )]
    pub fn headless(
        action_id: &str,
        message: &str,
        icon_name: &str,
        identities: Vec<PolkitIdentity>,
    ) -> Rc<PolkitRequest> {
        PolkitRequest::new(
            action_id.to_owned(),
            message.to_owned(),
            icon_name.to_owned(),
            Vec::new(),
            identities,
        )
    }

    fn new(
        action_id: String,
        message: String,
        icon_name: String,
        details: Vec<(String, String)>,
        identities: Vec<PolkitIdentity>,
    ) -> Rc<PolkitRequest> {
        Rc::new(PolkitRequest {
            action_id,
            message,
            icon_name,
            details,
            identities,
            identity: Prop::new(0),
            prompt: Prop::new(None),
            info: Prop::new(String::new()),
            error: Prop::new(String::new()),
            busy: Prop::new(false),
            finished: Signal::new(),
            backend: RefCell::new(None),
            recorded: RefCell::new(Vec::new()),
            ended: Cell::new(false),
        })
    }

    /// The request of a service's `AuthRequest`, following its events.
    fn from_service(request: AuthRequest) -> Rc<PolkitRequest> {
        let own_uid = rustix::process::getuid().as_raw();
        let mut offered: Vec<Identity> = request
            .identities()
            .into_iter()
            .filter(|identity| identity.user_name().is_some())
            .collect();
        // The session's user first when it is among them.
        if let Some(at) = offered.iter().position(
            |identity| matches!(identity, Identity::UnixUser { uid, .. } if *uid == own_uid),
        ) {
            let own = offered.remove(at);
            offered.insert(0, own);
        }
        let identities = offered.iter().map(polkit_identity).collect();
        let this = PolkitRequest::new(
            request.action_id(),
            request.message(),
            request.icon_name(),
            request.details().into_iter().collect(),
            identities,
        );
        let current = request.identity().or_else(|| request.default_identity());
        if let Some(index) =
            current.and_then(|current| offered.iter().position(|identity| *identity == current))
        {
            this.identity.set(index);
        }
        let weak: Weak<PolkitRequest> = Rc::downgrade(&this);
        let subscription = request.subscribe(move |event| {
            if let Some(this) = weak.upgrade() {
                this.handle(event);
            }
        });
        *this.backend.borrow_mut() = Some(PolkitBackend {
            request,
            identities: offered,
            _subscription: subscription,
        });
        this
    }

    /// One event of the conversation.
    fn handle(&self, event: &AuthEvent) {
        match event {
            AuthEvent::Started(identity) => {
                let index = self.backend.borrow().as_ref().and_then(|backend| {
                    backend
                        .identities
                        .iter()
                        .position(|known| known == identity)
                });
                hypertk::batch(|| {
                    if let Some(index) = index {
                        self.identity.set(index);
                    }
                    self.prompt.set(None);
                });
            }
            AuthEvent::Prompt { text, echo } => hypertk::batch(|| {
                self.busy.set(false);
                self.prompt.set(Some(PolkitPrompt {
                    text: text.clone(),
                    echo: *echo,
                }));
            }),
            AuthEvent::Error(text) => self.error.set(text.clone()),
            AuthEvent::Info(text) => self.info.set(text.clone()),
            AuthEvent::Failed { .. } => hypertk::batch(|| {
                if self.error.get_untracked().is_empty() {
                    self.error.set(AUTHENTICATION_FAILED.to_owned());
                }
                self.busy.set(false);
                self.prompt.set(None);
            }),
            AuthEvent::Succeeded => self.finish(PolkitOutcome::Authenticated),
            AuthEvent::Canceled { .. } => self.finish(PolkitOutcome::Cancelled),
            AuthEvent::HelperError(text) => {
                self.error.set(text.clone());
                self.finish(PolkitOutcome::Failed);
            }
        }
    }

    /// Answers the current prompt (the password). Ignored while no prompt is shown.
    pub fn respond(&self, answer: Secret) {
        if self.prompt.get_untracked().is_none() {
            return;
        }
        let request = self
            .backend
            .borrow()
            .as_ref()
            .map(|backend| backend.request.clone());
        hypertk::batch(|| {
            self.error.set(String::new());
            self.prompt.set(None);
            self.busy.set(true);
        });
        match request {
            Some(request) => {
                if let Err(error) = request.respond(answer) {
                    log::warn!("agents: polkit: {error}");
                    self.busy.set(false);
                }
            }
            None => {
                drop(answer);
                self.recorded.borrow_mut().push("respond".to_owned());
            }
        }
    }

    /// Authenticates as another of `identities` (a new conversation).
    pub fn select_identity(&self, index: usize) {
        if index >= self.identities.len() {
            return;
        }
        let selected = self.backend.borrow().as_ref().map(|backend| {
            (
                backend.request.clone(),
                backend.identities.get(index).cloned(),
            )
        });
        match selected {
            Some((request, Some(identity))) => {
                hypertk::batch(|| {
                    self.identity.set(index);
                    self.error.set(String::new());
                    self.info.set(String::new());
                    self.prompt.set(None);
                });
                if let Err(error) = request.start(&identity) {
                    log::warn!("agents: polkit: {error}");
                }
            }
            Some((_, None)) => {}
            None => {
                self.identity.set(index);
                self.recorded.borrow_mut().push(format!("select {index}"));
            }
        }
    }

    /// The user cancelled: the conversation ends, polkit gets `org.freedesktop.PolicyKit1.Error.Cancelled`.
    pub fn cancel(&self) {
        let request = self
            .backend
            .borrow()
            .as_ref()
            .map(|backend| backend.request.clone());
        match request {
            Some(request) => request.cancel(),
            None => self.recorded.borrow_mut().push("cancel".to_owned()),
        }
    }

    /// Ends the request (the backend's, and tests'): emits `finished` once.
    pub fn finish(&self, outcome: PolkitOutcome) {
        if self.ended.replace(true) {
            return;
        }
        hypertk::batch(|| {
            self.busy.set(false);
            self.prompt.set(None);
        });
        self.finished.emit(outcome);
    }

    /// Headless: what the dialog did, one line each: `respond`, `select <index>`, `cancel` (never the answer itself);
    /// taken.
    #[allow(
        dead_code,
        reason = "the headless adapters and requests serve the unit tests (docs/SHELL.md section 22)"
    )]
    pub fn recorded(&self) -> Vec<String> {
        std::mem::take(&mut *self.recorded.borrow_mut())
    }
}

/// The dialog's row of a service identity.
fn polkit_identity(identity: &Identity) -> PolkitIdentity {
    match identity {
        Identity::UnixUser { uid, name } => {
            let name = name.clone().unwrap_or_else(|| uid.to_string());
            let display_name = full_name(*uid).unwrap_or_else(|| name.clone());
            PolkitIdentity {
                kind: IdentityKind::UnixUser(*uid),
                name,
                display_name,
            }
        }
        Identity::UnixGroup { gid, name } => {
            let name = name.clone().unwrap_or_else(|| gid.to_string());
            PolkitIdentity {
                kind: IdentityKind::UnixGroup(*gid),
                display_name: name.clone(),
                name,
            }
        }
        Identity::UnixNetgroup { name } => PolkitIdentity {
            kind: IdentityKind::Other("unix-netgroup".to_owned()),
            name: name.clone(),
            display_name: name.clone(),
        },
        Identity::Other { kind } => PolkitIdentity {
            kind: IdentityKind::Other(kind.clone()),
            name: kind.clone(),
            display_name: kind.clone(),
        },
    }
}

/// The GECOS full name of a uid in /etc/passwd (up to its first comma), `None` when empty or not found.
fn full_name(uid: u32) -> Option<String> {
    let passwd = std::fs::read_to_string("/etc/passwd").ok()?;
    gecos_name(&passwd, uid)
}

/// The full name of `uid` in a passwd file's text (`name:password:uid:gid:gecos:home:shell`).
pub(crate) fn gecos_name(passwd: &str, uid: u32) -> Option<String> {
    passwd.lines().find_map(|line| {
        let fields: Vec<&str> = line.split(':').collect();
        if fields.len() < 5 || fields[2].parse::<u32>().ok()? != uid {
            return None;
        }
        let name = fields[4].split(',').next().unwrap_or("").trim();
        (!name.is_empty()).then(|| name.to_owned())
    })
}

// ---------------------------------------------------------------------------------------------------------------------
// NetworkManager secrets

/// What a connection asks secrets for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SecretsKind {
    /// `802-11-wireless-security` with WPA/WPA2/WPA3 personal: the `psk`.
    WifiPsk,
    /// `802-11-wireless-security` with WEP: `wep-key0`.
    WifiWep,
    /// `802-1x` (enterprise Wi-Fi or wired 802.1X): identity and password; also LEAP (hypertk-svc-network's
    /// `SecretKind::WifiLeap`: a user name and a password).
    Enterprise,
    /// A VPN plugin's secrets (`vpn.secrets`), with the plugin's service name and the texts of its `x-vpn-message:`
    /// hints (what the VPN server asks, e.g. for a one-time token; hypertk-svc-network's `SecretKind::Vpn::messages`),
    /// in the order NetworkManager gave them.
    Vpn {
        service: String,
        messages: Vec<String>,
    },
    /// WireGuard's or another setting's secrets, by setting name (hypertk-svc-network's `SecretKind::WireGuard` is
    /// `Other("wireguard")`).
    Other(String),
}

/// One field of the secrets dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecretField {
    /// The secret's key in its setting (`psk`, `password`, a VPN plugin's key).
    pub key: String,
    /// What the dialog calls it ("Password", "Identity", the plugin's hint).
    pub label: String,
    /// Hidden while typed (with a show button), as passwords are; `false` for an identity.
    pub secret: bool,
    /// What the field starts with (an identity NetworkManager has; never a stored secret).
    pub initial: String,
}

/// What the dialog calls a setting's key: the names nm-settings-dbus(5) documents, else the key itself in words.
pub fn secret_label(key: &str) -> String {
    match key {
        "psk" | "password" | "leap-password" => "Password".to_owned(),
        "identity" => "Identity".to_owned(),
        "leap-username" => "Username".to_owned(),
        "private-key" => "Private key".to_owned(),
        "private-key-password" => "Private key password".to_owned(),
        "pin" => "PIN".to_owned(),
        key if key.starts_with("wep-key") => "Key".to_owned(),
        key => {
            let words = key.replace(['-', '_'], " ");
            let mut chars = words.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect(),
                None => String::new(),
            }
        }
    }
}

/// One `GetSecrets` that needs the user, from the call until it is answered or cancelled.
pub struct SecretsRequest {
    /// The connection profile's name (`connection.id`).
    pub connection_name: String,
    /// The connection profile's uuid.
    #[allow(
        dead_code,
        reason = "the request's description; the secrets dialog shows the SSID or the name"
    )]
    pub connection_uuid: String,
    /// The network's SSID for Wi-Fi, "" otherwise.
    pub ssid: String,
    pub kind: SecretsKind,
    /// The fields to fill, in order.
    pub fields: Vec<SecretField>,
    /// NetworkManager asks again because the stored secret did not work (the `REQUEST_NEW` flag): the dialog says the
    /// password may be wrong.
    pub request_new: bool,
    /// NetworkManager withdrew the request (`CancelGetSecrets`): the dialog closes without answering.
    pub cancelled: Signal<()>,
    backend: RefCell<Option<hypertk_svc_network::SecretRequest>>,
    recorded: RefCell<Vec<String>>,
}

impl SecretsRequest {
    /// A request without backend (tests).
    #[allow(
        dead_code,
        reason = "the headless adapters and requests serve the unit tests (docs/SHELL.md section 22)"
    )]
    pub fn headless(
        connection_name: &str,
        ssid: &str,
        kind: SecretsKind,
        fields: Vec<SecretField>,
    ) -> Rc<SecretsRequest> {
        Rc::new(SecretsRequest {
            connection_name: connection_name.to_owned(),
            connection_uuid: String::new(),
            ssid: ssid.to_owned(),
            kind,
            fields,
            request_new: false,
            cancelled: Signal::new(),
            backend: RefCell::new(None),
            recorded: RefCell::new(Vec::new()),
        })
    }

    /// The request of a service's `SecretRequest`.
    fn from_service(request: hypertk_svc_network::SecretRequest) -> Rc<SecretsRequest> {
        use hypertk_svc_network::SecretKind as Service;
        let (kind, ssid) = match request.kind() {
            Service::WifiPsk { ssid } => (SecretsKind::WifiPsk, ssid.clone()),
            Service::WifiWep { ssid, .. } => (SecretsKind::WifiWep, ssid.clone()),
            Service::WifiLeap { ssid } => (SecretsKind::Enterprise, ssid.clone()),
            Service::Enterprise { ssid } => {
                (SecretsKind::Enterprise, ssid.clone().unwrap_or_default())
            }
            Service::Vpn {
                service_type,
                messages,
            } => (
                SecretsKind::Vpn {
                    service: service_type.clone(),
                    messages: messages.clone(),
                },
                String::new(),
            ),
            Service::WireGuard => (SecretsKind::Other("wireguard".to_owned()), String::new()),
        };
        let fields = request
            .fields()
            .iter()
            .map(|field| SecretField {
                key: field.key.clone(),
                label: secret_label(&field.key),
                secret: field.is_secret,
                initial: if field.is_secret {
                    String::new()
                } else {
                    field.value.clone().unwrap_or_default()
                },
            })
            .collect();
        let this = Rc::new(SecretsRequest {
            connection_name: request.connection_id(),
            connection_uuid: request.connection().uuid().unwrap_or_default(),
            ssid,
            kind,
            fields,
            request_new: request.is_retry(),
            cancelled: Signal::new(),
            backend: RefCell::new(None),
            recorded: RefCell::new(Vec::new()),
        });
        let weak = Rc::downgrade(&this);
        request.on_cancel(move || {
            if let Some(this) = weak.upgrade() {
                this.backend.borrow_mut().take();
                this.cancelled.emit(());
            }
        });
        *this.backend.borrow_mut() = Some(request);
        this
    }

    /// The user's values, by field key (every field, in `fields`' order).
    pub fn respond(&self, values: Vec<(String, Secret)>) {
        let request = self.backend.borrow_mut().take();
        match request {
            Some(request) => request.respond(values),
            None => {
                let keys: Vec<&str> = values.iter().map(|(key, _)| key.as_str()).collect();
                self.recorded
                    .borrow_mut()
                    .push(format!("respond {}", keys.join(" ")));
            }
        }
    }

    /// The user cancelled: NetworkManager gets `org.freedesktop.NetworkManager.SecretAgent.UserCanceled`.
    pub fn cancel(&self) {
        let request = self.backend.borrow_mut().take();
        match request {
            Some(request) => request.cancel(),
            None => self.recorded.borrow_mut().push("cancel".to_owned()),
        }
    }

    /// Headless: `respond <keys>` (the keys only), `cancel`; taken.
    #[allow(
        dead_code,
        reason = "the headless adapters and requests serve the unit tests (docs/SHELL.md section 22)"
    )]
    pub fn recorded(&self) -> Vec<String> {
        std::mem::take(&mut *self.recorded.borrow_mut())
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// BlueZ pairing

/// What BlueZ asks (`org.bluez.Agent1`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PairingKind {
    /// `RequestConfirmation`: the passkey both devices show; accept or reject.
    ConfirmPasskey(u32),
    /// `RequestPasskey`: a passkey (0 to 999999) the user types.
    RequestPasskey,
    /// `DisplayPasskey`: the passkey to type on the other device, and how many digits it has typed.
    DisplayPasskey { passkey: u32, entered: u16 },
    /// `RequestPinCode`: a PIN (1 to 16 characters) the user types.
    RequestPinCode,
    /// `DisplayPinCode`: the PIN to type on the other device.
    DisplayPinCode(String),
    /// `RequestAuthorization`: pairing without a code (just works); accept or reject.
    Authorize,
    /// `AuthorizeService`: a paired device wants a service (its UUID); accept or reject.
    AuthorizeService(String),
}

impl PairingKind {
    /// The kind of a service request.
    fn from_service(kind: &hypertk_svc_bluetooth::PairingKind) -> PairingKind {
        use hypertk_svc_bluetooth::PairingKind as Service;
        match kind {
            Service::RequestPinCode => PairingKind::RequestPinCode,
            Service::DisplayPinCode { pincode } => PairingKind::DisplayPinCode(pincode.clone()),
            Service::RequestPasskey => PairingKind::RequestPasskey,
            Service::DisplayPasskey { passkey, entered } => PairingKind::DisplayPasskey {
                passkey: *passkey,
                entered: *entered,
            },
            Service::RequestConfirmation { passkey } => PairingKind::ConfirmPasskey(*passkey),
            Service::RequestAuthorization => PairingKind::Authorize,
            Service::AuthorizeService { uuid } => PairingKind::AuthorizeService(uuid.clone()),
        }
    }

    /// A question that only shows a code (answered by BlueZ's agent at once).
    fn is_display(&self) -> bool {
        matches!(
            self,
            PairingKind::DisplayPasskey { .. } | PairingKind::DisplayPinCode(_)
        )
    }
}

/// The service's request behind a `PairingRequest`.
struct PairingBackend {
    request: Option<hypertk_svc_bluetooth::PairingRequest>,
    device: String,
    bluetooth: Option<hypertk_svc_bluetooth::Bluetooth>,
}

/// One pairing question, from the call until it is answered, replaced or cancelled.
pub struct PairingRequest {
    /// The device's `Alias` (else its address).
    pub device_name: String,
    /// `Address`.
    #[allow(
        dead_code,
        reason = "the request's description; the pairing dialog names the device by its alias"
    )]
    pub device_address: String,
    /// `Icon` (freedesktop name, "" for none).
    #[allow(
        dead_code,
        reason = "the pairing dialog shows the Bluetooth icon (docs/SHELL.md section 30), not the device's"
    )]
    pub device_icon: String,
    /// The question; `DisplayPasskey` updates `entered` in place: a new `DisplayPasskey` for the device of a shown
    /// display request sets this prop on the shown request (hypertk-svc-bluetooth hands the new request to the prompt
    /// before the replaced one's `on_cancel` runs; the adapter then ignores that cancel) instead of emitting a new one.
    pub kind: Prop<PairingKind>,
    /// BlueZ withdrew the question (`Cancel`), or the device went away: the dialog closes.
    pub cancelled: Signal<()>,
    backend: RefCell<Option<PairingBackend>>,
    recorded: RefCell<Vec<String>>,
    /// Counts the service requests this question has stood for (a cancel of an earlier one is ignored).
    generation: Cell<u64>,
    ended: Cell<bool>,
}

impl PairingRequest {
    /// A request without backend (tests).
    #[allow(
        dead_code,
        reason = "the headless adapters and requests serve the unit tests (docs/SHELL.md section 22)"
    )]
    pub fn headless(
        device_name: &str,
        device_address: &str,
        kind: PairingKind,
    ) -> Rc<PairingRequest> {
        PairingRequest::new(
            device_name.to_owned(),
            device_address.to_owned(),
            String::new(),
            kind,
        )
    }

    fn new(
        device_name: String,
        device_address: String,
        device_icon: String,
        kind: PairingKind,
    ) -> Rc<PairingRequest> {
        Rc::new(PairingRequest {
            device_name,
            device_address,
            device_icon,
            kind: Prop::new(kind),
            cancelled: Signal::new(),
            backend: RefCell::new(None),
            recorded: RefCell::new(Vec::new()),
            generation: Cell::new(0),
            ended: Cell::new(false),
        })
    }

    /// Takes a service request (the first, or a replacement shown in place).
    fn adopt(self: &Rc<Self>, request: hypertk_svc_bluetooth::PairingRequest) {
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        let weak = Rc::downgrade(self);
        request.on_cancel(move || {
            if let Some(this) = weak.upgrade()
                && this.generation.get() == generation
                && !this.ended.replace(true)
            {
                this.cancelled.emit(());
            }
        });
        let kind = PairingKind::from_service(request.kind());
        if let Some(backend) = self.backend.borrow_mut().as_mut() {
            backend.request = Some(request);
        }
        self.kind.set(kind);
    }

    /// The service request, taken (answers consume it); `None` headless (the line is recorded) or once answered.
    fn take(
        &self,
        line: &str,
    ) -> Option<(
        hypertk_svc_bluetooth::PairingRequest,
        Option<hypertk_svc_bluetooth::Bluetooth>,
        String,
    )> {
        let mut backend = self.backend.borrow_mut();
        match backend.as_mut() {
            Some(backend) => backend
                .request
                .take()
                .map(|request| (request, backend.bluetooth.clone(), backend.device.clone())),
            None => {
                self.recorded.borrow_mut().push(line.to_owned());
                None
            }
        }
    }

    /// Yes to `ConfirmPasskey`, `Authorize`, `AuthorizeService`; closes a display question.
    pub fn accept(&self) {
        if let Some((request, _, _)) = self.take("accept") {
            self.ended.set(true);
            request.accept();
        }
    }

    /// No (`org.bluez.Error.Rejected`); for a display question, cancels the pairing.
    pub fn reject(&self) {
        let display = self.kind.get_untracked().is_display();
        if let Some((request, bluetooth, device)) = self.take("reject") {
            self.ended.set(true);
            request.reject();
            if display && let Some(bluetooth) = bluetooth {
                crate::services::network::spawn_logged("agents", async move {
                    bluetooth.cancel_pairing(&device).await
                });
            }
        }
    }

    /// The PIN for `RequestPinCode`.
    pub fn respond_pin(&self, pin: Secret) {
        match self.take("pin") {
            Some((request, _, _)) => match request.reply_pin_code(pin) {
                Ok(()) => self.ended.set(true),
                Err((request, error)) => {
                    log::warn!("agents: BlueZ: {error}");
                    if let Some(backend) = self.backend.borrow_mut().as_mut() {
                        backend.request = Some(request);
                    }
                }
            },
            None => drop(pin),
        }
    }

    /// The passkey for `RequestPasskey`.
    pub fn respond_passkey(&self, passkey: u32) {
        if let Some((request, _, _)) = self.take("passkey") {
            match request.reply_passkey(passkey) {
                Ok(()) => self.ended.set(true),
                Err((request, error)) => {
                    log::warn!("agents: BlueZ: {error}");
                    if let Some(backend) = self.backend.borrow_mut().as_mut() {
                        backend.request = Some(request);
                    }
                }
            }
        }
    }

    /// Headless: `accept`, `reject`, `pin`, `passkey` (never the values); taken.
    #[allow(
        dead_code,
        reason = "the headless adapters and requests serve the unit tests (docs/SHELL.md section 22)"
    )]
    pub fn recorded(&self) -> Vec<String> {
        std::mem::take(&mut *self.recorded.borrow_mut())
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// The agents

/// The three agents, registered once by the shell's context. Each request is emitted on its signal; the dialogs
/// (src/dialogs/dialogs.rs) are the only receivers. A request no receiver keeps (its `Rc` dropped by the time the
/// signal returns: no dialogs were made) is cancelled by the adapter.
pub struct Agents {
    /// The polkit agent is registered for the session (`RegisterAuthenticationAgent` succeeded).
    pub polkit_registered: Prop<bool>,
    /// The NetworkManager secret agent is registered (`AgentManager.Register` succeeded).
    pub secrets_registered: Prop<bool>,
    /// The BlueZ agent is registered and the default agent.
    pub pairing_registered: Prop<bool>,
    /// `BeginAuthentication`.
    pub polkit_requests: Signal<Rc<PolkitRequest>>,
    /// `GetSecrets` with interaction allowed.
    pub secrets_requests: Signal<Rc<SecretsRequest>>,
    /// Every `org.bluez.Agent1` question.
    pub pairing_requests: Signal<Rc<PairingRequest>>,
    services: RefCell<Vec<Box<dyn std::any::Any>>>,
    /// The pairing question shown last, by device path (a display question is updated in place).
    pairing_shown: RefCell<Option<(String, Weak<PairingRequest>)>>,
    /// BlueZ's devices, for the names of the questions' devices.
    bluetooth: RefCell<Option<hypertk_svc_bluetooth::Bluetooth>>,
}

/// Logs that an agent is not registered, when its daemon is not on the bus.
async fn log_when_absent(bus: &Bus, agent: &str, name: &str) {
    match crate::services::name_has_owner(bus, name).await {
        Ok(true) => {}
        Ok(false) => {
            log::warn!("agents: {agent} agent is not registered: {name} is not on the system bus")
        }
        Err(error) => log::warn!("agents: {agent} agent is not registered: {error}"),
    }
}

impl Agents {
    /// Registers the three agents: polkit's on the system bus for this session (with `HYPER_SHELL_POLKIT_HELPER`
    /// that helper and no helper socket, else hypertk-svc-polkit's defaults), NetworkManager's secret agent (identifier
    /// `org.hyperde.shell`), BlueZ's agent (capability `KeyboardDisplay`, `RequestDefaultAgent`). A registration that
    /// fails (no polkit, another agent, no NetworkManager or BlueZ) is logged (`agents: {polkit|NetworkManager|BlueZ}
    /// agent is not registered: {error}`, warn) and the shell goes on without that agent; NetworkManager and BlueZ
    /// starting later are followed.
    pub fn register(app: &App, hooks: &DevHooks) -> Rc<Agents> {
        let agents = Agents::headless();
        let weak = Rc::downgrade(&agents);
        let options = polkit_options(hooks);
        app.event_loop()
            .spawn_local(async move {
                let bus = match Bus::system().await {
                    Ok(bus) => bus,
                    Err(error) => {
                        for agent in ["polkit", "NetworkManager", "BlueZ"] {
                            log::warn!("agents: {agent} agent is not registered: {error}");
                        }
                        return;
                    }
                };
                Agents::register_on(weak, &bus, options).await;
            })
            .detach();
        agents
    }

    /// Registers the agents of the adapter behind `weak` on `bus` (tests: a private bus standing in for the system
    /// bus), polkit's with `polkit`.
    pub async fn register_on(weak: Weak<Agents>, bus: &Bus, polkit: PolkitAgentOptions) {
        Agents::register_polkit(weak.clone(), bus, polkit).await;
        Agents::register_secrets(weak.clone(), bus).await;
        Agents::register_pairing(weak, bus).await;
    }

    async fn register_polkit(weak: Weak<Agents>, bus: &Bus, options: PolkitAgentOptions) {
        let prompt = {
            let weak = weak.clone();
            move |request: AuthRequest| {
                if let Some(agents) = weak.upgrade() {
                    agents.offer_polkit(request);
                }
            }
        };
        match PolkitAgent::register(bus, options, prompt).await {
            Ok(agent) => {
                let Some(agents) = weak.upgrade() else {
                    return;
                };
                let events = {
                    let weak = weak.clone();
                    agent.subscribe(move |event| {
                        let Some(agents) = weak.upgrade() else {
                            return;
                        };
                        match event {
                            hypertk_svc_polkit::PolkitAgentEvent::Registered(_) => {
                                agents.polkit_registered.set(true);
                            }
                            hypertk_svc_polkit::PolkitAgentEvent::Unregistered => {
                                agents.polkit_registered.set(false);
                            }
                            hypertk_svc_polkit::PolkitAgentEvent::RegistrationFailed(error) => {
                                log::warn!("agents: polkit agent is not registered: {error}");
                                agents.polkit_registered.set(false);
                            }
                        }
                    })
                };
                agents.polkit_registered.set(agent.is_registered());
                agents.services.borrow_mut().push(Box::new((agent, events)));
                drop(agents);
                log_when_absent(bus, "polkit", "org.freedesktop.PolicyKit1").await;
            }
            Err(error) => log::warn!("agents: polkit agent is not registered: {error}"),
        }
    }

    async fn register_secrets(weak: Weak<Agents>, bus: &Bus) {
        let prompt = {
            let weak = weak.clone();
            move |request: hypertk_svc_network::SecretRequest| {
                if let Some(agents) = weak.upgrade() {
                    agents.offer_secrets(request);
                }
            }
        };
        let options = hypertk_svc_network::SecretAgentOptions {
            identifier: SECRET_AGENT_IDENTIFIER.to_owned(),
            capabilities: hypertk_svc_network::AgentCapabilities::VPN_HINTS,
        };
        match hypertk_svc_network::SecretAgent::register(bus, options, prompt).await {
            Ok(agent) => {
                let Some(agents) = weak.upgrade() else {
                    return;
                };
                let events = {
                    let weak = weak.clone();
                    agent.subscribe(move |event| {
                        let Some(agents) = weak.upgrade() else {
                            return;
                        };
                        match event {
                            hypertk_svc_network::AgentEvent::Registered(_) => {
                                agents.secrets_registered.set(true);
                            }
                            hypertk_svc_network::AgentEvent::Unregistered => {
                                agents.secrets_registered.set(false);
                            }
                            hypertk_svc_network::AgentEvent::RegistrationFailed(error) => {
                                log::warn!(
                                    "agents: NetworkManager agent is not registered: {error}"
                                );
                                agents.secrets_registered.set(false);
                            }
                        }
                    })
                };
                agents.secrets_registered.set(agent.is_registered());
                agents.services.borrow_mut().push(Box::new((agent, events)));
                drop(agents);
                log_when_absent(bus, "NetworkManager", "org.freedesktop.NetworkManager").await;
            }
            Err(error) => log::warn!("agents: NetworkManager agent is not registered: {error}"),
        }
    }

    async fn register_pairing(weak: Weak<Agents>, bus: &Bus) {
        if let Some(agents) = weak.upgrade() {
            match hypertk_svc_bluetooth::Bluetooth::new(bus) {
                Ok(bluetooth) => *agents.bluetooth.borrow_mut() = Some(bluetooth),
                Err(error) => log::debug!("agents: BlueZ: {error}"),
            }
        }
        let prompt = {
            let weak = weak.clone();
            move |request: hypertk_svc_bluetooth::PairingRequest| {
                if let Some(agents) = weak.upgrade() {
                    agents.offer_pairing(request);
                }
            }
        };
        let options = hypertk_svc_bluetooth::AgentOptions {
            path: hypertk_svc_bluetooth::agent::DEFAULT_AGENT_PATH.to_owned(),
            capability: hypertk_svc_bluetooth::AgentCapability::KeyboardDisplay,
            request_default: true,
        };
        match hypertk_svc_bluetooth::PairingAgent::register(bus, options, prompt).await {
            Ok(agent) => {
                let Some(agents) = weak.upgrade() else {
                    return;
                };
                let events = {
                    let weak = weak.clone();
                    agent.subscribe(move |event| {
                        let Some(agents) = weak.upgrade() else {
                            return;
                        };
                        match event {
                            hypertk_svc_bluetooth::AgentEvent::Registered(_) => {
                                agents.pairing_registered.set(true);
                            }
                            hypertk_svc_bluetooth::AgentEvent::Unregistered => {
                                agents.pairing_registered.set(false);
                            }
                            hypertk_svc_bluetooth::AgentEvent::RegistrationFailed(error) => {
                                log::warn!("agents: BlueZ agent is not registered: {error}");
                                agents.pairing_registered.set(false);
                            }
                        }
                    })
                };
                agents.pairing_registered.set(agent.is_registered());
                agents.services.borrow_mut().push(Box::new((agent, events)));
                drop(agents);
                log_when_absent(bus, "BlueZ", "org.bluez").await;
            }
            Err(error) => log::warn!("agents: BlueZ agent is not registered: {error}"),
        }
    }

    /// Without backend: nothing registered; tests emit requests on the signals themselves.
    pub fn headless() -> Rc<Agents> {
        Rc::new(Agents {
            polkit_registered: Prop::new(false),
            secrets_registered: Prop::new(false),
            pairing_registered: Prop::new(false),
            polkit_requests: Signal::new(),
            secrets_requests: Signal::new(),
            pairing_requests: Signal::new(),
            services: RefCell::new(Vec::new()),
            pairing_shown: RefCell::new(None),
            bluetooth: RefCell::new(None),
        })
    }

    /// A `BeginAuthentication`: emitted; cancelled when nobody keeps it.
    fn offer_polkit(&self, request: AuthRequest) {
        let offered = PolkitRequest::from_service(request);
        log::debug!(
            "agents: polkit request for {} ({} listeners)",
            offered.action_id,
            self.polkit_requests.handler_count()
        );
        self.polkit_requests.emit(offered.clone());
        if Rc::strong_count(&offered) == 1 {
            offered.cancel();
        }
    }

    /// A `GetSecrets`: emitted; cancelled when nobody keeps it.
    fn offer_secrets(&self, request: hypertk_svc_network::SecretRequest) {
        let offered = SecretsRequest::from_service(request);
        self.secrets_requests.emit(offered.clone());
        if Rc::strong_count(&offered) == 1 {
            offered.cancel();
        }
    }

    /// A BlueZ question: a display question for the device of a shown display question updates it in place; others
    /// are emitted (and cancelled when nobody keeps them).
    fn offer_pairing(&self, request: hypertk_svc_bluetooth::PairingRequest) {
        let device = request.device().to_owned();
        let kind = PairingKind::from_service(request.kind());
        let shown = self
            .pairing_shown
            .borrow()
            .as_ref()
            .filter(|(path, _)| *path == device)
            .and_then(|(_, weak)| weak.upgrade());
        if let Some(shown) = shown
            && kind.is_display()
            && shown.kind.get_untracked().is_display()
            && !shown.ended.get()
        {
            shown.adopt(request);
            return;
        }
        let bluetooth = self.bluetooth.borrow().clone();
        let found = bluetooth
            .as_ref()
            .and_then(|bluetooth| bluetooth.device(&device));
        let address = found
            .as_ref()
            .map(|found| found.address.clone())
            .unwrap_or_else(|| address_of_path(&device));
        let name = found
            .as_ref()
            .map(|found| found.alias.clone())
            .filter(|alias| !alias.is_empty())
            .unwrap_or_else(|| address.clone());
        let icon = found
            .as_ref()
            .and_then(|found| found.icon.clone())
            .unwrap_or_default();
        let offered = PairingRequest::new(name, address, icon, kind);
        *offered.backend.borrow_mut() = Some(PairingBackend {
            request: None,
            device: device.clone(),
            bluetooth,
        });
        offered.adopt(request);
        *self.pairing_shown.borrow_mut() = Some((device, Rc::downgrade(&offered)));
        self.pairing_requests.emit(offered.clone());
        if Rc::strong_count(&offered) == 1
            && let Some((request, _, _)) = offered.take("cancel")
        {
            request.cancel();
        }
    }
}

/// The address in a BlueZ device path (`/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF` → `AA:BB:CC:DD:EE:FF`), else the path.
fn address_of_path(path: &str) -> String {
    path.rsplit('/')
        .next()
        .and_then(|last| last.strip_prefix("dev_"))
        .map_or_else(|| path.to_owned(), |address| address.replace('_', ":"))
}

/// polkit's options for the shell: hypertk-svc-polkit's defaults, or with `HYPER_SHELL_POLKIT_HELPER` that helper and
/// no helper socket.
pub fn polkit_options(hooks: &DevHooks) -> PolkitAgentOptions {
    let mut options = PolkitAgentOptions::default();
    if let Some(helper) = &hooks.polkit_helper {
        options.helper = helper.clone();
        options.helper_socket = None;
    }
    options
}

#[cfg(test)]
mod tests;
