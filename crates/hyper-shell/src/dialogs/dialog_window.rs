// hyper-shell, no QML counterpart: the layer window the shell's dialogs show in (docs/SHELL.md, "Agents and dialogs"):
// overlay layer, all anchors, exclusive zone -1, namespace `hyper-shell:dialog`, transparent, on the screen that had
// the focus when the dialog opened; keyboard exclusive while a field is shown, on demand otherwise; the scrim
// (`Theme.scrim` at 32 %) and the card's fade and scale of Modules/Home/UninstallDialog.qml (150 ms).
//
// As UninstallDialog.qml: the scrim and the card fade in and out over 150 ms (`opacity`, linear), the card grows from
// 0.95 to 1 over 150 ms (OutCubic); a press on the scrim outside the card is `outside_pressed`. The card stands in the
// middle of the work area, and above the on-screen keyboard's rectangle while it shows there.
//
// Owner: p2-osd-power-tray-dialogs.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use hypertk::anim::Easing;
use hypertk::core::geom::{Color, Size};
use hypertk::input::{Buttons, Keysym};
use hypertk::{
    Anchors, Anim, Item, KeyboardInteractivity, Layer, LayerWindow, LayerWindowOptions, Memo,
    PointHandler, Prop, Rectangle, Signal, Timer,
};

use crate::context::Shell;
use crate::core::screen_profile::{ScreenInfo, ScreenProfile};
use crate::core::theme::Theme;

/// The namespace of the dialogs' windows.
pub const NAMESPACE: &str = "hyper-shell:dialog";

/// `Qt.AllButtons`: UninstallDialog.qml's scrim and card MouseAreas take a press of any button.
pub(crate) const ALL_BUTTONS: Buttons = Buttons(0x7f);

/// The fade and the card's growth, ms (UninstallDialog.qml).
const FADE_MS: u64 = 150;

/// A dialog's window: the scrim over the screen and the place the card stands in (centred on the work area).
pub struct DialogWindow {
    /// The layer window; `None` for a dialog drawn into a test's window (`DialogWindow::headless`).
    pub window: Option<LayerWindow>,
    pub profile: Rc<ScreenProfile>,
    /// The screen's name.
    pub screen_name: String,
    /// The item the card goes into (centred on the work area, above the on-screen keyboard's rectangle); its size is
    /// its implicit size, which the dialog binds to the card's.
    pub content: Item,
    /// A field is shown: the window takes the keyboard exclusively (else on demand).
    pub wants_keyboard: Prop<bool>,
    /// 0 to 1: the scrim and the card fade in (150 ms), and out before the window closes.
    pub appear: Prop<f64>,
    /// A press on the scrim outside the card.
    pub outside_pressed: Signal<()>,
    /// Escape, when nothing in the card took it.
    pub escape_pressed: Signal<()>,
    /// The window's root item (the scrim, the content; a menu of the dialog goes over them).
    pub root: Item,
    card_scale: Prop<f64>,
    closed: Cell<bool>,
    close_timer: RefCell<Option<Timer>>,
    _parts: WindowParts,
}

#[allow(
    dead_code,
    reason = "the children and handlers live as long as the window"
)]
struct WindowParts {
    scrim: Rectangle,
    scrim_points: PointHandler,
}

