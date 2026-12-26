// Ported from hyper-shell (Apache-2.0):
//   Modules/Osd/Osd.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: Pipewire is the `Audio` adapter (a change of the default sink's snapshot with the same id is a volume or mute
// change, another id a new sink); the module (`load_module("Osd")`) makes an `OsdScreen` per screen and registers the
// IPC target `osd`. `onSinkChanged` (the sink object replaced) is a change of the snapshot's id; `onAudioReadyChanged`
// a change of `audioReady`; the `Connections` on the sink's audio (`volumesChanged`, `mutedChanged`) a change of the
// same sink's volume or mute. A headless context (no `App`) makes no screens, one without an IPC server registers no
// target.
//
// Owner: p2-osd-power-tray-dialogs.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::osd::osd_model::{self, LevelState};
use hypertk::{
    Dispose, Instantiator, IpcHandler, IpcServer, IpcType, IpcValue, Memo, Prop, Screen,
    Subscription, Timer,
};

use crate::context::Shell;
use crate::osd::backlight::Backlight;
use crate::osd::osd_screen::OsdScreen;
use crate::services::audio::AudioNode;
use crate::shell::Module;

/// What the pill shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OsdKind {
    #[default]
    Volume,
    Brightness,
}

/// How long the pill stays after the last change or touch (`osdModel.TIMEOUT_MS`).
const HIDE_MS: u64 = osd_model::TIMEOUT_MS as u64;
/// How long a requested volume is stepped from before PipeWire's reading counts again (`forgetRequest`).
const FORGET_MS: u64 = 400;

/// The volume and brightness indicator.
#[allow(
    dead_code,
    reason = "the QML file's properties (docs/SHELL.md section 22), read by its tests; the children live as long as it"
)]
pub struct Osd {
    /// `kind`.
    pub kind: Prop<OsdKind>,
    /// `open`.
    pub open: Prop<bool>,
    /// `shownScreen`.
    pub shown_screen: Prop<String>,
    /// `held`.
    pub held: Prop<bool>,
    /// `audioReady`.
    pub audio_ready: Memo<bool>,
    /// `brightnessAvailable`.
    pub brightness_available: Memo<bool>,
    /// `level`.
    pub level: Memo<f64>,
    /// `muted`.
    pub muted: Memo<bool>,
    /// `label`.
    pub label: Memo<String>,
    /// `buttonIcon`.
    pub button_icon: Memo<String>,
    /// `minimum`.
    pub minimum: Memo<f64>,
    /// `volumeState`.
    pub volume_state: Prop<LevelState>,
    /// `brightnessState`.
    pub brightness_state: Prop<LevelState>,
    /// `requestedVolume`: NaN while none.
    pub requested_volume: Prop<f64>,
    /// The backlight.
    pub backlight: Rc<Backlight>,
    shell: Shell,
    /// `sink`: `Pipewire.defaultAudioSink`.
    sink: Prop<Option<AudioNode>>,
    hide_timer: Timer,
    forget_request: Timer,
    screens: RefCell<Option<Instantiator<ScreenSlot, Screen>>>,
    ipc: RefCell<Option<IpcHandler>>,
    subscriptions: RefCell<Vec<Subscription>>,
}

/// An `OsdScreen`, or none when its screen's profile could not be made (the instantiator's object).
#[derive(Clone)]
struct ScreenSlot(Option<Rc<OsdScreen>>);

