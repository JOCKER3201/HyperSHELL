// hyper-shell, no QML counterpart: the embedded backend of the video seam (docs/SHELL-P7.md section 7.4). Inside HyperWM
// there is no Wayland surface to hang a subsurface on: hypertk-video converts the frames on the compositor's device into
// a ring of images (`Player::add_shared_output`), and each frame becomes the whole content of the player's window as an
// external image (`hypertk::embedded::set_external_image`): the wallpaper window of the screen for the wallpaper, the
// screensaver's window of the screen for the screensaver (`register_window` by role). HDR content is kept as
// PQ/BT.2020 when the output runs HDR and tone mapped to SDR (gamma 2.2) otherwise, with no CPU copy. The compositor
// hands the frame's slot back (`ImageReleased`), which goes to `SharedOutput::release`. The first frame a player hands
// over is logged ("video: external image <slot> shown on <screen>"), and so is its STEADY_FRAMES-th ("video: 30
// external images handed over on <screen>"), so a test can tell a picture HyperWM did not show from one that never
// reached it and from a player that stalled after its first frame.
//
// Each frame is described from what the player made of it (`frame_description`): PQ frames as BT.2020/PQ with the
// frame's peak (the content's, at most the target the player compressed it to) as the maximum luminance and the
// stream's mastering display, MaxCLL and MaxFALL, limited to that peak, so that HyperWM shows them 1:1 below the
// panel's peak instead of compressing them a second time; tone-mapped frames as gamma 2.2 (what the player encodes),
// SDR content as sRGB. The passthrough target peak is the output's (its colour description's maximum luminance)
// unless the settings' `hdr-peak-nits` names one (`SharedOutput::set_display_peak`).
//
// The compositor's device may come after the shell's start (a renderer that starts later): until then the backend is
// not `usable`, says once that the device has not come yet, and waits for HyperTK's
// `EmbeddedContext::on_device_ready`; when the device comes it becomes usable and the views make their players. When a
// call answers `Unsupported` the backend says so once, at info, and is no longer `usable`: the views then let the still
// wallpaper show (`VideoBackend::usable`), through the scene.
//
// The frames are polled while the player plays: the shared output has no callback, and a repeating timer at a few
// milliseconds costs nothing against decoding; it stops when the player is paused, fails or goes.
//
// Owner: shell-media (docs/SHELL-P7.md).

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::{Rc, Weak};
use std::time::Duration;

use hypertk::core::Subscription as CoreSubscription;
use hypertk::embedded::contract::ImageId;
use hypertk::embedded::contract::color::{
    Chromaticities, ColorDescription, MasteringDisplay, TransferFunction,
};
use hypertk::embedded::contract::render::{ImageSync, ShellImage};
use hypertk::embedded::services::Change;
use hypertk::embedded::{EmbeddedContext, ExternalImage, set_external_image};
use hypertk::gpu::vk;
use hypertk::{App, Item, Memo, Prop, Screen, Timer};
use hypertk_video::player::{SharedColor, SharedOutput};
use hypertk_video::{
    Error as VideoError, HdrMetadata, Player, PlayerEvent, PlayerOptions, VideoContext,
};

use super::backend::{
    PauseGate, ProbeAnswer, ProbeQueue, classify_answer, notice_reason, video_hdr, video_role,
};
use super::playback::{
    HdrMode, PROBE_TIMEOUT, PlayerFailure, PlayerRequest, ProbeResult, Role, VideoBackend,
    VideoPlayer,
};
use crate::context::Shell;

/// How often the player's shared output is asked for a new frame while it plays, ms.
const POLL_MS: u64 = 8;

thread_local! {
    /// The windows the frames are shown in, by role and screen name (`register_window`).
    static WINDOWS: RefCell<Vec<(Role, String, hypertk::LayerWindow)>> = const { RefCell::new(Vec::new()) };
}

/// The window of `role` on `screen` (the wallpaper's window, the screensaver's window), which that role's video frames
/// are shown in; it replaces an earlier one of the same role and screen.
pub fn register_window(role: Role, screen: &str, window: &hypertk::LayerWindow) {
    WINDOWS.with(|windows| {
        let mut windows = windows.borrow_mut();
        windows.retain(|(r, name, _)| !(*r == role && name == screen));
        windows.push((role, screen.to_owned(), window.clone()));
    });
}

/// The window of `role` on `screen` leaves (it closed).
pub fn unregister_window(role: Role, screen: &str) {
    WINDOWS.with(|windows| {
        windows
            .borrow_mut()
            .retain(|(r, name, _)| !(*r == role && name == screen));
    });
}

fn window_of(role: Role, screen: &str) -> Option<hypertk::LayerWindow> {
    WINDOWS.with(|windows| {
        windows
            .borrow()
            .iter()
            .find(|(r, name, _)| *r == role && name == screen)
            .map(|(_, _, window)| window.clone())
    })
}

/// The role's name in the log: `wallpaper`, `screensaver`.
fn role_name(role: Role) -> &'static str {
    match role {
        Role::Wallpaper => "wallpaper",
        Role::Screensaver => "screensaver",
    }
}

thread_local! {
    /// The process's embedded backend while someone holds it: one `VideoContext` and one probe queue per process.
    static BACKEND: RefCell<Weak<EmbeddedBackend>> = const { RefCell::new(Weak::new()) };
}

/// The embedded backend of the shell's running app (`None` when the app is not embedded); one per process while it is
/// held.
pub fn backend(shell: &Shell) -> Option<Rc<dyn VideoBackend>> {
    let app = shell.app.as_ref().filter(|app| app.is_embedded())?;
    if let Some(backend) = BACKEND.with(|cell| cell.borrow().upgrade()) {
        return Some(backend);
    }
    let embedding = hypertk::embedded::current();
    let backend = EmbeddedBackend::new(app.clone(), embedding);
    BACKEND.with(|cell| *cell.borrow_mut() = Rc::downgrade(&backend));
    Some(backend)
}

/// Whether video can be shown, from the compositor's device and the host's answers: `usable` for the views, and the
/// log lines of a device that has not come yet and of one that came later.
pub(super) struct DeviceGate {
    /// Video can be shown: the compositor has a device and took the external images.
    usable: Prop<bool>,
    /// A call answered `Unsupported`.
    unsupported: Cell<bool>,
    /// "The device has not come yet" was logged.
    waiting_logged: Cell<bool>,
    /// The device came after that line.
    came_logged: Cell<bool>,
}

