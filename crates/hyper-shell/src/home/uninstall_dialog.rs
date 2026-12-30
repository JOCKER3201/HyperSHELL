// Ported from hyper-shell (Apache-2.0):
//   Modules/Home/UninstallDialog.qml
// See LICENSES/Apache-2.0.txt.
//
// The question follows the package installer's UninstallerActivity dialog that Launcher3's SecondaryDropTarget starts
// (AOSP android17-qpr2-release), as a Material 3 basic dialog, as the QML file describes it.
//
// PORT: `kind` is the logic's `UninstallKind` (`None` for the QML's ""); the `MouseArea`s are exclusive
// `PointHandler`s; the inline `component DialogButton` is a private `DialogButton`; `playTap`'s `mapFromItem` is
// `Item::map_from_item` from the dialog's item.
//
// Owner: p3-home.

use std::rc::{Rc, Weak};

use hyper_shell_logic::core::uninstall::UninstallKind;
use hyper_shell_logic::geometry::Rect;
use hypertk::anim::Easing;
use hypertk::core::geom::Point as ItemPoint;
use hypertk::input::{Buttons, DeviceSet, KeyEvent, Keysym};
use hypertk::text::{LineHeight, Wrap};
use hypertk::{
    Anim, Column, HoverHandler, Item, Memo, PointHandler, Prop, Rectangle, Row, Signal, TapHandler,
    Text,
};

use crate::context::Shell;
use crate::core::drag_controller::{DragController, PendingUninstall};
use crate::core::screen_profile::ScreenProfile;
use crate::core::theme::Theme;
use crate::widgets::icon;

/// The dialog's fade and the card's scale, ms.
const FADE_MS: u64 = 150;

/// The question before an app dropped on Uninstall goes (`UninstallDialog.qml`): a card centred on the work area over a
/// 32 % scrim, "Uninstall NAME?", what will be removed, Cancel and Uninstall. A tap outside the card, Escape or Cancel
/// keeps the app; Uninstall or Enter removes it (`DragController::confirm_uninstall`). Fill the home overlay with
/// `item`.
#[allow(
    dead_code,
    reason = "the QML component's members (docs/SHELL-P3.md) and the elements it keeps; not every member has a reader yet"
)]
pub struct UninstallDialog {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `area` (default the work area).
    pub area: Prop<Rect>,
    /// `screenName`.
    pub screen_name: String,
    /// `pending`: `DragController.pendingUninstall`.
    pub pending: Memo<Option<PendingUninstall>>,
    /// `shown`: pending on this screen.
    pub shown: Memo<bool>,
    /// `appName`, `kind`: kept while the dialog fades out.
    pub app_name: Prop<String>,
    pub kind: Prop<Option<UninstallKind>>,
    /// `currentButton`: 0 Cancel, 1 Uninstall, -1 none.
    pub current_button: Prop<i32>,
    /// `cardRect`: an empty rect while not shown.
    pub card_rect: Memo<Rect>,
    shell: Shell,
    drag: Rc<DragController>,
    scrim: Rectangle,
    scrim_press: PointHandler,
    card: Rectangle,
    card_press: PointHandler,
    title: Text,
    body: Text,
    cancel_button: Rc<DialogButton>,
    confirm_button: Rc<DialogButton>,
}

/// Material 3's text button (`component DialogButton`): the label in the primary colour, a state layer when pressed,
/// hovered or focused.
struct DialogButton {
    rect: Rectangle,
    label: Prop<String>,
    current: Prop<bool>,
    clicked: Signal<()>,
    _text: Text,
    _hover: HoverHandler,
    _tap: TapHandler,
}

