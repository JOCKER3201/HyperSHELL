// Ported from mpvbackground 0.0.1 (MIT):
//   crates/daemon/src/app.rs (add_screen, the keyboard and pointer handlers: press_key, pointer_frame, PointerFocus)
//   crates/daemon/src/screen.rs (a screensaver screen: the overlay surface and what it shows)
// See LICENSES/MIT-mpvbackground.txt.
//
// PORT: a `LayerWindow` per covered screen (overlay layer, all anchors, exclusive zone -1, keyboard on demand, input
// region the whole window, the cursor hidden while over it through HyperWM's `Host::set_cursor_shape`, namespace
// `hyper-shell:screensaver`) with a black rectangle, the video's item or a `NoticeView`; its content is a private item
// tree on the window's content item, so that it also lives in a headless window for the tests. Inside HyperWM the
// video's frames become the window's whole content as an external image (the embedded video backend finds the window
// by its role and screen, `wallpaper::video::embedded::register_window`); the window goes back to its scene (black, the
// notice) when the player goes. The buffer size and the
// viewport are HyperTK's (fractional scale), so a scaled output gets native-resolution video as mpvbackground's
// viewport did.
//
// Owner: p5-screensaver.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

use hypertk::core::geom::{Color, Size};
use hypertk::input::{InputEvent, KeyState, MotionAction};
use hypertk::{
    Anchors, Item, KeyboardInteractivity, Layer, LayerWindow, LayerWindowOptions, Rectangle,
    Subscription,
};

use super::dismissal::{INPUT_GRACE, PointerOrigin, key_press_dismisses};
use crate::context::Shell;
use crate::wallpaper::video::notice::{Notice, NoticeView};
use crate::wallpaper::video::playback::{Role, VideoPlayer};

/// The windows' namespace.
pub const NAMESPACE: &str = "hyper-shell:screensaver";

/// What a screensaver window reports to the screensaver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceEvent {
    /// A non-modifier key press, a button press, a scroll, or motion beyond the slop, after `INPUT_GRACE`
    /// (`Input::SurfaceInput`), named for the log: `key`, `button`, `scroll`, `motion`.
    Input(&'static str),
}

/// What a screensaver window shows.
#[derive(Clone)]
pub enum Shows {
    /// Black (the probe has not answered yet, no player could be made).
    Black,
    /// The video's player (its item fills the window).
    Video(Rc<dyn VideoPlayer>),
    /// A notice, moving every minute.
    Notice(Notice),
}

impl Shows {
    /// `black`, `video`, `notice` (the log and the tests).
    pub fn name(&self) -> &'static str {
        match self {
            Shows::Black => "black",
            Shows::Video(_) => "video",
            Shows::Notice(_) => "notice",
        }
    }
}

/// The screensaver on one screen.
pub struct ScreensaverWindow {
    pub window: LayerWindow,
    /// The output's name.
    pub screen: String,
    content: Rc<ScreensaverContent>,
}

impl ScreensaverWindow {
    /// The window on `screen` with its content; surface events go to `on_event`.
    pub fn new(
        shell: &Shell,
        screen: &hypertk::Screen,
        on_event: Rc<dyn Fn(SurfaceEvent)>,
    ) -> Result<Rc<ScreensaverWindow>, hypertk::Error> {
        let name = screen.name();
        let window = LayerWindow::new(
            shell.app(),
            LayerWindowOptions {
                layer: Layer::Overlay,
                anchors: Anchors::ALL,
                size: Size::new(0.0, 0.0),
                exclusive_zone: -1,
                // mpvbackground's change from exclusive: an output it does not cover stays usable.
                keyboard: KeyboardInteractivity::OnDemand,
                namespace: NAMESPACE.to_owned(),
                output: Some(name.clone()),
                ..LayerWindowOptions::default()
            },
        )?;
        // Transparent, as the video wallpaper's window is: the content draws its own black, or the video's item.
        window.color().set(Color::TRANSPARENT);
        // The whole window takes input.
        window.window().input_region().set(None);
        let content = ScreensaverContent::new(shell, &window.content_item(), &name, on_event);
        // The screensaver's video frames are shown in this window (the embedded backend).
        crate::wallpaper::video::embedded::register_window(Role::Screensaver, &name, &window);
        Ok(Rc::new(ScreensaverWindow {
            window,
            screen: name,
            content,
        }))
    }