/// The line of a device that has not come yet: the video waits for it (not a failure while it may still come).
pub(super) const DEVICE_WAITING: &str =
    "video: the compositor's device has not come yet; the video starts when it comes";
/// The line of a device that came after [`DEVICE_WAITING`].
pub(super) const DEVICE_CAME: &str = "video: the compositor's device came; the video can start";

impl DeviceGate {
    pub(super) fn new() -> DeviceGate {
        DeviceGate {
            usable: Prop::new(false),
            unsupported: Cell::new(false),
            waiting_logged: Cell::new(false),
            came_logged: Cell::new(false),
        }
    }

    /// The device is there (`has_device`) or not: `usable` follows, and the waiting and coming lines are logged once.
    pub(super) fn update(&self, has_device: bool) {
        if !has_device && !self.waiting_logged.replace(true) {
            log::info!("{DEVICE_WAITING}");
        }
        if has_device && self.waiting_logged.get() && !self.came_logged.replace(true) {
            log::info!("{DEVICE_CAME}");
        }
        self.usable.set(has_device && !self.unsupported.get());
    }

    /// A call answered `Unsupported` (`what`): logged once, and video is no longer shown.
    pub(super) fn mark_unsupported(&self, what: &str) {
        if !self.unsupported.replace(true) {
            log::info!("wallpaper video: {what}; the still wallpaper shows");
        }
        self.usable.set(false);
    }

    pub(super) fn usable(&self) -> Memo<bool> {
        self.usable.read_only()
    }
}

/// hypertk-video on the compositor's device, once it has one.
pub struct EmbeddedBackend {
    app: App,
    context: RefCell<Option<VideoContext>>,
    probes: RefCell<Option<Rc<ProbeQueue<ProbeAnswer>>>>,
    gate: DeviceGate,
    this: Weak<EmbeddedBackend>,
    /// The compositor's outputs coming and changing: the device is looked for again then.
    _changes: RefCell<Option<CoreSubscription>>,
}

impl EmbeddedBackend {
    /// The backend of `app`; with the `embedding`, a device that comes later and a new or changed output make it look
    /// for the device again.
    pub fn new(app: App, embedding: Option<EmbeddedContext>) -> Rc<EmbeddedBackend> {
        let backend = Rc::new_cyclic(|this| EmbeddedBackend {
            app,
            context: RefCell::new(None),
            probes: RefCell::new(None),
            gate: DeviceGate::new(),
            this: this.clone(),
            _changes: RefCell::new(None),
        });
        backend.refresh();
        if let Some(embedding) = &embedding
            && backend.context.borrow().is_none()
        {
            // HyperTK calls this once the compositor's device is there (at once when it already is).
            let weak = Rc::downgrade(&backend);
            embedding.on_device_ready(move || {
                if let Some(backend) = weak.upgrade() {
                    backend.refresh();
                }
            });
        }
        if let Some(compositor) = embedding.map(|embedding| embedding.compositor().clone()) {
            let weak = Rc::downgrade(&backend);
            let subscription = compositor.subscribe(move |change| {
                let outputs = matches!(
                    change,
                    Change::Reset
                        | Change::Event(
                            hypertk::embedded::contract::Event::OutputAdded(_)
                                | hypertk::embedded::contract::Event::OutputChanged(_)
                        )
                );
                if outputs && let Some(backend) = weak.upgrade() {
                    backend.refresh();
                }
            });
            *backend._changes.borrow_mut() = Some(subscription);
        }
        backend
    }

    /// The video context on the compositor's device, made once the device exists.
    fn context(&self) -> Option<VideoContext> {
        if let Some(context) = self.context.borrow().clone() {
            return Some(context);
        }
        let vulkan = self.app.try_vulkan()?;
        let renderer = self.app.try_renderer()?;
        let context = VideoContext::new(&vulkan, renderer, &self.app.event_loop());
        *self.context.borrow_mut() = Some(context.clone());
        Some(context)
    }

    /// Looks for the device again and sets `usable`.
    fn refresh(&self) {
        self.gate.update(self.context().is_some());
    }

    /// A call answered `Unsupported` (`what`): logged once, and the still wallpaper stays.
    fn mark_unsupported(&self, what: &str) {
        self.gate.mark_unsupported(what);
    }

    /// The probe queue, made on the first probe.
    fn probe_queue(&self) -> Option<Rc<ProbeQueue<ProbeAnswer>>> {
        if let Some(queue) = self.probes.borrow().clone() {
            return Some(queue);
        }
        let weak = self.this.clone();
        let classify = Box::new(
            move |answer| match weak.upgrade().and_then(|b| b.context()) {
                Some(context) => classify_answer(&context, answer),
                None => ProbeResult::Failed {
                    reason: "the host has no device yet".to_owned(),
                },
            },
        );
        let queue = ProbeQueue::new(
            &self.app.event_loop(),
            std::sync::Arc::new(|path: &Path| hypertk_video::probe(path)),
            classify,
            PROBE_TIMEOUT,
        );
        match queue {
            Ok(queue) => {
                *self.probes.borrow_mut() = Some(queue.clone());
                Some(queue)
            }
            Err(error) => {
                log::warn!("video: {error}");
                None
            }
        }
    }

    /// The screen named `name`, for its colour description.
    fn screen(&self, name: &str) -> Option<Screen> {
        self.app.screens().by_name(name)
    }
}

/// The output runs HDR: PQ in its colour description, or HDR metadata.
fn output_is_hdr(screen: &Screen) -> bool {
    screen.hdr().is_some()
        || screen
            .color_description()
            .is_some_and(|color| matches!(color.transfer, TransferFunction::St2084Pq))
}

/// The peak luminance of an HDR output in cd/m², for the player's passthrough target: its colour description's
/// maximum luminance when that is PQ (the description HyperWM composes the output in); `None` for an SDR output or
/// a maximum that is not a positive number.
pub(super) fn hdr_output_peak(color: Option<&ColorDescription>) -> Option<f64> {
    color
        .filter(|color| matches!(color.transfer, TransferFunction::St2084Pq))
        .map(|color| color.luminances.max)
        .filter(|max| max.is_finite() && *max > 0.0)
}

impl VideoBackend for EmbeddedBackend {
    fn probe(&self, path: &Path, done: Box<dyn FnOnce(ProbeResult)>) {
        match self.probe_queue() {
            Some(queue) => queue.push(path.to_owned(), done),
            None => done(ProbeResult::Failed {
                reason: "the probe cannot start".to_owned(),
            }),
        }
    }

