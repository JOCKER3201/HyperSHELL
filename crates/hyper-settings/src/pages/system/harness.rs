// hyper-shell, no QML counterpart: what the system pages' item tests share (docs/SETTINGS.md section 13.1, test code K):
// a page mounted on a headless window as the window mounts it, taps on rows and on the parts of their controls, the
// open menu or dialog, and the store's values.
//
// Owner: settings-system.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use hypertk::Item;
use hypertk::core::geom::{Point, Size};
use hypertk::dconf::Variant;
use hypertk::input::{DeviceClass, MotionAction};
use hypertk::testing::HeadlessWindow;

use crate::data::KeyRef;
use crate::frame::page_view::{PageView, RowView};
use crate::host::{LocalDateTime, ThemeSource};
use crate::page::{PageContext, PageSpec};
use crate::services::{ServiceConfig, Services};
use crate::testing;
use crate::theme::Theme;

thread_local! {
    static CLOCK: Cell<u64> = const { Cell::new(1000) };
}

/// The next frame time (every call is 50 ms later than the one before).
fn now() -> Duration {
    CLOCK.with(|clock| {
        clock.set(clock.get() + 50);
        Duration::from_millis(clock.get())
    })
}

/// A page on a headless window.
pub struct Mounted {
    pub window: HeadlessWindow,
    pub context: Rc<PageContext>,
    pub view: Rc<PageView>,
}

/// The directories of the headless services of a context (fixtures go there before the page is mounted).
pub struct Dirs {
    /// `<dir>/root`.
    pub root: PathBuf,
    /// The data directory of the system (`<root>/usr/share`).
    pub share: PathBuf,
    /// The user's configuration directory.
    pub config: PathBuf,
    /// The user's data directory.
    pub data: PathBuf,
    /// The temporary directory.
    pub tmp: PathBuf,
}

impl Dirs {
    /// The directories of a configuration.
    pub fn of(config: &ServiceConfig) -> Dirs {
        Dirs {
            root: config.root.clone(),
            share: config.data_dirs[0].clone(),
            config: config
                .config_home
                .clone()
                .expect("a configuration directory"),
            data: config.data_home.clone().expect("a data directory"),
            tmp: config.tmp_dir.clone(),
        }
    }
}

/// Writes a file, creating its directories.
pub fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("a directory");
    std::fs::write(path, text).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
}

/// Mounts `page` on a headless window of 1100 × 900 dp over a context whose services are `services` (headless under
/// a fresh directory when `None`). The services' directories are those of [`Dirs`]: lay fixtures out first.
pub fn mount(page: &PageSpec, services: Option<Rc<Services>>) -> Mounted {
    let (window, context) = match services {
        None => testing::context(1100.0, 900.0),
        Some(services) => {
            let context = testing::context_on(testing::gnome_store(), services);
            let window = HeadlessWindow::new(Size::new(1100.0, 900.0));
            let overlay = context.overlay.item().clone();
            window.content_item().add_child(&overlay);
            overlay.anchors().fill(Some(&window.content_item()));
            (window, context)
        }
    };
    let view = PageView::new(&context, page);
    window.content_item().add_child(view.item());
    view.item().anchors().fill(Some(&window.content_item()));
    window.frame(now());
    Mounted {
        window,
        context,
        view,
    }
}

/// [`mount`] with a clock the test moves: the context's clock is this property (the shell's clock, which a real host
/// moves by the minute).
pub fn mount_with_clock(
    page: &PageSpec,
    services: Option<Rc<Services>>,
    clock: hypertk::Prop<LocalDateTime>,
) -> Mounted {
    let services = services.unwrap_or_else(|| services_named("harness-clock").0);
    let context = Rc::try_unwrap(testing::context_on(testing::gnome_store(), services))
        .unwrap_or_else(|_| panic!("a fresh context has no other holder"));
    let context = Rc::new(PageContext {
        clock: clock.read_only(),
        ..context
    });
    let window = HeadlessWindow::new(Size::new(1100.0, 900.0));
    let overlay = context.overlay.item().clone();
    window.content_item().add_child(&overlay);
    overlay.anchors().fill(Some(&window.content_item()));
    let view = PageView::new(&context, page);
    window.content_item().add_child(view.item());
    view.item().anchors().fill(Some(&window.content_item()));
    window.frame(now());
    Mounted {
        window,
        context,
        view,
    }
}

/// [`mount`] with the host's theme the test gives (the shell's scheme and mode, which a real host moves when the shell
/// makes new colours).
pub fn mount_with_theme(page: &PageSpec, theme: ThemeSource) -> Mounted {
    let services = services_named("harness-theme").0;
    let context = Rc::try_unwrap(testing::context_on(testing::gnome_store(), services))
        .unwrap_or_else(|_| panic!("a fresh context has no other holder"));
    let theme = Theme::new(&theme);
    let context = Rc::new(PageContext {
        overlay: crate::frame::overlay::Overlay::styled(
            Item::new(),
            theme.clone(),
            context.style.clone(),
        ),
        theme,
        ..context
    });
    let window = HeadlessWindow::new(Size::new(1100.0, 900.0));
    let overlay = context.overlay.item().clone();
    window.content_item().add_child(&overlay);
    overlay.anchors().fill(Some(&window.content_item()));
    let view = PageView::new(&context, page);
    window.content_item().add_child(view.item());
    view.item().anchors().fill(Some(&window.content_item()));
    window.frame(now());
    Mounted {
        window,
        context,
        view,
    }
}

fn services_named(name: &str) -> (Rc<Services>, Dirs) {
    services(name)
}

