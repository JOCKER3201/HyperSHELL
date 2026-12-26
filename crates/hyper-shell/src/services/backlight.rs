// hyper-shell, no QML counterpart: the screen's backlight for the OSD (Modules/Osd/Backlight.qml) and the shade's
// slider (Modules/Shade/Brightness.qml), which ran `brightnessctl` (info, set) and watched `actual_brightness`; bound in
// P2 to hypertk-svc-hardware's `Backlight` with logind's `SetBrightness` (docs/SHELL.md, "Native replacements").
//
// PORT: brightnessctl's device choice (the first backlight it finds) becomes `Backlight::open_preferred` (firmware,
// then platform, then raw); `set N%` becomes a raw value written through logind. `HYPER_SHELL_BACKLIGHT_DIR` names a
// stand-in tree (`<dir>/<device>/{brightness,actual_brightness,max_brightness}`, as /sys/class/backlight): its devices
// are listed from there (the same preference, by the `type` file) and written directly (the `brightness` file),
// never through logind. hypertk-svc-hardware's roots name a sysfs root (`<sys>/class/backlight`), not a class
// directory, so the stand-in tree is read and written here with std. Either way `actual_brightness` is watched with
// inotify, as the QML's FileView watched it, besides the kernel's uevents (the hardware path). brightnessctl wrote at
// once; logind's writer is known only once the system bus and the session answer, so a value asked before that waits
// for it (the last one asked is written then) instead of being dropped.
//
// Owner: p2-core.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

use hypertk::core::{EventLoop, Registration, WatchMask};
use hypertk::{App, Prop, Signal};
use hypertk_dbus::Bus;
use hypertk_svc_hardware::{BrightnessWriter, Roots, SessionBrightness, Subscription, Uevents};

use crate::context::DevHooks;

/// The device behind the adapter.
enum Device {
    /// Tests: requests are recorded.
    Headless,
    /// No backlight (or not found yet).
    None,
    /// A backlight of /sys/class/backlight, written through logind once the session is known.
    Hardware {
        backlight: hypertk_svc_hardware::Backlight,
        writer: Rc<RefCell<WriterState>>,
        _uevents: Uevents,
        _subscription: Subscription,
    },
    /// A device directory of the stand-in tree, written directly.
    Tree { dir: PathBuf },
}

/// The hardware backlight's writer: logind's, once the session is known.
enum WriterState {
    /// The system bus and logind's session are being asked; writes wait.
    Connecting,
    Ready(BrightnessWriter),
    /// No session (or no system bus): writes fail.
    Failed,
}

/// The backlight. Without one (a desktop monitor, or headless): `device` is "".
pub struct Backlight {
    /// The device's name under /sys/class/backlight ("" for none): brightnessctl's `--device`.
    pub device: Prop<String>,
    /// `max_brightness`.
    pub max: Prop<f64>,
    /// `actual_brightness`, followed as it changes (uevents and a watch on the file, as the QML's FileView watched it);
    /// `None` until read.
    pub raw: Prop<Option<f64>>,
    /// Every reading of `actual_brightness`, its value changed or not (the QML's FileView `onLoaded`, which set the
    /// OSD's level from each reading, the one after a write included).
    pub readings: Signal<()>,
    recorded: RefCell<Vec<String>>,
    backend: RefCell<Device>,
    /// The inotify watch of `actual_brightness`.
    watch: RefCell<Option<Registration>>,
    /// The value asked while a write is under way (merged into the last).
    pending: Cell<Option<u32>>,
    writing: Cell<bool>,
    this: Weak<Backlight>,
}

impl Backlight {
    /// The preferred backlight under /sys/class/backlight, or under `hooks.backlight_dir`.
    pub fn connect(app: &App, hooks: &DevHooks) -> Rc<Backlight> {
        let backlight = Backlight::with_backend(Device::None);
        match &hooks.backlight_dir {
            Some(dir) => backlight.open_tree(dir),
            None => backlight.open_hardware(&app.event_loop()),
        }
        backlight
    }

    /// The preferred device of a stand-in tree (`HYPER_SHELL_BACKLIGHT_DIR`; tests).
    #[allow(dead_code, reason = "the tests open a fixture tree")]
    pub fn open_dir(dir: &Path) -> Rc<Backlight> {
        let backlight = Backlight::with_backend(Device::None);
        backlight.open_tree(dir);
        backlight
    }

    /// Without backend: tests set the props and read `recorded`.
    pub fn headless() -> Rc<Backlight> {
        Backlight::with_backend(Device::Headless)
    }

    fn with_backend(backend: Device) -> Rc<Backlight> {
        Rc::new_cyclic(|this| Backlight {
            device: Prop::new(String::new()),
            max: Prop::new(0.0),
            raw: Prop::new(None),
            readings: Signal::new(),
            recorded: RefCell::new(Vec::new()),
            backend: RefCell::new(backend),
            watch: RefCell::new(None),
            pending: Cell::new(None),
            writing: Cell::new(false),
            this: this.clone(),
        })
    }

