// hyper-shell, no QML counterpart: the client backend of the video seam (docs/SHELL-P5.md, "Video seam"): probes and
// players on hypertk-video (Vulkan Video decoding, HDR passthrough or tone mapping, mpvbackground's hardware-only rule)
// as its contract, HyperTK's docs/api/hypertk-video.md, names them. In the embedded backend (PORT-MAP P7) another
// implementation of the same traits hands the frames to the compositor's scene.
//
// PORT: the probe takes turns as mpvbackground's `probe::probe` does (one probe at a time per process, each bounded by
// `PROBE_TIMEOUT`); the turn passes on when a probe answers or times out. The HDR subsurface (passthrough) is shown only
// while the item is opaque, untransformed and, for the wallpaper, while the desktop is not raised over the windows (the
// raised desktop draws its own surface under the video); otherwise the scene texture, tone mapped, is shown. A notice
// the player raises before its first frame also counts as its failure, so a file the probe passed but the decoder
// refuses shows the notice instead of black. Every screen's colour description is followed from the backend's start, as
// mpvbackground's colour module follows every output's, so that a surface's log line names its HDR or SDR path at once.
//
// Owner: p5-wallpaper-video.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use hypertk::core::geom::Color;
use hypertk::core::{EventLoop, Registration, Sender};
use hypertk::scene::FillMode;
use hypertk::{App, CaptureView, Item, Memo, Prop, Rectangle, Subscription};
use hypertk_svc_wayland::color::{
    ImageDescription, NamedTransfer, OutputColor, OutputColors, TransferFunction,
};
use hypertk_video::player::{ColorSupport, OutputPath};
use hypertk_video::{
    Codec, DisplayColor, Notice as VideoNotice, Player, PlayerEvent, PlayerOptions, StreamInfo,
    SurfaceOutput, SurfaceOutputOptions, VideoContext, WaylandOutputs,
};

use super::playback::{
    HdrMode, HdrSettings, PROBE_TIMEOUT, PlayerFailure, PlayerRequest, ProbeResult, Role,
    ToneMapping, VideoBackend, VideoPlayer,
};
use crate::context::{Shell, ShellContext};

/// The backend of a running shell: hypertk-video on the app's Vulkan device. A device without a video decode queue
/// still gets a backend: its probes answer `SoftwareOnly` (mpvbackground's software-decoding notice). `None` in a
/// headless context and when hypertk-video cannot start at all (logged once: `video: {error}`): surfaces then show
/// black, as mpvbackground's surfaces do when mpv cannot start.
pub fn client(shell: &Shell) -> Option<Rc<dyn VideoBackend>> {
    thread_local! {
        /// The process's backend while someone holds it: one `VideoContext` and one `WaylandOutputs` per process,
        /// shared by the video wallpaper and the screensaver.
        static CLIENT: RefCell<Weak<ClientBackend>> = const { RefCell::new(Weak::new()) };
    }
    let app = shell.app.as_ref()?;
    if let Some(client) = CLIENT.with(|client| client.borrow().upgrade()) {
        return Some(client);
    }
    let client = make_client(shell, app)?;
    CLIENT.with(|cell| *cell.borrow_mut() = Rc::downgrade(&client));
    Some(client)
}

/// The backend on `app`'s device, connection and loop.
fn make_client(shell: &Shell, app: &App) -> Option<Rc<ClientBackend>> {
    let event_loop = app.event_loop();
    let context = VideoContext::new(&app.vulkan(), app.renderer(), &event_loop);
    let classify = {
        let context = context.clone();
        Box::new(move |answer| classify_answer(&context, answer)) as ProbeClassify<ProbeAnswer>
    };
    let probes = match ProbeQueue::new(
        &event_loop,
        Arc::new(|path: &Path| hypertk_video::probe(path)),
        classify,
        PROBE_TIMEOUT,
    ) {
        Ok(probes) => probes,
        Err(error) => {
            log::warn!("video: {error}");
            return None;
        }
    };
    let outputs = match WaylandOutputs::new(&app.connection(), &app.globals(), &event_loop) {
        Ok(outputs) => Some(Rc::new(outputs)),
        Err(error) => {
            log::info!("video: no HDR surfaces: {error}");
            None
        }
    };
    let colors = OutputColors::new(&app.connection(), &app.globals()).ok();
    let screen_colors = ScreenColors::new(shell, app, colors.clone());
    log::info!(
        "video: hypertk-video on the app's device{}",
        if outputs.is_some() {
            ", HDR surfaces available"
        } else {
            ""
        }
    );
    Some(Rc::new(ClientBackend {
        shell: Rc::downgrade(shell),
        app: app.clone(),
        context,
        outputs,
        colors,
        screen_colors,
        probes,
    }))
}