    fn player(&self, request: &PlayerRequest) -> Result<Rc<dyn VideoPlayer>, String> {
        let Some(context) = self.context() else {
            self.refresh();
            return Err(
                "the compositor's device has not come yet; the video starts when it comes"
                    .to_owned(),
            );
        };
        let role = role_name(request.role);
        let Some(window) = window_of(request.role, &request.screen) else {
            return Err(format!("no {role} window on {}", request.screen));
        };
        let hdr_target = request.hdr.mode == HdrMode::Passthrough
            && self
                .screen(&request.screen)
                .is_some_and(|screen| output_is_hdr(&screen));
        let player = Player::new(
            &context,
            PlayerOptions {
                role: video_role(request.role),
                hdr: video_hdr(&request.hdr),
                ..PlayerOptions::default()
            },
        );
        let mut output = match player.add_shared_output(hdr_target) {
            Ok(output) => output,
            Err(VideoError::Unsupported(reason)) => {
                self.mark_unsupported(&format!(
                    "the shared-image output is unsupported ({reason})"
                ));
                return Err("the shared-image output is unsupported".to_owned());
            }
            Err(error) => return Err(error.to_string()),
        };
        // The passthrough target when `hdr-peak-nits` follows the output (0).
        output.set_display_peak(self.output_peak(&request.screen));
        player.set_source(Some(&request.path));
        let this = self.this.clone();
        let player = EmbeddedPlayer::new(
            Some(player),
            Box::new(SharedFrames(output)),
            Rc::new(WindowImages(window)),
            request.screen.clone(),
            role,
            Box::new(move |what| {
                if let Some(backend) = this.upgrade() {
                    backend.mark_unsupported(what);
                }
            }),
        );
        Ok(player)
    }

    fn color_management(&self) -> bool {
        // The compositor describes every output's colours (`Screen::color_description`) and takes PQ images.
        true
    }

    fn output_is_pq(&self, screen: &str) -> bool {
        self.screen(screen)
            .is_some_and(|screen| output_is_hdr(&screen))
    }

    fn output_peak(&self, screen: &str) -> Option<f64> {
        self.screen(screen)
            .and_then(|screen| hdr_output_peak(screen.color_description().as_ref()))
    }

    fn usable(&self) -> Option<Memo<bool>> {
        Some(self.gate.usable())
    }
}

// ---------------------------------------------------------------------- //
// The frames from the player to the window

/// One converted frame of the shared output, as the pump needs it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Frame {
    pub image: vk::Image,
    pub format: vk::Format,
    pub width: u32,
    pub height: u32,
    /// What its pixel values mean: PQ/BT.2020, gamma 2.2 (tone mapped) or sRGB.
    pub color: SharedColor,
    /// Its peak luminance after the player's own compression, cd/m² (`SharedFrame::peak`).
    pub peak: f64,
    /// The stream's static HDR metadata (`SharedFrame::hdr`).
    pub hdr: HdrMetadata,
    pub semaphore: vk::Semaphore,
    pub value: u64,
    pub slot: u32,
}

/// Where the frames come from: the player's shared output (tests: a list).
pub(super) trait FrameSource {
    fn take_frame(&mut self) -> Option<Frame>;
    /// The compositor no longer reads the frame in `slot`.
    fn release(&mut self, slot: u32);
}

/// Where the frames go: the wallpaper window's external image (tests: a recorder).
pub(super) trait ImageSink {
    fn show(&self, image: Option<ExternalImage>) -> Result<(), hypertk::Error>;
}

struct SharedFrames(SharedOutput);

impl FrameSource for SharedFrames {
    fn take_frame(&mut self) -> Option<Frame> {
        let frame = self.0.take_frame()?;
        Some(Frame {
            image: frame.image,
            format: frame.format,
            width: frame.width,
            height: frame.height,
            color: frame.color,
            peak: frame.peak,
            hdr: frame.hdr,
            semaphore: frame.semaphore,
            value: frame.value,
            slot: frame.slot,
        })
    }

    fn release(&mut self, slot: u32) {
        self.0.release(slot);
    }
}

struct WindowImages(hypertk::LayerWindow);

impl ImageSink for WindowImages {
    fn show(&self, image: Option<ExternalImage>) -> Result<(), hypertk::Error> {
        set_external_image(&self.0, image)
    }
}

/// The image a frame is for the compositor: its format and size, its colour description ([`frame_description`]),
/// ordered by the frame's timeline semaphore value.
pub(super) fn shell_image(frame: &Frame) -> ShellImage {
    let mut image = ShellImage::new(
        ImageId(0),
        frame.image,
        frame.format,
        frame.width,
        frame.height,
    );
    image.color = frame_description(frame.color, frame.peak, &frame.hdr);
    image.sync = ImageSync::Timeline {
        semaphore: frame.semaphore,
        value: frame.value,
    };
    image
}

/// The minimum luminance of PQ frames, cd/m² (hypertk-video's passthrough descriptions, mpvbackground's
/// `set_luminances(50, ..)` in 0.0001 cd/m²).
const PQ_MIN_LUMINANCE: f64 = 0.005;
/// The reference white of PQ frames, cd/m² (BT.2408).
const PQ_REFERENCE_LUMINANCE: f64 = 203.0;

