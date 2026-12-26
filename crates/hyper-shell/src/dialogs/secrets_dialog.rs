// hyper-shell, no QML counterpart: NetworkManager's secrets dialog (docs/SHELL.md, "Agents and dialogs"): the icon
// (`wifi_password` for Wi-Fi, `vpn_key` for VPN, `lock` otherwise), the heading (the SSID, else the connection's name),
// the message ("Enter the password for this network", "The password did not work. Enter it again." with
// `request_new`, "Enter the secrets for this VPN connection"; a VPN plugin's own texts, its `x-vpn-message:` hints, one
// per line in place of the generic VPN text, and after the retry text), one field per `SecretField` (a secret with
// show/hide),
// the buttons "Cancel" and "Connect" (enabled when every secret field has text).
//
// Wi-Fi is `WifiPsk`, `WifiWep`, and `Enterprise` with an SSID; VPN is `Vpn` and `Other("wireguard")`; the rest is
// "other" ("Enter the secrets for this connection"). Enter in a field moves to the next one, in the last it connects.
// A field's id for the on-screen keyboard is `secrets-<key>:<screen>`.
//
// Owner: p2-osd-power-tray-dialogs.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use hypertk::{Memo, Signal, Subscription};

use crate::context::Shell;
use crate::dialogs::dialog_card::{DialogButton, DialogCard};
use crate::dialogs::dialog_window::DialogWindow;
use crate::dialogs::password_field::PasswordField;
use crate::services::agents::{Secret, SecretsKind, SecretsRequest};

pub const CANCEL: &str = "Cancel";
pub const CONNECT: &str = "Connect";
pub const RETRY_MESSAGE: &str = "The password did not work. Enter it again.";

/// What a request is for, as the dialog words it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecretsClass {
    Wifi,
    Vpn,
    Other,
}

/// The class of a request.
pub fn class_of(kind: &SecretsKind, ssid: &str) -> SecretsClass {
    match kind {
        SecretsKind::WifiPsk | SecretsKind::WifiWep => SecretsClass::Wifi,
        SecretsKind::Enterprise if !ssid.is_empty() => SecretsClass::Wifi,
        SecretsKind::Vpn { .. } => SecretsClass::Vpn,
        SecretsKind::Other(setting) if setting == "wireguard" => SecretsClass::Vpn,
        _ => SecretsClass::Other,
    }
}

/// The icon of a class.
pub fn icon_of(class: SecretsClass) -> &'static str {
    match class {
        SecretsClass::Wifi => "wifi_password",
        SecretsClass::Vpn => "vpn_key",
        SecretsClass::Other => "lock",
    }
}

/// The message of a class (without `request_new`).
pub fn message_of(class: SecretsClass) -> &'static str {
    match class {
        SecretsClass::Wifi => "Enter the password for this network",
        SecretsClass::Vpn => "Enter the secrets for this VPN connection",
        SecretsClass::Other => "Enter the secrets for this connection",
    }
}

/// The message of a request: the retry text after a wrong secret, else the class's message; a VPN plugin's own texts
/// (its `x-vpn-message:` hints) take the place of the class's message and follow the retry text, one per line.
pub fn message_for(kind: &SecretsKind, ssid: &str, request_new: bool) -> String {
    let plugin: &[String] = match kind {
        SecretsKind::Vpn { messages, .. } => messages,
        _ => &[],
    };
    let mut lines: Vec<&str> = Vec::new();
    if request_new {
        lines.push(RETRY_MESSAGE);
    } else if plugin.is_empty() {
        lines.push(message_of(class_of(kind, ssid)));
    }
    lines.extend(
        plugin
            .iter()
            .map(|text| text.trim())
            .filter(|text| !text.is_empty()),
    );
    if lines.is_empty() {
        lines.push(message_of(class_of(kind, ssid)));
    }
    lines.join("\n")
}

/// One secrets request's dialog.
pub struct SecretsDialog {
    pub window: Rc<DialogWindow>,
    pub card: Rc<DialogCard>,
    /// One per field, in the request's order.
    pub fields: Vec<Rc<PasswordField>>,
    pub request: Rc<SecretsRequest>,
    /// The dialog ended (answered, cancelled, withdrawn): emitted once.
    pub ended: Signal<()>,
    done: Cell<bool>,
    _subscriptions: RefCell<Vec<Subscription>>,
}

impl SecretsDialog {
    pub fn new(
        shell: &Shell,
        screen: &str,
        request: Rc<SecretsRequest>,
    ) -> Result<Rc<SecretsDialog>, hypertk::Error> {
        let window = DialogWindow::new(shell, screen)?;
        Ok(SecretsDialog::build(shell, window, request))
    }