/// hypertk-video on the app.
struct ClientBackend {
    shell: Weak<ShellContext>,
    app: App,
    context: VideoContext,
    /// The subsurface side (HDR passthrough); `None` without `wl_subcompositor`.
    outputs: Option<Rc<WaylandOutputs>>,
    /// The outputs' colour descriptions; `None` without `wp_color_manager_v1`.
    colors: Option<OutputColors>,
    /// Every screen's description, followed from the start.
    screen_colors: Rc<ScreenColors>,
    probes: Rc<ProbeQueue<ProbeAnswer>>,
}

impl VideoBackend for ClientBackend {
    fn probe(&self, path: &Path, done: Box<dyn FnOnce(ProbeResult)>) {
        self.probes.push(path.to_owned(), done);
    }

    fn player(&self, request: &PlayerRequest) -> Result<Rc<dyn VideoPlayer>, String> {
        let player = Player::new(
            &self.context,
            PlayerOptions {
                role: video_role(request.role),
                hdr: video_hdr(&request.hdr),
                ..PlayerOptions::default()
            },
        );
        let color = self.output_color(&request.screen);
        let raised = self
            .shell
            .upgrade()
            .filter(|_| request.role == Role::Wallpaper)
            .map(|shell| {
                let state = shell.shell_state.clone();
                let screen = request.screen.clone();
                Memo::new(move || {
                    state
                        .desktop_raised
                        .with(|raised| raised.get(&screen).copied() == Some(true))
                })
            });
        let client = ClientPlayer::new(player, request, self.outputs.clone(), color, raised);
        client.player.set_source(Some(&request.path));
        Ok(client)
    }

    fn color_management(&self) -> bool {
        self.outputs
            .as_ref()
            .map(|outputs| outputs.color_support())
            .is_some_and(|support| support.available && support.set_luminances)
    }

    fn output_is_pq(&self, screen: &str) -> bool {
        self.screen_colors.is_pq(screen)
    }
}

/// Every screen's colour description, followed from the backend's start (mpvbackground's `color` module follows every
/// output's and makes a surface only once its output's description is known): a surface made later knows at once
/// whether its output runs PQ.
struct ScreenColors {
    app: App,
    /// `None` without `wp_color_manager_v1`: no output is PQ.
    colors: Option<OutputColors>,
    watches: RefCell<Vec<(String, OutputColor)>>,
    screens: RefCell<Option<Subscription>>,
}

impl ScreenColors {
    fn new(shell: &Shell, app: &App, colors: Option<OutputColors>) -> Rc<ScreenColors> {
        let screen_colors = Rc::new(ScreenColors {
            app: app.clone(),
            colors,
            watches: RefCell::new(Vec::new()),
            screens: RefCell::new(None),
        });
        if screen_colors.colors.is_some() {
            screen_colors.sync(&shell.screen_names.get_untracked());
            let weak = Rc::downgrade(&screen_colors);
            let subscription = shell.screen_names.on_change(move |names| {
                if let Some(screen_colors) = weak.upgrade() {
                    screen_colors.sync(names);
                }
            });
            *screen_colors.screens.borrow_mut() = Some(subscription);
        }
        screen_colors
    }

    /// A watch per screen in `names`; the watches of screens that went are dropped.
    fn sync(&self, names: &[String]) {
        let Some(colors) = self.colors.as_ref() else {
            return;
        };
        let mut watches = self.watches.borrow_mut();
        watches.retain(|(name, _)| names.contains(name));
        for name in names {
            if watches.iter().any(|(watched, _)| watched == name) {
                continue;
            }
            let Some(output) = self
                .app
                .screens()
                .by_name(name)
                .and_then(|screen| screen.wl_output())
                .and_then(|output| output.proxy())
            else {
                continue;
            };
            match colors.watch(&output) {
                Ok(color) => watches.push((name.clone(), color)),
                Err(error) => log::debug!("video: no colour description of {name}: {error}"),
            }
        }
    }

    fn is_pq(&self, screen: &str) -> bool {
        self.watches
            .borrow()
            .iter()
            .find(|(name, _)| name == screen)
            .is_some_and(|(_, color)| description_is_pq(color.description().as_ref()))
    }
}

/// mpvbackground's `is_pq`: the output's description names the PQ transfer function (ST 2084); unknown is not PQ.
fn description_is_pq(description: Option<&ImageDescription>) -> bool {
    matches!(
        description.and_then(|description| description.transfer_function.as_ref()),
        Some(TransferFunction::Named(NamedTransfer::St2084Pq))
    )
}

impl ClientBackend {
    /// The colour description of the screen named `screen`, followed (`None` without a colour manager or output).
    fn output_color(&self, screen: &str) -> Option<OutputColor> {
        let colors = self.colors.as_ref()?;
        let output = self.app.screens().by_name(screen)?.wl_output()?.proxy()?;
        match colors.watch(&output) {
            Ok(color) => Some(color),
            Err(error) => {
                log::debug!("video: no colour description of {screen}: {error}");
                None
            }
        }
    }
}