/// How the compositor is to read a frame of colour `color` whose peak luminance is `peak` (cd/m²), from a stream with
/// the static HDR metadata `hdr`.
///
/// - PQ/BT.2020: luminances 0.005 / `peak` / 203 cd/m², the stream's mastering display and its MaxCLL and MaxFALL.
///   HyperWM takes a content's peak from MaxCLL, else the mastering maximum, else the maximum luminance; after the
///   player compressed brighter content to `peak` no light level above it occurs, so MaxCLL, MaxFALL and the
///   mastering maximum are limited to `peak` (else HyperWM would compress the frames a second time). Unknown levels
///   (0, or a mastering luminance that is not a number) stay unknown: `None`, or 0 in the mastering display.
/// - Gamma 2.2 (HDR content tone mapped to SDR): sRGB primaries with the pure power 2.2 the player encodes, at
///   color-management-v1's SDR levels (0.2 / 80 / 80 cd/m²): the frame's peak is SDR white, its reference.
/// - sRGB (SDR content): `ColorDescription::srgb()`.
pub(super) fn frame_description(
    color: SharedColor,
    peak: f64,
    hdr: &HdrMetadata,
) -> ColorDescription {
    match color {
        SharedColor::Pq2020 => {
            let mut description = ColorDescription::bt2020_pq();
            description.luminances.min = PQ_MIN_LUMINANCE;
            description.luminances.max = peak;
            description.luminances.reference = PQ_REFERENCE_LUMINANCE;
            let known = |value: f64| value.is_finite() && value > 0.0;
            description.mastering = hdr.mastering.map(|mastering| {
                let [red, green, blue] = mastering.primaries;
                MasteringDisplay {
                    primaries: Chromaticities {
                        red,
                        green,
                        blue,
                        white: mastering.white_point,
                    },
                    min_luminance: if mastering.min_luminance.is_finite() {
                        mastering.min_luminance.max(0.0)
                    } else {
                        0.0
                    },
                    max_luminance: if known(mastering.max_luminance) {
                        mastering.max_luminance.min(peak)
                    } else {
                        0.0
                    },
                }
            });
            let level = |value: u16| (value > 0).then(|| f64::from(value).min(peak));
            description.max_cll = hdr.content_light.and_then(|light| level(light.max_cll));
            description.max_fall = hdr.content_light.and_then(|light| level(light.max_fall));
            description
        }
        SharedColor::Gamma22 => {
            let mut description = ColorDescription::srgb();
            description.transfer = TransferFunction::Gamma22;
            description
        }
        _ => ColorDescription::srgb(),
    }
}

/// A player that was dropped while the compositor still read the frames it handed over: its output and decoder live on
/// until the compositor has given back the last of them (`ImageReleased`), so no image or semaphore is destroyed under
/// the compositor's read.
struct Retired {
    /// Frames handed to the compositor and not yet given back.
    outstanding: Rc<Cell<u32>>,
    _player: Option<Player>,
    _source: Rc<RefCell<dyn FrameSource>>,
}

thread_local! {
    /// The retired players, freed when their last frame comes back (at the latest when the thread ends).
    static RETIRED: RefCell<Vec<Retired>> = const { RefCell::new(Vec::new()) };
}

/// Frees the retired players whose frames are all back.
fn sweep_retired() {
    let done = RETIRED
        .try_with(|retired| {
            let mut retired = retired.borrow_mut();
            let (done, waiting): (Vec<_>, Vec<_>) = retired
                .drain(..)
                .partition(|entry| entry.outstanding.get() == 0);
            *retired = waiting;
            done
        })
        .unwrap_or_default();
    // Freed with the list no longer borrowed.
    drop(done);
}

/// Hands the player's frames to the window.
/// How many frames a player hands over before the shell logs that it keeps playing
/// ("video: 30 external images handed over on <screen> (<role> video)"): with the first frame's line, a test tells a
/// player that stalled after its first frame from a picture the compositor does not show.
pub const STEADY_FRAMES: u32 = 30;

pub(crate) struct Pump {
    source: Rc<RefCell<dyn FrameSource>>,
    /// Frames handed to the compositor and not yet given back.
    outstanding: Rc<Cell<u32>>,
    sink: Rc<dyn ImageSink>,
    /// A call answered `Unsupported` (the reason): the owner stops.
    on_unsupported: Box<dyn Fn(&str)>,
    /// The sink took no image any more (unsupported): nothing is asked of the source.
    stopped: Cell<bool>,
    /// Another failure was logged.
    warned: Cell<bool>,
    /// The first frame handed over was logged.
    shown_logged: Cell<bool>,
    /// Frames the compositor took, counted up to [`STEADY_FRAMES`] (logged once then).
    handed: Cell<u32>,
    screen: String,
    /// Whose frames: `wallpaper`, `screensaver` (the log).
    role: &'static str,
}

impl Pump {
    pub(super) fn new(
        source: Box<dyn FrameSource>,
        sink: Rc<dyn ImageSink>,
        screen: String,
        role: &'static str,
        on_unsupported: Box<dyn Fn(&str)>,
    ) -> Rc<Pump> {
        let source: Rc<RefCell<dyn FrameSource>> = Rc::new(RefCell::new(BoxedSource(source)));
        Rc::new(Pump {
            source,
            outstanding: Rc::new(Cell::new(0)),
            sink,
            on_unsupported,
            stopped: Cell::new(false),
            warned: Cell::new(false),
            shown_logged: Cell::new(false),
            handed: Cell::new(0),
            screen,
            role,
        })
    }

    /// Takes the newest frame, if there is one, and shows it.
    pub(crate) fn tick(&self) {
        if self.stopped.get() {
            return;
        }
        let frame = self.source.borrow_mut().take_frame();
        let Some(frame) = frame else {
            return;
        };
        let slot = frame.slot;
        let source = Rc::downgrade(&self.source);
        let outstanding = self.outstanding.clone();
        let mut external = ExternalImage::new(shell_image(&frame));
        external.on_released = Some(Box::new(move || {
            if let Some(source) = source.upgrade() {
                source.borrow_mut().release(slot);
            }
            outstanding.set(outstanding.get().saturating_sub(1));
            if outstanding.get() == 0 {
                sweep_retired();
            }
        }));
        match self.sink.show(Some(external)) {
            Ok(()) => {
                self.outstanding.set(self.outstanding.get() + 1);
                if !self.shown_logged.replace(true) {
                    log::info!(
                        "video: external image {slot} shown on {} ({} video)",
                        self.screen,
                        self.role
                    );
                }
                let handed = self.handed.get();
                if handed < STEADY_FRAMES {
                    self.handed.set(handed + 1);
                    if handed + 1 == STEADY_FRAMES {
                        log::info!(
                            "video: {STEADY_FRAMES} external images handed over on {} ({} video)",
                            self.screen,
                            self.role
                        );
                    }
                }
            }
            Err(error) => {
                // The image was not taken: no release will come for it.
                self.source.borrow_mut().release(slot);
                if let hypertk::Error::Io(io) = &error
                    && io.kind() == std::io::ErrorKind::Unsupported
                {
                    self.stopped.set(true);
                    (self.on_unsupported)("the host takes no external images");
                } else if !self.warned.replace(true) {
                    log::warn!("{} video on {}: {error}", self.role, self.screen);
                }
            }
        }
    }

    /// The window goes back to its scene.
    pub(super) fn clear(&self) {
        if let Err(error) = self.sink.show(None) {
            log::debug!(
                "{} video on {}: back to the scene: {error}",
                self.role,
                self.screen
            );
        }
    }