    /// The dialog in a window made for it.
    pub(crate) fn build(
        shell: &Shell,
        window: Rc<DialogWindow>,
        request: Rc<SecretsRequest>,
    ) -> Rc<SecretsDialog> {
        let profile = window.profile.clone();
        let card = DialogCard::new(shell, profile.clone());
        card.place_in(&window);
        let class = class_of(&request.kind, &request.ssid);
        card.icon.set(icon_of(class).to_owned());
        card.title.set(if request.ssid.is_empty() {
            request.connection_name.clone()
        } else {
            request.ssid.clone()
        });
        card.message.set(message_for(
            &request.kind,
            &request.ssid,
            request.request_new,
        ));
        if request.request_new {
            let theme = shell.theme.clone();
            card.message_color.bind(move || theme.error.get());
        }
        let fields: Vec<Rc<PasswordField>> = request
            .fields
            .iter()
            .map(|spec| {
                let field = PasswordField::new(
                    shell,
                    profile.clone(),
                    &format!("secrets-{}:{}", spec.key, window.screen_name),
                );
                field.placeholder.set(spec.label.clone());
                field.secret.set(spec.secret);
                if !spec.initial.is_empty() {
                    field.set_text(&Secret::copy_from(&spec.initial));
                }
                field
            })
            .collect();
        card.set_content(
            &fields
                .iter()
                .map(|field| field.item.clone())
                .collect::<Vec<_>>(),
            profile.dp(16.0),
        );
        window.wants_keyboard.set(!fields.is_empty());
        let can_connect = {
            let secret_fields: Vec<(bool, Memo<bool>)> = fields
                .iter()
                .zip(&request.fields)
                .map(|(field, spec)| (spec.secret, field.filled.clone()))
                .collect();
            Memo::new(move || {
                secret_fields
                    .iter()
                    .all(|(secret, filled)| !*secret || filled.get())
            })
        };
        {
            let can_connect = can_connect.clone();
            card.buttons.bind(move || {
                vec![
                    DialogButton::new(CANCEL, true, false),
                    DialogButton::new(CONNECT, can_connect.get(), true),
                ]
            });
        }
        let dialog = Rc::new(SecretsDialog {
            window,
            card,
            fields,
            request,
            ended: Signal::new(),
            done: Cell::new(false),
            _subscriptions: RefCell::new(Vec::new()),
        });
        dialog.wire(can_connect);
        match dialog.fields.first() {
            Some(field) => field.focus(),
            None => dialog.card.item.force_active_focus(),
        }
        dialog
    }

    fn wire(self: &Rc<Self>, can_connect: Memo<bool>) {
        let weak = Rc::downgrade(self);
        {
            let weak = weak.clone();
            self.card
                .button_clicked
                .connect(move |&index| {
                    if let Some(dialog) = weak.upgrade() {
                        if index == 0 {
                            dialog.cancel();
                        } else {
                            dialog.submit();
                        }
                    }
                })
                .detach();
        }
        for (index, field) in self.fields.iter().enumerate() {
            let weak = weak.clone();
            field
                .accepted
                .connect(move |_| {
                    let Some(dialog) = weak.upgrade() else {
                        return;
                    };
                    match dialog.fields.get(index + 1) {
                        Some(next) => next.focus(),
                        None => dialog.submit(),
                    }
                })
                .detach();
        }
        {
            let weak = weak.clone();
            self.window
                .escape_pressed
                .connect(move |_| {
                    if let Some(dialog) = weak.upgrade() {
                        dialog.cancel();
                    }
                })
                .detach();
        }
        {
            let weak = weak.clone();
            self.window
                .outside_pressed
                .connect(move |_| {
                    if let Some(dialog) = weak.upgrade()
                        && !dialog.any_typed()
                    {
                        dialog.cancel();
                    }
                })
                .detach();
        }
        {
            let card = Rc::downgrade(&self.card);
            self.card
                .item
                .on_key(move |event| card.upgrade().is_some_and(|card| card.handle_key(event)))
                .detach();
        }
        {
            let weak = weak.clone();
            self.request
                .cancelled
                .connect(move |_| {
                    if let Some(dialog) = weak.upgrade() {
                        dialog.end();
                    }
                })
                .detach();
        }
        let _ = can_connect;
    }

    /// A secret field has text (a press outside keeps the dialog then).
    fn any_typed(&self) -> bool {
        self.fields
            .iter()
            .zip(&self.request.fields)
            .any(|(field, spec)| spec.secret && field.filled.get_untracked())
    }