impl DialogWindow {
    /// On the named screen (`ShellState::focused_screen()` when the dialog opens).
    pub fn new(shell: &Shell, screen: &str) -> Result<Rc<DialogWindow>, hypertk::Error> {
        let app = shell.app.as_ref().ok_or_else(|| {
            hypertk::Error::Io(std::io::Error::new(
                std::io::ErrorKind::NotConnected,
                "no display connection",
            ))
        })?;
        let screens = shell.screens.as_ref().map(|screens| screens.model().rows());
        let found = screens
            .as_ref()
            .and_then(|rows| {
                rows.iter()
                    .find(|candidate| candidate.name() == screen)
                    .or_else(|| rows.first())
                    .cloned()
            })
            .ok_or_else(|| {
                hypertk::Error::Io(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    format!("no screen {screen}"),
                ))
            })?;
        let profile = ScreenProfile::new(shell, ScreenInfo::from_screen(&found));
        let screen_name = profile.screen.name.clone();
        let window = LayerWindow::new(
            app,
            LayerWindowOptions {
                layer: Layer::Overlay,
                anchors: Anchors::ALL,
                size: Size::new(0.0, 0.0),
                exclusive_zone: -1,
                keyboard: KeyboardInteractivity::OnDemand,
                namespace: NAMESPACE.to_owned(),
                output: Some(screen_name),
                ..LayerWindowOptions::default()
            },
        )?;
        window.window().color().set(Color::TRANSPARENT);
        let root = window.window().content_item();
        let dialog = DialogWindow::build(shell, profile, root, Some(window));
        if let Some(window) = &dialog.window {
            let wants_keyboard = dialog.wants_keyboard.clone();
            window.props().keyboard.bind(move || {
                if wants_keyboard.get() {
                    KeyboardInteractivity::Exclusive
                } else {
                    KeyboardInteractivity::OnDemand
                }
            });
        }
        Ok(dialog)
    }

    /// The dialog drawn into `parent` (a test's headless window) on the screen of a profile.
    #[cfg(test)]
    pub(crate) fn headless(
        shell: &Shell,
        profile: Rc<ScreenProfile>,
        parent: &Item,
    ) -> Rc<DialogWindow> {
        let root = Item::new();
        parent.add_child(&root);
        root.anchors().fill(Some(parent));
        DialogWindow::build(shell, profile, root, None)
    }

    fn build(
        shell: &Shell,
        profile: Rc<ScreenProfile>,
        root: Item,
        window: Option<LayerWindow>,
    ) -> Rc<DialogWindow> {
        let theme = shell.theme.clone();
        let screen_name = profile.screen.name.clone();
        let wants_keyboard = Prop::new(false);
        let appear = Prop::new(0.0);
        let _ = appear.behavior(Anim::duration_ms(FADE_MS));
        let card_scale = Prop::new(0.95);
        let _ = card_scale.behavior(Anim::duration_ms(FADE_MS).easing(Easing::OutCubic));
        let outside_pressed: Signal<()> = Signal::new();
        let escape_pressed: Signal<()> = Signal::new();

        let scrim = Rectangle::new();
        root.add_child(&scrim);
        scrim.anchors().fill(Some(&root));
        {
            let theme = theme.clone();
            scrim
                .color
                .bind(move || Theme::with_alpha(theme.scrim.get(), 0.32));
        }
        {
            let appear = appear.clone();
            scrim.opacity.bind(move || appear.get() as f32);
        }
        // A press of any button outside the card (Dialog.setCanceledOnTouchOutside; `Qt.AllButtons`).
        let scrim_points = PointHandler::new(&scrim);
        scrim_points.exclusive.set(true);
        scrim_points.accepted_buttons.set(ALL_BUTTONS);
        {
            let outside_pressed = outside_pressed.clone();
            scrim_points
                .pressed
                .connect(move |_| outside_pressed.emit(()))
                .detach();
        }

        let content = Item::new();
        root.add_child(&content);
        // The card in the middle of the work area, above the on-screen keyboard while it shows.
        let area = {
            let profile = profile.clone();
            Memo::new(move || {
                let area = profile.work_area.get();
                let keyboard = profile.keyboard_rect.get();
                let bottom = if keyboard.height > 0.0 && keyboard.y < area.y + area.height {
                    keyboard.y.max(area.y)
                } else {
                    area.y + area.height
                };
                (area.x, area.y, area.width, bottom - area.y)
            })
        };
        {
            let (area, width) = (area.clone(), content.width.clone());
            content.x.bind(move || {
                let (x, _, w, _) = area.get();
                ((x + (w - f64::from(width.get())) / 2.0) as f32).round()
            });
        }
        {
            let (area, height) = (area.clone(), content.height.clone());
            content.y.bind(move || {
                let (_, y, _, h) = area.get();
                ((y + (h - f64::from(height.get())) / 2.0) as f32).round()
            });
        }
        {
            let appear = appear.clone();
            content.opacity.bind(move || appear.get() as f32);
        }
        {
            let card_scale = card_scale.clone();
            content.scale.bind(move || card_scale.get() as f32);
        }
        {
            let escape_pressed = escape_pressed.clone();
            root.on_key(move |event| {
                if hypertk::focus::is_press(event) && event.keysym == Keysym::ESCAPE {
                    escape_pressed.emit(());
                    return true;
                }
                false
            })
            .detach();
        }

        let dialog = Rc::new(DialogWindow {
            window,
            profile,
            screen_name,
            content,
            wants_keyboard,
            appear,
            outside_pressed,
            escape_pressed,
            root,
            card_scale,
            closed: Cell::new(false),
            close_timer: RefCell::new(None),
            _parts: WindowParts {
                scrim,
                scrim_points,
            },
        });
        // Fade and grow in.
        dialog.appear.set(1.0);
        dialog.card_scale.set(1.0);
        dialog
    }

    /// Fades out, then closes the window.
    pub fn dismiss(self: &Rc<Self>) {
        if self.closed.get() || self.close_timer.borrow().is_some() {
            return;
        }
        self.appear.set(0.0);
        self.card_scale.set(0.95);
        // Without an event loop (tests) the window closes at once.
        if hypertk::core::EventLoop::current().is_none() {
            self.close();
            return;
        }
        // The timer's handler keeps the window until it closes, also after the dialog that owned it has gone (the
        // window, its timer and the handler let go of each other in `close`).
        let timer = Timer::with_interval(Duration::from_millis(FADE_MS));
        let window = self.clone();
        timer.triggered.connect(move |_| window.close()).detach();
        timer.start();
        *self.close_timer.borrow_mut() = Some(timer);
    }

    /// Closes at once (shutdown, the screen went).
    pub fn close(&self) {
        if self.closed.replace(true) {
            return;
        }
        let timer = self.close_timer.borrow_mut().take();
        if let Some(timer) = &timer {
            timer.stop();
        }
        match &self.window {
            Some(window) => window.close(),
            None => self.root.destroy(),
        }
    }

    /// Whether the window is closed.
    #[cfg(test)]
    pub fn is_closed(&self) -> bool {
        self.closed.get()
    }
}