impl PartialEq for ScreenSlot {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

impl Dispose for ScreenSlot {
    fn dispose(&self) {
        if let Some(screen) = &self.0 {
            screen.close();
        }
    }
}

impl Osd {
    pub fn new(shell: &Shell) -> Result<Rc<Osd>, hypertk::Error> {
        let backlight = Backlight::new(shell);
        let sink = shell.services.audio.default_sink.clone();
        let kind = Prop::new(OsdKind::Volume);
        let audio_ready = {
            let sink = sink.clone();
            Memo::new(move || {
                sink.with(|sink| {
                    sink.as_ref()
                        .is_some_and(|sink| sink.has_audio && sink.ready)
                })
            })
        };
        let brightness_available = {
            let available = backlight.available.clone();
            Memo::new(move || available.get())
        };
        let level = {
            let (kind, audio_ready, sink, backlight_level) = (
                kind.clone(),
                audio_ready.clone(),
                sink.clone(),
                backlight.level.clone(),
            );
            Memo::new(move || match kind.get() {
                OsdKind::Volume => {
                    if audio_ready.get() {
                        sink.with(|sink| sink.as_ref().map_or(0.0, |sink| sink.volume.min(1.0)))
                    } else {
                        0.0
                    }
                }
                OsdKind::Brightness => {
                    let level = backlight_level.get();
                    if level.is_nan() { 0.0 } else { level }
                }
            })
        };
        let muted = {
            let (kind, audio_ready, sink) = (kind.clone(), audio_ready.clone(), sink.clone());
            Memo::new(move || {
                kind.get() == OsdKind::Volume
                    && audio_ready.get()
                    && sink.with(|sink| sink.as_ref().is_some_and(|sink| sink.muted))
            })
        };
        let label = {
            let kind = kind.clone();
            Memo::new(move || match kind.get() {
                OsdKind::Volume => "Volume".to_owned(),
                OsdKind::Brightness => "Brightness".to_owned(),
            })
        };
        let button_icon = {
            let (kind, level, muted) = (kind.clone(), level.clone(), muted.clone());
            Memo::new(move || {
                match kind.get() {
                    OsdKind::Volume => osd_model::volume_icon(level.get(), muted.get()),
                    OsdKind::Brightness => osd_model::brightness_icon(level.get()),
                }
                .to_owned()
            })
        };
        let minimum = {
            let kind = kind.clone();
            Memo::new(move || match kind.get() {
                OsdKind::Volume => 0.0,
                OsdKind::Brightness => crate::osd::backlight::MINIMUM,
            })
        };
        let osd = Rc::new_cyclic(|this: &Weak<Osd>| {
            let hide_timer = Timer::with_interval(Duration::from_millis(HIDE_MS));
            {
                let this = this.clone();
                hide_timer
                    .triggered
                    .connect(move |_| {
                        if let Some(osd) = this.upgrade() {
                            osd.hide();
                        }
                    })
                    .detach();
            }
            let forget_request = Timer::with_interval(Duration::from_millis(FORGET_MS));
            let requested_volume = Prop::new(f64::NAN);
            {
                let requested_volume = requested_volume.clone();
                forget_request
                    .triggered
                    .connect(move |_| requested_volume.set(f64::NAN))
                    .detach();
            }
            Osd {
                kind,
                open: Prop::new(false),
                shown_screen: Prop::new(String::new()),
                held: Prop::new(false),
                audio_ready,
                brightness_available,
                level,
                muted,
                label,
                button_icon,
                minimum,
                volume_state: Prop::new(LevelState::default()),
                brightness_state: Prop::new(LevelState::default()),
                requested_volume,
                backlight,
                shell: shell.clone(),
                sink,
                hide_timer,
                forget_request,
                screens: RefCell::new(None),
                ipc: RefCell::new(None),
                subscriptions: RefCell::new(Vec::new()),
            }
        });
        osd.watch();
        if let Some(server) = &shell.ipc {
            let handler = osd.register_ipc(server);
            *osd.ipc.borrow_mut() = Some(handler);
        }
        if let Some(app) = &shell.app {
            let (creator, weak) = (shell.clone(), Rc::downgrade(&osd));
            let screens = hypertk::per_screen(app, move |screen| {
                let Some(osd) = weak.upgrade() else {
                    return ScreenSlot(None);
                };
                match OsdScreen::new(&creator, screen, &osd) {
                    Ok(screen) => ScreenSlot(Some(screen)),
                    Err(error) => {
                        log::warn!("{}: {error}", screen.name());
                        ScreenSlot(None)
                    }
                }
            });
            *osd.screens.borrow_mut() = Some(screens);
        }
        Ok(osd)
    }