    /// Whether "Connect" can be pressed.
    fn can_connect(&self) -> bool {
        self.fields
            .iter()
            .zip(&self.request.fields)
            .all(|(field, spec)| !spec.secret || field.filled.get_untracked())
    }

    /// "Connect" (Enter in the last field): the values to the request, the dialog closes.
    pub fn submit(&self) {
        if self.done.get() || !self.can_connect() {
            return;
        }
        let values = self
            .fields
            .iter()
            .zip(&self.request.fields)
            .map(|(field, spec)| (spec.key.clone(), field.take()))
            .collect();
        self.request.respond(values);
        self.end();
    }

    /// "Cancel".
    pub fn cancel(&self) {
        if self.done.get() {
            return;
        }
        self.request.cancel();
        self.end();
    }

    fn end(&self) {
        if self.done.replace(true) {
            return;
        }
        for field in &self.fields {
            field.clear();
        }
        self.window.dismiss();
        self.ended.emit(());
    }

    /// The service ended the request (finished, withdrawn): the dialog goes without answering.
    pub fn request_ended(&self) {
        self.end();
    }

    /// Whether the dialog ended.
    pub fn is_done(&self) -> bool {
        self.done.get()
    }

    pub fn close(&self) {
        if !self.done.get() {
            self.cancel();
        }
        self.window.close();
    }
}

#[cfg(test)]
mod tests {
    use hypertk::input::Keysym;

    use super::*;
    use crate::dialogs::dialogs::test_support::{
        Host, assert_not_logged, capture_logs, host, ms, run_for, type_text,
    };
    use crate::services::agents::SecretField;

    const MADE_UP: &str = "made-up-wifi-psk";

    fn psk() -> SecretField {
        SecretField {
            key: "psk".into(),
            label: "Password".into(),
            secret: true,
            initial: String::new(),
        }
    }

    fn dialog(host: &Host, request: Rc<SecretsRequest>) -> Rc<SecretsDialog> {
        let dialog = SecretsDialog::build(&host.shell, host.dialog_window(), request);
        host.frame(1000);
        host.frame(1300);
        dialog
    }

    #[test]
    fn classes_icons_and_messages() {
        let vpn = SecretsKind::Vpn {
            service: "org.freedesktop.NetworkManager.openvpn".into(),
            messages: Vec::new(),
        };
        assert_eq!(class_of(&SecretsKind::WifiPsk, "Cafe"), SecretsClass::Wifi);
        assert_eq!(class_of(&SecretsKind::WifiWep, "Cafe"), SecretsClass::Wifi);
        assert_eq!(
            class_of(&SecretsKind::Enterprise, "Office"),
            SecretsClass::Wifi
        );
        assert_eq!(class_of(&SecretsKind::Enterprise, ""), SecretsClass::Other);
        assert_eq!(class_of(&vpn, ""), SecretsClass::Vpn);
        assert_eq!(
            class_of(&SecretsKind::Other("wireguard".into()), ""),
            SecretsClass::Vpn
        );
        assert_eq!(
            class_of(&SecretsKind::Other("pppoe".into()), ""),
            SecretsClass::Other
        );
        assert_eq!(icon_of(SecretsClass::Wifi), "wifi_password");
        assert_eq!(icon_of(SecretsClass::Vpn), "vpn_key");
        assert_eq!(icon_of(SecretsClass::Other), "lock");
        assert_eq!(
            message_of(SecretsClass::Wifi),
            "Enter the password for this network"
        );
        assert_eq!(
            message_of(SecretsClass::Vpn),
            "Enter the secrets for this VPN connection"
        );
        assert_eq!(
            message_of(SecretsClass::Other),
            "Enter the secrets for this connection"
        );
    }

    #[test]
    fn a_vpn_plugins_messages_are_shown() {
        let token = SecretsKind::Vpn {
            service: "org.freedesktop.NetworkManager.openconnect".into(),
            messages: vec![
                "Enter the one-time token".into(),
                " ".into(),
                "Ask the helpdesk".into(),
            ],
        };
        // The plugin's texts replace the generic VPN text, one per line (empty ones left out).
        assert_eq!(
            message_for(&token, "", false),
            "Enter the one-time token\nAsk the helpdesk"
        );
        // After a wrong secret they follow the retry text.
        assert_eq!(
            message_for(&token, "", true),
            format!("{RETRY_MESSAGE}\nEnter the one-time token\nAsk the helpdesk")
        );
        // Without texts: the class's message.
        let plain = SecretsKind::Vpn {
            service: "org.freedesktop.NetworkManager.openvpn".into(),
            messages: Vec::new(),
        };
        assert_eq!(
            message_for(&plain, "", false),
            message_of(SecretsClass::Vpn)
        );
        assert_eq!(
            message_for(&SecretsKind::WifiPsk, "Cafe", true),
            RETRY_MESSAGE
        );

        let host = host();
        let field = SecretField {
            key: "password".into(),
            label: "Password".into(),
            secret: true,
            initial: String::new(),
        };
        let request = SecretsRequest::headless("Office VPN", "", token, vec![field]);
        let dialog = dialog(&host, request);
        assert_eq!(dialog.card.title.get(), "Office VPN");
        assert_eq!(dialog.card.icon.get(), "vpn_key");
        assert_eq!(
            dialog.card.message.get(),
            "Enter the one-time token\nAsk the helpdesk"
        );
    }

