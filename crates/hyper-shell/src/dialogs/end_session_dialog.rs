// hyper-shell, no QML counterpart: the end-session dialog HyperDE asks for over org.hyperde.Shell.EndSessionDialog
// (docs/SHELL-P7.md section 8.2): log out, power off, restart or suspend, in the shell dialogs' card. It shows the
// action's heading and icon, a countdown while no inhibitor holds the action back, the inhibitors (application and
// reason, one line each) and the buttons Cancel and the action's own, the default one.
//
// The countdown ends in a confirmation when it runs out without inhibitors, as the interface's documentation says
// (data/org.hyperde.Shell.EndSessionDialog.xml); with inhibitors the dialog waits for the user. A second `open` of the
// service replaces the content (`EndSessionDialog::update`).
//
// Owner: shell-lock.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use hyperde_dbus::EndSessionAction;
use hypertk::{HAlign, Item, Memo, Prop, Signal, Subscription, Text};

use crate::context::Shell;
use crate::dialogs::dialog_card::{DialogButton, DialogCard};
use crate::dialogs::dialog_window::DialogWindow;
use crate::widgets::icon;

/// One inhibitor the dialog lists.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EndSessionInhibitor {
    /// The application's id (`firefox`).
    pub app: String,
    /// Why it holds the action back, for the user.
    pub reason: String,
}

/// What the dialog shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EndSessionRequest {
    pub action: EndSessionAction,
    /// The countdown, in seconds; 0 for none.
    pub seconds: u32,
    pub inhibitors: Vec<EndSessionInhibitor>,
}

/// How the dialog ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndSessionEnd {
    /// The user confirmed, or the countdown ran out without inhibitors.
    Confirmed(EndSessionAction),
    /// The user cancelled (Cancel, Escape, a press outside the card).
    Canceled,
}

/// The icon of an action (Material Symbols).
pub fn icon_of(action: EndSessionAction) -> &'static str {
    match action {
        EndSessionAction::Logout => "logout",
        EndSessionAction::Shutdown => "power_settings_new",
        EndSessionAction::Reboot => "restart_alt",
        EndSessionAction::Suspend => "bedtime",
    }
}

/// The heading of an action.
pub fn title_of(action: EndSessionAction) -> &'static str {
    match action {
        EndSessionAction::Logout => "Log out?",
        EndSessionAction::Shutdown => "Power off?",
        EndSessionAction::Reboot => "Restart?",
        EndSessionAction::Suspend => "Suspend?",
    }
}

/// The confirming button's label.
pub fn confirm_label(action: EndSessionAction) -> &'static str {
    match action {
        EndSessionAction::Logout => "Log out",
        EndSessionAction::Shutdown => "Power off",
        EndSessionAction::Reboot => "Restart",
        EndSessionAction::Suspend => "Suspend",
    }
}

/// The message: the countdown while it runs and nothing holds the action back, else what the inhibitors mean.
pub fn message_of(action: EndSessionAction, remaining: u32, inhibitors: usize) -> String {
    if inhibitors > 0 {
        return if inhibitors == 1 {
            "An app asks you to wait:".to_owned()
        } else {
            "Some apps ask you to wait:".to_owned()
        };
    }
    if remaining == 0 {
        return String::new();
    }
    let what = match action {
        EndSessionAction::Logout => "Logging out",
        EndSessionAction::Shutdown => "Powering off",
        EndSessionAction::Reboot => "Restarting",
        EndSessionAction::Suspend => "Suspending",
    };
    let unit = if remaining == 1 { "second" } else { "seconds" };
    format!("{what} in {remaining} {unit}.")
}

/// The inhibitors as the list shows them, one line each.
pub fn list_text(inhibitors: &[EndSessionInhibitor]) -> String {
    inhibitors
        .iter()
        .map(
            |inhibitor| match (inhibitor.app.is_empty(), inhibitor.reason.is_empty()) {
                (false, false) => format!("{}: {}", inhibitor.app, inhibitor.reason),
                (false, true) => inhibitor.app.clone(),
                (true, false) => inhibitor.reason.clone(),
                (true, true) => "An app".to_owned(),
            },
        )
        .collect::<Vec<_>>()
        .join("\n")
}

/// The buttons: Cancel, then the action's own (the default).
pub fn buttons_of(action: EndSessionAction) -> Vec<DialogButton> {
    vec![
        DialogButton::new("Cancel", true, false),
        DialogButton::new(confirm_label(action), true, true),
    ]
}