    /// The stand-in tree's preferred device.
    fn open_tree(self: &Rc<Self>, dir: &Path) {
        let Some(name) = preferred_in(dir) else {
            return;
        };
        let device_dir = dir.join(&name);
        let max = match read_number(&device_dir.join("max_brightness")) {
            Ok(max) => max,
            Err(error) => {
                log::warn!("backlight: {}: {error}", device_dir.display());
                return;
            }
        };
        *self.backend.borrow_mut() = Device::Tree {
            dir: device_dir.clone(),
        };
        hypertk::batch(|| {
            self.max.set(f64::from(max));
            self.device.set(name);
        });
        self.watch_actual(&device_dir.join("actual_brightness"));
        self.refresh();
    }

    /// /sys/class/backlight's preferred device, its uevents, and logind's writer once the session is known.
    fn open_hardware(self: &Rc<Self>, event_loop: &EventLoop) {
        let uevents = match Uevents::open() {
            Ok(uevents) => uevents,
            Err(error) => {
                log::warn!("backlight: uevents: {error}");
                return;
            }
        };
        let connect = async {
            let bus = Bus::system()
                .await
                .map_err(|error| format!("the system bus: {error}"))?;
            SessionBrightness::connect(&bus, None)
                .await
                .map(BrightnessWriter::Logind)
                .map_err(|error| format!("logind: {error}"))
        };
        self.open_hardware_with(&Roots::default(), &uevents, event_loop, connect);
    }

    /// The preferred device under `roots`, followed through `uevents`, written through the writer `connect` yields
    /// (values asked before it is known wait for it).
    fn open_hardware_with(
        self: &Rc<Self>,
        roots: &Roots,
        uevents: &Uevents,
        event_loop: &EventLoop,
        connect: impl Future<Output = Result<BrightnessWriter, String>> + 'static,
    ) {
        let uevents = uevents.clone();
        let backlight = match hypertk_svc_hardware::Backlight::open_preferred(roots, &uevents) {
            Ok(Some(backlight)) => backlight,
            Ok(None) => return,
            Err(error) => {
                log::debug!("backlight: {error}");
                return;
            }
        };
        let weak: Weak<Backlight> = Rc::downgrade(self);
        let subscription = backlight.subscribe(move |_| {
            if let Some(adapter) = weak.upgrade() {
                adapter.read_hardware();
            }
        });
        let writer = Rc::new(RefCell::new(WriterState::Connecting));
        {
            let (writer, weak) = (writer.clone(), Rc::downgrade(self));
            event_loop
                .spawn_local(async move {
                    let state = match connect.await {
                        Ok(ready) => WriterState::Ready(ready),
                        Err(error) => {
                            log::warn!("backlight: {error}");
                            WriterState::Failed
                        }
                    };
                    *writer.borrow_mut() = state;
                    // A value asked meanwhile is written now (or fails, without a session).
                    if let Some(adapter) = weak.upgrade() {
                        adapter.flush();
                    }
                })
                .detach();
        }
        let name = backlight.name();
        let max = backlight.max_brightness();
        let actual = roots
            .class("backlight")
            .join(&name)
            .join("actual_brightness");
        *self.backend.borrow_mut() = Device::Hardware {
            backlight,
            writer,
            _uevents: uevents,
            _subscription: subscription,
        };
        hypertk::batch(|| {
            self.max.set(f64::from(max));
            self.device.set(name);
        });
        self.watch_actual(&actual);
        self.read_hardware();
    }

    /// The hardware backlight's `actual_brightness` into `raw`.
    fn read_hardware(&self) {
        let read = match &*self.backend.borrow() {
            Device::Hardware { backlight, .. } => {
                self.raw.set(Some(f64::from(backlight.actual_brightness())));
                true
            }
            _ => false,
        };
        if read {
            self.readings.emit(());
        }
    }

    /// Follows changes of `actual_brightness` (the QML's `watchChanges`).
    fn watch_actual(self: &Rc<Self>, file: &Path) {
        let Some(event_loop) = EventLoop::current() else {
            return;
        };
        let weak = Rc::downgrade(self);
        match event_loop.watch_path(
            file,
            WatchMask(WatchMask::MODIFY.0 | WatchMask::CLOSE_WRITE.0),
            move |_event| {
                if let Some(adapter) = weak.upgrade() {
                    adapter.refresh();
                }
            },
        ) {
            Ok(registration) => *self.watch.borrow_mut() = Some(registration),
            Err(error) => log::debug!("backlight: watching {}: {error}", file.display()),
        }
    }

    /// There is a backlight; tracked.
    pub fn available(&self) -> bool {
        self.device.with(|device| !device.is_empty())
    }

