// hyper-shell, no QML counterpart: polkit's authentication dialog (docs/SHELL.md, "Agents and dialogs"): the icon
// `lock`, the heading "Authentication required", the action's message, the identity (a row that opens the identities in
// the item menu when there are several), the helper's prompt over a field (secret unless the prompt echoes), PAM's info
// and error lines (`error` in `Theme.error`), the buttons "Cancel" and "Authenticate" (disabled while busy or empty). A
// wrong password: the error line, the field cleared and focused again.
//
// The dialog ends when the request does (`finished`), or at once when the user cancels; an answer keeps it up until
// the helper's verdict (a wrong one asks again). The field's id for the on-screen keyboard is
// `polkit-password:<screen>`.
//
// Owner: p2-osd-power-tray-dialogs.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use hyper_shell_logic::geometry::Rect;
use hypertk::core::geom::Point;
use hypertk::input::CursorShape;
use hypertk::text::{Elide, Wrap};
use hypertk::{HoverHandler, Item, Memo, Signal, Subscription, TapHandler, Text};

use crate::context::Shell;
use crate::dialogs::dialog_card::{DialogButton, DialogCard};
use crate::dialogs::dialog_window::DialogWindow;
use crate::dialogs::password_field::PasswordField;
use crate::services::agents::PolkitRequest;
use crate::widgets::icon::{self, Icon};
use crate::widgets::item_menu::{ItemMenu, MenuAction};

/// The dialog's texts.
pub const ICON: &str = "lock";
pub const TITLE: &str = "Authentication required";
pub const PLACEHOLDER: &str = "Password";
pub const CANCEL: &str = "Cancel";
pub const AUTHENTICATE: &str = "Authenticate";

/// One polkit request's dialog.
#[allow(
    dead_code,
    reason = "the QML file's properties (docs/SHELL.md section 22), read by its tests; the children live as long as it"
)]
pub struct PolkitDialog {
    pub window: Rc<DialogWindow>,
    pub card: Rc<DialogCard>,
    pub field: Rc<PasswordField>,
    pub request: Rc<PolkitRequest>,
    /// The dialog ended (the request finished, or the user cancelled it): emitted once.
    pub ended: Signal<()>,
    /// The identity's row (its display name, and the menu's arrow when there are several).
    pub identity_text: Text,
    /// The prompt's text over the field.
    pub prompt_text: Text,
    /// PAM's informational line.
    pub info_text: Text,
    /// The error line.
    pub error_text: Text,
    menu: Rc<ItemMenu>,
    identity_row: Item,
    done: Cell<bool>,
    _parts: RefCell<Vec<Subscription>>,
    _keep: (Rc<Icon>, TapHandler, HoverHandler),
}

impl PolkitDialog {
    /// Shows the request on a screen; the dialog closes itself when the request ends.
    pub fn new(
        shell: &Shell,
        screen: &str,
        request: Rc<PolkitRequest>,
    ) -> Result<Rc<PolkitDialog>, hypertk::Error> {
        let window = DialogWindow::new(shell, screen)?;
        Ok(PolkitDialog::build(shell, window, request))
    }