/// The end-session dialog.
#[allow(
    dead_code,
    reason = "the members are the dialog's interface, read by its tests; the children live as long as it"
)]
pub struct EndSessionDialog {
    pub window: Rc<DialogWindow>,
    pub card: Rc<DialogCard>,
    /// What is asked.
    pub action: Prop<EndSessionAction>,
    /// The seconds left of the countdown (0: none, or run out).
    pub remaining: Prop<u32>,
    /// The inhibitors listed.
    pub inhibitors: Prop<Vec<EndSessionInhibitor>>,
    /// The dialog ended: emitted once.
    pub ended: Signal<EndSessionEnd>,
    /// The countdown's tick (one second; the tests make it shorter).
    pub(crate) timer: hypertk::Timer,
    list: Text,
    done: Cell<bool>,
    keep: RefCell<Keep>,
}

/// What the dialog keeps alive besides its members: its handlers, the list's box and the memo that shows it.
#[derive(Default)]
struct Keep {
    subscriptions: Vec<Subscription>,
    _list_box: Option<Item>,
    _any: Option<Memo<bool>>,
}

impl EndSessionDialog {
    /// On the named screen.
    pub fn new(
        shell: &Shell,
        screen: &str,
        request: EndSessionRequest,
    ) -> Result<Rc<EndSessionDialog>, hypertk::Error> {
        let window = DialogWindow::new(shell, screen)?;
        Ok(EndSessionDialog::build(shell, window, request))
    }

    /// The dialog in a window made for it.
    pub(crate) fn build(
        shell: &Shell,
        window: Rc<DialogWindow>,
        request: EndSessionRequest,
    ) -> Rc<EndSessionDialog> {
        let profile = window.profile.clone();
        let card = DialogCard::new(shell, profile.clone());
        card.place_in(&window);
        let action = Prop::new(request.action);
        let remaining = Prop::new(request.seconds);
        let inhibitors = Prop::new(request.inhibitors);
        {
            let action = action.clone();
            card.icon.bind(move || icon_of(action.get()).to_owned());
        }
        {
            let action = action.clone();
            card.title.bind(move || title_of(action.get()).to_owned());
        }
        {
            let (action, remaining, inhibitors) =
                (action.clone(), remaining.clone(), inhibitors.clone());
            card.message.bind(move || {
                message_of(
                    action.get(),
                    remaining.get(),
                    inhibitors.with(|list| list.len()),
                )
            });
        }
        {
            let action = action.clone();
            card.buttons.bind(move || buttons_of(action.get()));
        }

        // The inhibitors, one line each, in the card's content.
        let list = icon::text(shell);
        let list_box = Item::new();
        list_box.add_child(&list);
        {
            let box_width = list_box.width.clone();
            list.width.bind(move || box_width.get());
        }
        {
            let inhibitors = inhibitors.clone();
            list.text
                .bind(move || inhibitors.with(|list| list_text(list)));
        }
        {
            let profile = profile.clone();
            list.font_size
                .bind(move || icon::pixel_size(profile.dp(14.0)));
        }
        list.horizontal_alignment.set(HAlign::Start);
        {
            let theme = shell.theme.clone();
            list.color.bind(move || theme.surface_text.get());
        }
        {
            let height = list.implicit_height.clone();
            list_box.implicit_height.bind(move || height.get());
        }
        let any = {
            let inhibitors = inhibitors.clone();
            Memo::new(move || inhibitors.with(|list| !list.is_empty()))
        };
        {
            let any = any.clone();
            list_box.visible.bind(move || any.get());
        }
        card.set_content(std::slice::from_ref(&list_box), profile.dp(8.0));

        let timer = hypertk::Timer::with_interval(Duration::from_secs(1));
        timer.repeat.set(true);
        let dialog = Rc::new(EndSessionDialog {
            window,
            card,
            action,
            remaining,
            inhibitors,
            ended: Signal::new(),
            timer,
            list,
            done: Cell::new(false),
            keep: RefCell::new(Keep {
                subscriptions: Vec::new(),
                _list_box: Some(list_box),
                _any: Some(any),
            }),
        });
        dialog.wire();
        dialog.restart_countdown();
        dialog.card.item.force_active_focus();
        dialog
    }