    /// The player is gone: the window goes back to its scene, and `player` (the decoder) and the source (the shared
    /// output's ring) are freed once the compositor has given back every frame it was handed.
    fn retire(&self, player: Option<Player>) {
        self.clear();
        if self.outstanding.get() == 0 {
            drop(player);
            return;
        }
        if let Some(player) = &player {
            // Nothing new is decoded while the last frames are read.
            player.set_paused(true);
        }
        let entry = Retired {
            outstanding: self.outstanding.clone(),
            _player: player,
            _source: self.source.clone(),
        };
        if RETIRED
            .try_with(|retired| retired.borrow_mut().push(entry))
            .is_err()
        {
            log::debug!(
                "{} video on {}: the thread is ending; its frames are freed with it",
                self.role,
                self.screen
            );
        }
    }
}

struct BoxedSource(Box<dyn FrameSource>);

impl FrameSource for BoxedSource {
    fn take_frame(&mut self) -> Option<Frame> {
        self.0.take_frame()
    }

    fn release(&mut self, slot: u32) {
        self.0.release(slot);
    }
}

/// One screen's player: the shared output's frames polled into its role's window.
pub(crate) struct EmbeddedPlayer {
    /// The player; `None` in the tests, which feed the pump themselves.
    player: Option<Player>,
    pump: Rc<Pump>,
    /// Nothing to show: the window shows the frames itself (the view puts this item under its black).
    item: Item,
    pause: PauseGate,
    failure: Prop<Option<PlayerFailure>>,
    timer: Timer,
    subscriptions: RefCell<Vec<hypertk::Subscription>>,
    events: RefCell<Option<CoreSubscription>>,
}

impl EmbeddedPlayer {
    pub(super) fn new(
        player: Option<Player>,
        source: Box<dyn FrameSource>,
        sink: Rc<dyn ImageSink>,
        screen: String,
        role: &'static str,
        on_unsupported: Box<dyn Fn(&str)>,
    ) -> Rc<EmbeddedPlayer> {
        let item = Item::new();
        item.set_debug_name("VideoPlayer");
        let timer = Timer::with_interval(Duration::from_millis(POLL_MS));
        timer.repeat.set(true);
        let embedded = Rc::new(EmbeddedPlayer {
            player,
            pump: Pump::new(source, sink, screen, role, on_unsupported),
            item,
            pause: PauseGate::default(),
            failure: Prop::new(None),
            timer,
            subscriptions: RefCell::new(Vec::new()),
            events: RefCell::new(None),
        });
        let weak = Rc::downgrade(&embedded);
        let tick = embedded.timer.triggered.connect(move |()| {
            if let Some(embedded) = weak.upgrade() {
                embedded.pump.tick();
                if embedded.pump.stopped.get() {
                    embedded.timer.stop();
                }
            }
        });
        embedded.subscriptions.borrow_mut().push(tick);
        if let Some(player) = &embedded.player {
            let weak = Rc::downgrade(&embedded);
            let events = player.subscribe(move |event| {
                if let Some(embedded) = weak.upgrade() {
                    embedded.on_event(event);
                }
            });
            *embedded.events.borrow_mut() = Some(events);
        }
        embedded.timer.start();
        embedded
    }

    /// The player's events: the first frame (a pause asked before it now applies) and a notice (its failure).
    fn on_event(&self, event: &PlayerEvent) {
        match event {
            PlayerEvent::FirstFrame => {
                if let Some(paused) = self.pause.first_frame() {
                    // The first frame is published in the tick of this event: it is taken before the polling stops.
                    self.pump.tick();
                    if let Some(player) = &self.player {
                        player.set_paused(paused);
                    }
                    self.timer.stop();
                }
            }
            PlayerEvent::Notice(Some(notice)) => {
                self.failure
                    .set(Some(PlayerFailure::Error(notice_reason(notice))));
            }
            _ => {}
        }
    }

    /// Takes a frame now (the timer's tick).
    #[cfg(test)]
    pub(crate) fn pump(&self) -> &Rc<Pump> {
        &self.pump
    }
}

impl VideoPlayer for EmbeddedPlayer {
    fn item(&self) -> Item {
        self.item.clone()
    }

    fn set_paused(&self, paused: bool) {
        // A paused player that never presented draws its first frame: the pause waits for it.
        if let Some(paused) = self.pause.set(paused) {
            if paused {
                // A frame already converted is shown before the polling stops.
                self.pump.tick();
            }
            if let Some(player) = &self.player {
                player.set_paused(paused);
            }
            if paused {
                self.timer.stop();
            } else if !self.pump.stopped.get() {
                self.timer.start();
            }
        }
    }

    fn is_paused(&self) -> bool {
        self.pause.paused()
    }

    fn failure(&self) -> Memo<Option<PlayerFailure>> {
        self.failure.read_only()
    }
}

impl Drop for EmbeddedPlayer {
    fn drop(&mut self) {
        self.timer.stop();
        self.subscriptions.borrow_mut().clear();
        drop(self.events.borrow_mut().take());
        self.pump.retire(self.player.take());
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::collections::VecDeque;

    use super::*;

    /// A source of frames the test lists, recording the slots handed back.
    pub(crate) struct ListedFrames {
        pub(crate) frames: VecDeque<Frame>,
        pub(crate) released: Rc<RefCell<Vec<u32>>>,
        /// Set when the source is freed.
        pub(crate) freed: Rc<Cell<bool>>,
    }

    impl Drop for ListedFrames {
        fn drop(&mut self) {
            self.freed.set(true);
        }
    }

    impl FrameSource for ListedFrames {
        fn take_frame(&mut self) -> Option<Frame> {
            self.frames.pop_front()
        }

        fn release(&mut self, slot: u32) {
            self.released.borrow_mut().push(slot);
        }
    }

    /// What the window was handed, in order: `Some((format, width, height, pq, value))` (`pq`: its description's
    /// transfer is PQ) or `None` for the scene.
    pub(crate) type Shown = Option<(vk::Format, u32, u32, bool, Option<u64>)>;

    /// A window that records the images and keeps their release callbacks, or refuses them.
    pub(crate) struct RecordingWindow {
        pub(crate) shown: RefCell<Vec<Shown>>,
        pub(crate) callbacks: RefCell<Vec<Box<dyn FnOnce()>>>,
        pub(crate) refuse: Cell<bool>,
    }

    impl RecordingWindow {
        pub(crate) fn new() -> Rc<RecordingWindow> {
            Rc::new(RecordingWindow {
                shown: RefCell::new(Vec::new()),
                callbacks: RefCell::new(Vec::new()),
                refuse: Cell::new(false),
            })
        }
    }

    impl ImageSink for RecordingWindow {
        fn show(&self, image: Option<ExternalImage>) -> Result<(), hypertk::Error> {
            if self.refuse.get() && image.is_some() {
                return Err(hypertk::Error::Io(std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    "no device",
                )));
            }
            match image {
                Some(external) => {
                    let image = &external.image;
                    let value = match image.sync {
                        ImageSync::Timeline { value, .. } => Some(value),
                        _ => None,
                    };
                    self.shown.borrow_mut().push(Some((
                        image.format,
                        image.width,
                        image.height,
                        image.color.transfer == TransferFunction::St2084Pq,
                        value,
                    )));
                    if let Some(released) = external.on_released {
                        self.callbacks.borrow_mut().push(released);
                    }
                }
                None => self.shown.borrow_mut().push(None),
            }
            Ok(())
        }
    }