impl DialogButton {
    fn new(shell: &Shell, profile: &Rc<ScreenProfile>) -> Rc<DialogButton> {
        let theme = shell.theme.clone();
        let rect = Rectangle::new();
        rect.set_debug_name("UninstallDialog.button");
        let label = Prop::new(String::new());
        let current = Prop::new(false);
        let text = icon::text(shell);
        rect.add_child(&text);
        text.anchors().center_in(Some(&rect));
        {
            let label = label.clone();
            text.text.bind(move || label.get());
        }
        {
            let theme = theme.clone();
            text.color.bind(move || theme.primary.get());
        }
        {
            let profile = profile.clone();
            text.font_size
                .bind(move || icon::pixel_size(profile.dp(14.0)));
        }
        text.font_weight.set(icon::MEDIUM);
        {
            let (width, profile) = (text.implicit_width.clone(), profile.clone());
            rect.implicit_width
                .bind(move || (f64::from(width.get()) + 2.0 * profile.dp(12.0)) as f32);
        }
        {
            let profile = profile.clone();
            rect.implicit_height.bind(move || profile.dp(40.0) as f32);
        }
        {
            let (height, profile) = (rect.height.clone(), profile.clone());
            rect.radius
                .bind(move || profile.pill(f64::from(height.get())) as f32);
        }
        let hover = HoverHandler::new(&rect);
        hover.accepted_devices.set(DeviceSet::POINTER);
        // A finger's tap comes with no button (Qt.NoButton): the handler does not test which button it was.
        let tap = TapHandler::new(&rect);
        {
            let (theme, pressed, hovered, current) = (
                theme.clone(),
                tap.pressed.clone(),
                hover.hovered.clone(),
                current.clone(),
            );
            rect.color.bind(move || {
                let alpha = if pressed.get() {
                    0.12
                } else if hovered.get() || current.get() {
                    0.08
                } else {
                    0.0
                };
                Theme::with_alpha(theme.primary.get(), alpha)
            });
        }
        let clicked = Signal::new();
        {
            let clicked = clicked.clone();
            tap.tapped.connect(move |_| clicked.emit(())).detach();
        }
        Rc::new(DialogButton {
            rect,
            label,
            current,
            clicked,
            _text: text,
            _hover: hover,
            _tap: tap,
        })
    }
}

impl UninstallDialog {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>) -> Rc<UninstallDialog> {
        let theme = shell.theme.clone();
        let drag = shell.drag_controller.clone();
        let screen_name = profile.screen.name.clone();
        let item = Item::new();
        item.set_debug_name("UninstallDialog");
        let area = {
            let work_area = profile.work_area.clone();
            Prop::bound(move || work_area.get())
        };
        let pending = {
            let drag = drag.clone();
            Memo::new(move || drag.pending_uninstall.get())
        };
        let shown = {
            let (pending, screen_name) = (pending.clone(), screen_name.clone());
            Memo::new(move || {
                pending.with(|pending| {
                    pending
                        .as_ref()
                        .is_some_and(|pending| pending.screen == screen_name)
                })
            })
        };
        let app_name = Prop::new(String::new());
        let kind: Prop<Option<UninstallKind>> = Prop::new(None);
        let current_button = Prop::new(-1);

        {
            let shown = shown.clone();
            item.opacity
                .bind(move || if shown.get() { 1.0 } else { 0.0 });
        }
        item.opacity.behavior(Anim::duration_ms(FADE_MS));
        {
            let opacity = item.opacity.clone();
            item.visible.bind(move || opacity.get() > 0.0);
        }

        let scrim = Rectangle::new();
        item.add_child(&scrim);
        scrim.anchors().fill(Some(&item));
        {
            let theme = theme.clone();
            scrim
                .color
                .bind(move || Theme::with_alpha(theme.scrim.get(), 0.32));
        }
        // A press outside the card dismisses the dialog (Dialog.setCanceledOnTouchOutside).
        // `Qt.AllButtons`.
        let all_buttons = Buttons(0x7f);
        let scrim_press = PointHandler::new(&scrim);
        scrim_press.exclusive.set(true);
        scrim_press.accepted_devices.set(DeviceSet::ALL);
        scrim_press.accepted_buttons.set(all_buttons);
        {
            let shown = shown.clone();
            scrim_press.enabled.bind(move || shown.get());
        }