    fn wire(self: &Rc<Self>) {
        let mut subscriptions = Vec::new();
        let weak = Rc::downgrade(self);
        {
            let weak = weak.clone();
            subscriptions.push(self.card.button_clicked.connect(move |&index| {
                let Some(dialog) = weak.upgrade() else {
                    return;
                };
                if index == 0 {
                    dialog.cancel();
                } else {
                    dialog.confirm();
                }
            }));
        }
        {
            let weak = weak.clone();
            subscriptions.push(self.window.escape_pressed.connect(move |_| {
                if let Some(dialog) = weak.upgrade() {
                    dialog.cancel();
                }
            }));
        }
        {
            let weak = weak.clone();
            subscriptions.push(self.window.outside_pressed.connect(move |_| {
                if let Some(dialog) = weak.upgrade() {
                    dialog.cancel();
                }
            }));
        }
        {
            let weak = weak.clone();
            subscriptions.push(self.timer.triggered.connect(move |_| {
                if let Some(dialog) = weak.upgrade() {
                    dialog.tick();
                }
            }));
        }
        {
            let card = Rc::downgrade(&self.card);
            self.card
                .item
                .on_key(move |event| card.upgrade().is_some_and(|card| card.handle_key(event)))
                .detach();
        }
        self.keep.borrow_mut().subscriptions = subscriptions;
    }

    /// The service opened the dialog again: the content is replaced and the countdown starts over.
    pub fn update(&self, request: EndSessionRequest) {
        if self.done.get() {
            return;
        }
        hypertk::batch(|| {
            self.action.set(request.action);
            self.remaining.set(request.seconds);
            self.inhibitors.set(request.inhibitors);
        });
        self.restart_countdown();
    }

    /// The countdown runs while there are seconds left and nothing holds the action back.
    fn restart_countdown(&self) {
        self.timer.stop();
        if self.remaining.get_untracked() > 0 && self.inhibitors.with(Vec::is_empty) {
            self.timer.start();
        }
    }

    fn tick(&self) {
        if self.done.get() {
            return;
        }
        if !self.inhibitors.with(Vec::is_empty) {
            // An inhibitor came in with an update: the dialog waits for the user.
            self.timer.stop();
            return;
        }
        let left = self.remaining.get_untracked().saturating_sub(1);
        self.remaining.set(left);
        if left == 0 {
            self.confirm();
        }
    }

    /// The action's button: confirmed.
    pub fn confirm(&self) {
        self.end(EndSessionEnd::Confirmed(self.action.get_untracked()));
    }

    /// Cancel, Escape, a press outside the card.
    pub fn cancel(&self) {
        self.end(EndSessionEnd::Canceled);
    }

    fn end(&self, how: EndSessionEnd) {
        if self.done.replace(true) {
            return;
        }
        self.timer.stop();
        self.window.dismiss();
        self.ended.emit(how);
    }

    /// Whether the dialog ended.
    #[cfg(test)]
    pub(crate) fn is_done(&self) -> bool {
        self.done.get()
    }

    /// The service closed it, or the shell goes: the window goes without an answer.
    pub fn close(&self) {
        self.done.set(true);
        self.timer.stop();
        self.window.close();
    }