    /// The dialog in a window made for it.
    pub(crate) fn build(
        shell: &Shell,
        window: Rc<DialogWindow>,
        request: Rc<PolkitRequest>,
    ) -> Rc<PolkitDialog> {
        let theme = shell.theme.clone();
        let profile = window.profile.clone();
        let card = DialogCard::new(shell, profile.clone());
        card.place_in(&window);
        card.icon.set(ICON.to_owned());
        card.title.set(TITLE.to_owned());
        card.message.set(request.message.clone());

        let text = |size: f64| {
            let text = icon::text(shell);
            text.wrap_mode.set(Wrap::WordOrAnywhere);
            let profile = profile.clone();
            text.font_size
                .bind(move || icon::pixel_size(profile.dp(size)));
            text
        };

        // The identity: its display name; with several, a row that opens them in the item menu.
        let several = request.identities.len() > 1;
        let identity_row = Item::new();
        {
            let profile = profile.clone();
            identity_row
                .implicit_height
                .bind(move || profile.dp(40.0) as f32);
        }
        identity_row.visible.set(!request.identities.is_empty());
        let identity_text = text(14.0);
        identity_row.add_child(&identity_text);
        identity_text.wrap_mode.set(Wrap::NoWrap);
        identity_text.elide.set(Elide::End);
        identity_text
            .anchors()
            .vertical_center(Some(identity_row.vertical_center()));
        {
            let theme = theme.clone();
            identity_text.color.bind(move || theme.surface_text.get());
        }
        identity_text.font_weight.set(icon::MEDIUM);
        {
            let (identity, identities) = (request.identity.clone(), request.identities.clone());
            identity_text.text.bind(move || {
                identities
                    .get(identity.get())
                    .map(|identity| identity.display_name.clone())
                    .unwrap_or_default()
            });
        }
        let arrow = Icon::new(shell);
        identity_row.add_child(&arrow.item);
        arrow.name.set("arrow_drop_down".to_owned());
        arrow.item.visible.set(several);
        {
            let profile = profile.clone();
            arrow.size.bind(move || profile.dp(24.0));
        }
        {
            let theme = theme.clone();
            arrow.color.bind(move || theme.surface_variant_text.get());
        }
        arrow
            .item
            .anchors()
            .vertical_center(Some(identity_row.vertical_center()));
        {
            let (text_width, profile, row_width, arrow_width) = (
                identity_text.implicit_width.clone(),
                profile.clone(),
                identity_row.width.clone(),
                arrow.item.width.clone(),
            );
            identity_text.width.bind(move || {
                let room = row_width.get() - arrow_width.get() - profile.dp(4.0) as f32;
                text_width.get().min(room.max(0.0))
            });
        }
        {
            let (text_width, profile) = (identity_text.width.clone(), profile.clone());
            arrow
                .item
                .x
                .bind(move || text_width.get() + profile.dp(4.0) as f32);
        }
        let identity_tap = TapHandler::new(&identity_row);
        identity_tap.enabled.set(several);
        let identity_hover = HoverHandler::new(&identity_row);
        identity_hover.enabled.set(several);
        identity_hover.cursor_shape.set(Some(CursorShape::Pointer));

        let prompt_text = text(14.0);
        {
            let theme = theme.clone();
            prompt_text.color.bind(move || theme.surface_text.get());
        }
        {
            let prompt = request.prompt.clone();
            prompt_text.text.bind(move || {
                prompt
                    .get()
                    .map(|prompt| prompt.text.trim().to_owned())
                    .unwrap_or_default()
            });
        }
        {
            let content = prompt_text.text.clone();
            prompt_text
                .visible
                .bind(move || content.with(|text| !text.is_empty()));
        }

        let field = PasswordField::new(
            shell,
            profile.clone(),
            &format!("polkit-password:{}", window.screen_name),
        );
        field.placeholder.set(PLACEHOLDER.to_owned());
        {
            let prompt = request.prompt.clone();
            field
                .secret
                .bind(move || prompt.get().is_none_or(|prompt| !prompt.echo));
        }
        {
            let error = request.error.clone();
            field
                .error
                .bind(move || error.with(|error| !error.is_empty()));
        }
        window.wants_keyboard.set(true);

        let info_text = text(14.0);
        {
            let theme = theme.clone();
            info_text
                .color
                .bind(move || theme.surface_variant_text.get());
        }
        {
            let info = request.info.clone();
            info_text.text.bind(move || info.get());
        }
        {
            let info = request.info.clone();
            info_text
                .visible
                .bind(move || info.with(|info| !info.is_empty()));
        }
        let error_text = text(14.0);
        {
            let theme = theme.clone();
            error_text.color.bind(move || theme.error.get());
        }
        {
            let error = request.error.clone();
            error_text.text.bind(move || error.get());
        }
        {
            let error = request.error.clone();
            error_text
                .visible
                .bind(move || error.with(|error| !error.is_empty()));
        }
        {
            let profile = profile.clone();
            let gap = profile.dp(8.0);
            card.set_content(
                &[
                    identity_row.clone(),
                    prompt_text.item.clone(),
                    field.item.clone(),
                    info_text.item.clone(),
                    error_text.item.clone(),
                ],
                gap,
            );
        }

        let can_submit = {
            let (busy, filled, prompt) = (
                request.busy.clone(),
                field.filled.clone(),
                request.prompt.clone(),
            );
            Memo::new(move || !busy.get() && filled.get() && prompt.with(Option::is_some))
        };
        {
            let can_submit = can_submit.clone();
            card.buttons.bind(move || {
                vec![
                    DialogButton::new(CANCEL, true, false),
                    DialogButton::new(AUTHENTICATE, can_submit.get(), true),
                ]
            });
        }

        let menu = ItemMenu::new(shell, profile.clone());
        window.root.add_child(&menu.item);
        menu.item.anchors().fill(Some(&window.root));

        let dialog = Rc::new(PolkitDialog {
            window,
            card,
            field,
            request,
            ended: Signal::new(),
            identity_text,
            prompt_text,
            info_text,
            error_text,
            menu,
            identity_row,
            done: Cell::new(false),
            _parts: RefCell::new(Vec::new()),
            _keep: (arrow, identity_tap.clone(), identity_hover),
        });
        dialog.wire(&identity_tap);
        dialog.field.focus();
        dialog
    }

