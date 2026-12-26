// hyper-shell, no QML counterpart: BlueZ's pairing dialog (docs/SHELL.md, "Agents and dialogs"), in the words of
// Android's Bluetooth pairing dialog: the icon `bluetooth`, the heading "Pair with {device}?" (`AuthorizeService`:
// "Allow {device} to connect?"), and by kind: the passkey in large digits with "Make sure it shows this passkey"
// (confirm) and "Pair"/"Cancel"; a field for the PIN or the 6-digit passkey with "Usually 0000 or 1234" (PIN) and
// "Pair"/"Cancel"; "Type {code} on {device}, then press Return or Enter" with the code in large digits (display) and
// "Cancel"; "Pair"/"Cancel" (authorize); "Allow"/"Deny" (service).
//
// The large digits are 32 dp `surfaceText`, a passkey printed `%06u`; while a passkey is typed on the other device,
// the digits typed so far are drawn in `primary`. A display question updated in place (`kind` changes) updates the
// dialog. The field's id for the on-screen keyboard is `pairing-pin:<screen>` or `pairing-passkey:<screen>`.
//
// Owner: p2-osd-power-tray-dialogs.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use hypertk::{HAlign, Item, Memo, Row, Signal, Subscription, Text};

use crate::context::Shell;
use crate::dialogs::dialog_card::{DialogButton, DialogCard};
use crate::dialogs::dialog_window::DialogWindow;
use crate::dialogs::password_field::PasswordField;
use crate::services::agents::{PairingKind, PairingRequest};
use crate::widgets::icon;

pub const ICON: &str = "bluetooth";

/// The heading for a question about `device`.
pub fn title_of(kind: &PairingKind, device: &str) -> String {
    match kind {
        PairingKind::AuthorizeService(_) => format!("Allow {device} to connect?"),
        _ => format!("Pair with {device}?"),
    }
}

/// The message for a question about `device`.
pub fn message_of(kind: &PairingKind, device: &str) -> String {
    match kind {
        PairingKind::ConfirmPasskey(_) => "Make sure it shows this passkey".to_owned(),
        PairingKind::RequestPinCode => "Usually 0000 or 1234".to_owned(),
        PairingKind::DisplayPasskey { passkey, .. } => {
            format!(
                "Type {} on {device}, then press Return or Enter",
                passkey_text(*passkey)
            )
        }
        PairingKind::DisplayPinCode(pin) => {
            format!("Type {pin} on {device}, then press Return or Enter")
        }
        PairingKind::RequestPasskey | PairingKind::Authorize | PairingKind::AuthorizeService(_) => {
            String::new()
        }
    }
}

/// The buttons of a question (the confirming one is the default).
pub fn buttons_of(kind: &PairingKind, field_filled: bool) -> Vec<DialogButton> {
    match kind {
        PairingKind::ConfirmPasskey(_) | PairingKind::Authorize => vec![
            DialogButton::new("Cancel", true, false),
            DialogButton::new("Pair", true, true),
        ],
        PairingKind::RequestPinCode | PairingKind::RequestPasskey => vec![
            DialogButton::new("Cancel", true, false),
            DialogButton::new("Pair", field_filled, true),
        ],
        PairingKind::DisplayPasskey { .. } | PairingKind::DisplayPinCode(_) => {
            vec![DialogButton::new("Cancel", true, false)]
        }
        PairingKind::AuthorizeService(_) => vec![
            DialogButton::new("Deny", true, false),
            DialogButton::new("Allow", true, true),
        ],
    }
}

/// A passkey as six digits (`%06u`).
pub fn passkey_text(passkey: u32) -> String {
    format!("{passkey:06}")
}

/// The code in large digits, split at the digits typed so far: (typed, rest).
pub fn code_parts(kind: &PairingKind) -> Option<(String, String)> {
    match kind {
        PairingKind::ConfirmPasskey(passkey) => Some((String::new(), passkey_text(*passkey))),
        PairingKind::DisplayPasskey { passkey, entered } => {
            let text = passkey_text(*passkey);
            let typed = usize::from(*entered).min(text.len());
            Some((text[..typed].to_owned(), text[typed..].to_owned()))
        }
        PairingKind::DisplayPinCode(pin) => Some((String::new(), pin.clone())),
        _ => None,
    }
}