    /// The inhibitors' text as the list shows it (tests).
    #[allow(dead_code, reason = "read by the dialog's tests")]
    pub(crate) fn list_shown(&self) -> String {
        self.list.text.get_untracked()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    use super::*;
    use crate::dialogs::dialogs::test_support::{host, run_for};

    fn request(action: EndSessionAction, seconds: u32, apps: &[(&str, &str)]) -> EndSessionRequest {
        EndSessionRequest {
            action,
            seconds,
            inhibitors: apps
                .iter()
                .map(|(app, reason)| EndSessionInhibitor {
                    app: (*app).to_owned(),
                    reason: (*reason).to_owned(),
                })
                .collect(),
        }
    }

    /// The dialog on a headless window, and what it ended with.
    fn shown(
        request: EndSessionRequest,
    ) -> (
        crate::dialogs::dialogs::test_support::Host,
        Rc<EndSessionDialog>,
        Rc<RefCell<Vec<EndSessionEnd>>>,
    ) {
        let host = host();
        let dialog = EndSessionDialog::build(&host.shell, host.dialog_window(), request);
        let ends = Rc::new(RefCell::new(Vec::new()));
        {
            let ends = ends.clone();
            dialog
                .ended
                .connect(move |end| ends.borrow_mut().push(*end))
                .detach();
        }
        (host, dialog, ends)
    }

    #[test]
    fn the_words_follow_the_action() {
        use EndSessionAction::*;
        assert_eq!(title_of(Logout), "Log out?");
        assert_eq!(title_of(Shutdown), "Power off?");
        assert_eq!(title_of(Reboot), "Restart?");
        assert_eq!(title_of(Suspend), "Suspend?");
        assert_eq!(confirm_label(Shutdown), "Power off");
        assert_eq!(icon_of(Reboot), "restart_alt");
        assert_eq!(message_of(Logout, 60, 0), "Logging out in 60 seconds.");
        assert_eq!(message_of(Reboot, 1, 0), "Restarting in 1 second.");
        assert_eq!(message_of(Shutdown, 0, 0), "");
        // Inhibitors replace the countdown.
        assert_eq!(message_of(Shutdown, 60, 1), "An app asks you to wait:");
        assert_eq!(message_of(Shutdown, 60, 2), "Some apps ask you to wait:");
        let list = list_text(&[
            EndSessionInhibitor {
                app: "firefox".into(),
                reason: "Downloading".into(),
            },
            EndSessionInhibitor {
                app: "editor".into(),
                reason: String::new(),
            },
            EndSessionInhibitor::default(),
        ]);
        assert_eq!(list, "firefox: Downloading\neditor\nAn app");
    }

    #[test]
    fn the_buttons_cancel_and_confirm() {
        let (_host, dialog, ends) = shown(request(EndSessionAction::Shutdown, 0, &[]));
        let buttons = dialog.card.buttons.get_untracked();
        assert_eq!(
            buttons.iter().map(|b| b.label.as_str()).collect::<Vec<_>>(),
            ["Cancel", "Power off"]
        );
        assert!(buttons[1].default);
        dialog.card.button_clicked.emit(1);
        assert_eq!(
            *ends.borrow(),
            [EndSessionEnd::Confirmed(EndSessionAction::Shutdown)]
        );
        // Once: a later cancel changes nothing.
        dialog.cancel();
        assert_eq!(ends.borrow().len(), 1);
        assert!(dialog.is_done());

        let (_host, dialog, ends) = shown(request(EndSessionAction::Logout, 0, &[]));
        dialog.card.button_clicked.emit(0);
        assert_eq!(*ends.borrow(), [EndSessionEnd::Canceled]);
        let (_host, dialog, ends) = shown(request(EndSessionAction::Logout, 0, &[]));
        dialog.window.escape_pressed.emit(());
        assert_eq!(*ends.borrow(), [EndSessionEnd::Canceled]);
        drop(dialog);
    }

    #[test]
    fn the_countdown_confirms_when_nothing_holds_the_action_back() {
        let (_host, dialog, ends) = shown(request(EndSessionAction::Reboot, 3, &[]));
        dialog.timer.interval.set(Duration::from_millis(20));
        dialog.timer.restart();
        assert_eq!(
            dialog.card.message.get_untracked(),
            "Restarting in 3 seconds."
        );
        run_for(400);
        assert_eq!(dialog.remaining.get_untracked(), 0);
        assert_eq!(
            *ends.borrow(),
            [EndSessionEnd::Confirmed(EndSessionAction::Reboot)]
        );
    }

    #[test]
    fn inhibitors_stop_the_countdown_and_are_listed() {
        let (_host, dialog, ends) = shown(request(
            EndSessionAction::Logout,
            2,
            &[("firefox", "Downloading a file")],
        ));
        dialog.timer.interval.set(Duration::from_millis(20));
        dialog.timer.restart();
        assert_eq!(dialog.list_shown(), "firefox: Downloading a file");
        assert_eq!(
            dialog.card.message.get_untracked(),
            "An app asks you to wait:"
        );
        run_for(300);
        assert!(ends.borrow().is_empty(), "the dialog waits for the user");
        assert_eq!(dialog.remaining.get_untracked(), 2);
        // A second open replaces the content: no inhibitors, a new action, the countdown again.
        dialog.update(request(EndSessionAction::Suspend, 2, &[]));
        dialog.timer.interval.set(Duration::from_millis(20));
        dialog.timer.restart();
        assert_eq!(dialog.list_shown(), "");
        assert_eq!(dialog.card.title.get_untracked(), "Suspend?");
        run_for(300);
        assert_eq!(
            *ends.borrow(),
            [EndSessionEnd::Confirmed(EndSessionAction::Suspend)]
        );
    }

    #[test]
    fn closing_ends_without_an_answer() {
        let (_host, dialog, ends) = shown(request(EndSessionAction::Logout, 5, &[]));
        dialog.close();
        assert!(dialog.is_done());
        assert!(dialog.window.is_closed());
        assert!(ends.borrow().is_empty());
    }
}
