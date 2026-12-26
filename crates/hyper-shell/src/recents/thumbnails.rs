// hyper-shell, no QML counterpart: the live pictures of windows that the overview shows (QML `ScreencopyView {
// captureSource: toplevel.wayland; live; paintCursor: false }`), as hypertk-svc-wayland's live captures of Hyprland
// windows by address (`CaptureSource::HyprlandWindow`, hyprland-toplevel-export) for hypertk's `CaptureView`.
//
// Owner: p3-recents.

use std::cell::RefCell;
use std::rc::Rc;

use hypertk::Signal;
use hypertk::scene::LiveTexture;
use hypertk_svc_wayland::{
    Capture, CaptureEvent, CaptureSource, CaptureState, LiveCapture, LiveOptions,
};

use crate::context::Shell;

/// Makes the pictures of a test (`Thumbnails::with_factory`).
#[cfg(test)]
type Factory = Box<dyn Fn(&str, bool) -> Option<Thumbnail>>;

/// The overview's captures: one `Capture` on the app's connection (`Capture::new(&app.connection(), &app.globals(),
/// app.renderer(), &app.vulkan())`), none headless or when it cannot be made (`log::warn!("thumbnails: {error}")`).
pub struct Thumbnails {
    capture: Option<Capture>,
    #[cfg(test)]
    factory: Option<Factory>,
}

impl Thumbnails {
    /// The captures of the shell's app (none headless).
    pub fn new(shell: &Shell) -> Rc<Thumbnails> {
        let Some(app) = shell.app.as_ref() else {
            return Thumbnails::none();
        };
        let capture = match Capture::new(
            &app.connection(),
            &app.globals(),
            app.renderer(),
            &app.vulkan(),
        ) {
            Ok(capture) => Some(capture),
            Err(error) => {
                log::warn!("thumbnails: {error}");
                None
            }
        };
        Rc::new(Thumbnails {
            capture,
            #[cfg(test)]
            factory: None,
        })
    }

    /// No captures: every window shows its app's icon (headless tests).
    pub fn none() -> Rc<Thumbnails> {
        Rc::new(Thumbnails {
            capture: None,
            #[cfg(test)]
            factory: None,
        })
    }

    /// Pictures made by `factory` (tests: detached thumbnails they feed themselves).
    #[cfg(test)]
    pub fn with_factory(
        factory: impl Fn(&str, bool) -> Option<Thumbnail> + 'static,
    ) -> Rc<Thumbnails> {
        Rc::new(Thumbnails {
            capture: None,
            factory: Some(Box::new(factory)),
        })
    }

    /// Whether windows can be captured at all.
    #[allow(dead_code, reason = "part of the contract (read by the tests)")]
    pub fn available(&self) -> bool {
        #[cfg(test)]
        if self.factory.is_some() {
            return true;
        }
        self.capture.is_some()
    }

    /// A live capture of the Hyprland window at `address` (bare lower-case hex, as `ClientInfo::address`), cursor not
    /// painted, `live` as given; `None` without captures or when the compositor has no protocol for it.
    pub fn window(&self, address: &str, live: bool) -> Option<Thumbnail> {
        #[cfg(test)]
        if let Some(factory) = &self.factory {
            return factory(address, live);
        }
        let capture = self.capture.as_ref()?;
        let address = parse_address(address)?;
        let live_capture = match capture.live(
            CaptureSource::HyprlandWindow(address),
            LiveOptions {
                paint_cursor: false,
                live,
            },
        ) {
            Ok(live_capture) => live_capture,
            Err(error) => {
                log::debug!("thumbnails: window {address:x}: {error}");
                return None;
            }
        };
        let stopped: Signal<()> = Signal::new();
        let events = {
            let stopped = stopped.clone();
            live_capture.subscribe(move |event| {
                if let CaptureEvent::State(CaptureState::Stopped(_)) = event {
                    let stopped = stopped.clone();
                    hypertk::batch(move || stopped.emit(()));
                }
            })
        };
        Some(Thumbnail {
            texture: live_capture.texture(),
            stopped,
            capture: Some(live_capture),
            events: RefCell::new(Some(events)),
        })
    }
}

/// A window's address as `j/clients` gives it, bare hex (an optional `0x` is taken too).
pub fn parse_address(address: &str) -> Option<u64> {
    let hex = address.strip_prefix("0x").unwrap_or(address);
    if hex.is_empty() {
        return None;
    }
    u64::from_str_radix(hex, 16).ok()
}

/// One window's live picture: the texture a `CaptureView` shows, and `stopped` when the compositor ended the stream
/// (QML `ScreencopyView.stopped`: `CaptureEvent::State(CaptureState::Stopped(_))`). Dropping it ends the capture.
pub struct Thumbnail {
    /// The picture (`CaptureView::source`).
    pub texture: LiveTexture,
    /// `stopped`.
    pub stopped: Signal<()>,
    capture: Option<LiveCapture>,
    /// The capture's event subscription (dropped before the capture).
    events: RefCell<Option<hypertk::core::Subscription>>,
}

impl Drop for Thumbnail {
    fn drop(&mut self) {
        drop(self.events.borrow_mut().take());
        drop(self.capture.take());
    }
}

impl Thumbnail {
    /// A picture fed by nobody (tests set frames on `texture` and emit `stopped` themselves).
    #[allow(dead_code, reason = "part of the contract, for the tests")]
    pub fn detached() -> Thumbnail {
        Thumbnail {
            texture: LiveTexture::new(),
            stopped: Signal::new(),
            capture: None,
            events: RefCell::new(None),
        }
    }

    /// QML `live`: continuous frames, or one and then one per `capture_frame`.
    pub fn set_live(&self, live: bool) {
        if let Some(capture) = &self.capture {
            capture.set_live(live);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};

    #[test]
    fn headless_there_are_no_pictures() {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let thumbnails = Thumbnails::new(&shell);
        assert!(!thumbnails.available());
        assert!(thumbnails.window("55d0c1a0b2c0", true).is_none());
        let none = Thumbnails::none();
        assert!(!none.available());
        assert!(none.window("1", false).is_none());
    }

    #[test]
    fn addresses_are_bare_hex() {
        // ClientInfo::address: format!("{:x}", address), Quickshell's `address` without "0x".
        assert_eq!(parse_address("55d0c1a0b2c0"), Some(0x55d0_c1a0_b2c0));
        assert_eq!(parse_address("0x1f"), Some(0x1f));
        assert_eq!(parse_address("ff"), Some(255));
        assert_eq!(parse_address(""), None);
        assert_eq!(parse_address("zz"), None);
    }

    #[test]
    fn a_detached_picture_is_fed_by_its_owner() {
        let thumbnail = Thumbnail::detached();
        let stopped = Rc::new(Cell::new(0));
        let _s = {
            let stopped = stopped.clone();
            thumbnail
                .stopped
                .connect(move |()| stopped.set(stopped.get() + 1))
        };
        assert!(thumbnail.texture.frame().is_none());
        thumbnail.set_live(true);
        thumbnail.stopped.emit(());
        assert_eq!(stopped.get(), 1);
        let made = Rc::new(RefCell::new(Vec::new()));
        let thumbnails = {
            let made = made.clone();
            Thumbnails::with_factory(move |address, live| {
                made.borrow_mut().push((address.to_owned(), live));
                Some(Thumbnail::detached())
            })
        };
        assert!(thumbnails.available());
        assert!(thumbnails.window("abc", true).is_some());
        assert_eq!(*made.borrow(), [("abc".to_owned(), true)]);
    }
}