/// hypertk-video's role of a function.
fn video_role(role: Role) -> hypertk_video::Role {
    match role {
        Role::Screensaver => hypertk_video::Role::Screensaver,
        Role::Wallpaper => hypertk_video::Role::Wallpaper,
    }
}

/// hypertk-video's HDR settings of the shell's: a curve it does not implement falls back to its default (BT.2390),
/// logged once at debug.
fn video_hdr(hdr: &HdrSettings) -> hypertk_video::HdrSettings {
    static FALLBACK_LOGGED: AtomicBool = AtomicBool::new(false);
    let nick = hdr.tone_mapping.nick();
    let tone_mapping = hypertk_video::ToneMapping::from_mpv_name(nick);
    if tone_mapping == hypertk_video::ToneMapping::Auto
        && hdr.tone_mapping != ToneMapping::Auto
        && !FALLBACK_LOGGED.swap(true, Ordering::Relaxed)
    {
        log::debug!("video: the tone-mapping curve {nick} is not implemented; BT.2390 is used");
    }
    hypertk_video::HdrSettings {
        mode: match hdr.mode {
            HdrMode::Passthrough => hypertk_video::HdrMode::Passthrough,
            HdrMode::Tonemap => hypertk_video::HdrMode::ToneMap,
        },
        peak_nits: hdr.peak_nits,
        tone_mapping,
        peak_detection: hdr.peak_detection,
    }
}

/// mpv's codec name of a codec (`h264`, `hevc`, `av1`), as mpvbackground's notices name it.
fn mpv_codec_name(codec: Codec) -> &'static str {
    match codec {
        Codec::H264 => "h264",
        Codec::H265 => "hevc",
        Codec::Av1 => "av1",
    }
}

/// The reason a hypertk-video notice gives.
fn notice_reason(notice: &VideoNotice) -> String {
    match notice {
        VideoNotice::Unsupported { reason, .. } => reason.clone(),
        other => other.details().join(": "),
    }
}

/// What hypertk-video's probe answers on its thread.
type ProbeAnswer = Result<StreamInfo, VideoNotice>;

/// What a probe thread runs (`hypertk_video::probe` in the client).
type ProbeRun<A> = Arc<dyn Fn(&Path) -> A + Send + Sync>;

/// What turns a thread's answer into the result, on the main thread.
type ProbeClassify<A> = Box<dyn Fn(A) -> ProbeResult>;

/// The callback of a probe.
type ProbeDone = Box<dyn FnOnce(ProbeResult)>;

/// A probe thread's answer: the format checked against the device on the main thread (`Playable` or `SoftwareOnly`),
/// hypertk-video's notice as `Unplayable`.
fn classify_answer(context: &VideoContext, answer: ProbeAnswer) -> ProbeResult {
    match answer {
        Ok(info) => {
            let codec = mpv_codec_name(info.format.codec).to_owned();
            let hdr = info.is_hdr();
            match context.capabilities().check(&info.format) {
                Ok(_) => ProbeResult::Playable { codec, hdr },
                Err(reason) => {
                    log::debug!("video: {reason}");
                    ProbeResult::SoftwareOnly { codec, hdr }
                }
            }
        }
        Err(notice) => ProbeResult::Unplayable {
            reason: notice_reason(&notice),
        },
    }
}

/// Probes taking turns (mpvbackground's `probe::probe`): one probe thread at a time, each answered on the main loop
/// or after its timeout, when the turn passes on; an answer that comes after its timeout is ignored.
struct ProbeQueue<A: Send + 'static> {
    run: ProbeRun<A>,
    classify: ProbeClassify<A>,
    timeout: Duration,
    sender: Sender<(u64, A)>,
    _registration: Registration,
    timer: hypertk::core::Timer,
    waiting: RefCell<VecDeque<(u64, PathBuf, ProbeDone)>>,
    /// The probe whose turn it is.
    running: RefCell<Option<(u64, ProbeDone)>>,
    next_id: Cell<u64>,
}