    /// The watches of the QML's `onSinkChanged`, `onAudioReadyChanged`, the sink's `Connections` and the
    /// backlight's `onDeviceChanged`/`onLevelChanged`.
    fn watch(self: &Rc<Self>) {
        let mut subscriptions = Vec::new();
        let last_sink: Rc<RefCell<Option<AudioNode>>> =
            Rc::new(RefCell::new(self.sink.get_untracked()));
        let last_ready = Rc::new(Cell::new(self.audio_ready.get_untracked()));
        if last_ready.get() {
            self.sample_volume();
        }
        // The adapters read before the module was made (the QML's Backlight and Pipewire objects report their first
        // reading after the Osd exists): that reading only starts the comparison.
        self.sample_brightness();
        {
            let weak = Rc::downgrade(self);
            subscriptions.push(self.sink.on_change(move |sink| {
                let Some(osd) = weak.upgrade() else {
                    return;
                };
                let old = last_sink.replace(sink.clone());
                let same_sink =
                    old.as_ref().map(|node| node.id) == sink.as_ref().map(|node| node.id);
                if !same_sink {
                    osd.volume_state.set(LevelState::default());
                    osd.requested_volume.set(f64::NAN);
                }
                let ready = osd.audio_ready.get_untracked();
                // A new sink object in Quickshell is bound and becomes ready after it is the default: its first
                // reading (here, at once when the snapshot is ready) only starts the comparison.
                if ready != last_ready.get() || !same_sink {
                    last_ready.set(ready);
                    osd.volume_state.set(LevelState::default());
                    osd.sample_volume();
                } else if same_sink
                    && let (Some(old), Some(new)) = (&old, sink)
                    && (old.volume != new.volume || old.muted != new.muted)
                {
                    osd.sample_volume();
                }
            }));
        }
        {
            let weak = Rc::downgrade(self);
            subscriptions.push(self.backlight.device.on_change(move |_| {
                if let Some(osd) = weak.upgrade() {
                    osd.brightness_state.set(LevelState::default());
                }
            }));
        }
        {
            let weak = Rc::downgrade(self);
            subscriptions.push(self.backlight.level.on_change(move |_| {
                if let Some(osd) = weak.upgrade() {
                    osd.sample_brightness();
                }
            }));
        }
        self.subscriptions.borrow_mut().extend(subscriptions);
    }

    /// `show(what)`.
    pub fn show(&self, kind: OsdKind) {
        hypertk::batch(|| {
            self.kind.set(kind);
            self.shown_screen
                .set(self.shell.shell_state.focused_screen());
            self.open.set(true);
            self.keep_open();
        });
    }

    /// `keepOpen()`.
    pub fn keep_open(&self) {
        if !self.held.get_untracked() {
            self.hide_timer.restart();
        }
    }

    /// `hold(value)`.
    pub fn hold(&self, value: bool) {
        self.held.set(value);
        if value {
            self.hide_timer.stop();
        } else if self.open.get_untracked() {
            self.hide_timer.restart();
        }
    }

    /// `hide()`.
    pub fn hide(&self) {
        hypertk::batch(|| {
            self.open.set(false);
            self.held.set(false);
            self.hide_timer.stop();
        });
    }

    /// `currentVolume()`.
    pub fn current_volume(&self) -> f64 {
        let requested = self.requested_volume.get_untracked();
        if requested.is_nan() {
            self.sink
                .get_untracked()
                .map_or(0.0, |sink| sink.volume.min(1.0))
        } else {
            requested
        }
    }

    /// `setVolume(value)`.
    pub fn set_volume(&self, value: f64) {
        if !self.audio_ready.get_untracked() {
            return;
        }
        let Some((id, muted)) = self.sink.get_untracked().map(|sink| (sink.id, sink.muted)) else {
            return;
        };
        let requested = value.clamp(0.0, 1.0);
        self.requested_volume.set(requested);
        self.forget_request.restart();
        let audio = &self.shell.services.audio;
        if muted && requested > 0.0 {
            audio.set_muted(id, false);
        }
        audio.set_volume(id, requested);
        self.show(OsdKind::Volume);
    }

    /// `toggleMute()`.
    pub fn toggle_mute(&self) {
        if !self.audio_ready.get_untracked() {
            return;
        }
        let Some((id, muted)) = self.sink.get_untracked().map(|sink| (sink.id, sink.muted)) else {
            return;
        };
        self.shell.services.audio.set_muted(id, !muted);
        self.show(OsdKind::Volume);
    }

    /// `setLevel(value)`: the slider's request on the pill that is up.
    pub fn set_level(&self, value: f64) {
        if self.kind.get_untracked() == OsdKind::Volume {
            self.set_volume(value);
        } else {
            self.backlight.request(value);
        }
    }

    /// `stepLevel(direction)`.
    pub fn step_level(&self, direction: i32) {
        if self.kind.get_untracked() == OsdKind::Volume {
            if self.audio_ready.get_untracked() {
                self.set_volume(osd_model::step(
                    self.current_volume(),
                    direction,
                    None,
                    None,
                    None,
                ));
            }
        } else {
            self.step_brightness(direction);
        }
    }