    fn wire(self: &Rc<Self>, identity_tap: &TapHandler) {
        let mut subscriptions = Vec::new();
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
        {
            let weak = weak.clone();
            self.field
                .accepted
                .connect(move |_| {
                    if let Some(dialog) = weak.upgrade() {
                        dialog.submit();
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
                        && !dialog.field.filled.get_untracked()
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
        // A wrong answer: the field cleared and focused again for the next try.
        {
            let weak = weak.clone();
            subscriptions.push(self.request.error.on_change(move |error| {
                if let Some(dialog) = weak.upgrade()
                    && !error.is_empty()
                {
                    dialog.field.clear();
                    dialog.field.focus();
                }
            }));
        }
        {
            let weak = weak.clone();
            subscriptions.push(self.request.prompt.on_change(move |prompt| {
                if let Some(dialog) = weak.upgrade()
                    && prompt.is_some()
                {
                    dialog.field.focus();
                }
            }));
        }
        {
            let weak = weak.clone();
            self.request
                .finished
                .connect(move |_| {
                    if let Some(dialog) = weak.upgrade() {
                        dialog.end();
                    }
                })
                .detach();
        }
        // The identities in the item menu.
        {
            let weak = weak.clone();
            identity_tap
                .tapped
                .connect(move |_| {
                    if let Some(dialog) = weak.upgrade() {
                        dialog.open_identities();
                    }
                })
                .detach();
        }
        {
            let menu = Rc::downgrade(&self.menu);
            self.menu
                .item
                .on_key(move |event| menu.upgrade().is_some_and(|menu| menu.handle_key(event)))
                .detach();
        }
        {
            let weak = weak.clone();
            self.menu
                .closed
                .connect(move |_| {
                    if let Some(dialog) = weak.upgrade() {
                        dialog.field.focus();
                    }
                })
                .detach();
        }
        self._parts.borrow_mut().extend(subscriptions);
    }

    /// Opens the identities in the item menu, under the identity's row.
    pub fn open_identities(self: &Rc<Self>) {
        if self.request.identities.len() < 2 || self.done.get() {
            return;
        }
        let actions = self
            .request
            .identities
            .iter()
            .enumerate()
            .map(|(index, identity)| {
                let weak = Rc::downgrade(self);
                MenuAction {
                    label: identity.display_name.clone(),
                    icon: if index == self.request.identity.get_untracked() {
                        "check".to_owned()
                    } else {
                        "person".to_owned()
                    },
                    icon_name: String::new(),
                    icon_source: String::new(),
                    launches: false,
                    run: Some(Rc::new(move || {
                        if let Some(dialog) = weak.upgrade() {
                            dialog.select_identity(index);
                        }
                    })),
                    context_run: None,
                    enabled: true,
                    separator: false,
                    submenu: false,
                }
            })
            .collect();
        let row = &self.identity_row;
        let top_left = row.map_to_item(Point::new(0.0, 0.0), Some(&self.window.root));
        let rect = Rect::new(
            f64::from(top_left.x),
            f64::from(top_left.y),
            f64::from(row.width.get_untracked()),
            f64::from(row.height.get_untracked()),
        );
        self.menu.open(actions, rect, false);
        self.menu.item.force_active_focus();
    }

    /// Authenticates as another identity (a new conversation).
    pub fn select_identity(&self, index: usize) {
        if self.done.get() || index >= self.request.identities.len() {
            return;
        }
        self.field.clear();
        self.request.select_identity(index);
    }

    /// The identity menu (tests).
    #[cfg(test)]
    pub(crate) fn menu(&self) -> &Rc<ItemMenu> {
        &self.menu
    }

    /// "Authenticate" (Enter): the field's text to the request.
    pub fn submit(&self) {
        if self.done.get()
            || self.request.busy.get_untracked()
            || !self.field.filled.get_untracked()
            || self.request.prompt.with(Option::is_none)
        {
            return;
        }
        self.request.respond(self.field.take());
    }

    /// "Cancel" (Escape, a press outside without typed text).
    pub fn cancel(&self) {
        if self.done.get() {
            return;
        }
        self.field.clear();
        self.request.cancel();
        self.end();
    }

    /// The request ended: the dialog fades out and says so.
    fn end(&self) {
        if self.done.replace(true) {
            return;
        }
        self.field.clear();
        self.menu.close();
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
    use hypertk::core::geom::Point;
    use hypertk::input::{DeviceClass, Keysym, MotionAction};

    use super::*;
    use crate::dialogs::dialogs::test_support::{
        Host, assert_not_logged, capture_logs, host, ms, run_for, type_text,
    };
    use crate::services::agents::{IdentityKind, PolkitIdentity, PolkitOutcome, PolkitPrompt};

    const MADE_UP: &str = "made-up-polkit-pw";

    fn identity(uid: u32, name: &str, display: &str) -> PolkitIdentity {
        PolkitIdentity {
            kind: IdentityKind::UnixUser(uid),
            name: name.to_owned(),
            display_name: display.to_owned(),
        }
    }

    fn dialog(host: &Host, identities: Vec<PolkitIdentity>) -> Rc<PolkitDialog> {
        let request = PolkitRequest::headless(
            "org.example.test",
            "Authentication is needed to run a test",
            "",
            identities,
        );
        request.prompt.set(Some(PolkitPrompt {
            text: "Password: ".into(),
            echo: false,
        }));
        let dialog = PolkitDialog::build(&host.shell, host.dialog_window(), request);
        host.frame(1000);
        host.frame(1300);
        dialog
    }

    #[test]
    fn texts_field_and_buttons() {
        let host = host();
        let dialog = dialog(&host, vec![identity(1000, "tester", "Test User")]);
        assert_eq!(dialog.card.icon.get(), "lock");
        assert_eq!(dialog.card.title.get(), "Authentication required");
        assert_eq!(
            dialog.card.message.get(),
            "Authentication is needed to run a test"
        );
        assert_eq!(dialog.identity_text.text.get(), "Test User");
        assert_eq!(dialog.prompt_text.text.get(), "Password:");
        assert!(dialog.prompt_text.visible.get());
        assert_eq!(dialog.field.placeholder.get(), "Password");
        assert!(dialog.field.secret.get());
        assert!(dialog.window.wants_keyboard.get());
        // The field has the focus; Authenticate is the default, disabled while the field is empty.
        assert!(dialog.field.input.item.active_focus().get());
        let buttons = dialog.card.buttons.get();
        assert_eq!(buttons[0], DialogButton::new("Cancel", true, false));
        assert_eq!(buttons[1], DialogButton::new("Authenticate", false, true));
        type_text(&host.window, "x", 1400);
        assert!(dialog.card.buttons.get()[1].enabled);
        dialog.request.busy.set(true);
        assert!(!dialog.card.buttons.get()[1].enabled);
        dialog.request.busy.set(false);
        // An echoing prompt shows the text.
        dialog.request.prompt.set(Some(PolkitPrompt {
            text: "Name: ".into(),
            echo: true,
        }));
        assert!(!dialog.field.secret.get());
        // Info and error lines.
        assert!(!dialog.info_text.visible.get());
        dialog.request.info.set("Welcome".into());
        assert!(dialog.info_text.visible.get());
        assert_eq!(
            dialog.info_text.color.get(),
            host.shell.theme.surface_variant_text.get()
        );
        assert_eq!(dialog.error_text.color.get(), host.shell.theme.error.get());
    }

    #[test]
    fn enter_answers_and_a_wrong_password_clears_the_field() {
        let captured = capture_logs();
        let host = host();
        let dialog = dialog(&host, vec![identity(1000, "tester", "Test User")]);
        let ended = Rc::new(Cell::new(0));
        {
            let ended = ended.clone();
            dialog
                .ended
                .connect(move |_| ended.set(ended.get() + 1))
                .detach();
        }
        type_text(&host.window, MADE_UP, 1400);
        host.window.press_key(Keysym::RETURN, 0, None, ms(1800));
        // The answer went in one move; the field is empty; the request's record never has the value.
        assert_eq!(dialog.request.recorded(), ["respond"]);
        assert_eq!(dialog.field.input.text.get(), "");
        // The helper said no: the error line, the field cleared and focused again, the dialog still up.
        type_text(&host.window, "typo", 1900);
        dialog.request.error.set("Authentication failed".into());
        dialog.request.busy.set(false);
        dialog.request.prompt.set(Some(PolkitPrompt {
            text: "Password: ".into(),
            echo: false,
        }));
        assert_eq!(dialog.field.input.text.get(), "");
        assert!(dialog.field.error.get());
        assert!(dialog.error_text.visible.get());
        assert!(dialog.field.input.item.active_focus().get());
        assert_eq!(ended.get(), 0);
        // The second answer, then the verdict: the dialog ends.
        type_text(&host.window, MADE_UP, 2000);
        dialog.submit();
        assert_eq!(dialog.request.recorded(), ["respond"]);
        dialog.request.finish(PolkitOutcome::Authenticated);
        assert_eq!(ended.get(), 1);
        assert!(dialog.is_done());
        run_for(200);
        assert!(dialog.window.is_closed());
        // The state never has the text; no log line has it.
        assert_not_logged(captured, MADE_UP);
        assert!(!format!("{:?}", dialog.card.buttons.get()).contains(MADE_UP));
    }

    #[test]
    fn escape_and_the_scrim_cancel() {
        let host = host();
        let dialog = dialog(&host, vec![identity(1000, "tester", "Test User")]);
        host.window.press_key(Keysym::ESCAPE, 0, None, ms(1400));
        assert_eq!(dialog.request.recorded(), ["cancel"]);
        assert!(dialog.is_done());

        let host = self::host();
        let dialog = self::dialog(&host, vec![identity(1000, "tester", "Test User")]);
        // A press on the scrim with text typed keeps the dialog; without, it cancels.
        type_text(&host.window, "a", 1400);
        let outside = Point::new(5.0, 5.0);
        host.window
            .motion(MotionAction::Down, DeviceClass::Mouse, outside, ms(1500));
        host.window
            .motion(MotionAction::Up, DeviceClass::Mouse, outside, ms(1550));
        assert!(!dialog.is_done());
        dialog.field.clear();
        host.window
            .motion(MotionAction::Down, DeviceClass::Mouse, outside, ms(1700));
        host.window
            .motion(MotionAction::Up, DeviceClass::Mouse, outside, ms(1750));
        assert!(dialog.is_done());
        assert_eq!(dialog.request.recorded(), ["cancel"]);
        // The Cancel button.
        let host = self::host();
        let dialog = self::dialog(&host, vec![identity(1000, "tester", "Test User")]);
        dialog.card.button_clicked.emit(0);
        assert_eq!(dialog.request.recorded(), ["cancel"]);
    }

    #[test]
    fn several_identities_open_the_menu() {
        let host = host();
        let dialog = dialog(
            &host,
            vec![
                identity(1000, "tester", "Test User"),
                identity(0, "root", "root"),
            ],
        );
        dialog.open_identities();
        assert!(dialog.menu().opened.get());
        let actions = dialog.menu().actions.get();
        assert_eq!(actions.len(), 2);
        assert_eq!(actions[0].label, "Test User");
        assert_eq!(actions[1].label, "root");
        (actions[1].run.clone().unwrap())();
        assert_eq!(dialog.request.recorded(), ["select 1"]);
        // One identity: no menu.
        let host = self::host();
        let dialog = self::dialog(&host, vec![identity(1000, "tester", "Test User")]);
        dialog.open_identities();
        assert!(!dialog.menu().opened.get());
    }
}