/// One pairing question's dialog.
#[allow(
    dead_code,
    reason = "the QML file's properties (docs/SHELL.md section 22), read by its tests; the children live as long as it"
)]
pub struct PairingDialog {
    pub window: Rc<DialogWindow>,
    pub card: Rc<DialogCard>,
    /// The PIN or passkey field (`RequestPinCode`, `RequestPasskey`).
    pub field: Option<Rc<PasswordField>>,
    pub request: Rc<PairingRequest>,
    /// The dialog ended (answered, rejected, withdrawn): emitted once.
    pub ended: Signal<()>,
    /// The large digits: typed so far (`primary`) and the rest (`surfaceText`).
    pub code_typed: Text,
    pub code_rest: Text,
    done: Cell<bool>,
    _keep: RefCell<(Vec<Subscription>, Option<Item>, Option<Row>)>,
}

impl PairingDialog {
    pub fn new(
        shell: &Shell,
        screen: &str,
        request: Rc<PairingRequest>,
    ) -> Result<Rc<PairingDialog>, hypertk::Error> {
        let window = DialogWindow::new(shell, screen)?;
        Ok(PairingDialog::build(shell, window, request))
    }

    /// The dialog in a window made for it.
    pub(crate) fn build(
        shell: &Shell,
        window: Rc<DialogWindow>,
        request: Rc<PairingRequest>,
    ) -> Rc<PairingDialog> {
        let theme = shell.theme.clone();
        let profile = window.profile.clone();
        let card = DialogCard::new(shell, profile.clone());
        card.place_in(&window);
        card.icon.set(ICON.to_owned());
        let device = request.device_name.clone();
        {
            let (kind, device) = (request.kind.clone(), device.clone());
            card.title.bind(move || title_of(&kind.get(), &device));
        }
        {
            let (kind, device) = (request.kind.clone(), device.clone());
            card.message.bind(move || message_of(&kind.get(), &device));
        }

        // The code in large digits, centred.
        let code_box = Item::new();
        let code_row = Row::new();
        code_box.add_child(&code_row);
        {
            let (box_width, row_width) = (code_box.width.clone(), code_row.width.clone());
            code_row
                .x
                .bind(move || ((box_width.get() - row_width.get()) / 2.0).round());
        }
        {
            let height = code_row.implicit_height.clone();
            code_box.implicit_height.bind(move || height.get());
        }
        let digits = |color_primary: bool| {
            let text = icon::text(shell);
            code_row.add_child(&text);
            {
                let profile = profile.clone();
                text.font_size
                    .bind(move || icon::pixel_size(profile.dp(32.0)));
            }
            text.horizontal_alignment.set(HAlign::Center);
            let theme = theme.clone();
            text.color.bind(move || {
                if color_primary {
                    theme.primary.get()
                } else {
                    theme.surface_text.get()
                }
            });
            text
        };
        let code_typed = digits(true);
        let code_rest = digits(false);
        let parts = {
            let kind = request.kind.clone();
            Memo::new(move || code_parts(&kind.get()))
        };
        {
            let parts = parts.clone();
            code_typed
                .text
                .bind(move || parts.get().map(|parts| parts.0).unwrap_or_default());
        }
        {
            let parts = parts.clone();
            code_rest
                .text
                .bind(move || parts.get().map(|parts| parts.1).unwrap_or_default());
        }
        {
            let parts = parts.clone();
            code_box.visible.bind(move || parts.get().is_some());
        }

        let kind_now = request.kind.get_untracked();
        let field = match kind_now {
            PairingKind::RequestPinCode | PairingKind::RequestPasskey => {
                let passkey = kind_now == PairingKind::RequestPasskey;
                let field = PasswordField::new(
                    shell,
                    profile.clone(),
                    &format!(
                        "pairing-{}:{}",
                        if passkey { "passkey" } else { "pin" },
                        window.screen_name
                    ),
                );
                field.secret.set(false);
                if passkey {
                    field.digits.set(6);
                    field.placeholder.set("Passkey".to_owned());
                } else {
                    field.max_length.set(16);
                    field.placeholder.set("PIN".to_owned());
                }
                Some(field)
            }
            _ => None,
        };
        let mut items = vec![code_box.clone()];
        if let Some(field) = &field {
            items.push(field.item.clone());
        }
        card.set_content(&items, profile.dp(16.0));
        window.wants_keyboard.set(field.is_some());
        {
            let kind = request.kind.clone();
            let filled = field.as_ref().map(|field| field.filled.clone());
            card.buttons.bind(move || {
                let filled = filled.as_ref().is_some_and(|filled| filled.get());
                buttons_of(&kind.get(), filled)
            });
        }

        let dialog = Rc::new(PairingDialog {
            window,
            card,
            field,
            request,
            ended: Signal::new(),
            code_typed,
            code_rest,
            done: Cell::new(false),
            _keep: RefCell::new((Vec::new(), Some(code_box), Some(code_row))),
        });
        dialog.wire();
        match &dialog.field {
            Some(field) => field.focus(),
            None => dialog.card.item.force_active_focus(),
        }
        dialog
    }