    /// `stepBrightness(direction)`.
    pub fn step_brightness(&self, direction: i32) {
        let level = self.backlight.level.get_untracked();
        if !self.backlight.available.get_untracked() || level.is_nan() {
            log::info!("osd: no backlight to change");
            return;
        }
        self.backlight.request(osd_model::step(
            level,
            direction,
            Some(osd_model::STEP),
            Some(crate::osd::backlight::MINIMUM),
            Some(1.0),
        ));
        self.show(OsdKind::Brightness);
    }

    /// `shadeInSight()`: the shade is open on the focused screen.
    fn shade_in_sight(&self) -> bool {
        let state = &self.shell.shell_state;
        let shade = state.shade_screen.get_untracked();
        !shade.is_empty() && shade == state.focused_screen()
    }

    /// `sampleVolume()`.
    fn sample_volume(&self) {
        if !self.audio_ready.get_untracked() {
            return;
        }
        let Some((volume, muted)) = self
            .sink
            .get_untracked()
            .map(|sink| (sink.volume.min(1.0), sink.muted))
        else {
            return;
        };
        let result = osd_model::observe(&self.volume_state.get_untracked(), volume, muted);
        self.volume_state.set(result.state);
        if result.changed && !self.shade_in_sight() {
            self.show(OsdKind::Volume);
        }
    }

    /// `sampleBrightness()`.
    fn sample_brightness(&self) {
        let level = self.backlight.level.get_untracked();
        if !self.backlight.available.get_untracked() || level.is_nan() {
            return;
        }
        let result = osd_model::observe(&self.brightness_state.get_untracked(), level, false);
        self.brightness_state.set(result.state);
        if result.changed && !self.shade_in_sight() {
            self.show(OsdKind::Brightness);
        }
    }