impl<A: Send + 'static> ProbeQueue<A> {
    fn new(
        event_loop: &EventLoop,
        run: ProbeRun<A>,
        classify: ProbeClassify<A>,
        timeout: Duration,
    ) -> std::io::Result<Rc<ProbeQueue<A>>> {
        let this: Rc<RefCell<Weak<ProbeQueue<A>>>> = Rc::new(RefCell::new(Weak::new()));
        let (sender, registration) = {
            let this = this.clone();
            event_loop.channel(move |(id, answer): (u64, A)| {
                let queue = this.borrow().upgrade();
                if let Some(queue) = queue {
                    hypertk::batch(|| queue.answered(id, answer));
                }
            })?
        };
        let timer = {
            let this = this.clone();
            hypertk::core::Timer::new(event_loop, move || {
                let queue = this.borrow().upgrade();
                if let Some(queue) = queue {
                    hypertk::batch(|| queue.timed_out());
                }
            })?
        };
        let queue = Rc::new(ProbeQueue {
            run,
            classify,
            timeout,
            sender,
            _registration: registration,
            timer,
            waiting: RefCell::new(VecDeque::new()),
            running: RefCell::new(None),
            next_id: Cell::new(1),
        });
        *this.borrow_mut() = Rc::downgrade(&queue);
        Ok(queue)
    }

    fn push(&self, path: PathBuf, done: ProbeDone) {
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        self.waiting.borrow_mut().push_back((id, path, done));
        self.start_next();
    }

    /// Starts the next probe unless one has its turn.
    fn start_next(&self) {
        loop {
            if self.running.borrow().is_some() {
                return;
            }
            let Some((id, path, done)) = self.waiting.borrow_mut().pop_front() else {
                return;
            };
            let sender = self.sender.clone();
            let run = self.run.clone();
            let spawned = std::thread::Builder::new()
                .name("video-probe".to_owned())
                .spawn(move || {
                    let answer = run(&path);
                    let _ = sender.send((id, answer));
                });
            match spawned {
                Ok(_) => {
                    *self.running.borrow_mut() = Some((id, done));
                    self.timer.start(self.timeout);
                    return;
                }
                Err(error) => done(ProbeResult::Failed {
                    reason: format!("cannot start the probe thread: {error}"),
                }),
            }
        }
    }

    /// A probe thread's answer, classified on the main thread; the turn passes on.
    fn answered(&self, id: u64, answer: A) {
        let done = {
            let mut running = self.running.borrow_mut();
            match running.take() {
                Some((running_id, done)) if running_id == id => done,
                other => {
                    // An answer after its timeout: the turn has passed on already.
                    *running = other;
                    return;
                }
            }
        };
        self.timer.stop();
        let result = (self.classify)(answer);
        done(result);
        self.start_next();
    }

    fn timed_out(&self) {
        let running = self.running.borrow_mut().take();
        if let Some((_, done)) = running {
            done(ProbeResult::Failed {
                reason: "probing timed out".to_owned(),
            });
        }
        self.start_next();
    }
}

/// One screen's player: the scene texture in a `CaptureView` on black, and for HDR passthrough a subsurface under
/// the window's surface.
struct ClientPlayer {
    player: Player,
    item: Item,
    black: Rectangle,
    view: CaptureView,
    outputs: Option<Rc<WaylandOutputs>>,
    surface: RefCell<Option<SurfaceOutput>>,
    /// The output's description says PQ.
    display_hdr: Prop<bool>,
    /// The stream is HDR (PQ or HLG).
    stream_hdr: Prop<bool>,
    /// Passthrough is asked for in the settings.
    passthrough_mode: bool,
    /// The HDR subsurface may be shown now: the item is shown opaque, untransformed and not raised.
    surface_allowed: Memo<bool>,
    /// Paused as asked (`set_paused`); a pause waits for the first frame.
    pause: PauseGate,
    failure: Prop<Option<PlayerFailure>>,
    /// The screen, for the log.
    screen: String,
    /// The HDR path is in use: the subsurface output passes the frames through with a PQ description.
    hdr_output: Cell<bool>,
    /// The output's colour description, followed while the player lives.
    color: Option<OutputColor>,
    subscriptions: RefCell<Vec<hypertk::core::Subscription>>,
    effects: RefCell<Vec<hypertk::Effect>>,
}

/// The pause of a player: a pause asked before the first frame waits for it (a paused player that never presented
/// would show black instead of the video's first frame); playing applies at once.
#[derive(Default)]
struct PauseGate {
    paused: Cell<bool>,
    first_frame: Cell<bool>,
}

impl PauseGate {
    /// Asks for `paused`; returns what to apply to the player now.
    fn set(&self, paused: bool) -> Option<bool> {
        self.paused.set(paused);
        (!paused || self.first_frame.get()).then_some(paused)
    }

    /// The first frame was shown; returns the pause that waited for it.
    fn first_frame(&self) -> Option<bool> {
        self.first_frame.set(true);
        self.paused.get().then_some(true)
    }

    /// Paused as asked.
    fn paused(&self) -> bool {
        self.paused.get()
    }
}

/// The HDR subsurface (passthrough) is made: passthrough is asked for, the stream and the output are HDR, and the
/// compositor's colour manager describes parametric PQ/BT.2020 surfaces with luminances (`None`: no subsurface side).
fn passthrough_wanted(
    passthrough_mode: bool,
    stream_hdr: bool,
    display_hdr: bool,
    support: Option<ColorSupport>,
) -> bool {
    passthrough_mode
        && stream_hdr
        && display_hdr
        && support.is_some_and(|support| {
            support.available
                && support.parametric
                && support.set_luminances
                && support.pq
                && support.bt2020
        })
}

