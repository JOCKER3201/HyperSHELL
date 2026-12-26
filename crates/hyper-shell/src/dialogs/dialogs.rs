// hyper-shell, no QML counterpart: the dialogs' coordinator (docs/SHELL.md, "Agents and dialogs"): it takes the
// agents' requests (`Services::agents`), shows one dialog at a time per kind (polkit, secrets, pairing) on the focused
// screen, queues the others of a kind in order (a request withdrawn while queued is dropped), waits while the session
// is locked (the lock surfaces cover the overlay layer) and shows them after, and with `HYPER_SHELL_DEV=1` registers
// the IPC target `dialogs` (`state(): string`).
//
// A dialog whose window cannot be made is logged (`dialogs: {error}`); its request stays unanswered (the service's own
// timeout ends it, the shell never answers on its own) and the next one of its kind shows.
//
// Owner: p2-osd-power-tray-dialogs.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::{Rc, Weak};

use hyper_shell_logic::geometry::Rect;
use hyper_shell_logic::js;
use hypertk::{IpcHandler, IpcServer, IpcType, IpcValue, Signal, Subscription};

use crate::context::Shell;
use crate::dialogs::dialog_card::DialogCard;
use crate::dialogs::dialog_window::DialogWindow;
use crate::dialogs::pairing_dialog::PairingDialog;
use crate::dialogs::polkit_dialog::PolkitDialog;
use crate::dialogs::secrets_dialog::SecretsDialog;
use crate::services::agents::{PairingRequest, PolkitRequest, SecretsRequest};

#[cfg(test)]
pub(crate) mod test_support;
#[cfg(test)]
mod tests;

/// Makes a dialog's window on a screen (the layer window; tests draw into a headless window).
type WindowFactory = Box<dyn Fn(&str) -> Result<Rc<DialogWindow>, hypertk::Error>>;

/// What the coordinator needs of a dialog.
trait Dialog {
    fn card(&self) -> &Rc<DialogCard>;
    fn window(&self) -> &Rc<DialogWindow>;
    /// `(key, filled, secret)` of each field.
    fn fields(&self) -> Vec<(String, bool, bool)>;
}

impl Dialog for PolkitDialog {
    fn card(&self) -> &Rc<DialogCard> {
        &self.card
    }
    fn window(&self) -> &Rc<DialogWindow> {
        &self.window
    }
    fn fields(&self) -> Vec<(String, bool, bool)> {
        vec![(
            "password".to_owned(),
            self.field.filled.get_untracked(),
            self.field.secret.get_untracked(),
        )]
    }
}

impl Dialog for SecretsDialog {
    fn card(&self) -> &Rc<DialogCard> {
        &self.card
    }
    fn window(&self) -> &Rc<DialogWindow> {
        &self.window
    }
    fn fields(&self) -> Vec<(String, bool, bool)> {
        self.fields
            .iter()
            .zip(&self.request.fields)
            .map(|(field, spec)| {
                (
                    spec.key.clone(),
                    field.filled.get_untracked(),
                    field.secret.get_untracked(),
                )
            })
            .collect()
    }
}

impl Dialog for PairingDialog {
    fn card(&self) -> &Rc<DialogCard> {
        &self.card
    }
    fn window(&self) -> &Rc<DialogWindow> {
        &self.window
    }
    fn fields(&self) -> Vec<(String, bool, bool)> {
        self.field
            .iter()
            .map(|field| {
                let key = if field.digits.get_untracked() > 0 {
                    "passkey"
                } else {
                    "pin"
                };
                (
                    key.to_owned(),
                    field.filled.get_untracked(),
                    field.secret.get_untracked(),
                )
            })
            .collect()
    }
}

/// One kind's dialog and queue.
struct Slot<R, D> {
    shown: Option<(Rc<R>, Rc<D>)>,
    queue: VecDeque<Rc<R>>,
    /// Requests whose window could not be made, kept until they end.
    stranded: Vec<Rc<R>>,
}