    /// Registers the target `osd`: `volumeUp`, `volumeDown`, `mute`, `brightnessUp`, `brightnessDown` (all void).
    pub fn register_ipc(self: &Rc<Self>, server: &IpcServer) -> IpcHandler {
        let handler = IpcHandler::new(server, "osd");
        let void = |name: &str, f: fn(&Osd)| {
            let weak = Rc::downgrade(self);
            handler.function(name, &[], IpcType::Void, move |_| {
                if let Some(osd) = weak.upgrade() {
                    f(&osd);
                }
                IpcValue::Void
            });
        };
        void("volumeUp", |osd| {
            if osd.audio_ready.get_untracked() {
                osd.set_volume(osd_model::step(osd.current_volume(), 1, None, None, None));
            }
        });
        void("volumeDown", |osd| {
            if osd.audio_ready.get_untracked() {
                osd.set_volume(osd_model::step(osd.current_volume(), -1, None, None, None));
            }
        });
        void("mute", Osd::toggle_mute);
        void("brightnessUp", |osd| osd.step_brightness(1));
        void("brightnessDown", |osd| osd.step_brightness(-1));
        handler
    }
}

impl Module for Osd {
    fn close(&self) {
        let screens = self.screens.borrow_mut().take();
        drop(screens);
        self.ipc.borrow_mut().take();
        self.hide_timer.stop();
        self.forget_request.stop();
        self.subscriptions.borrow_mut().clear();
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use hypertk::core::EventLoop;
    use hypertk::core::testing::ShortTempDir;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::ipc::testing::call;

    fn shell() -> Shell {
        ShellContext::headless(HeadlessOptions::default())
    }

    fn sink(id: u32, volume: f64, muted: bool) -> AudioNode {
        AudioNode {
            id,
            name: format!("sink-{id}"),
            is_sink: true,
            has_audio: true,
            ready: true,
            volume,
            muted,
            ..AudioNode::default()
        }
    }

    /// Runs the loop for `duration` (timers fire).
    fn run_for(event_loop: &EventLoop, duration: Duration) {
        let end = Instant::now() + duration;
        while Instant::now() < end {
            event_loop
                .dispatch(Some(Duration::from_millis(10)))
                .expect("the loop dispatches");
        }
    }

    #[test]
    fn no_pill_at_start_up_and_a_change_shows_it() {
        let shell = shell();
        let audio = &shell.services.audio;
        audio.default_sink.set(Some(sink(40, 0.3, false)));
        let osd = Osd::new(&shell).unwrap();
        assert!(osd.audio_ready.get());
        assert!(!osd.open.get());
        // The first reading of a sink that becomes ready: no pill.
        audio.default_sink.set(None);
        assert!(!osd.audio_ready.get());
        audio.default_sink.set(Some(sink(41, 0.3, false)));
        assert!(!osd.open.get());
        // Noise below EPSILON: no pill.
        audio.default_sink.set(Some(sink(41, 0.302, false)));
        assert!(!osd.open.get());
        // A real change: the pill on the focused screen.
        audio.default_sink.set(Some(sink(41, 0.35, false)));
        assert!(osd.open.get());
        assert_eq!(osd.kind.get(), OsdKind::Volume);
        assert_eq!(osd.shown_screen.get(), shell.shell_state.focused_screen());
        assert!((osd.level.get() - 0.35).abs() < 1e-9);
        assert_eq!(osd.label.get(), "Volume");
        assert_eq!(osd.button_icon.get(), "volume_down");
        osd.hide();
        // Mute alone is a change.
        audio.default_sink.set(Some(sink(41, 0.35, true)));
        assert!(osd.open.get());
        assert!(osd.muted.get());
        assert_eq!(osd.button_icon.get(), "volume_off");
        osd.hide();
        // Another sink starts the comparison over: no pill for its first reading, the next change shows it.
        audio.default_sink.set(Some(sink(42, 0.8, false)));
        assert!(!osd.open.get());
        assert_eq!(
            osd.volume_state.get(),
            LevelState {
                known: true,
                level: 0.8,
                muted: false
            }
        );
        // Over 100 %: the level is capped at 1.
        audio.default_sink.set(Some(sink(42, 1.4, false)));
        assert!(osd.open.get());
        assert_eq!(osd.level.get(), 1.0);
        assert_eq!(osd.button_icon.get(), "volume_up");
    }

    #[test]
    fn not_while_the_shade_is_in_sight() {
        let shell = shell();
        let audio = &shell.services.audio;
        audio.default_sink.set(Some(sink(40, 0.3, false)));
        let osd = Osd::new(&shell).unwrap();
        shell
            .shell_state
            .open_shade(&shell.shell_state.focused_screen(), "quickSettings");
        audio.default_sink.set(Some(sink(40, 0.6, false)));
        assert!(!osd.open.get());
        // The keys still show it.
        osd.step_level(1);
        assert!(osd.open.get());
    }

    #[test]
    fn steps_from_the_requested_volume() {
        let shell = shell();
        let audio = &shell.services.audio;
        audio.default_sink.set(Some(sink(40, 0.47, false)));
        let osd = Osd::new(&shell).unwrap();
        // 47 % up is 50 %; PipeWire has not answered yet: the next step goes from 50 %.
        osd.step_level(1);
        osd.step_level(1);
        assert_eq!(audio.recorded(), ["volume 40 0.5", "volume 40 0.55"]);
        assert_eq!(osd.requested_volume.get(), 0.55);
        assert!(osd.open.get());
        // Unmuted by a volume up, not by a volume of 0.
        audio.default_sink.set(Some(sink(40, 0.55, true)));
        osd.set_volume(0.0);
        assert_eq!(audio.recorded(), ["volume 40 0"]);
        osd.set_volume(0.2);
        assert_eq!(audio.recorded(), ["mute 40 false", "volume 40 0.2"]);
        // Mute toggles.
        osd.toggle_mute();
        assert_eq!(audio.recorded(), ["mute 40 false"]);
        audio.default_sink.set(Some(sink(40, 0.2, false)));
        osd.toggle_mute();
        assert_eq!(audio.recorded(), ["mute 40 true"]);
        // Without a ready sink nothing happens.
        audio.default_sink.set(None);
        osd.step_level(1);
        osd.toggle_mute();
        assert!(audio.recorded().is_empty());
    }

    #[test]
    fn the_request_is_forgotten_after_400_ms_and_the_pill_goes_after_3_s() {
        let event_loop = EventLoop::new().unwrap();
        let shell = shell();
        let audio = &shell.services.audio;
        audio.default_sink.set(Some(sink(40, 0.3, false)));
        let osd = Osd::new(&shell).unwrap();
        osd.set_volume(0.5);
        assert_eq!(osd.requested_volume.get(), 0.5);
        run_for(&event_loop, Duration::from_millis(300));
        assert_eq!(osd.requested_volume.get(), 0.5);
        run_for(&event_loop, Duration::from_millis(250));
        assert!(osd.requested_volume.get().is_nan());
        assert!(osd.open.get());
        // Held: it stays; let go, 3 s again.
        osd.hold(true);
        run_for(&event_loop, Duration::from_millis(2700));
        assert!(osd.open.get());
        osd.hold(false);
        run_for(&event_loop, Duration::from_millis(2800));
        assert!(osd.open.get());
        run_for(&event_loop, Duration::from_millis(400));
        assert!(!osd.open.get());
        audio.recorded();
    }

    #[test]
    fn brightness_keeps_its_minimum() {
        let shell = shell();
        let osd = Osd::new(&shell).unwrap();
        // No backlight: logged, nothing shown.
        osd.step_brightness(1);
        assert!(!osd.open.get());
        let adapter = &shell.services.backlight;
        adapter.max.set(100.0);
        adapter.device.set("acpi_video0".into());
        adapter.raw.set(Some(3.0));
        assert!(osd.brightness_available.get());
        // A reading before the module exists only starts the comparison too.
        let early = Osd::new(&shell).unwrap();
        adapter.raw.set(Some(4.0));
        assert!(early.open.get());
        early.close();
        adapter.raw.set(Some(3.0));
        osd.hide();
        // The first reading is no change.
        assert!(!osd.open.get());
        osd.step_brightness(-1);
        assert_eq!(adapter.recorded(), ["set 1"]);
        assert!(osd.open.get());
        assert_eq!(osd.kind.get(), OsdKind::Brightness);
        assert_eq!(osd.minimum.get(), 0.01);
        assert_eq!(osd.level.get(), 0.01);
        assert_eq!(osd.label.get(), "Brightness");
        assert_eq!(osd.button_icon.get(), "brightness_low");
        osd.step_brightness(-1);
        assert_eq!(adapter.recorded(), ["set 1"]);
        osd.step_brightness(1);
        assert_eq!(adapter.recorded(), ["set 5"]);
        osd.hide();
        // A change from elsewhere shows the brightness pill.
        adapter.raw.set(Some(70.0));
        assert!(osd.open.get());
        assert_eq!(osd.button_icon.get(), "brightness_high");
        // The slider on the brightness pill asks the backlight.
        osd.set_level(0.5);
        assert_eq!(adapter.recorded(), ["set 50"]);
    }

    #[test]
    fn the_osd_ipc_target() {
        let event_loop = EventLoop::new().unwrap();
        let dir = ShortTempDir::new("hsosd").unwrap();
        let server = IpcServer::bind_at(&dir.path().join("ipc.sock")).unwrap();
        let shell = shell();
        let audio = &shell.services.audio;
        audio.default_sink.set(Some(sink(40, 0.5, false)));
        let osd = Osd::new(&shell).unwrap();
        let _handler = osd.register_ipc(&server);
        let path = server.path();
        assert_eq!(
            call(&event_loop, &path, "osd", "volumeUp", &[]),
            Ok(IpcValue::Void)
        );
        assert_eq!(audio.recorded(), ["volume 40 0.55"]);
        assert_eq!(
            call(&event_loop, &path, "osd", "volumeDown", &[]),
            Ok(IpcValue::Void)
        );
        assert_eq!(audio.recorded(), ["volume 40 0.5"]);
        assert_eq!(
            call(&event_loop, &path, "osd", "mute", &[]),
            Ok(IpcValue::Void)
        );
        assert_eq!(audio.recorded(), ["mute 40 true"]);
        let adapter = &shell.services.backlight;
        adapter.max.set(200.0);
        adapter.device.set("intel_backlight".into());
        adapter.raw.set(Some(100.0));
        assert_eq!(
            call(&event_loop, &path, "osd", "brightnessUp", &[]),
            Ok(IpcValue::Void)
        );
        assert_eq!(adapter.recorded(), ["set 110"]);
        assert_eq!(
            call(&event_loop, &path, "osd", "brightnessDown", &[]),
            Ok(IpcValue::Void)
        );
        assert_eq!(adapter.recorded(), ["set 100"]);
        assert!(osd.open.get());
        osd.close();
    }
}