    fn wire(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        {
            let weak = weak.clone();
            self.card
                .button_clicked
                .connect(move |&index| {
                    let Some(dialog) = weak.upgrade() else {
                        return;
                    };
                    let count = dialog.card.buttons.get_untracked().len();
                    if index + 1 == count && count > 1 {
                        dialog.accept();
                    } else {
                        dialog.reject();
                    }
                })
                .detach();
        }
        if let Some(field) = &self.field {
            let weak = weak.clone();
            field
                .accepted
                .connect(move |_| {
                    if let Some(dialog) = weak.upgrade() {
                        dialog.accept();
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
                        dialog.reject();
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
                        && !dialog
                            .field
                            .as_ref()
                            .is_some_and(|field| field.filled.get_untracked())
                    {
                        dialog.reject();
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
    }

    /// The confirming button (Pair, Allow; the field's value).
    pub fn accept(&self) {
        if self.done.get() {
            return;
        }
        match self.request.kind.get_untracked() {
            PairingKind::RequestPinCode => {
                let Some(field) = &self.field else {
                    return;
                };
                if !field.filled.get_untracked() {
                    return;
                }
                self.request.respond_pin(field.take());
            }
            PairingKind::RequestPasskey => {
                let Some(field) = &self.field else {
                    return;
                };
                if !field.filled.get_untracked() {
                    return;
                }
                let typed = field.take();
                let Ok(passkey) = typed.expose().parse::<u32>() else {
                    return;
                };
                if passkey > 999_999 {
                    return;
                }
                self.request.respond_passkey(passkey);
            }
            _ => self.request.accept(),
        }
        self.end();
    }

    /// Cancel, Deny.
    pub fn reject(&self) {
        if self.done.get() {
            return;
        }
        if let Some(field) = &self.field {
            field.clear();
        }
        self.request.reject();
        self.end();
    }

    fn end(&self) {
        if self.done.replace(true) {
            return;
        }
        if let Some(field) = &self.field {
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
            self.reject();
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

    fn dialog(host: &Host, kind: PairingKind) -> Rc<PairingDialog> {
        let request = PairingRequest::headless("Headphones", "00:11:22:33:44:55", kind);
        let dialog = PairingDialog::build(&host.shell, host.dialog_window(), request);
        host.frame(1000);
        host.frame(1300);
        dialog
    }

    fn labels(dialog: &PairingDialog) -> Vec<(String, bool, bool)> {
        dialog
            .card
            .buttons
            .get()
            .into_iter()
            .map(|button| (button.label, button.enabled, button.default))
            .collect()
    }

    fn button(label: &str, enabled: bool, default: bool) -> (String, bool, bool) {
        (label.to_owned(), enabled, default)
    }

    #[test]
    fn texts_of_every_kind() {
        assert_eq!(passkey_text(42), "000042");
        assert_eq!(passkey_text(123456), "123456");
        assert_eq!(
            title_of(&PairingKind::Authorize, "Mouse"),
            "Pair with Mouse?"
        );
        assert_eq!(
            title_of(
                &PairingKind::AuthorizeService("0000110b-0000-1000-8000-00805f9b34fb".into()),
                "Mouse"
            ),
            "Allow Mouse to connect?"
        );
        assert_eq!(
            message_of(&PairingKind::ConfirmPasskey(7), "Mouse"),
            "Make sure it shows this passkey"
        );
        assert_eq!(
            message_of(&PairingKind::RequestPinCode, "Mouse"),
            "Usually 0000 or 1234"
        );
        assert_eq!(
            message_of(
                &PairingKind::DisplayPasskey {
                    passkey: 5,
                    entered: 0
                },
                "Keyboard"
            ),
            "Type 000005 on Keyboard, then press Return or Enter"
        );
        assert_eq!(
            message_of(&PairingKind::DisplayPinCode("4321".into()), "Keyboard"),
            "Type 4321 on Keyboard, then press Return or Enter"
        );
        assert_eq!(message_of(&PairingKind::Authorize, "Mouse"), "");
        assert_eq!(
            code_parts(&PairingKind::DisplayPasskey {
                passkey: 123456,
                entered: 2
            }),
            Some(("12".into(), "3456".into()))
        );
        assert_eq!(
            code_parts(&PairingKind::ConfirmPasskey(9)),
            Some((String::new(), "000009".into()))
        );
        assert_eq!(code_parts(&PairingKind::RequestPasskey), None);
    }

    #[test]
    fn confirm_the_passkey() {
        let host = host();
        let dialog = dialog(&host, PairingKind::ConfirmPasskey(12345));
        assert_eq!(dialog.card.icon.get(), "bluetooth");
        assert_eq!(dialog.card.title.get(), "Pair with Headphones?");
        assert_eq!(dialog.card.message.get(), "Make sure it shows this passkey");
        assert_eq!(dialog.code_rest.text.get(), "012345");
        assert_eq!(dialog.code_typed.text.get(), "");
        assert_eq!(
            dialog.code_rest.font_size.get(),
            icon::pixel_size(host.profile.dp(32.0))
        );
        assert_eq!(
            dialog.code_rest.color.get(),
            host.shell.theme.surface_text.get()
        );
        assert!(dialog.field.is_none());
        assert!(!dialog.window.wants_keyboard.get());
        assert_eq!(
            labels(&dialog),
            [button("Cancel", true, false), button("Pair", true, true)]
        );
        // Enter: the default button, Pair.
        host.window.press_key(Keysym::RETURN, 0, None, ms(1400));
        assert_eq!(dialog.request.recorded(), ["accept"]);
        assert!(dialog.is_done());
    }

    #[test]
    fn a_pin_and_a_passkey() {
        let captured = capture_logs();
        let host = host();
        let dialog = dialog(&host, PairingKind::RequestPinCode);
        let field = dialog.field.clone().expect("a field");
        assert_eq!(field.placeholder.get(), "PIN");
        assert!(!field.secret.get());
        assert!(dialog.window.wants_keyboard.get());
        assert_eq!(
            labels(&dialog),
            [button("Cancel", true, false), button("Pair", false, true)]
        );
        type_text(&host.window, "8642", 1400);
        assert_eq!(labels(&dialog)[1], button("Pair", true, true));
        host.window.press_key(Keysym::RETURN, 0, None, ms(1600));
        assert_eq!(dialog.request.recorded(), ["pin"]);
        assert!(dialog.is_done());
        assert_not_logged(captured, "8642");

        let host = self::host();
        let dialog = self::dialog(&host, PairingKind::RequestPasskey);
        let field = dialog.field.clone().expect("a field");
        assert_eq!(field.digits.get(), 6);
        type_text(&host.window, "12x3456789", 1400);
        assert_eq!(field.input.text.get(), "123456");
        dialog.accept();
        assert_eq!(dialog.request.recorded(), ["passkey"]);
    }

    #[test]
    fn display_service_and_cancel() {
        let host = host();
        let dialog = dialog(
            &host,
            PairingKind::DisplayPasskey {
                passkey: 987654,
                entered: 0,
            },
        );
        assert_eq!(
            dialog.card.message.get(),
            "Type 987654 on Headphones, then press Return or Enter"
        );
        assert_eq!(labels(&dialog), [button("Cancel", true, false)]);
        // Typed digits in place: the first ones in primary.
        dialog.request.kind.set(PairingKind::DisplayPasskey {
            passkey: 987654,
            entered: 3,
        });
        assert_eq!(dialog.code_typed.text.get(), "987");
        assert_eq!(
            dialog.code_typed.color.get(),
            host.shell.theme.primary.get()
        );
        assert_eq!(dialog.code_rest.text.get(), "654");
        // Enter does nothing (no default button); Escape cancels the pairing.
        host.window.press_key(Keysym::RETURN, 0, None, ms(1400));
        assert!(dialog.request.recorded().is_empty());
        host.window.press_key(Keysym::ESCAPE, 0, None, ms(1500));
        assert_eq!(dialog.request.recorded(), ["reject"]);

        let host = self::host();
        let dialog = self::dialog(&host, PairingKind::AuthorizeService("0000110b".into()));
        assert_eq!(dialog.card.title.get(), "Allow Headphones to connect?");
        assert_eq!(
            labels(&dialog),
            [button("Deny", true, false), button("Allow", true, true)]
        );
        dialog.card.button_clicked.emit(0);
        assert_eq!(dialog.request.recorded(), ["reject"]);

        let host = self::host();
        let dialog = self::dialog(&host, PairingKind::Authorize);
        assert_eq!(
            labels(&dialog),
            [button("Cancel", true, false), button("Pair", true, true)]
        );
        // BlueZ withdraws it: the dialog ends without an answer.
        dialog.request.cancelled.emit(());
        assert!(dialog.is_done());
        run_for(200);
        assert!(dialog.window.is_closed());
        assert!(dialog.request.recorded().is_empty());
    }
}