impl<R, D> Default for Slot<R, D> {
    fn default() -> Self {
        Slot {
            shown: None,
            queue: VecDeque::new(),
            stranded: Vec::new(),
        }
    }
}

impl<R, D: Dialog> Slot<R, D> {
    /// A request ended: its dialog goes, or it leaves the queue.
    fn remove(&mut self, request: &Rc<R>) -> Option<Rc<D>> {
        self.queue.retain(|queued| !Rc::ptr_eq(queued, request));
        self.stranded
            .retain(|stranded| !Rc::ptr_eq(stranded, request));
        if self
            .shown
            .as_ref()
            .is_some_and(|(shown, _)| Rc::ptr_eq(shown, request))
        {
            return self.shown.take().map(|(_, dialog)| dialog);
        }
        None
    }

    /// `D` of `dialogs state()`.
    fn state_json(&self) -> String {
        let Some((_, dialog)) = &self.shown else {
            return "null".to_owned();
        };
        let card = dialog.card();
        let fields: Vec<String> = dialog
            .fields()
            .into_iter()
            .map(|(key, filled, secret)| {
                object(&[
                    ("key", string(&key)),
                    ("filled", boolean(filled)),
                    ("secret", boolean(secret)),
                ])
            })
            .collect();
        let rects = card.button_rects();
        let buttons: Vec<String> = card
            .buttons
            .get_untracked()
            .iter()
            .enumerate()
            .map(|(index, button)| {
                let rect = rects
                    .get(index)
                    .copied()
                    .unwrap_or(Rect::new(0.0, 0.0, 0.0, 0.0));
                object(&[
                    ("label", string(&button.label)),
                    ("enabled", boolean(button.enabled)),
                    ("x", number(rect.x)),
                    ("y", number(rect.y)),
                    ("width", number(rect.width)),
                    ("height", number(rect.height)),
                ])
            })
            .collect();
        object(&[
            ("screen", string(&dialog.window().screen_name)),
            ("title", string(&card.title.get_untracked())),
            ("fields", format!("[{}]", fields.join(","))),
            ("buttons", format!("[{}]", buttons.join(","))),
            ("queued", number(self.queue.len() as f64)),
        ])
    }
}

/// A JSON string as `JSON.stringify` writes it.
fn string(text: &str) -> String {
    crate::ipc::js_json(&serde_json::Value::String(text.to_owned()))
}

fn boolean(value: bool) -> String {
    if value { "true" } else { "false" }.to_owned()
}

/// A number as `JSON.stringify` writes it.
fn number(value: f64) -> String {
    if value.is_finite() {
        js::number_to_string(value)
    } else {
        "null".to_owned()
    }
}

/// An object with its members in the given order.
fn object(members: &[(&str, String)]) -> String {
    let inner: Vec<String> = members
        .iter()
        .map(|(name, value)| format!("{}:{value}", string(name)))
        .collect();
    format!("{{{}}}", inner.join(","))
}

/// The dialogs: made once by `ShellRoot::new` after the modules (always, whatever `HYPER_SHELL_MODULES` says), closed
/// at shutdown (open requests are cancelled).
pub struct Dialogs {
    shell: Shell,
    this: Weak<Dialogs>,
    /// `None`: each dialog makes its layer window (`<Dialog>::new`); tests draw into a headless window.
    factory: Option<WindowFactory>,
    polkit: RefCell<Slot<PolkitRequest, PolkitDialog>>,
    secrets: RefCell<Slot<SecretsRequest, SecretsDialog>>,
    pairing: RefCell<Slot<PairingRequest, PairingDialog>>,
    ipc: RefCell<Option<IpcHandler>>,
    subscriptions: RefCell<Vec<Subscription>>,
}

impl Dialogs {
    pub fn new(shell: &Shell) -> Rc<Dialogs> {
        let dialogs = Dialogs::with_factory(shell, None);
        if shell.hooks.dev
            && let Some(server) = &shell.ipc
        {
            let handler = dialogs.register_ipc(server);
            *dialogs.ipc.borrow_mut() = Some(handler);
        }
        dialogs
    }