        let card = Rectangle::new();
        card.set_debug_name("UninstallDialog.card");
        item.add_child(&card);
        let padding = {
            let profile = profile.clone();
            Memo::new(move || profile.dp(24.0))
        };
        {
            let (profile, area) = (profile.clone(), area.clone());
            card.width.bind(move || {
                profile.dp(560.0).min(
                    profile
                        .dp(280.0)
                        .max((area.get().width - 2.0 * profile.dp(24.0)).min(profile.dp(400.0))),
                ) as f32
            });
        }
        {
            let (area, width) = (area.clone(), card.width.clone());
            card.x.bind(move || {
                let area = area.get();
                (area.x + (area.width - f64::from(width.get())) / 2.0) as f32
            });
        }
        {
            let (area, height) = (area.clone(), card.height.clone());
            card.y.bind(move || {
                let area = area.get();
                (area.y + (area.height - f64::from(height.get())) / 2.0) as f32
            });
        }
        {
            let profile = profile.clone();
            card.radius
                .bind(move || profile.surface_radius(28.0) as f32);
        }
        {
            let theme = theme.clone();
            card.color.bind(move || theme.surface_container_high.get());
        }
        {
            let shown = shown.clone();
            card.scale
                .bind(move || if shown.get() { 1.0 } else { 0.95 });
        }
        card.scale
            .behavior(Anim::duration_ms(FADE_MS).easing(Easing::OutCubic));
        // Presses on the card stay on it.
        let card_press = PointHandler::new(&card);
        card_press.exclusive.set(true);
        card_press.accepted_devices.set(DeviceSet::ALL);
        card_press.accepted_buttons.set(all_buttons);

        let column = Column::new();
        card.add_child(&column);
        {
            let padding = padding.clone();
            column.x.bind(move || padding.get() as f32);
        }
        {
            let padding = padding.clone();
            column.y.bind(move || padding.get() as f32);
        }
        {
            let (width, padding) = (card.width.clone(), padding.clone());
            column
                .width
                .bind(move || (f64::from(width.get()) - 2.0 * padding.get()) as f32);
        }
        {
            let profile = profile.clone();
            column.spacing.bind(move || profile.dp(16.0) as f32);
        }
        {
            let (column_height, padding) = (column.implicit_height.clone(), padding.clone());
            card.height
                .bind(move || (f64::from(column_height.get()) + 2.0 * padding.get()) as f32);
        }

        let title = icon::text(shell);
        column.add_child(&title);
        {
            let width = column.width.clone();
            title.width.bind(move || width.get());
        }
        title.wrap_mode.set(Wrap::WordOrAnywhere);
        {
            let app_name = app_name.clone();
            title
                .text
                .bind(move || format!("Uninstall {}?", app_name.get()));
        }
        {
            let theme = theme.clone();
            title.color.bind(move || theme.surface_text.get());
        }
        {
            let profile = profile.clone();
            title
                .font_size
                .bind(move || icon::pixel_size(profile.dp(24.0)));
        }

        let body = icon::text(shell);
        column.add_child(&body);
        {
            let width = column.width.clone();
            body.width.bind(move || width.get());
        }
        body.wrap_mode.set(Wrap::WordOrAnywhere);
        {
            let kind = kind.clone();
            body.text.bind(move || {
                if kind.get() == Some(UninstallKind::AppImage) {
                    "The AppImage file and its menu entry will be deleted.".to_owned()
                } else {
                    "This Flatpak app will be uninstalled.".to_owned()
                }
            });
        }
        {
            let theme = theme.clone();
            body.color.bind(move || theme.surface_variant_text.get());
        }
        {
            let profile = profile.clone();
            body.font_size
                .bind(move || icon::pixel_size(profile.dp(14.0)));
        }
        {
            let profile = profile.clone();
            body.line_height
                .bind(move || LineHeight::Fixed(profile.dp(20.0) as f32));
        }