    /// The content (what it shows).
    pub(crate) fn content(&self) -> &Rc<ScreensaverContent> {
        &self.content
    }

    /// Closes the window (its player goes with the content, and the window goes back to its scene first).
    pub fn close(&self) {
        self.content.release();
        crate::wallpaper::video::embedded::unregister_window(Role::Screensaver, &self.screen);
        self.window.close();
    }
}

/// The window's content: black, then the video's item or the notice; the input handlers.
pub(crate) struct ScreensaverContent {
    pub(crate) item: Item,
    notice: Rc<NoticeView>,
    /// What it shows now (keeps the player alive).
    shows: RefCell<Shows>,
    /// The player's item while it is in the tree.
    video_item: RefCell<Option<Item>>,
    /// Surface input before this + `INPUT_GRACE` is ignored.
    shown_at: Cell<Option<Instant>>,
    /// Where the pointer entered, while it is over the window.
    pointer: Cell<Option<PointerOrigin>>,
    /// The cursor was hidden over the window (and is given back when the pointer leaves or the window goes).
    cursor_hidden: Cell<bool>,
    /// The compositor refused to hide the cursor once (logged once per window, so a cursor left drawn over the black is
    /// explained in the log).
    cursor_refused: Cell<bool>,
    on_event: Rc<dyn Fn(SurfaceEvent)>,
    input: RefCell<Option<Subscription>>,
    /// The black behind a notice or nothing; hidden under a video, whose item draws its own black.
    pub(crate) black: Rectangle,
}

impl ScreensaverContent {
    /// The content for `screen` on `root` (a window's content item, or a headless window's).
    pub(crate) fn new(
        shell: &Shell,
        root: &Item,
        screen: &str,
        on_event: Rc<dyn Fn(SurfaceEvent)>,
    ) -> Rc<ScreensaverContent> {
        let item = Item::new();
        item.set_debug_name(&format!("Screensaver {screen}"));
        root.add_child(&item);
        item.anchors().fill(Some(root));
        let black = Rectangle::new();
        black.color.set(Color::BLACK);
        item.add_child(&black);
        black.anchors().fill(Some(&item));
        let notice = NoticeView::new(shell);
        item.add_child(&notice.item);
        notice.item.anchors().fill(Some(&item));
        notice.item.visible.set(false);
        let content = Rc::new(ScreensaverContent {
            item,
            notice,
            shows: RefCell::new(Shows::Black),
            video_item: RefCell::new(None),
            shown_at: Cell::new(None),
            pointer: Cell::new(None),
            cursor_hidden: Cell::new(false),
            cursor_refused: Cell::new(false),
            on_event,
            input: RefCell::new(None),
            black,
        });
        match root.window() {
            Some(window) => {
                let weak = Rc::downgrade(&content);
                let subscription = window.on_input(move |_, event| {
                    if let Some(content) = weak.upgrade() {
                        content.handle_event(event);
                    }
                });
                *content.input.borrow_mut() = Some(subscription);
            }
            None => log::debug!(
                "screensaver: the content on {screen} is in no window: it takes no input"
            ),
        }
        content
    }

    /// Shows `what` (the previous player is dropped).
    pub(crate) fn show(&self, what: Shows) {
        if let Some(old) = self.video_item.borrow_mut().take() {
            self.item.remove_child(&old);
        }
        match &what {
            Shows::Black => {
                self.notice.notice.set(None);
                self.notice.item.visible.set(false);
                self.black.visible.set(true);
            }
            Shows::Video(player) => {
                self.notice.notice.set(None);
                self.notice.item.visible.set(false);
                // The player's item draws its own black (as the video wallpaper's view hides its black under a
                // player).
                self.black.visible.set(false);
                let video = player.item();
                self.item.add_child(&video);
                video.anchors().fill(Some(&self.item));
                *self.video_item.borrow_mut() = Some(video);
            }
            Shows::Notice(notice) => {
                self.notice.notice.set(Some(notice.clone()));
                self.notice.item.visible.set(true);
                self.black.visible.set(true);
            }
        }
        // The old player goes once it is out of the tree.
        let old = self.shows.replace(what);
        drop(old);
    }