    #[test]
    fn a_wifi_password() {
        let captured = capture_logs();
        let host = host();
        let request =
            SecretsRequest::headless("Cafe profile", "Cafe", SecretsKind::WifiPsk, vec![psk()]);
        let dialog = dialog(&host, request);
        assert_eq!(dialog.card.icon.get(), "wifi_password");
        assert_eq!(dialog.card.title.get(), "Cafe");
        assert_eq!(
            dialog.card.message.get(),
            "Enter the password for this network"
        );
        assert_eq!(
            dialog.card.message_color.get(),
            host.shell.theme.surface_variant_text.get()
        );
        assert_eq!(dialog.fields.len(), 1);
        assert_eq!(dialog.fields[0].placeholder.get(), "Password");
        assert!(dialog.fields[0].secret.get());
        assert!(dialog.fields[0].input.item.active_focus().get());
        let buttons = dialog.card.buttons.get();
        assert_eq!(buttons[0], DialogButton::new("Cancel", true, false));
        assert_eq!(buttons[1], DialogButton::new("Connect", false, true));
        type_text(&host.window, MADE_UP, 1400);
        assert!(dialog.card.buttons.get()[1].enabled);
        let ended = Rc::new(Cell::new(0));
        {
            let ended = ended.clone();
            dialog
                .ended
                .connect(move |_| ended.set(ended.get() + 1))
                .detach();
        }
        host.window.press_key(Keysym::RETURN, 0, None, ms(1800));
        assert_eq!(dialog.request.recorded(), ["respond psk"]);
        assert_eq!(ended.get(), 1);
        run_for(200);
        assert!(dialog.window.is_closed());
        assert_not_logged(captured, MADE_UP);
    }

    #[test]
    fn asked_again_and_withdrawn() {
        let host = host();
        let mut fields = vec![
            SecretField {
                key: "identity".into(),
                label: "Identity".into(),
                secret: false,
                initial: "tester".into(),
            },
            SecretField {
                key: "password".into(),
                label: "Password".into(),
                secret: true,
                initial: String::new(),
            },
        ];
        let request = SecretsRequest::headless(
            "Office",
            "",
            SecretsKind::Enterprise,
            std::mem::take(&mut fields),
        );
        let dialog = dialog(&host, request);
        // No SSID: the connection's name; "other" for wired 802.1X.
        assert_eq!(dialog.card.title.get(), "Office");
        assert_eq!(dialog.card.icon.get(), "lock");
        assert_eq!(dialog.fields[0].input.text.get(), "tester");
        assert!(!dialog.fields[0].secret.get());
        // Connect needs every secret field: the identity has text, the password not yet.
        assert!(!dialog.card.buttons.get()[1].enabled);
        // Enter in the first field moves to the next.
        host.window.press_key(Keysym::RETURN, 0, None, ms(1400));
        assert!(dialog.fields[1].input.item.active_focus().get());
        // Withdrawn: the dialog ends without an answer.
        dialog.request.cancelled.emit(());
        assert!(dialog.is_done());
        assert!(dialog.request.recorded().is_empty());

        // `request_new`: the retry message in the error colour.
        let host = self::host();
        let mut request =
            SecretsRequest::headless("Cafe", "Cafe", SecretsKind::WifiPsk, vec![psk()]);
        Rc::get_mut(&mut request)
            .expect("the only handle")
            .request_new = true;
        let dialog = self::dialog(&host, request);
        assert_eq!(
            dialog.card.message.get(),
            "The password did not work. Enter it again."
        );
        assert_eq!(
            dialog.card.message_color.get(),
            host.shell.theme.error.get()
        );
        // Escape cancels.
        host.window.press_key(Keysym::ESCAPE, 0, None, ms(1400));
        assert_eq!(dialog.request.recorded(), ["cancel"]);
        assert!(dialog.is_done());
    }
}