    pub(crate) fn frame(slot: u32, pq: bool, value: u64) -> Frame {
        Frame {
            image: vk::Image::null(),
            format: if pq {
                vk::Format::R16G16B16A16_SFLOAT
            } else {
                vk::Format::B8G8R8A8_UNORM
            },
            width: 3840,
            height: 2160,
            color: if pq {
                SharedColor::Pq2020
            } else {
                SharedColor::Srgb
            },
            peak: if pq { 1000.0 } else { 203.0 },
            hdr: HdrMetadata::default(),
            semaphore: vk::Semaphore::null(),
            value,
            slot,
        }
    }

    /// A player of `role` on `screen` that hands `frames` to a recording window, as the embedded backend makes one
    /// (its timer stopped: the tests drive the pump), with the window and the slots handed back.
    pub(crate) fn recording_player(
        frames: Vec<Frame>,
        screen: &str,
        role: &'static str,
    ) -> (
        Rc<EmbeddedPlayer>,
        Rc<RecordingWindow>,
        Rc<RefCell<Vec<u32>>>,
    ) {
        let window = RecordingWindow::new();
        let released = Rc::new(RefCell::new(Vec::new()));
        let player = EmbeddedPlayer::new(
            None,
            Box::new(ListedFrames {
                frames: frames.into(),
                released: released.clone(),
                freed: Rc::new(Cell::new(false)),
            }),
            window.clone(),
            screen.to_owned(),
            role,
            Box::new(|_| {}),
        );
        player.timer.stop();
        (player, window, released)
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::{ListedFrames, RecordingWindow, frame};
    use super::*;

    /// This thread's log lines from now on (the per-thread capture: other tests' lines are not seen); `None` when
    /// another logger is installed.
    fn thread_log_lines() -> Option<fn() -> Vec<String>> {
        use crate::dialogs::dialogs::test_support as capture;
        if capture::capture_logs() {
            Some(capture::captured_logs)
        } else {
            println!("skipped: another logger is installed, the log lines are not seen");
            None
        }
    }

    struct Rig {
        window: Rc<RecordingWindow>,
        released: Rc<RefCell<Vec<u32>>>,
        freed: Rc<Cell<bool>>,
        unsupported: Rc<RefCell<Vec<String>>>,
        player: Rc<EmbeddedPlayer>,
    }

    fn rig(frames: Vec<Frame>) -> Rig {
        let window = RecordingWindow::new();
        let released = Rc::new(RefCell::new(Vec::new()));
        let unsupported = Rc::new(RefCell::new(Vec::new()));
        let freed = Rc::new(Cell::new(false));
        let player = EmbeddedPlayer::new(
            None,
            Box::new(ListedFrames {
                frames: frames.into(),
                released: released.clone(),
                freed: freed.clone(),
            }),
            window.clone(),
            "HTK-1".to_owned(),
            "wallpaper",
            {
                let unsupported = unsupported.clone();
                Box::new(move |what| unsupported.borrow_mut().push(what.to_owned()))
            },
        );
        // The tests drive the pump themselves.
        player.timer.stop();
        Rig {
            window,
            released,
            freed,
            unsupported,
            player,
        }
    }

    #[test]
    fn a_frame_becomes_the_windows_external_image_with_its_format_size_colour_and_timeline() {
        let rig = rig(vec![frame(0, true, 7), frame(1, false, 8)]);
        rig.player.pump().tick();
        rig.player.pump().tick();
        rig.player.pump().tick();
        assert_eq!(
            *rig.window.shown.borrow(),
            vec![
                // HDR: half-float PQ/BT.2020, ordered by the semaphore's value.
                Some((vk::Format::R16G16B16A16_SFLOAT, 3840, 2160, true, Some(7))),
                // SDR: sRGB 8 bit.
                Some((vk::Format::B8G8R8A8_UNORM, 3840, 2160, false, Some(8))),
            ],
            "no frame: nothing new"
        );
        assert!(rig.unsupported.borrow().is_empty());
    }

    fn hdr10(max_cll: u16, max_fall: u16, mastering_max: f64) -> HdrMetadata {
        HdrMetadata {
            mastering: Some(hypertk_video::MasteringDisplay {
                primaries: [(0.708, 0.292), (0.170, 0.797), (0.131, 0.046)],
                white_point: (0.3127, 0.3290),
                max_luminance: mastering_max,
                min_luminance: 0.0001,
            }),
            content_light: Some(hypertk_video::ContentLightLevel { max_cll, max_fall }),
        }
    }

    // The audit's finding: every PQ frame went out as generic PQ (max 10000, no metadata), so HyperWM compressed the
    // frames the player had already fitted to the panel. A PQ frame within the target keeps the stream's metadata and
    // names its peak.
    #[test]
    fn a_pq_frame_is_described_with_its_peak_and_the_streams_metadata() {
        let description = frame_description(SharedColor::Pq2020, 600.0, &hdr10(600, 180, 1000.0));
        assert_eq!(
            description.primaries,
            ColorDescription::bt2020_pq().primaries
        );
        assert_eq!(description.transfer, TransferFunction::St2084Pq);
        assert_eq!(description.luminances.min, 0.005);
        assert_eq!(description.luminances.max, 600.0);
        assert_eq!(description.luminances.reference, 203.0);
        assert_eq!(description.max_cll, Some(600.0));
        assert_eq!(description.max_fall, Some(180.0));
        let mastering = description.mastering.expect("the mastering display");
        assert_eq!(
            mastering.primaries,
            Chromaticities {
                red: (0.708, 0.292),
                green: (0.170, 0.797),
                blue: (0.131, 0.046),
                white: (0.3127, 0.3290),
            }
        );
        assert_eq!(mastering.min_luminance, 0.0001);
        // The mastering display (1000) above the frame's peak: its maximum is limited to what the frame holds.
        assert_eq!(mastering.max_luminance, 600.0);
    }

    // Content brighter than the target was compressed by the player: no level above the frame's peak may remain, or
    // HyperWM (MaxCLL first) would compress it again.
    #[test]
    fn a_compressed_pq_frame_limits_the_streams_light_levels_to_its_peak() {
        let description =
            frame_description(SharedColor::Pq2020, 1000.0, &hdr10(4000, 1200, 4000.0));
        assert_eq!(description.luminances.max, 1000.0);
        assert_eq!(description.max_cll, Some(1000.0));
        assert_eq!(description.max_fall, Some(1000.0));
        assert_eq!(description.mastering.unwrap().max_luminance, 1000.0);
    }

    #[test]
    fn a_pq_frame_without_metadata_names_only_its_peak() {
        let description = frame_description(SharedColor::Pq2020, 800.0, &HdrMetadata::default());
        assert_eq!(description.transfer, TransferFunction::St2084Pq);
        assert_eq!(description.luminances.max, 800.0);
        assert_eq!(description.mastering, None);
        assert_eq!(description.max_cll, None);
        assert_eq!(description.max_fall, None);
        assert_ne!(
            description,
            ColorDescription::bt2020_pq(),
            "not the generic 10000 cd/m² PQ"
        );
        // Unknown levels stay unknown: MaxCLL/MaxFALL 0, a mastering maximum that is not a number.
        let unknown = HdrMetadata {
            content_light: Some(hypertk_video::ContentLightLevel {
                max_cll: 0,
                max_fall: 0,
            }),
            ..hdr10(0, 0, f64::NAN)
        };
        let description = frame_description(SharedColor::Pq2020, 800.0, &unknown);
        assert_eq!(description.max_cll, None);
        assert_eq!(description.max_fall, None);
        assert_eq!(description.mastering.unwrap().max_luminance, 0.0);
    }

    // The player encodes tone-mapped frames with the pure power 1/2.2: they are labelled gamma 2.2, not sRGB, at the
    // SDR levels whose maximum is their reference (the frame's peak is SDR white).
    #[test]
    fn a_tone_mapped_frame_is_gamma_22_and_sdr_content_srgb() {
        let tone_mapped = frame_description(SharedColor::Gamma22, 203.0, &hdr10(4000, 400, 4000.0));
        assert_eq!(tone_mapped.transfer, TransferFunction::Gamma22);
        assert_eq!(tone_mapped.primaries, ColorDescription::srgb().primaries);
        assert_eq!(tone_mapped.luminances, ColorDescription::srgb().luminances);
        assert_eq!(tone_mapped.luminances.max, tone_mapped.luminances.reference);
        assert_eq!(tone_mapped.mastering, None);
        assert_eq!(tone_mapped.max_cll, None);
        let sdr = frame_description(SharedColor::Srgb, 203.0, &HdrMetadata::default());
        assert_eq!(sdr, ColorDescription::srgb());
    }

    #[test]
    fn the_shell_image_carries_the_frames_description() {
        let mut pq = frame(0, true, 1);
        pq.peak = 700.0;
        pq.hdr = hdr10(700, 200, 1000.0);
        assert_eq!(
            shell_image(&pq).color,
            frame_description(SharedColor::Pq2020, 700.0, &pq.hdr)
        );
        let mut tone_mapped = frame(1, false, 2);
        tone_mapped.color = SharedColor::Gamma22;
        assert_eq!(
            shell_image(&tone_mapped).color.transfer,
            TransferFunction::Gamma22
        );
    }

    #[test]
    fn the_output_peak_comes_from_an_hdr_description() {
        let mut hdr = ColorDescription::bt2020_pq();
        hdr.luminances.max = 1015.0;
        assert_eq!(hdr_output_peak(Some(&hdr)), Some(1015.0));
        // An SDR output, no description, or a broken maximum: unknown (the player's default target).
        assert_eq!(hdr_output_peak(Some(&ColorDescription::srgb())), None);
        assert_eq!(hdr_output_peak(None), None);
        hdr.luminances.max = 0.0;
        assert_eq!(hdr_output_peak(Some(&hdr)), None);
        hdr.luminances.max = f64::NAN;
        assert_eq!(hdr_output_peak(Some(&hdr)), None);
    }

    #[test]
    fn the_compositors_release_gives_the_slot_back_to_the_player() {
        let rig = rig(vec![frame(2, false, 1), frame(0, false, 2)]);
        rig.player.pump().tick();
        rig.player.pump().tick();
        assert!(rig.released.borrow().is_empty(), "nothing released yet");
        // `ImageReleased` for the first image.
        let first = rig.window.callbacks.borrow_mut().remove(0);
        first();
        assert_eq!(*rig.released.borrow(), vec![2]);
        let second = rig.window.callbacks.borrow_mut().remove(0);
        second();
        assert_eq!(*rig.released.borrow(), vec![2, 0]);
    }

    #[test]
    fn a_host_that_takes_no_images_is_told_once_and_asked_no_more() {
        let rig = rig(vec![frame(3, false, 1), frame(4, false, 2)]);
        rig.window.refuse.set(true);
        rig.player.pump().tick();
        rig.player.pump().tick();
        assert!(rig.window.shown.borrow().is_empty(), "nothing was shown");
        assert_eq!(
            rig.unsupported.borrow().len(),
            1,
            "reported once: the second frame was never taken"
        );
        // The refused image's slot is given back at once: no release will come for it.
        assert_eq!(*rig.released.borrow(), vec![3]);
    }

    #[test]
    fn dropping_the_player_puts_the_scene_back() {
        let rig = rig(vec![frame(0, false, 1)]);
        rig.player.pump().tick();
        let window = rig.window.clone();
        drop(rig);
        assert_eq!(window.shown.borrow().last(), Some(&None));
    }

    #[test]
    fn a_pause_asked_before_the_first_frame_takes_that_frame_first() {
        let rig = rig(vec![frame(0, false, 1)]);
        // The pause waits for the first frame, which the player publishes in the tick of its event.
        VideoPlayer::set_paused(&*rig.player, true);
        assert!(rig.window.shown.borrow().is_empty());
        rig.player.on_event(&PlayerEvent::FirstFrame);
        assert_eq!(
            rig.window.shown.borrow().len(),
            1,
            "the frame was taken before the polling stopped"
        );
        assert!(rig.player.is_paused());
    }

    #[test]
    fn pausing_after_the_first_frame_takes_a_frame_already_converted() {
        let rig = rig(vec![frame(0, false, 1), frame(1, false, 2)]);
        rig.player.on_event(&PlayerEvent::FirstFrame);
        rig.player.pump().tick();
        assert_eq!(rig.window.shown.borrow().len(), 1);
        VideoPlayer::set_paused(&*rig.player, true);
        assert_eq!(rig.window.shown.borrow().len(), 2);
    }

    #[test]
    fn a_dropped_player_keeps_its_frames_until_the_compositor_gave_them_back() {
        let rig = rig(vec![frame(1, false, 1), frame(2, false, 2)]);
        rig.player.pump().tick();
        rig.player.pump().tick();
        let (window, released, freed) =
            (rig.window.clone(), rig.released.clone(), rig.freed.clone());
        drop(rig);
        assert_eq!(
            window.shown.borrow().last(),
            Some(&None),
            "the scene is back"
        );
        assert!(!freed.get(), "the compositor may still read the frames");
        let mut callbacks: Vec<_> = window.callbacks.borrow_mut().drain(..).collect();
        let last = callbacks.pop().expect("two frames were handed over");
        callbacks.remove(0)();
        assert_eq!(*released.borrow(), vec![1]);
        assert!(!freed.get(), "one frame is still out");
        last();
        assert_eq!(*released.borrow(), vec![1, 2]);
        assert!(freed.get(), "all frames are back: the output is freed");
    }

    #[test]
    fn a_dropped_player_with_no_frame_out_frees_its_output_at_once() {
        let rig = rig(vec![frame(1, false, 1)]);
        rig.player.pump().tick();
        let (window, freed) = (rig.window.clone(), rig.freed.clone());
        // The compositor gave the frame back before the player went.
        let callback = window.callbacks.borrow_mut().remove(0);
        callback();
        assert!(!freed.get());
        drop(rig);
        assert!(freed.get());
    }

    #[test]
    fn a_device_that_comes_later_makes_video_usable_once_it_comes() {
        let gate = DeviceGate::new();
        let usable = gate.usable();
        let lines = thread_log_lines();
        // At the start: no device yet. Not usable, and the line says the video waits (no failure line).
        gate.update(false);
        assert!(!usable.get());
        gate.update(false);
        // HyperTK's `on_device_ready`: the device came. Usable: the views make their pending players.
        gate.update(true);
        assert!(usable.get());
        if let Some(lines) = lines {
            let lines = lines();
            assert_eq!(
                lines
                    .iter()
                    .filter(|line| line.contains(DEVICE_WAITING))
                    .count(),
                1,
                "{lines:?}"
            );
            assert_eq!(
                lines
                    .iter()
                    .filter(|line| line.contains(DEVICE_CAME))
                    .count(),
                1,
                "{lines:?}"
            );
            assert!(
                !lines
                    .iter()
                    .any(|line| line.contains("cannot take images")
                        || line.contains("still wallpaper")),
                "a device that came is no failure: {lines:?}"
            );
        }
        // A host that refuses external images afterwards: no longer usable, whatever the device does.
        gate.mark_unsupported("the host takes no external images");
        assert!(!usable.get());
        gate.update(true);
        assert!(!usable.get());
    }

    #[test]
    fn a_device_there_from_the_start_logs_nothing() {
        let gate = DeviceGate::new();
        let lines = thread_log_lines();
        gate.update(true);
        assert!(gate.usable().get());
        if let Some(lines) = lines {
            let lines = lines();
            assert!(
                !lines
                    .iter()
                    .any(|line| line.contains(DEVICE_WAITING) || line.contains(DEVICE_CAME)),
                "{lines:?}"
            );
        }
    }

    #[test]
    fn the_first_frame_handed_over_is_logged_once_with_the_role() {
        let lines = thread_log_lines();
        let (player, window, _) = super::test_support::recording_player(
            vec![frame(4, false, 1), frame(5, false, 2)],
            "HTK-2",
            "screensaver",
        );
        player.pump().tick();
        player.pump().tick();
        assert_eq!(window.shown.borrow().len(), 2);
        if let Some(lines) = lines {
            let lines = lines();
            let shown: Vec<_> = lines
                .iter()
                .filter(|line| line.contains("video: external image "))
                .collect();
            assert_eq!(shown.len(), 1, "{lines:?}");
            assert!(
                shown[0].contains("video: external image 4 shown on HTK-2 (screensaver video)"),
                "{shown:?}"
            );
        }
    }

    // The STEADY_FRAMES-th frame handed over is logged once, so a rig test tells a player that keeps playing from
    // one that stalled after its first frame.
    #[test]
    fn the_steady_frame_count_is_logged_once() {
        let lines = thread_log_lines();
        let count = super::STEADY_FRAMES + 5;
        let frames = (0..count)
            .map(|n| frame(n % 4, false, u64::from(n) + 1))
            .collect();
        let (player, window, _) =
            super::test_support::recording_player(frames, "HTK-1", "wallpaper");
        let steady = |lines: &[String]| {
            lines
                .iter()
                .filter(|line| {
                    line.contains("external images handed over on HTK-1 (wallpaper video)")
                })
                .count()
        };
        for _ in 1..super::STEADY_FRAMES {
            player.pump().tick();
        }
        if let Some(lines) = &lines {
            assert_eq!(steady(&lines()), 0, "{:?}", lines());
        }
        for _ in super::STEADY_FRAMES..=count {
            player.pump().tick();
        }
        assert_eq!(window.shown.borrow().len(), count as usize);
        if let Some(lines) = lines {
            let lines = lines();
            assert_eq!(steady(&lines), 1, "{lines:?}");
            assert!(
                lines.iter().any(|line| line
                    .contains("video: 30 external images handed over on HTK-1 (wallpaper video)")),
                "{lines:?}"
            );
        }
    }
}