    /// The coordinator with a window factory of its own (tests: headless windows).
    fn with_factory(shell: &Shell, factory: Option<WindowFactory>) -> Rc<Dialogs> {
        let dialogs = Rc::new_cyclic(|this| Dialogs {
            shell: shell.clone(),
            this: this.clone(),
            factory,
            polkit: RefCell::new(Slot::default()),
            secrets: RefCell::new(Slot::default()),
            pairing: RefCell::new(Slot::default()),
            ipc: RefCell::new(None),
            subscriptions: RefCell::new(Vec::new()),
        });
        let agents = &shell.services.agents;
        let mut subscriptions = Vec::new();
        {
            let weak = Rc::downgrade(&dialogs);
            subscriptions.push(agents.polkit_requests.connect(move |request| {
                if let Some(dialogs) = weak.upgrade() {
                    dialogs.offer_polkit(request.clone());
                }
            }));
        }
        {
            let weak = Rc::downgrade(&dialogs);
            subscriptions.push(agents.secrets_requests.connect(move |request| {
                if let Some(dialogs) = weak.upgrade() {
                    dialogs.offer_secrets(request.clone());
                }
            }));
        }
        {
            let weak = Rc::downgrade(&dialogs);
            subscriptions.push(agents.pairing_requests.connect(move |request| {
                if let Some(dialogs) = weak.upgrade() {
                    dialogs.offer_pairing(request.clone());
                }
            }));
        }
        // After the unlock, what waited shows.
        {
            let weak = Rc::downgrade(&dialogs);
            subscriptions.push(shell.shell_state.locked.on_change(move |&locked| {
                if let Some(dialogs) = weak.upgrade()
                    && !locked
                {
                    dialogs.show_next_all();
                }
            }));
        }
        *dialogs.subscriptions.borrow_mut() = subscriptions;
        dialogs
    }

    fn offer_polkit(&self, request: Rc<PolkitRequest>) {
        {
            let (weak, request_weak) = (self.this.clone(), Rc::downgrade(&request));
            request
                .finished
                .connect(move |_| {
                    if let (Some(dialogs), Some(request)) = (weak.upgrade(), request_weak.upgrade())
                    {
                        dialogs.polkit_ended(&request);
                    }
                })
                .detach();
        }
        self.polkit.borrow_mut().queue.push_back(request);
        self.show_next_polkit();
    }

    fn offer_secrets(&self, request: Rc<SecretsRequest>) {
        {
            let (weak, request_weak) = (self.this.clone(), Rc::downgrade(&request));
            request
                .cancelled
                .connect(move |_| {
                    if let (Some(dialogs), Some(request)) = (weak.upgrade(), request_weak.upgrade())
                    {
                        dialogs.secrets_ended(&request);
                    }
                })
                .detach();
        }
        self.secrets.borrow_mut().queue.push_back(request);
        self.show_next_secrets();
    }

    fn offer_pairing(&self, request: Rc<PairingRequest>) {
        {
            let (weak, request_weak) = (self.this.clone(), Rc::downgrade(&request));
            request
                .cancelled
                .connect(move |_| {
                    if let (Some(dialogs), Some(request)) = (weak.upgrade(), request_weak.upgrade())
                    {
                        dialogs.pairing_ended(&request);
                    }
                })
                .detach();
        }
        self.pairing.borrow_mut().queue.push_back(request);
        self.show_next_pairing();
    }

    fn polkit_ended(&self, request: &Rc<PolkitRequest>) {
        let removed = self.polkit.borrow_mut().remove(request);
        if let Some(dialog) = removed {
            dialog.request_ended();
            self.show_next_polkit();
        }
    }

    fn secrets_ended(&self, request: &Rc<SecretsRequest>) {
        let removed = self.secrets.borrow_mut().remove(request);
        if let Some(dialog) = removed {
            dialog.request_ended();
            self.show_next_secrets();
        }
    }