    /// `actual_brightness / max_brightness` (`backlightModel.level`); `None` before the first reading; tracked.
    pub fn fraction(&self) -> Option<f64> {
        let max = self.max.get();
        self.raw
            .get()
            .filter(|_| max > 0.0)
            .map(|raw| hyper_shell_logic::osd::backlight_model::level(raw, max))
    }

    /// Writes a raw brightness (clamped to 0..=max), then reads it back. Writes asked while one is under way are
    /// merged into the last. Headless: records `set <raw>`.
    pub fn set_raw(&self, raw: u32) {
        if matches!(*self.backend.borrow(), Device::Headless) {
            self.recorded.borrow_mut().push(format!("set {raw}"));
            return;
        }
        if !self.available() {
            return;
        }
        let max = self.max.get_untracked();
        let clamped = if max > 0.0 { raw.min(max as u32) } else { raw };
        self.pending.set(Some(clamped));
        self.flush();
    }

    /// Sends the pending value unless a write is under way.
    fn flush(&self) {
        if self.writing.get() || self.waiting_for_writer() {
            return;
        }
        let Some(value) = self.pending.take() else {
            return;
        };
        let write: Box<dyn std::future::Future<Output = Result<(), String>>> =
            match &*self.backend.borrow() {
                Device::Tree { dir } => {
                    let file = dir.join("brightness");
                    Box::new(async move {
                        std::fs::write(&file, format!("{value}\n"))
                            .map_err(|error| format!("{}: {error}", file.display()))
                    })
                }
                Device::Hardware {
                    backlight, writer, ..
                } => {
                    let writer = match &*writer.borrow() {
                        WriterState::Ready(writer) => Some(writer.clone()),
                        WriterState::Connecting | WriterState::Failed => None,
                    };
                    let backlight = backlight.clone();
                    Box::new(async move {
                        match writer {
                            Some(writer) => backlight
                                .set(value, &writer)
                                .await
                                .map_err(|error| error.to_string()),
                            None => Err("logind has no session for this shell".to_owned()),
                        }
                    })
                }
                Device::Headless | Device::None => return,
            };
        let Some(event_loop) = EventLoop::current() else {
            return;
        };
        self.writing.set(true);
        let weak = self.this.clone();
        let write = Box::into_pin(write);
        event_loop
            .spawn_local(async move {
                if let Err(error) = write.await {
                    log::warn!("backlight: {error}");
                }
                if let Some(adapter) = weak.upgrade() {
                    adapter.writing.set(false);
                    adapter.refresh();
                    adapter.flush();
                }
            })
            .detach();
    }

    /// The hardware backlight's writer is not known yet (the pending value waits for it).
    fn waiting_for_writer(&self) -> bool {
        matches!(
            &*self.backend.borrow(),
            Device::Hardware { writer, .. } if matches!(*writer.borrow(), WriterState::Connecting)
        )
    }

    /// Reads `actual_brightness` again (the shade reads it each time it opens).
    pub fn refresh(&self) {
        let read = match &*self.backend.borrow() {
            Device::Hardware { backlight, .. } => {
                if let Err(error) = backlight.refresh() {
                    log::debug!("backlight: {error}");
                }
                self.raw.set(Some(f64::from(backlight.actual_brightness())));
                true
            }
            Device::Tree { dir } => match read_number(&dir.join("actual_brightness")) {
                Ok(raw) => {
                    self.raw.set(Some(f64::from(raw)));
                    true
                }
                Err(error) => {
                    log::debug!("backlight: {error}");
                    false
                }
            },
            Device::Headless | Device::None => false,
        };
        // Emitted once the backend is no longer borrowed: a handler may ask the adapter again.
        if read {
            self.readings.emit(());
        }
    }

    /// Headless: the requests made, one line each, oldest first (taken).
    #[allow(
        dead_code,
        reason = "the headless adapters and requests serve the unit tests (docs/SHELL.md section 22)"
    )]
    pub fn recorded(&self) -> Vec<String> {
        std::mem::take(&mut *self.recorded.borrow_mut())
    }
}

/// A sysfs number file (`actual_brightness`, `max_brightness`).
fn read_number(file: &Path) -> io::Result<u32> {
    let text = std::fs::read_to_string(file)?;
    text.trim().parse().map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{}: {text:?}", file.display()),
        )
    })
}

/// The preferred device of a backlight class directory: `firmware` before `platform` before `raw` (by the `type`
/// file; other or missing types last), ties by name; `None` without one.
fn preferred_in(dir: &Path) -> Option<String> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut devices: Vec<(u8, String)> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().join("max_brightness").is_file())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .map(|name| {
            let rank = match std::fs::read_to_string(dir.join(&name).join("type"))
                .unwrap_or_default()
                .trim()
            {
                "firmware" => 0,
                "platform" => 1,
                "raw" => 2,
                _ => 3,
            };
            (rank, name)
        })
        .collect();
    devices.sort();
    devices.into_iter().next().map(|(_, name)| name)
}

#[cfg(test)]
mod tests;