/// The HDR subsurface is shown (else the tone-mapped scene texture): the item's window is mapped, the item and its
/// ancestors are shown opaque and untransformed, and (the wallpaper) the desktop is not raised over the windows
/// (tracked).
fn surface_shown(item: &Item, raised: bool) -> bool {
    item.window().is_some_and(|window| window.mapped()) && shown_untransformed(item) && !raised
}

/// Whether `item` and its ancestors are visible, fully opaque and not scaled or rotated (tracked).
fn shown_untransformed(item: &Item) -> bool {
    let mut current = Some(item.clone());
    while let Some(item) = current {
        if !item.visible.get()
            || item.opacity.get() < 1.0
            || item.scale.get() != 1.0
            || item.rotation.get() != 0.0
        {
            return false;
        }
        current = item.parent();
    }
    true
}

impl ClientPlayer {
    fn new(
        player: Player,
        request: &PlayerRequest,
        outputs: Option<Rc<WaylandOutputs>>,
        color: Option<OutputColor>,
        raised: Option<Memo<bool>>,
    ) -> Rc<ClientPlayer> {
        let item = Item::new();
        item.set_debug_name("VideoPlayer");
        let black = Rectangle::new();
        item.add_child(&black);
        black.anchors().fill(Some(&item));
        black.color.set(Color::BLACK);
        let view = CaptureView::new();
        item.add_child(&view);
        view.anchors().fill(Some(&item));
        view.fill_mode.set(FillMode::PreserveAspectFit);
        view.source.set(Some(player.texture()));

        // mpvbackground's `is_pq` (the field's rule): an HLG output does not take the PQ passthrough path.
        let display_hdr = Prop::new(description_is_pq(
            color.as_ref().and_then(OutputColor::description).as_ref(),
        ));
        let surface_allowed = {
            let item = item.clone();
            Memo::new(move || surface_shown(&item, raised.as_ref().is_some_and(Memo::get)))
        };
        let client = Rc::new(ClientPlayer {
            player,
            item,
            black,
            view,
            outputs,
            surface: RefCell::new(None),
            display_hdr,
            stream_hdr: Prop::new(false),
            passthrough_mode: request.hdr.mode == HdrMode::Passthrough,
            surface_allowed,
            pause: PauseGate::default(),
            failure: Prop::new(None),
            screen: request.screen.clone(),
            hdr_output: Cell::new(false),
            color,
            subscriptions: RefCell::new(Vec::new()),
            effects: RefCell::new(Vec::new()),
        });
        let mut subscriptions = Vec::new();
        if let Some(color) = &client.color {
            let display_hdr = client.display_hdr.clone();
            subscriptions.push(color.subscribe(move |description| {
                display_hdr.set(description_is_pq(Some(description)))
            }));
        }
        let weak = Rc::downgrade(&client);
        subscriptions.push(client.player.subscribe(move |event| {
            if let Some(client) = weak.upgrade() {
                client.on_event(event);
            }
        }));
        client.subscriptions.borrow_mut().extend(subscriptions);
        // The HDR subsurface: made while passthrough is possible, shown while the item is opaque and untransformed.
        let weak = Rc::downgrade(&client);
        let surface_effect = hypertk::effect(move || {
            if let Some(client) = weak.upgrade() {
                client.update_surface();
            }
        });
        client.effects.borrow_mut().push(surface_effect);
        client
    }

    /// The player's events: the first frame (a pause asked before it now applies), the stream's information, a
    /// notice (its failure).
    fn on_event(&self, event: &PlayerEvent) {
        match event {
            PlayerEvent::FirstFrame => {
                if let Some(paused) = self.pause.first_frame() {
                    self.player.set_paused(paused);
                }
                self.update_hdr_output();
            }
            PlayerEvent::Info(info) => {
                self.stream_hdr
                    .set(info.as_ref().is_some_and(StreamInfo::is_hdr));
            }
            PlayerEvent::Notice(Some(notice)) => {
                self.failure
                    .set(Some(PlayerFailure::Error(notice_reason(notice))));
            }
            PlayerEvent::Notice(None) | PlayerEvent::State(_) | PlayerEvent::Looped(_) => {
                self.update_hdr_output()
            }
        }
    }

    fn update_hdr_output(&self) {
        let passthrough = self
            .surface
            .borrow()
            .as_ref()
            .is_some_and(|surface| surface.path() == Some(OutputPath::Passthrough));
        // The surface's log line named the path it asked for (`wants_hdr_path`); this says when the path in use
        // changes (mpvbackground: a refused PQ description sends the screen down the SDR path).
        if self.hdr_output.replace(passthrough) != passthrough {
            if passthrough {
                log::info!(
                    "video: {}: the HDR path is in use (passthrough)",
                    self.screen
                );
            } else {
                log::info!(
                    "video: {}: the SDR path is in use (tone mapped)",
                    self.screen
                );
            }
        }
    }