    fn pairing_ended(&self, request: &Rc<PairingRequest>) {
        let removed = self.pairing.borrow_mut().remove(request);
        if let Some(dialog) = removed {
            dialog.request_ended();
            self.show_next_pairing();
        }
    }

    fn show_next_all(&self) {
        self.show_next_polkit();
        self.show_next_secrets();
        self.show_next_pairing();
    }

    /// The screen a dialog opens on, unless the session is locked (then it waits).
    fn target_screen(&self) -> Option<String> {
        if self.shell.shell_state.locked.get_untracked() {
            return None;
        }
        Some(self.shell.shell_state.focused_screen())
    }

    fn show_next_polkit(&self) {
        loop {
            let request = {
                let mut slot = self.polkit.borrow_mut();
                if slot.shown.is_some() || slot.queue.is_empty() {
                    return;
                }
                let Some(screen) = self.target_screen() else {
                    return;
                };
                let request = slot.queue.pop_front().expect("a queued request");
                (request, screen)
            };
            let (request, screen) = request;
            let made = match &self.factory {
                None => PolkitDialog::new(&self.shell, &screen, request.clone()),
                Some(factory) => factory(&screen)
                    .map(|window| PolkitDialog::build(&self.shell, window, request.clone())),
            };
            match made {
                Ok(dialog) => {
                    log::debug!("dialogs: the polkit dialog shows on {screen}");
                    self.follow(&dialog.ended, Kind::Polkit);
                    self.polkit.borrow_mut().shown = Some((request, dialog));
                    return;
                }
                Err(error) => {
                    log::warn!("dialogs: {error}");
                    self.polkit.borrow_mut().stranded.push(request);
                }
            }
        }
    }

    fn show_next_secrets(&self) {
        loop {
            let (request, screen) = {
                let mut slot = self.secrets.borrow_mut();
                if slot.shown.is_some() || slot.queue.is_empty() {
                    return;
                }
                let Some(screen) = self.target_screen() else {
                    return;
                };
                (slot.queue.pop_front().expect("a queued request"), screen)
            };
            let made = match &self.factory {
                None => SecretsDialog::new(&self.shell, &screen, request.clone()),
                Some(factory) => factory(&screen)
                    .map(|window| SecretsDialog::build(&self.shell, window, request.clone())),
            };
            match made {
                Ok(dialog) => {
                    self.follow(&dialog.ended, Kind::Secrets);
                    self.secrets.borrow_mut().shown = Some((request, dialog));
                    return;
                }
                Err(error) => {
                    log::warn!("dialogs: {error}");
                    self.secrets.borrow_mut().stranded.push(request);
                }
            }
        }
    }

    fn show_next_pairing(&self) {
        loop {
            let (request, screen) = {
                let mut slot = self.pairing.borrow_mut();
                if slot.shown.is_some() || slot.queue.is_empty() {
                    return;
                }
                let Some(screen) = self.target_screen() else {
                    return;
                };
                (slot.queue.pop_front().expect("a queued request"), screen)
            };
            let made = match &self.factory {
                None => PairingDialog::new(&self.shell, &screen, request.clone()),
                Some(factory) => factory(&screen)
                    .map(|window| PairingDialog::build(&self.shell, window, request.clone())),
            };
            match made {
                Ok(dialog) => {
                    self.follow(&dialog.ended, Kind::Pairing);
                    self.pairing.borrow_mut().shown = Some((request, dialog));
                    return;
                }
                Err(error) => {
                    log::warn!("dialogs: {error}");
                    self.pairing.borrow_mut().stranded.push(request);
                }
            }
        }
    }