    /// What it shows now.
    pub(crate) fn shows(&self) -> Shows {
        self.shows.borrow().clone()
    }

    /// The notice view (tests).
    #[cfg(test)]
    pub(crate) fn notice_view(&self) -> &Rc<NoticeView> {
        &self.notice
    }

    /// When it was shown: surface input before `at + INPUT_GRACE` is ignored.
    pub(crate) fn mark_shown(&self, at: Instant) {
        self.shown_at.set(Some(at));
    }

    /// Drops the player and gives the cursor back (the window goes).
    fn release(&self) {
        self.show(Shows::Black);
        self.input.borrow_mut().take();
        self.restore_cursor();
    }

    /// Within the grace period after showing.
    fn in_grace(&self) -> bool {
        self.shown_at
            .get()
            .is_some_and(|at| at.elapsed() < INPUT_GRACE)
    }

    /// mpvbackground's `press_key` and `pointer_frame`: what counts as surface input.
    fn handle_event(&self, event: &InputEvent) {
        let what = match event {
            InputEvent::Key(key) => {
                (key.state == KeyState::Pressed && key_press_dismisses(key.keysym)).then_some("key")
            }
            InputEvent::Motion(motion) => {
                let position = motion
                    .pointers
                    .first()
                    .map(|pointer| (f64::from(pointer.position.x), f64::from(pointer.position.y)));
                match motion.action {
                    MotionAction::HoverEnter => {
                        self.pointer.set(position.map(PointerOrigin::enter));
                        self.hide_cursor();
                        None
                    }
                    MotionAction::HoverExit | MotionAction::Cancel => {
                        self.pointer.set(None);
                        self.restore_cursor();
                        None
                    }
                    MotionAction::HoverMove | MotionAction::Move => {
                        let Some(position) = position else {
                            return;
                        };
                        match self.pointer.get() {
                            Some(mut origin) => {
                                let far = origin.moved_far(position);
                                self.pointer.set(Some(origin));
                                far.then_some("motion")
                            }
                            None => {
                                // Motion without an enter first: it counts from here.
                                self.pointer.set(Some(PointerOrigin {
                                    origin: position,
                                    moved_once: true,
                                }));
                                None
                            }
                        }
                    }
                    MotionAction::Down | MotionAction::PointerDown | MotionAction::ButtonPress => {
                        Some("button")
                    }
                    MotionAction::Scroll => Some("scroll"),
                    MotionAction::Up | MotionAction::PointerUp | MotionAction::ButtonRelease => {
                        None
                    }
                }
            }
            _ => None,
        };
        if let Some(what) = what
            && !self.in_grace()
        {
            (self.on_event)(SurfaceEvent::Input(what));
        }
    }

    /// Hides the cursor while it is over the window (after the item tree set its shape for the motion): HyperWM draws
    /// the cursor and takes its shape (`Host::set_cursor_shape`). Headless, there is no cursor to hide.
    fn hide_cursor(&self) {
        let Some(context) = hypertk::embedded::current() else {
            return;
        };
        let hidden = hypertk::embedded::contract::input::CursorShape::Hidden;
        match context.compositor().set_cursor_shape(hidden) {
            Ok(()) => self.cursor_hidden.set(true),
            Err(error) => {
                if !self.cursor_refused.replace(true) {
                    log::info!(
                        "screensaver: the cursor could not be hidden: {error}; it stays drawn over the window"
                    );
                }
            }
        }
    }

    /// Gives the default cursor back (HyperWM keeps a hidden cursor otherwise).
    fn restore_cursor(&self) {
        if !self.cursor_hidden.replace(false) {
            return;
        }
        if let Some(context) = hypertk::embedded::current() {
            let shape = hypertk::embedded::contract::input::CursorShape::Default;
            let _ = context.compositor().set_cursor_shape(shape);
        }
    }
}