    /// Makes, places and shows or hides the HDR subsurface (tracked: runs as an effect).
    fn update_surface(&self) {
        let wanted = passthrough_wanted(
            self.passthrough_mode,
            self.stream_hdr.get(),
            self.display_hdr.get(),
            self.outputs.as_ref().map(|outputs| outputs.color_support()),
        );
        let window = self.item.window();
        let parent = window
            .as_ref()
            .filter(|window| window.mapped())
            .and_then(|window| window.surface());
        let (Some(window), Some(parent), true) = (window.clone(), parent, wanted) else {
            if self.surface.borrow_mut().take().is_some() {
                show_texture(&self.view, &self.black, true);
            }
            return;
        };
        let size = window.size();
        let allowed = self.surface_allowed.get();
        hypertk::untracked(|| {
            if self.surface.borrow().is_none() {
                let Some(outputs) = self.outputs.as_ref() else {
                    return;
                };
                let options = SurfaceOutputOptions {
                    display: DisplayColor { hdr: true },
                    above_parent: false,
                    visible: false,
                    ..SurfaceOutputOptions::default()
                };
                match self.player.add_surface_output(outputs, &parent, options) {
                    Ok(surface) => *self.surface.borrow_mut() = Some(surface),
                    Err(error) => {
                        log::info!("video: no HDR surface, the picture is tone mapped: {error}");
                        return;
                    }
                }
            }
            let surface = self.surface.borrow();
            let Some(surface) = surface.as_ref() else {
                return;
            };
            let bounds = self.item.window_bounds();
            let width = if bounds.width > 0.0 {
                bounds.width
            } else {
                size.width
            };
            let height = if bounds.height > 0.0 {
                bounds.height
            } else {
                size.height
            };
            surface.set_geometry(
                bounds.x.round() as i32,
                bounds.y.round() as i32,
                width.round().max(1.0) as u32,
                height.round().max(1.0) as u32,
            );
            surface.set_display(DisplayColor {
                hdr: self.display_hdr.get_untracked(),
            });
            surface.set_visible(allowed);
            show_texture(&self.view, &self.black, !allowed);
            window.request_frame();
        });
        self.update_hdr_output();
    }
}

/// The scene texture on its black, or nothing of the video in the window: the subsurface under the window shows
/// through it then.
fn show_texture(view: &CaptureView, black: &Rectangle, shown: bool) {
    view.visible.set(shown);
    black.visible.set(shown);
}

impl VideoPlayer for ClientPlayer {
    fn item(&self) -> Item {
        self.item.clone()
    }

    fn set_paused(&self, paused: bool) {
        // A paused player that never presented draws its first frame: the pause waits for it.
        if let Some(paused) = self.pause.set(paused) {
            self.player.set_paused(paused);
        }
    }

    fn is_paused(&self) -> bool {
        self.pause.paused()
    }

    fn failure(&self) -> Memo<Option<PlayerFailure>> {
        self.failure.read_only()
    }
}

impl Drop for ClientPlayer {
    fn drop(&mut self) {
        self.effects.borrow_mut().clear();
        self.subscriptions.borrow_mut().clear();
        drop(self.surface.borrow_mut().take());
    }
}

#[cfg(test)]
mod tests {
    // The client backend's rules without a GPU or a compositor: the probe queue on the test's loop with probe threads
    // the test answers, the pause gate, the HDR subsurface rules on headless items. The expectations are
    // docs/SHELL-P5.md section 7 and mpvbackground's DESIGN.md ("Notices": probes take turns, a probe first waits for
    // the running one, then gets its own timeout), never the code's own output.

    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::sync::mpsc;
    use std::time::Instant;

    use hypertk::core::geom::Size;
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::core::nm_connections::test_support::{event_loop, run_for, run_until};

    const LIMIT: Duration = Duration::from_secs(5);

    /// Probe threads that record their start, then wait until the test answers their path (an unanswered one gives
    /// up when its sender goes).
    struct Gated {
        run: ProbeRun<ProbeResult>,
        answers: HashMap<PathBuf, mpsc::Sender<ProbeResult>>,
        started: Arc<Mutex<Vec<PathBuf>>>,
    }

    impl Gated {
        fn new(paths: &[&str]) -> Gated {
            let started = Arc::new(Mutex::new(Vec::new()));
            let mut answers = HashMap::new();
            let mut receivers = HashMap::new();
            for path in paths {
                let (sender, receiver) = mpsc::channel();
                answers.insert(PathBuf::from(path), sender);
                receivers.insert(PathBuf::from(path), receiver);
            }
            let receivers = Arc::new(Mutex::new(receivers));
            let run: ProbeRun<ProbeResult> = {
                let started = started.clone();
                Arc::new(move |path: &Path| {
                    started.lock().unwrap().push(path.to_owned());
                    let receiver = receivers.lock().unwrap().remove(path);
                    receiver
                        .and_then(|receiver| receiver.recv().ok())
                        .unwrap_or(ProbeResult::Failed {
                            reason: "never answered".to_owned(),
                        })
                })
            };
            Gated {
                run,
                answers,
                started,
            }
        }