        let buttons = Row::new();
        column.add_child(&buttons);
        buttons.anchors().right(Some(column.right()));
        {
            let profile = profile.clone();
            buttons.spacing.bind(move || profile.dp(8.0) as f32);
        }
        {
            let profile = profile.clone();
            buttons.padding.bind(move || hypertk::core::geom::Insets {
                left: 0.0,
                top: profile.dp(8.0) as f32,
                right: 0.0,
                bottom: 0.0,
            });
        }
        let cancel_button = DialogButton::new(shell, &profile);
        buttons.add_child(&cancel_button.rect);
        cancel_button.label.set("Cancel".to_owned());
        {
            let current = current_button.clone();
            cancel_button.current.bind(move || current.get() == 0);
        }
        let confirm_button = DialogButton::new(shell, &profile);
        buttons.add_child(&confirm_button.rect);
        confirm_button.label.set("Uninstall".to_owned());
        {
            let current = current_button.clone();
            confirm_button.current.bind(move || current.get() == 1);
        }

        let card_rect = {
            let (shown, x, y, width, height) = (
                shown.clone(),
                card.x.clone(),
                card.y.clone(),
                card.width.clone(),
                card.height.clone(),
            );
            Memo::new(move || {
                if shown.get() {
                    Rect::new(
                        f64::from(x.get()),
                        f64::from(y.get()),
                        f64::from(width.get()),
                        f64::from(height.get()),
                    )
                } else {
                    Rect::default()
                }
            })
        };