/// Services whose fixtures the test lays out first: headless under a fresh directory, with a name for it.
pub fn services(name: &str) -> (Rc<Services>, Dirs) {
    let config = ServiceConfig::headless(&testing::tmp_dir(name));
    let dirs = Dirs::of(&config);
    (Services::new(config, None), dirs)
}

impl Mounted {
    /// Runs frames for `ms` milliseconds (animations settle).
    pub fn settle(&self, ms: u64) {
        for _ in 0..(ms / 50).max(1) {
            self.window.frame(now());
        }
    }

    /// The row of an id or a key it places.
    pub fn row(&self, target: &str) -> Rc<RowView> {
        self.view
            .row(target)
            .unwrap_or_else(|| panic!("the page has no row {target}"))
    }

    /// A row's control text (`value_text`).
    pub fn text(&self, target: &str) -> String {
        let row = self.row(target);
        let control = row
            .control()
            .unwrap_or_else(|| panic!("{target} has no control"));
        control.value_text().get()
    }

    /// Whether a row is enabled (its control takes input).
    pub fn enabled(&self, target: &str) -> bool {
        self.view.reveal(target, false);
        self.settle(100);
        self.row(target).enabled()
    }

    /// Types text (one key per character) into the focused item.
    pub fn type_text(&self, text: &str) {
        for c in text.chars() {
            self.window.press_key(
                hypertk::input::Keysym(c as u32),
                0,
                Some(&c.to_string()),
                now(),
            );
        }
        self.settle(50);
    }

    /// Presses a key.
    pub fn key(&self, keysym: hypertk::input::Keysym) {
        self.window.press_key(keysym, 0, None, now());
        self.settle(50);
    }

    /// A tap on the middle of an item (window coordinates).
    pub fn tap_item(&self, item: &Item) {
        hypertk::settle();
        let rect = item.window_bounds();
        let at = Point::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
        self.window
            .motion(MotionAction::Down, DeviceClass::Mouse, at, now());
        self.window
            .motion(MotionAction::Up, DeviceClass::Mouse, at, now());
        self.settle(100);
    }

    /// Scrolls a row into view: the page lays out first (a page that grew, or a row that moved, has its height only
    /// after a frame), then the scroll, then the frames the scroll needs: until the row stays where it is (a press on
    /// a page that is still moving stops it instead of tapping), at most two seconds of frames.
    pub fn show(&self, target: &str) {
        self.settle(100);
        self.view.reveal(target, false);
        self.settle(100);
        // The page's height may have changed under the first scroll (rows above laying out): scroll again.
        self.view.reveal(target, false);
        self.settle(100);
        let Some(row) = self.view.row(target) else {
            return;
        };
        let mut last = row.item().window_bounds();
        let mut still = 0;
        for _ in 0..40 {
            self.window.frame(now());
            let bounds = row.item().window_bounds();
            still = if bounds == last { still + 1 } else { 0 };
            last = bounds;
            if still >= 2 {
                break;
            }
        }
    }

    /// A tap on a row (a toggle toggles, a dropdown opens), scrolled into view first.
    pub fn tap_row(&self, target: &str) {
        self.show(target);
        self.tap_item(self.row(target).item());
    }

    /// A tap on a row's control as a whole (an action's button), scrolled into view first.
    pub fn tap_control(&self, target: &str) {
        self.show(target);
        let row = self.row(target);
        let control = row
            .control()
            .unwrap_or_else(|| panic!("{target} has no control"));
        self.tap_item(control.item());
    }

    /// A tap on a named part of a row's control (`segment0`, `swatch3`, `button`, `field`).
    pub fn tap_part(&self, target: &str, part: &str) {
        self.show(target);
        let row = self.row(target);
        let control = row
            .control()
            .unwrap_or_else(|| panic!("{target} has no control"));
        let item = control
            .parts()
            .into_iter()
            .find(|(name, _)| *name == part)
            .unwrap_or_else(|| panic!("{target} has no part {part}"))
            .1;
        self.tap_item(&item);
    }

    /// The labels of the open menu's entries or dialog's buttons.
    pub fn entries(&self) -> Vec<String> {
        self.context
            .overlay
            .entries()
            .into_iter()
            .map(|(label, _)| label)
            .collect()
    }

    /// Activates the open menu's entry or dialog's button with this label.
    pub fn choose(&self, label: &str) {
        assert!(
            self.context.overlay.activate(label),
            "the overlay has no entry {label}: {:?}",
            self.entries()
        );
        self.settle(100);
    }

    /// Answers the open confirmation dialog with its accept button (the one that is not Cancel).
    pub fn accept(&self) {
        let accept = self
            .entries()
            .into_iter()
            .find(|label| label != "Cancel")
            .expect("a dialog with an accept button");
        self.choose(&accept);
    }

    /// A key's effective value.
    pub fn get(&self, path: &str) -> Variant {
        self.context
            .store
            .value(&KeyRef::owned(path.to_owned()))
            .unwrap_or_else(|| panic!("{path} is in the model"))
            .get()
    }

    /// Writes a key as the user's value (as another program would).
    pub fn set(&self, path: &str, value: Variant) {
        self.context
            .store
            .value(&KeyRef::owned(path.to_owned()))
            .unwrap_or_else(|| panic!("{path} is in the model"))
            .set(value)
            .unwrap_or_else(|error| panic!("{path}: {error}"));
        self.settle(100);
    }

    /// Whether a key has a user value.
    pub fn is_set(&self, path: &str) -> bool {
        self.context
            .store
            .value(&KeyRef::owned(path.to_owned()))
            .unwrap_or_else(|| panic!("{path} is in the model"))
            .is_set()
            .get()
    }
}