        fn answer(&self, path: &str, result: ProbeResult) {
            self.answers[Path::new(path)].send(result).unwrap();
        }

        fn started(&self) -> Vec<PathBuf> {
            self.started.lock().unwrap().clone()
        }
    }

    type Results = Rc<RefCell<Vec<(&'static str, ProbeResult)>>>;

    fn done(results: &Results, name: &'static str) -> ProbeDone {
        let results = results.clone();
        Box::new(move |result| results.borrow_mut().push((name, result)))
    }

    fn make_queue(
        event_loop: &EventLoop,
        gated: &Gated,
        timeout: Duration,
    ) -> Rc<ProbeQueue<ProbeResult>> {
        ProbeQueue::new(
            event_loop,
            gated.run.clone(),
            Box::new(|result| result),
            timeout,
        )
        .expect("the queue")
    }

    fn playable(codec: &str, hdr: bool) -> ProbeResult {
        ProbeResult::Playable {
            codec: codec.to_owned(),
            hdr,
        }
    }

    #[test]
    fn probes_take_turns() {
        let event_loop = event_loop();
        let gated = Gated::new(&["/v/a.mp4", "/v/b.mkv"]);
        let queue = make_queue(&event_loop, &gated, PROBE_TIMEOUT);
        let results: Results = Rc::default();
        queue.push("/v/a.mp4".into(), done(&results, "a"));
        queue.push("/v/b.mkv".into(), done(&results, "b"));
        run_until(&event_loop, LIMIT, "a's probe", || {
            !gated.started().is_empty()
        });
        run_for(&event_loop, Duration::from_millis(100));
        // One probe at a time: b waits for its turn.
        assert_eq!(gated.started(), [PathBuf::from("/v/a.mp4")]);
        assert!(results.borrow().is_empty());
        gated.answer("/v/a.mp4", playable("h264", false));
        run_until(&event_loop, LIMIT, "a's answer", || {
            !results.borrow().is_empty()
        });
        assert_eq!(*results.borrow(), [("a", playable("h264", false))]);
        // The turn passed on with the answer.
        run_until(&event_loop, LIMIT, "b's probe", || {
            gated.started().len() == 2
        });
        assert_eq!(gated.started()[1], PathBuf::from("/v/b.mkv"));
        let unplayable = ProbeResult::Unplayable {
            reason: "it has no video track".to_owned(),
        };
        gated.answer("/v/b.mkv", unplayable.clone());
        run_until(&event_loop, LIMIT, "b's answer", || {
            results.borrow().len() == 2
        });
        assert_eq!(results.borrow()[1], ("b", unplayable));
        // An idle queue starts the next probe at once.
        let gated_c = Gated::new(&[]);
        let queue_c = make_queue(&event_loop, &gated_c, PROBE_TIMEOUT);
        queue_c.push("/v/c.mp4".into(), done(&results, "c"));
        run_until(&event_loop, LIMIT, "c's probe", || {
            gated_c.started().len() == 1
        });
        run_until(&event_loop, LIMIT, "c's answer", || {
            results.borrow().len() == 3
        });
        assert_eq!(
            results.borrow()[2],
            (
                "c",
                ProbeResult::Failed {
                    reason: "never answered".to_owned()
                }
            )
        );
    }

    #[test]
    fn a_probe_that_times_out_passes_the_turn_on_and_its_late_answer_is_ignored() {
        let event_loop = event_loop();
        let gated = Gated::new(&["/v/slow.mp4", "/v/next.mkv"]);
        let timeout = Duration::from_millis(300);
        let queue = make_queue(&event_loop, &gated, timeout);
        let results: Results = Rc::default();
        let pushed = Instant::now();
        queue.push("/v/slow.mp4".into(), done(&results, "slow"));
        queue.push("/v/next.mkv".into(), done(&results, "next"));
        run_until(&event_loop, LIMIT, "the timeout", || {
            !results.borrow().is_empty()
        });
        assert!(pushed.elapsed() >= timeout, "{:?}", pushed.elapsed());
        assert_eq!(
            *results.borrow(),
            [(
                "slow",
                ProbeResult::Failed {
                    reason: "probing timed out".to_owned()
                }
            )]
        );
        // The turn passed on to the next probe, with a timeout of its own.
        run_until(&event_loop, LIMIT, "the next probe", || {
            gated.started().len() == 2
        });
        let next_started = Instant::now();
        // The slow probe answers late: ignored (it neither answers again nor answers the next one).
        gated.answer("/v/slow.mp4", playable("h264", false));
        run_for(&event_loop, Duration::from_millis(100));
        assert!(next_started.elapsed() < timeout, "the check ran too late");
        assert_eq!(results.borrow().len(), 1, "{:?}", results.borrow());
        gated.answer("/v/next.mkv", playable("hevc", true));
        run_until(&event_loop, LIMIT, "the next answer", || {
            results.borrow().len() == 2
        });
        assert_eq!(results.borrow()[1], ("next", playable("hevc", true)));
    }

    #[test]
    fn a_pause_before_the_first_frame_waits_for_it() {
        let gate = PauseGate::default();
        assert_eq!(gate.set(true), None, "a pause before the first frame waits");
        assert!(gate.paused(), "but counts as asked");
        assert_eq!(gate.first_frame(), Some(true), "the first frame applies it");
        assert_eq!(gate.set(false), Some(false));
        assert_eq!(gate.set(true), Some(true), "after the first frame at once");
        let gate = PauseGate::default();
        assert_eq!(gate.set(false), Some(false), "playing applies at once");
        assert_eq!(gate.set(true), None);
        assert_eq!(gate.set(false), Some(false), "playing again before it");
        assert!(!gate.paused());
        assert_eq!(gate.first_frame(), None, "nothing waits");
    }

    #[test]
    fn the_hdr_subsurface_needs_passthrough_hdr_content_an_hdr_output_and_the_colour_features() {
        let full = ColorSupport {
            available: true,
            parametric: true,
            set_luminances: true,
            pq: true,
            bt2020: true,
        };
        assert!(passthrough_wanted(true, true, true, Some(full)));
        assert!(
            !passthrough_wanted(false, true, true, Some(full)),
            "tone-map mode"
        );
        assert!(
            !passthrough_wanted(true, false, true, Some(full)),
            "an SDR stream"
        );
        assert!(
            !passthrough_wanted(true, true, false, Some(full)),
            "an SDR output"
        );
        assert!(
            !passthrough_wanted(true, true, true, None),
            "no subsurface side"
        );
        for missing in [
            ColorSupport {
                available: false,
                ..full
            },
            ColorSupport {
                parametric: false,
                ..full
            },
            ColorSupport {
                set_luminances: false,
                ..full
            },
            ColorSupport { pq: false, ..full },
            ColorSupport {
                bt2020: false,
                ..full
            },
        ] {
            assert!(
                !passthrough_wanted(true, true, true, Some(missing)),
                "{missing:?}"
            );
        }
    }

    #[test]
    fn the_hdr_subsurface_shows_only_while_opaque_untransformed_and_not_raised() {
        let window = HeadlessWindow::new(Size::new(320.0, 180.0));
        let parent = Item::new();
        window.content_item().add_child(&parent);
        let item = Item::new();
        parent.add_child(&item);
        let raised = Prop::new(false);
        let allowed = {
            let (item, raised) = (item.clone(), raised.clone());
            Memo::new(move || surface_shown(&item, raised.get()))
        };
        assert!(allowed.get(), "opaque, untransformed, in a mapped window");
        raised.set(true);
        assert!(!allowed.get(), "the desktop raised over the windows");
        raised.set(false);
        parent.opacity.set(0.5);
        assert!(
            !allowed.get(),
            "a translucent ancestor (the desktop's fade)"
        );
        parent.opacity.set(1.0);
        parent.scale.set(1.05);
        assert!(!allowed.get(), "a scaled ancestor (the desktop's grow)");
        parent.scale.set(1.0);
        item.rotation.set(90.0);
        assert!(!allowed.get(), "rotated");
        item.rotation.set(0.0);
        parent.visible.set(false);
        assert!(!allowed.get(), "hidden");
        parent.visible.set(true);
        assert!(allowed.get(), "shown again");
        let lone = Item::new();
        assert!(!surface_shown(&lone, false), "an item in no window");
        // While the subsurface shows, the window draws nothing of the video; else the texture on black.
        let view = CaptureView::new();
        let black = Rectangle::new();
        show_texture(&view, &black, false);
        assert!(!view.visible.get() && !black.visible.get());
        show_texture(&view, &black, true);
        assert!(view.visible.get() && black.visible.get());
    }

    #[test]
    fn an_output_is_pq_when_its_description_names_st2084() {
        let described = |transfer| ImageDescription {
            transfer_function: transfer,
            ..ImageDescription::default()
        };
        assert!(description_is_pq(Some(&described(Some(
            TransferFunction::Named(NamedTransfer::St2084Pq)
        )))));
        assert!(!description_is_pq(Some(&described(Some(
            TransferFunction::Named(NamedTransfer::Hlg)
        )))));
        assert!(!description_is_pq(Some(&described(Some(
            TransferFunction::Named(NamedTransfer::Gamma22)
        )))));
        assert!(!description_is_pq(Some(&described(Some(
            TransferFunction::Power(2.2)
        )))));
        assert!(!description_is_pq(Some(&described(None))));
        assert!(!description_is_pq(None), "unknown is not PQ");
    }
}