        let dialog = Rc::new(UninstallDialog {
            item,
            profile,
            area,
            screen_name,
            pending,
            shown,
            app_name,
            kind,
            current_button,
            card_rect,
            shell: shell.clone(),
            drag,
            scrim,
            scrim_press,
            card,
            card_press,
            title,
            body,
            cancel_button,
            confirm_button,
        });
        dialog.connect();
        dialog
    }

    /// `onShownChanged`, the scrim's press, the buttons' `onClicked`.
    fn connect(self: &Rc<Self>) {
        let scope = self.item.scope();
        let weak: Weak<UninstallDialog> = Rc::downgrade(self);
        {
            let weak = weak.clone();
            scope.add(self.shown.on_change(move |&shown| {
                if let Some(dialog) = weak.upgrade()
                    && shown
                {
                    dialog.shown_now();
                }
            }));
        }
        {
            let weak = weak.clone();
            scope.add(self.scrim_press.pressed.connect(move |_| {
                if let Some(dialog) = weak.upgrade() {
                    dialog.answer(false);
                }
            }));
        }
        {
            let weak = weak.clone();
            scope.add(self.cancel_button.clicked.connect(move |()| {
                if let Some(dialog) = weak.upgrade() {
                    dialog.answer(false);
                }
            }));
        }
        scope.add(self.confirm_button.clicked.connect(move |()| {
            if let Some(dialog) = weak.upgrade() {
                dialog.answer(true);
            }
        }));
    }

    /// `onShownChanged` while shown: what is asked about.
    fn shown_now(&self) {
        let Some(pending) = self.pending.get_untracked() else {
            return;
        };
        let item = &pending.item;
        let entry_name = hypertk::untracked(|| self.shell.home_items.entry_of(&item.app))
            .map(|entry| entry.name().to_owned())
            .unwrap_or_default();
        let name = [entry_name, item.name.clone(), item.app.clone()]
            .into_iter()
            .find(|name| !name.is_empty())
            .unwrap_or_default();
        self.app_name.set(name);
        self.kind.set(Some(pending.info.kind()));
        self.current_button.set(-1);
    }

    /// `answer(yes)`.
    pub fn answer(&self, yes: bool) {
        if self.shown.get_untracked() {
            self.drag.confirm_uninstall(yes);
        }
    }

    /// `handleKey(event)`: whether the key was the dialog's.
    pub fn handle_key(&self, event: &KeyEvent) -> bool {
        if !self.shown.get_untracked() {
            return false;
        }
        match event.keysym {
            Keysym::ESCAPE => {
                self.answer(false);
                true
            }
            Keysym::RETURN | Keysym::KP_ENTER => {
                self.answer(self.current_button.get_untracked() != 0);
                true
            }
            Keysym::LEFT | Keysym::ISO_LEFT_TAB => {
                self.current_button.set(0);
                true
            }
            Keysym::RIGHT | Keysym::TAB => {
                self.current_button.set(1);
                true
            }
            _ => false,
        }
    }

    /// `playTap(x, y)`: a tap played in this item's coordinates; whether the dialog took it.
    pub fn play_tap(&self, x: f64, y: f64) -> bool {
        if !self.shown.get_untracked() {
            return false;
        }
        let inside = |item: &Item| {
            let global = self
                .item
                .map_to_item(ItemPoint::new(x as f32, y as f32), None);
            let point = item.map_from_item(global, None);
            point.x >= 0.0
                && point.y >= 0.0
                && point.x < item.width.get_untracked()
                && point.y < item.height.get_untracked()
        };
        if inside(&self.confirm_button.rect) {
            self.answer(true);
        } else if inside(&self.cancel_button.rect) || !inside(&self.card) {
            self.answer(false);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::time::Duration;

    use hyper_shell_logic::core::uninstall::Classified;
    use hypertk::core::geom::Size;
    use hypertk::input::KeyState;
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::core::drag_controller::DragItem;
    use crate::core::drag_controller::testing::{SCREEN, shell};
    use crate::core::screen_profile::ScreenInfo;
    use crate::home::played_key::played_key;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    struct Fixture {
        shell: Shell,
        window: HeadlessWindow,
        dialog: Rc<UninstallDialog>,
        answers: Rc<RefCell<Vec<String>>>,
    }

    fn fixture() -> Fixture {
        let shell = shell();
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed(SCREEN, 1280.0, 720.0, 1.0));
        let window = HeadlessWindow::new(Size::new(1280.0, 720.0));
        let dialog = UninstallDialog::new(&shell, profile);
        window.content_item().add_child(&dialog.item);
        dialog.item.anchors().fill(Some(&window.content_item()));
        window.frame(ms(1000));
        let answers = Rc::new(RefCell::new(Vec::new()));
        {
            let answers = answers.clone();
            shell
                .drag_controller
                .uninstall_confirmed
                .connect(move |(_, item, _)| answers.borrow_mut().push(item.app.clone()))
                .detach();
        }
        Fixture {
            shell,
            window,
            dialog,
            answers,
        }
    }

    fn ask(f: &Fixture, screen: &str, app: &str, info: Classified) {
        f.shell
            .drag_controller
            .pending_uninstall
            .set(Some(PendingUninstall {
                screen: screen.to_owned(),
                item: DragItem {
                    app: app.to_owned(),
                    ..DragItem::default()
                },
                info,
            }));
        f.window.frames(ms(2000), ms(2300), ms(16));
    }

    fn key(f: &Fixture, keysym: Keysym) -> bool {
        let mut event = played_key(f.window.surface().clone(), keysym, ms(0));
        event.state = KeyState::Pressed;
        f.dialog.handle_key(&event)
    }

    #[test]
    fn it_shows_only_on_the_pending_screen_with_the_kinds_text() {
        let f = fixture();
        ask(
            &f,
            "OTHER-1",
            "org.example.Notes",
            Classified::AppImage {
                path: "/opt/apps/Notes.AppImage".into(),
            },
        );
        assert!(!f.dialog.shown.get());
        assert_eq!(f.dialog.card_rect.get(), Rect::default());
        assert!(!key(&f, Keysym::ESCAPE), "not shown: not its key");
        ask(
            &f,
            SCREEN,
            "org.example.Notes",
            Classified::AppImage {
                path: "/opt/apps/Notes.AppImage".into(),
            },
        );
        assert!(f.dialog.shown.get());
        assert_eq!(f.dialog.app_name.get(), "Notes");
        assert_eq!(f.dialog.kind.get(), Some(UninstallKind::AppImage));
        assert_eq!(f.dialog.title.text.get(), "Uninstall Notes?");
        assert_eq!(
            f.dialog.body.text.get(),
            "The AppImage file and its menu entry will be deleted."
        );
        assert_eq!(f.dialog.current_button.get(), -1);
        // The card: centred on the work area, min(560, max(280, min(area − 48, 400))) dp wide.
        let area = f.dialog.area.get();
        let card = f.dialog.card_rect.get();
        let dp = |value: f64| f.dialog.profile.dp(value);
        assert_eq!(
            card.width,
            (dp(560.0).min(dp(280.0).max((area.width - 2.0 * dp(24.0)).min(dp(400.0)))) as f32)
                as f64
        );
        assert!((card.x + card.width / 2.0 - (area.x + area.width / 2.0)).abs() < 1.0);
        f.dialog.answer(false);
        assert!(f.answers.borrow().is_empty());
        ask(
            &f,
            SCREEN,
            "org.example.Files",
            Classified::Flatpak {
                app_id: "org.example.Files".into(),
            },
        );
        assert_eq!(
            f.dialog.body.text.get(),
            "This Flatpak app will be uninstalled."
        );
    }

    #[test]
    fn keys_choose_and_answer() {
        let f = fixture();
        ask(
            &f,
            SCREEN,
            "org.example.Notes",
            Classified::AppImage {
                path: "/opt/apps/Notes.AppImage".into(),
            },
        );
        assert!(key(&f, Keysym::LEFT));
        assert_eq!(f.dialog.current_button.get(), 0);
        assert!(key(&f, Keysym::TAB));
        assert_eq!(f.dialog.current_button.get(), 1);
        assert!(key(&f, Keysym::ISO_LEFT_TAB));
        assert_eq!(f.dialog.current_button.get(), 0);
        assert!(!key(&f, Keysym::UP), "another key is not the dialog's");
        // Enter on Cancel keeps the app.
        assert!(key(&f, Keysym::RETURN));
        assert!(f.answers.borrow().is_empty());
        assert!(f.shell.drag_controller.pending_uninstall.get().is_none());
        // Enter with no button chosen uninstalls.
        ask(
            &f,
            SCREEN,
            "org.example.Notes",
            Classified::AppImage {
                path: "/opt/apps/Notes.AppImage".into(),
            },
        );
        assert!(key(&f, Keysym::RETURN));
        assert_eq!(*f.answers.borrow(), ["org.example.Notes"]);
        ask(
            &f,
            SCREEN,
            "org.example.Notes",
            Classified::AppImage {
                path: "/opt/apps/Notes.AppImage".into(),
            },
        );
        assert!(key(&f, Keysym::ESCAPE));
        assert_eq!(f.answers.borrow().len(), 1);
    }

    #[test]
    fn played_taps_hit_the_buttons_the_card_and_outside() {
        let f = fixture();
        ask(
            &f,
            SCREEN,
            "org.example.Notes",
            Classified::AppImage {
                path: "/opt/apps/Notes.AppImage".into(),
            },
        );
        let center = |item: &Item| {
            let point = item.map_to_item(
                ItemPoint::new(item.width.get() / 2.0, item.height.get() / 2.0),
                None,
            );
            (f64::from(point.x), f64::from(point.y))
        };
        let card = f.dialog.card_rect.get();
        // On the card's text: taken, no answer.
        assert!(f.dialog.play_tap(card.x + 30.0, card.y + 30.0));
        assert!(f.shell.drag_controller.pending_uninstall.get().is_some());
        let (x, y) = center(&f.dialog.confirm_button.rect);
        assert!(f.dialog.play_tap(x, y));
        assert_eq!(*f.answers.borrow(), ["org.example.Notes"]);
        ask(
            &f,
            SCREEN,
            "org.example.Notes",
            Classified::AppImage {
                path: "/opt/apps/Notes.AppImage".into(),
            },
        );
        let (x, y) = center(&f.dialog.cancel_button.rect);
        assert!(f.dialog.play_tap(x, y));
        assert_eq!(f.answers.borrow().len(), 1);
        assert!(f.shell.drag_controller.pending_uninstall.get().is_none());
        ask(
            &f,
            SCREEN,
            "org.example.Notes",
            Classified::AppImage {
                path: "/opt/apps/Notes.AppImage".into(),
            },
        );
        assert!(f.dialog.play_tap(2.0, 2.0), "outside the card");
        assert!(f.shell.drag_controller.pending_uninstall.get().is_none());
        assert!(!f.dialog.play_tap(2.0, 2.0), "not shown");
    }
}