    /// A shown dialog ended (the user answered or cancelled, or the request ended): the next of its kind shows.
    fn follow(&self, ended: &Signal<()>, kind: Kind) {
        let weak = self.this.clone();
        ended
            .connect(move |_| {
                let Some(dialogs) = weak.upgrade() else {
                    return;
                };
                // The dialog may still be in its constructor's caller: let the slot be set first.
                match kind {
                    Kind::Polkit => {
                        let done = dialogs
                            .polkit
                            .borrow_mut()
                            .shown
                            .take_if(|(_, dialog)| dialog.is_done());
                        if done.is_some() {
                            dialogs.show_next_polkit();
                        }
                    }
                    Kind::Secrets => {
                        let done = dialogs
                            .secrets
                            .borrow_mut()
                            .shown
                            .take_if(|(_, dialog)| dialog.is_done());
                        if done.is_some() {
                            dialogs.show_next_secrets();
                        }
                    }
                    Kind::Pairing => {
                        let done = dialogs
                            .pairing
                            .borrow_mut()
                            .shown
                            .take_if(|(_, dialog)| dialog.is_done());
                        if done.is_some() {
                            dialogs.show_next_pairing();
                        }
                    }
                }
            })
            .detach();
    }

    /// `dialogs state()` (dev): `{"polkit": D, "secrets": D, "pairing": D}` with `D` null or `{"screen", "title",
    /// "fields": [{"key", "filled", "secret"}], "buttons": [{"label", "enabled", "x", "y", "width", "height"}],
    /// "queued": n}` (window-local logical px; never a field's text), written as `JSON.stringify` writes it.
    pub fn state_json(&self) -> String {
        object(&[
            ("polkit", self.polkit.borrow().state_json()),
            ("secrets", self.secrets.borrow().state_json()),
            ("pairing", self.pairing.borrow().state_json()),
        ])
    }

    /// Registers `dialogs` (only with `HYPER_SHELL_DEV=1`).
    pub fn register_ipc(self: &Rc<Self>, server: &IpcServer) -> IpcHandler {
        let handler = IpcHandler::new(server, "dialogs");
        let weak = Rc::downgrade(self);
        handler.function("state", &[], IpcType::String, move |_| {
            IpcValue::String(
                weak.upgrade()
                    .map_or_else(String::new, |dialogs| dialogs.state_json()),
            )
        });
        handler
    }

    /// The shown polkit dialog (tests and the rig's dev hooks).
    #[cfg(test)]
    pub fn polkit_dialog(&self) -> Option<Rc<PolkitDialog>> {
        self.polkit
            .borrow()
            .shown
            .as_ref()
            .map(|(_, dialog)| dialog.clone())
    }

    /// The shown secrets dialog.
    #[cfg(test)]
    pub fn secrets_dialog(&self) -> Option<Rc<SecretsDialog>> {
        self.secrets
            .borrow()
            .shown
            .as_ref()
            .map(|(_, dialog)| dialog.clone())
    }

    /// The shown pairing dialog.
    #[cfg(test)]
    pub fn pairing_dialog(&self) -> Option<Rc<PairingDialog>> {
        self.pairing
            .borrow()
            .shown
            .as_ref()
            .map(|(_, dialog)| dialog.clone())
    }

    /// Cancels what shows and what waits, closes the windows.
    pub fn close(&self) {
        self.subscriptions.borrow_mut().clear();
        self.ipc.borrow_mut().take();
        let polkit = std::mem::take(&mut *self.polkit.borrow_mut());
        let secrets = std::mem::take(&mut *self.secrets.borrow_mut());
        let pairing = std::mem::take(&mut *self.pairing.borrow_mut());
        if let Some((_, dialog)) = polkit.shown {
            dialog.close();
        }
        for request in polkit.queue {
            request.cancel();
        }
        if let Some((_, dialog)) = secrets.shown {
            dialog.close();
        }
        for request in secrets.queue {
            request.cancel();
        }
        if let Some((_, dialog)) = pairing.shown {
            dialog.close();
        }
        for request in pairing.queue {
            request.reject();
        }
    }
}

/// The three kinds.
#[derive(Clone, Copy)]
enum Kind {
    Polkit,
    Secrets,
    Pairing,
}
