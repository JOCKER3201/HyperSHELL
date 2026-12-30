// Ported from mpvbackground 0.0.1 (MIT):
//   crates/common/src/config.rs (HdrSettings, HdrMode, ToneMapping)
//   crates/daemon/src/video.rs (VideoProbe: the probe of one function's video, its stamp, Content, WAIT_LIMIT)
//   crates/daemon/src/screen.rs (Role)
//   crates/daemon/src/player.rs (wants_hdr_path)
// See LICENSES/MIT-mpvbackground.txt.
//
// PORT: libmpv is replaced by the video backend seam (`VideoBackend`, `VideoPlayer`): the embedded backend plays on
// hypertk-video (Vulkan Video), the tests on a fake. A probe runs in the backend and answers on the main loop instead of
// a thread with a calloop ping; "waiting for the probe" never blocks: a surface shows black until the probe answers or
// `WAIT_LIMIT` passes. The tone-mapping curves keep mpv's names as the schema's nicks; the backend maps a curve it does
// not implement to its own default (BT.2390). `hdr-peak-nits` 0 (the default) follows the output's peak instead of
// mpvbackground's fixed 1000 nits: the embedded backend knows each output's colour description.
//
// Owner: p5-wallpaper-video.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant, SystemTime};

use hypertk::core::EventLoop;
use hypertk::{Item, Memo, Prop};

use super::notice::Notice;

/// How long one probe may take.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a surface waits for a probe before the video plays as if the probe had timed out: the probe timeout twice
/// (the other function's probe may run first) plus a second.
pub const WAIT_LIMIT: Duration = Duration::from_secs(2 * PROBE_TIMEOUT.as_secs() + 1);

/// The function a video serves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Screensaver,
    Wallpaper,
}

impl Role {
    /// `screensaver`, `wallpaper` (log lines, the notice).
    pub fn label(self) -> &'static str {
        match self {
            Role::Screensaver => "screensaver",
            Role::Wallpaper => "wallpaper",
        }
    }
}

/// How an HDR video is shown (`org.hyperde.shell.HdrMode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HdrMode {
    /// HDR outputs get PQ / BT.2020; SDR outputs a tone-mapped picture.
    #[default]
    Passthrough,
    /// Every output gets a tone-mapped SDR picture.
    Tonemap,
}

impl HdrMode {
    pub const ALL: [HdrMode; 2] = [HdrMode::Passthrough, HdrMode::Tonemap];

    /// The schema's nick: `passthrough`, `tonemap`.
    pub fn nick(self) -> &'static str {
        match self {
            HdrMode::Passthrough => "passthrough",
            HdrMode::Tonemap => "tonemap",
        }
    }

    /// The mode of a nick; unknown: `Passthrough`.
    pub fn from_nick(nick: &str) -> HdrMode {
        HdrMode::ALL
            .into_iter()
            .find(|mode| mode.nick() == nick)
            .unwrap_or_default()
    }

    /// mpvbackground's label.
    #[allow(
        dead_code,
        reason = "mpvbackground's labels for a settings page; hyper-settings keeps its own"
    )]
    pub fn label(self) -> &'static str {
        match self {
            HdrMode::Passthrough => "HDR passthrough",
            HdrMode::Tonemap => "Tone-map to SDR",
        }
    }
}

/// The tone-mapping curves (`org.hyperde.shell.ToneMapping`; nicks = mpv's names, as mpvbackground's `mpv_name`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToneMapping {
    #[default]
    Auto,
    Spline,
    Bt2390,
    Bt2446a,
    St2094_40,
    St2094_10,
    Hable,
    Mobius,
    Reinhard,
    Clip,
}

impl ToneMapping {
    pub const ALL: [ToneMapping; 10] = [
        ToneMapping::Auto,
        ToneMapping::Spline,
        ToneMapping::Bt2390,
        ToneMapping::Bt2446a,
        ToneMapping::St2094_40,
        ToneMapping::St2094_10,
        ToneMapping::Hable,
        ToneMapping::Mobius,
        ToneMapping::Reinhard,
        ToneMapping::Clip,
    ];

    /// The schema's nick (mpv's name): `auto`, `spline`, `bt.2390`, `bt.2446a`, `st2094-40`, `st2094-10`, `hable`,
    /// `mobius`, `reinhard`, `clip`.
    pub fn nick(self) -> &'static str {
        match self {
            ToneMapping::Auto => "auto",
            ToneMapping::Spline => "spline",
            ToneMapping::Bt2390 => "bt.2390",
            ToneMapping::Bt2446a => "bt.2446a",
            ToneMapping::St2094_40 => "st2094-40",
            ToneMapping::St2094_10 => "st2094-10",
            ToneMapping::Hable => "hable",
            ToneMapping::Mobius => "mobius",
            ToneMapping::Reinhard => "reinhard",
            ToneMapping::Clip => "clip",
        }
    }

    /// The curve of a nick; unknown: `Auto`.
    pub fn from_nick(nick: &str) -> ToneMapping {
        ToneMapping::ALL
            .into_iter()
            .find(|curve| curve.nick() == nick)
            .unwrap_or_default()
    }

    /// mpvbackground's label.
    #[allow(
        dead_code,
        reason = "mpvbackground's labels for a settings page; hyper-settings keeps its own"
    )]
    pub fn label(self) -> &'static str {
        match self {
            ToneMapping::Auto => "Automatic",
            ToneMapping::Spline => "Spline",
            ToneMapping::Bt2390 => "BT.2390",
            ToneMapping::Bt2446a => "BT.2446a",
            ToneMapping::St2094_40 => "ST 2094-40",
            ToneMapping::St2094_10 => "ST 2094-10",
            ToneMapping::Hable => "Hable",
            ToneMapping::Mobius => "Möbius",
            ToneMapping::Reinhard => "Reinhard",
            ToneMapping::Clip => "Clip",
        }
    }
}

/// How an HDR video is shown; ignored for SDR videos.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HdrSettings {
    pub mode: HdrMode,
    /// Target peak luminance, nits; also the ceiling brighter highlights are tone-mapped to. 0 follows the output: the
    /// peak of its colour description ([`VideoBackend::output_peak`]), 1000 nits while that is unknown; any other value
    /// (100 to 10000) is the user's explicit choice, which wins over the output's.
    pub peak_nits: u32,
    pub tone_mapping: ToneMapping,
    /// Measure each frame's brightness instead of trusting the metadata.
    pub peak_detection: bool,
}

/// [`HdrSettings::peak_nits`] that follows the output's peak.
pub const PEAK_FROM_OUTPUT: u32 = 0;

impl Default for HdrSettings {
    /// mpvbackground's, except the peak: passthrough, the output's peak, automatic, peak detection on.
    fn default() -> HdrSettings {
        HdrSettings {
            mode: HdrMode::Passthrough,
            peak_nits: PEAK_FROM_OUTPUT,
            tone_mapping: ToneMapping::Auto,
            peak_detection: true,
        }
    }
}

/// What a probe found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProbeResult {
    /// The device decodes it in hardware.
    Playable { codec: String, hdr: bool },
    /// It decodes, but not on this device (mpvbackground: `hwdec-current` = `no`).
    SoftwareOnly { codec: String, hdr: bool },
    /// Not a playable video (no video track, unknown container or codec, a directory): mpvbackground's
    /// `probe::Unplayable`, with its reason.
    Unplayable { reason: String },
    /// The probe failed for another reason (a timeout): says nothing about the file, the video plays.
    Failed { reason: String },
}

/// What a surface shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Content {
    /// The video (also while its probe runs, after a failed probe, and after `WAIT_LIMIT`).
    Video(PathBuf),
    Notice(Notice),
}

/// What a player plays.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerRequest {
    pub path: PathBuf,
    pub hdr: HdrSettings,
    pub role: Role,
    /// The screen (output name) whose window the item is in: the backend picks passthrough or tone mapping from that
    /// output's colour description.
    pub screen: String,
}

/// mpvbackground's `wants_hdr_path`: whether a screen gets the HDR path: an HDR video, passthrough mode, a compositor
/// that can describe PQ surfaces with luminances ([`VideoBackend::color_management`]), and an output that currently
/// runs a PQ signal ([`VideoBackend::output_is_pq`]). The log line of a surface names the path it decides.
pub fn wants_hdr_path(
    hdr: &HdrSettings,
    video_hdr: bool,
    compositor_hdr_capable: bool,
    output_is_pq: bool,
) -> bool {
    video_hdr && hdr.mode == HdrMode::Passthrough && compositor_hdr_capable && output_is_pq
}

/// The log line of a surface's content, mpvbackground's `new_screen` line: `playing {path} ({HDR|SDR} path)` or
/// `showing the notice "{notice}" (SDR path)` (a notice is always SDR).
pub fn surface_log_line(content: &Content, hdr_path: bool) -> String {
    match content {
        Content::Video(path) => format!(
            "playing {} ({} path)",
            path.display(),
            if hdr_path { "HDR" } else { "SDR" }
        ),
        Content::Notice(notice) => {
            format!("showing the notice \"{}\" (SDR path)", notice.describe())
        }
    }
}

/// Why a player gave up after it started (mpvbackground's player: software decoding once playback started, an
/// end-file error): the surface switches to the notice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlayerFailure {
    #[allow(
        dead_code,
        reason = "hypertk-video never decodes in software: only the fake and the tests give it"
    )]
    SoftwareOnly {
        codec: String,
    },
    Error(String),
}

/// A playing video: looped, muted, on its own clock.
pub trait VideoPlayer {
    /// The item that shows the frames, filling its parent: the whole frame scaled to fit, centred, on black (mpv's
    /// defaults `keepaspect=yes`, `panscan=0`, which mpvbackground keeps).
    fn item(&self) -> Item;
    /// Pauses (the last frame stays) or plays on.
    fn set_paused(&self, paused: bool);
    fn is_paused(&self) -> bool;
    /// Set once it gave up.
    fn failure(&self) -> Memo<Option<PlayerFailure>>;
}

/// The video backend: probes and players. The embedded backend: hypertk-video (`embedded.rs`); tests: [`fake`].
pub trait VideoBackend {
    /// Probes `path` (container, codec, HDR, hardware decoding on this device), bounded by [`PROBE_TIMEOUT`], one probe
    /// at a time; `done` runs on the main loop.
    fn probe(&self, path: &Path, done: Box<dyn FnOnce(ProbeResult)>);
    /// A player; an error is a sentence for the log, and the surface shows black.
    fn player(&self, request: &PlayerRequest) -> Result<Rc<dyn VideoPlayer>, String>;
    /// The compositor tags HDR surfaces (`wp_color_manager_v1` with `set_luminances`): `status`'s `color_management`.
    fn color_management(&self) -> bool;
    /// The output named `screen` currently runs a PQ signal (its colour description says so; false while unknown or
    /// without a colour manager): mpvbackground's `output_is_pq` for [`wants_hdr_path`]. Tracked where the backend
    /// can (the embedded backend reads the screen's colour description), so that a view's player follows a switch
    /// between SDR and HDR.
    fn output_is_pq(&self, screen: &str) -> bool;
    /// The peak luminance of the HDR output named `screen`, cd/m² (its colour description's maximum), tracked like
    /// [`Self::output_is_pq`]; `None` for an SDR output or while unknown. The passthrough target when
    /// [`HdrSettings::peak_nits`] follows the output.
    fn output_peak(&self, screen: &str) -> Option<f64> {
        let _ = screen;
        None
    }
    /// Whether video can be shown at all now, tracked (`None`: always). The embedded backend says no while the host
    /// cannot take images (no device, no external images), and the views let the still wallpaper show instead
    /// (docs/SHELL-P7.md section 7.4).
    fn usable(&self) -> Option<Memo<bool>> {
        None
    }
}

/// Identifies the probed file: path plus modification time and size.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Stamp {
    path: PathBuf,
    modified: Option<SystemTime>,
    len: u64,
}

impl Stamp {
    /// `None` unless `path` is an existing regular file (links followed).
    fn of(path: &Path) -> Option<Stamp> {
        let meta = std::fs::metadata(path).ok().filter(|meta| meta.is_file())?;
        Some(Stamp {
            path: path.to_owned(),
            modified: meta.modified().ok(),
            len: meta.len(),
        })
    }
}

/// The probe of one function's video, cached per file (path, modification time, length) until the file changes or a
/// reload asks again.
pub struct VideoProbe {
    role: Role,
    backend: Option<Rc<dyn VideoBackend>>,
    /// What the screens show now, tracked.
    pub content: Memo<Content>,
    /// The probe said HDR.
    pub hdr: Memo<bool>,
    /// A probe runs.
    pub pending: Memo<bool>,
    state: Prop<ProbeState>,
    /// The file of the running or finished probe.
    stamp: RefCell<Option<Stamp>>,
    /// When the running probe started.
    started: Cell<Option<Instant>>,
    /// Bumped per probe: an answer to an older one is ignored.
    generation: Cell<u64>,
    /// Ends a probe that runs for `WAIT_LIMIT`.
    wait_timer: RefCell<Option<hypertk::core::Timer>>,
    this: Weak<VideoProbe>,
}

/// The probe's state.
#[derive(Clone, Debug, PartialEq)]
pub enum ProbeState {
    /// No video is set (none, or an empty path).
    NotSet,
    /// The path is not an existing regular file.
    Missing(PathBuf),
    /// A probe of this path runs.
    Pending(PathBuf),
    Done(PathBuf, ProbeResult),
}

impl VideoProbe {
    /// Not set; `backend` `None` = no backend (the content is still decided: no video, missing, else the video, which a
    /// surface without a player shows as black).
    pub fn new(role: Role, backend: Option<Rc<dyn VideoBackend>>) -> Rc<VideoProbe> {
        Rc::new_cyclic(|this: &Weak<VideoProbe>| {
            let state = Prop::new(ProbeState::NotSet);
            let content = {
                let state = state.clone();
                Memo::new(move || state.with(|state| content_of(role, state)))
            };
            let hdr = {
                let state = state.clone();
                Memo::new(move || {
                    state.with(|state| {
                        matches!(
                            state,
                            ProbeState::Done(
                                _,
                                ProbeResult::Playable { hdr: true, .. }
                                    | ProbeResult::SoftwareOnly { hdr: true, .. }
                            )
                        )
                    })
                })
            };
            let pending = {
                let state = state.clone();
                Memo::new(move || state.with(|state| matches!(state, ProbeState::Pending(_))))
            };
            VideoProbe {
                role,
                backend,
                content,
                hdr,
                pending,
                state,
                stamp: RefCell::new(None),
                started: Cell::new(None),
                generation: Cell::new(0),
                wait_timer: RefCell::new(None),
                this: this.clone(),
            }
        })
    }

    /// Probes `video` unless the same unchanged file was probed already; `force` probes again (reload).
    pub fn refresh(self: &Rc<Self>, video: Option<&Path>, force: bool) {
        let video = video.filter(|path| !path.as_os_str().is_empty());
        let stamp = video.and_then(Stamp::of);
        let probed = matches!(
            self.state.get_untracked(),
            ProbeState::Pending(_) | ProbeState::Done(..)
        );
        if !force && stamp.is_some() && *self.stamp.borrow() == stamp && probed {
            return;
        }
        self.generation.set(self.generation.get() + 1);
        self.started.set(None);
        self.stop_wait_timer();
        *self.stamp.borrow_mut() = stamp.clone();
        let role = self.role.label();
        let Some(stamp) = stamp else {
            let state = match video {
                None => {
                    log::info!("no {role} video is set; the {role} shows a notice");
                    ProbeState::NotSet
                }
                Some(path) => {
                    log::warn!(
                        "video {} does not exist; the {role} shows a notice",
                        path.display()
                    );
                    ProbeState::Missing(path.to_owned())
                }
            };
            self.state.set(state);
            return;
        };
        let path = stamp.path;
        let Some(backend) = self.backend.clone() else {
            // Nothing can probe it: the surfaces show black (no player), as for a failed probe.
            log::debug!("video {}: no video backend to probe it", path.display());
            self.state.set(ProbeState::Done(
                path,
                ProbeResult::Failed {
                    reason: "no video backend".to_owned(),
                },
            ));
            return;
        };
        self.started.set(Some(Instant::now()));
        self.state.set(ProbeState::Pending(path.clone()));
        self.start_wait_timer();
        let generation = self.generation.get();
        let weak = self.this.clone();
        backend.probe(
            &path,
            Box::new(move |result| {
                if let Some(probe) = weak.upgrade()
                    && probe.generation.get() == generation
                    && matches!(probe.state.get_untracked(), ProbeState::Pending(_))
                {
                    probe.finish(result);
                }
            }),
        );
    }

    /// The state now.
    #[allow(dead_code, reason = "the tests of the wallpaper and the screensaver")]
    pub fn state(&self) -> ProbeState {
        self.state.get_untracked()
    }

    /// mpvbackground's `plays_hdr`: the probe said HDR and the screens play the video (a notice is always SDR).
    pub fn plays_hdr(&self) -> bool {
        self.hdr.get_untracked() && matches!(self.content.get_untracked(), Content::Video(_))
    }

    /// A probe running for [`WAIT_LIMIT`] counts as timed out: `Done(Failed("probing timed out"))` (the video plays).
    pub fn expire_overdue(&self) {
        let overdue = self
            .started
            .get()
            .is_some_and(|started| started.elapsed() >= WAIT_LIMIT);
        if overdue && matches!(self.state.get_untracked(), ProbeState::Pending(_)) {
            self.finish(ProbeResult::Failed {
                reason: "probing timed out".to_owned(),
            });
        }
    }

    /// Logs the result (mpvbackground's lines, docs/SHELL-P5.md section 15) and keeps it.
    fn finish(&self, result: ProbeResult) {
        self.started.set(None);
        self.stop_wait_timer();
        let ProbeState::Pending(path) = self.state.get_untracked() else {
            return;
        };
        let shown = path.display();
        let role = self.role.label();
        match &result {
            ProbeResult::Playable { codec, hdr } => {
                log::info!("video {shown}: {codec}{}", if *hdr { ", HDR" } else { "" });
            }
            ProbeResult::SoftwareOnly { codec, hdr } => log::warn!(
                "video {shown}: {codec}{}, no hardware decoding; the {role} shows a notice",
                if *hdr { ", HDR" } else { "" }
            ),
            ProbeResult::Unplayable { reason } => {
                log::warn!("video {shown} cannot be played: {reason}; the {role} shows a notice");
            }
            ProbeResult::Failed { reason } => {
                log::warn!("cannot probe video {shown}: {reason}; playing it anyway");
            }
        }
        self.state.set(ProbeState::Done(path, result));
    }

    /// Arms the `WAIT_LIMIT` timer of the running probe (none without an event loop: `expire_overdue` then runs when
    /// someone calls it).
    fn start_wait_timer(&self) {
        let mut timer = self.wait_timer.borrow_mut();
        if timer.is_none() {
            let Some(event_loop) = EventLoop::current() else {
                return;
            };
            let weak = self.this.clone();
            match hypertk::core::Timer::new(&event_loop, move || {
                if let Some(probe) = weak.upgrade() {
                    hypertk::batch(|| probe.expire_overdue());
                }
            }) {
                Ok(created) => *timer = Some(created),
                Err(error) => {
                    log::warn!("video probe: no timer for the wait limit: {error}");
                    return;
                }
            }
        }
        if let Some(timer) = timer.as_ref() {
            timer.start(WAIT_LIMIT);
        }
    }

    fn stop_wait_timer(&self) {
        if let Some(timer) = self.wait_timer.borrow().as_ref() {
            timer.stop();
        }
    }
}

/// mpvbackground's `VideoProbe::content`: a notice when no video is set, the file is missing, the probe found it
/// unplayable or decoded only in software ("the graphics hardware cannot decode <CODEC>", the codec in upper case; "it"
/// without a codec); the video otherwise (pending, failed for another reason, playable).
pub fn content_of(role: Role, state: &ProbeState) -> Content {
    match state {
        ProbeState::NotSet => Content::Notice(Notice::NoVideo(role)),
        ProbeState::Missing(path) => Content::Notice(Notice::NotFound(path.clone())),
        ProbeState::Done(path, ProbeResult::SoftwareOnly { codec, .. }) => {
            Content::Notice(Notice::Unsupported {
                path: path.clone(),
                reason: cannot_decode(codec),
            })
        }
        ProbeState::Done(path, ProbeResult::Unplayable { reason }) => {
            Content::Notice(Notice::Unsupported {
                path: path.clone(),
                reason: reason.clone(),
            })
        }
        ProbeState::Pending(path) | ProbeState::Done(path, _) => Content::Video(path.clone()),
    }
}

/// "the graphics hardware cannot decode <CODEC>" ("it" without a codec).
fn cannot_decode(codec: &str) -> String {
    if codec.is_empty() {
        "the graphics hardware cannot decode it".to_owned()
    } else {
        format!(
            "the graphics hardware cannot decode {}",
            codec.to_uppercase()
        )
    }
}

/// The notice of a player that gave up after starting (mpvbackground's player): software decoding as in
/// [`content_of`], an error as "Video format not supported" with "the video cannot be played: <error>".
pub fn failure_notice(path: &Path, failure: &PlayerFailure) -> Notice {
    let reason = match failure {
        PlayerFailure::SoftwareOnly { codec } => cannot_decode(codec),
        PlayerFailure::Error(error) => format!("the video cannot be played: {error}"),
    };
    Notice::Unsupported {
        path: path.to_owned(),
        reason,
    }
}

/// A fake backend for the unit tests of the video wallpaper and the screensaver: probes answer from a table (default
/// `Playable { codec: "h264", hdr: false }`) on the next idle callback; players are records whose item is a plain item.
#[cfg(test)]
pub(crate) mod fake {
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::rc::{Rc, Weak};

    use hypertk::core::EventLoop;
    use hypertk::{Item, Memo, Prop};

    use super::{PlayerFailure, PlayerRequest, ProbeResult, VideoBackend, VideoPlayer};

    /// A fresh directory for a test's files under the target directory (`<target>/tmp/hyper-shell/`).
    pub(crate) fn test_dir(name: &str) -> PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let target = option_env!("CARGO_TARGET_DIR")
            .map_or_else(|| root.join("target"), |dir| root.join(dir));
        let dir = target.join("tmp/hyper-shell").join(format!(
            "video-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("the test's directory");
        dir
    }

    /// Starts capturing the log lines for a test, through whichever of the crate's two test loggers is the installed
    /// one (the dialogs' per-thread capture or nm_connections' process-wide one); `None` when neither is (the caller
    /// then says that the log part is skipped).
    pub(crate) fn capture_log_lines() -> Option<fn() -> Vec<String>> {
        use crate::core::nm_connections::test_support as nm;
        use crate::dialogs::dialogs::test_support as dialogs;
        if dialogs::capture_logs() {
            return Some(dialogs::captured_logs);
        }
        if nm::capture_log() {
            return Some(nm::log_lines);
        }
        None
    }

    pub(crate) struct FakeVideoBackend {
        pub(crate) probes: RefCell<HashMap<PathBuf, ProbeResult>>,
        /// Every probe asked, in order.
        pub(crate) probed: RefCell<Vec<PathBuf>>,
        /// Every player made, in order, with its request (weak: a dropped player is gone).
        pub(crate) players: RefCell<Vec<(PlayerRequest, Weak<FakePlayer>)>>,
        pub(crate) color_management: Cell<bool>,
        /// The outputs whose colour description says PQ (untracked; [`Self::set_output_hdr`] also tells the views).
        pub(crate) pq_screens: RefCell<Vec<String>>,
        /// The HDR outputs' peaks (`output_peak`).
        pub(crate) peaks: RefCell<HashMap<String, f64>>,
        /// Bumped by [`Self::set_output_hdr`]: `output_is_pq` and `output_peak` read it, so they are tracked.
        pub(crate) outputs_changed: Prop<u64>,
        /// Probes are held (never answered) while true.
        pub(crate) hold_probes: Cell<bool>,
        /// `player` fails with this sentence when set.
        pub(crate) player_error: RefCell<Option<String>>,
        /// `usable`: the embedded backend's "video can be shown now".
        pub(crate) usable: Prop<bool>,
    }

    /// A fake player: paused state and a failure the test sets.
    pub(crate) struct FakePlayer {
        pub(crate) request: PlayerRequest,
        pub(crate) item: Item,
        pub(crate) paused: Cell<bool>,
        /// Every `set_paused`, in order.
        pub(crate) pauses: RefCell<Vec<bool>>,
        pub(crate) failure: Prop<Option<PlayerFailure>>,
    }

    impl FakePlayer {
        /// Makes the player give up.
        pub(crate) fn fail(&self, failure: PlayerFailure) {
            self.failure.set(Some(failure));
        }
    }

    impl VideoPlayer for FakePlayer {
        fn item(&self) -> Item {
            self.item.clone()
        }

        fn set_paused(&self, paused: bool) {
            self.paused.set(paused);
            self.pauses.borrow_mut().push(paused);
        }

        fn is_paused(&self) -> bool {
            self.paused.get()
        }

        fn failure(&self) -> Memo<Option<PlayerFailure>> {
            self.failure.read_only()
        }
    }

    impl FakeVideoBackend {
        pub(crate) fn new() -> Rc<FakeVideoBackend> {
            Rc::new(FakeVideoBackend {
                probes: RefCell::new(HashMap::new()),
                probed: RefCell::new(Vec::new()),
                players: RefCell::new(Vec::new()),
                color_management: Cell::new(false),
                pq_screens: RefCell::new(Vec::new()),
                peaks: RefCell::new(HashMap::new()),
                outputs_changed: Prop::new(0),
                hold_probes: Cell::new(false),
                player_error: RefCell::new(None),
                usable: Prop::new(true),
            })
        }

        /// The output `screen` switches to HDR with `peak` (its description's maximum, `None`: unknown) or, with
        /// `hdr` false, to SDR, as a colour description change from the compositor does (tracked).
        pub(crate) fn set_output_hdr(&self, screen: &str, hdr: bool, peak: Option<f64>) {
            let mut pq = self.pq_screens.borrow_mut();
            pq.retain(|name| name != screen);
            let mut peaks = self.peaks.borrow_mut();
            peaks.remove(screen);
            if hdr {
                pq.push(screen.to_owned());
                if let Some(peak) = peak {
                    peaks.insert(screen.to_owned(), peak);
                }
            }
            drop((pq, peaks));
            self.outputs_changed.update(|n| *n += 1);
        }

        /// The answer to probes of `path`.
        pub(crate) fn set_probe(&self, path: &Path, result: ProbeResult) {
            self.probes.borrow_mut().insert(path.to_owned(), result);
        }

        /// The players made for `screen` that are still alive (not dropped), oldest first.
        pub(crate) fn live_players(&self, screen: &str) -> Vec<Rc<FakePlayer>> {
            self.players
                .borrow()
                .iter()
                .filter(|(request, _)| request.screen == screen)
                .filter_map(|(_, player)| player.upgrade())
                .collect()
        }

        /// How many players were made for `screen`, alive or not.
        pub(crate) fn made_for(&self, screen: &str) -> usize {
            self.players
                .borrow()
                .iter()
                .filter(|(request, _)| request.screen == screen)
                .count()
        }
    }

    impl VideoBackend for FakeVideoBackend {
        fn probe(&self, path: &Path, done: Box<dyn FnOnce(ProbeResult)>) {
            self.probed.borrow_mut().push(path.to_owned());
            if self.hold_probes.get() {
                return;
            }
            let result = self
                .probes
                .borrow()
                .get(path)
                .cloned()
                .unwrap_or(ProbeResult::Playable {
                    codec: "h264".to_owned(),
                    hdr: false,
                });
            let event_loop =
                EventLoop::current().unwrap_or_else(|| EventLoop::new().expect("an event loop"));
            event_loop
                .add_idle(move || hypertk::batch(|| done(result)))
                .detach();
        }

        fn player(&self, request: &PlayerRequest) -> Result<Rc<dyn VideoPlayer>, String> {
            if let Some(error) = self.player_error.borrow().clone() {
                return Err(error);
            }
            let item = Item::new();
            item.set_debug_name("FakePlayer");
            let player = Rc::new(FakePlayer {
                request: request.clone(),
                item,
                paused: Cell::new(false),
                pauses: RefCell::new(Vec::new()),
                failure: Prop::new(None),
            });
            self.players
                .borrow_mut()
                .push((request.clone(), Rc::downgrade(&player)));
            Ok(player)
        }

        fn color_management(&self) -> bool {
            self.color_management.get()
        }

        fn output_is_pq(&self, screen: &str) -> bool {
            self.outputs_changed.get();
            self.pq_screens.borrow().iter().any(|name| name == screen)
        }

        fn output_peak(&self, screen: &str) -> Option<f64> {
            self.outputs_changed.get();
            self.peaks.borrow().get(screen).copied()
        }

        fn usable(&self) -> Option<Memo<bool>> {
            Some(self.usable.read_only())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::fake::FakeVideoBackend;
    use super::*;

    fn event_loop() -> EventLoop {
        EventLoop::current().unwrap_or_else(|| EventLoop::new().expect("an event loop"))
    }

    /// Runs the loop until `done` holds, at most 3 s.
    fn run_until(done: impl Fn() -> bool) -> bool {
        let event_loop = event_loop();
        let deadline = Instant::now() + Duration::from_secs(3);
        while !done() {
            if Instant::now() > deadline {
                return false;
            }
            event_loop
                .dispatch(Some(Duration::from_millis(10)))
                .expect("the loop");
        }
        true
    }

    /// A file of `len` bytes under the test's directory.
    fn video_file(name: &str, len: usize) -> PathBuf {
        let path = super::fake::test_dir("probe").join(name);
        std::fs::write(&path, vec![0u8; len]).expect("the test file");
        path
    }

    fn probe_of(role: Role) -> (Rc<FakeVideoBackend>, Rc<VideoProbe>) {
        let backend = FakeVideoBackend::new();
        let probe = VideoProbe::new(role, Some(backend.clone() as Rc<dyn VideoBackend>));
        (backend, probe)
    }

    fn done(path: &str, result: ProbeResult) -> ProbeState {
        ProbeState::Done(PathBuf::from(path), result)
    }

    #[test]
    fn no_video_and_missing_files_give_notices() {
        let _loop = event_loop();
        let (backend, video) = probe_of(Role::Screensaver);
        assert_eq!(
            video.content.get(),
            Content::Notice(Notice::NoVideo(Role::Screensaver))
        );
        video.refresh(Some(Path::new("")), false);
        assert_eq!(
            video.content.get(),
            Content::Notice(Notice::NoVideo(Role::Screensaver)),
            "an empty path is no video"
        );
        video.refresh(Some(Path::new("/nonexistent/clip.mp4")), false);
        assert_eq!(
            video.content.get(),
            Content::Notice(Notice::NotFound("/nonexistent/clip.mp4".into()))
        );
        video.refresh(Some(Path::new("/")), false);
        assert_eq!(
            video.content.get(),
            Content::Notice(Notice::NotFound("/".into())),
            "a directory is not a video file"
        );
        assert!(!video.hdr.get());
        assert!(!video.pending.get());
        assert!(backend.probed.borrow().is_empty(), "nothing to probe");
    }

    #[test]
    fn the_wallpaper_notice_points_to_the_wallpaper_settings() {
        let _loop = event_loop();
        let (_backend, video) = probe_of(Role::Wallpaper);
        assert_eq!(
            video.content.get(),
            Content::Notice(Notice::NoVideo(Role::Wallpaper))
        );
        assert_eq!(
            Notice::NoVideo(Role::Wallpaper).details(),
            ["Choose a video in the wallpaper settings."]
        );
    }

    #[test]
    fn hardware_decodable_video_plays() {
        let _loop = event_loop();
        let state = done(
            "/v/hdr.mkv",
            ProbeResult::Playable {
                codec: "hevc".into(),
                hdr: true,
            },
        );
        assert_eq!(
            content_of(Role::Screensaver, &state),
            Content::Video("/v/hdr.mkv".into())
        );
        // Through the fake: pending first (the video already counts), then its answer.
        let (backend, video) = probe_of(Role::Wallpaper);
        let path = video_file("playable.mp4", 16);
        backend.set_probe(
            &path,
            ProbeResult::Playable {
                codec: "hevc".into(),
                hdr: true,
            },
        );
        video.refresh(Some(&path), false);
        assert!(video.pending.get());
        assert_eq!(video.content.get(), Content::Video(path.clone()));
        assert!(run_until(|| !video.pending.get()));
        assert_eq!(video.content.get(), Content::Video(path.clone()));
        assert!(video.hdr.get());
        assert!(video.plays_hdr());
        assert_eq!(*backend.probed.borrow(), [path]);
    }

    #[test]
    fn software_only_video_gives_a_notice() {
        let _loop = event_loop();
        let state = done(
            "/v/a.mkv",
            ProbeResult::SoftwareOnly {
                codec: "av1".into(),
                hdr: true,
            },
        );
        assert_eq!(
            content_of(Role::Screensaver, &state),
            Content::Notice(Notice::Unsupported {
                path: "/v/a.mkv".into(),
                reason: "the graphics hardware cannot decode AV1".into(),
            })
        );
        let unknown = done(
            "/v/b.mkv",
            ProbeResult::SoftwareOnly {
                codec: String::new(),
                hdr: false,
            },
        );
        assert_eq!(
            content_of(Role::Screensaver, &unknown),
            Content::Notice(Notice::Unsupported {
                path: "/v/b.mkv".into(),
                reason: "the graphics hardware cannot decode it".into(),
            })
        );
        // The probe says HDR, but the notice is what the screens show.
        let (backend, video) = probe_of(Role::Screensaver);
        let path = video_file("software.mkv", 8);
        backend.set_probe(
            &path,
            ProbeResult::SoftwareOnly {
                codec: "av1".into(),
                hdr: true,
            },
        );
        video.refresh(Some(&path), false);
        assert!(run_until(|| !video.pending.get()));
        assert!(video.hdr.get());
        assert!(matches!(
            video.content.get(),
            Content::Notice(Notice::Unsupported { .. })
        ));
        assert!(!video.plays_hdr(), "the notice is SDR");
    }

    /// mpvbackground's `hdr_path_needs_everything` (crates/daemon/src/player.rs).
    #[test]
    fn hdr_path_needs_everything() {
        let mut cfg = HdrSettings::default();
        assert!(wants_hdr_path(&cfg, true, true, true));
        assert!(!wants_hdr_path(&cfg, false, true, true), "SDR video");
        assert!(
            !wants_hdr_path(&cfg, true, false, true),
            "no colour management / set_luminances"
        );
        assert!(!wants_hdr_path(&cfg, true, true, false), "SDR output");
        cfg.mode = HdrMode::Tonemap;
        assert!(!wants_hdr_path(&cfg, true, true, true), "tone-map mode");
    }

    /// mpvbackground's `new_screen` line (crates/daemon/src/app.rs): `{name}: {role} playing {path} (HDR path)`,
    /// `... showing the notice "{describe}" (SDR path)`.
    #[test]
    fn the_surface_log_line_names_the_path() {
        assert_eq!(
            surface_log_line(&Content::Video("/v/hdr.mkv".into()), true),
            "playing /v/hdr.mkv (HDR path)"
        );
        assert_eq!(
            surface_log_line(&Content::Video("/v/sdr.mp4".into()), false),
            "playing /v/sdr.mp4 (SDR path)"
        );
        assert_eq!(
            surface_log_line(&Content::Notice(Notice::NoVideo(Role::Wallpaper)), true),
            "showing the notice \"No video selected\" (SDR path)"
        );
    }

    #[test]
    fn a_pending_or_failed_probe_plays_sdr() {
        let _loop = event_loop();
        let (backend, video) = probe_of(Role::Screensaver);
        let path = video_file("held.mkv", 8);
        backend.hold_probes.set(true);
        video.refresh(Some(&path), false);
        assert_eq!(video.content.get(), Content::Video(path.clone()));
        assert!(!video.plays_hdr(), "unknown while the probe runs");
        let (backend, video) = probe_of(Role::Screensaver);
        backend.set_probe(
            &path,
            ProbeResult::Failed {
                reason: "probing timed out".into(),
            },
        );
        video.refresh(Some(&path), false);
        assert!(run_until(|| !video.pending.get()));
        assert_eq!(video.content.get(), Content::Video(path));
        assert!(!video.plays_hdr(), "false on errors");
    }

    #[test]
    fn unplayable_files_give_a_notice_and_other_failures_play() {
        let unplayable = done(
            "/v/song.flac",
            ProbeResult::Unplayable {
                reason: "it has no video track".into(),
            },
        );
        assert_eq!(
            content_of(Role::Screensaver, &unplayable),
            Content::Notice(Notice::Unsupported {
                path: "/v/song.flac".into(),
                reason: "it has no video track".into(),
            })
        );
        let timeout = done(
            "/v/slow.mp4",
            ProbeResult::Failed {
                reason: "probing timed out".into(),
            },
        );
        assert_eq!(
            content_of(Role::Screensaver, &timeout),
            Content::Video("/v/slow.mp4".into())
        );
        let pending = ProbeState::Pending("/v/new.mp4".into());
        assert_eq!(
            content_of(Role::Screensaver, &pending),
            Content::Video("/v/new.mp4".into())
        );
    }

    #[test]
    fn a_probe_running_too_long_counts_as_timed_out() {
        let _loop = event_loop();
        let (backend, video) = probe_of(Role::Screensaver);
        backend.hold_probes.set(true);
        let path = video_file("hung.mp4", 4);
        video.refresh(Some(&path), false);
        assert!(video.pending.get());
        video.expire_overdue();
        assert!(video.pending.get(), "still within the limit");

        let Some(long_ago) = Instant::now().checked_sub(WAIT_LIMIT) else {
            return;
        };
        video.started.set(Some(long_ago));
        video.expire_overdue();
        assert!(!video.pending.get());
        assert_eq!(
            video.state(),
            ProbeState::Done(
                path.clone(),
                ProbeResult::Failed {
                    reason: "probing timed out".into()
                }
            )
        );
        assert_eq!(
            video.content.get(),
            Content::Video(path.clone()),
            "a timed-out probe does not stop the video"
        );
        video.expire_overdue();
        assert!(matches!(video.state(), ProbeState::Done(..)), "only once");
        assert_eq!(WAIT_LIMIT, Duration::from_secs(11));
    }

    #[test]
    fn the_stamp_reprobes_a_changed_file_and_force_reprobes() {
        let _loop = event_loop();
        let (backend, video) = probe_of(Role::Wallpaper);
        let path = video_file("stamped.mp4", 10);
        video.refresh(Some(&path), false);
        assert!(run_until(|| !video.pending.get()));
        video.refresh(Some(&path), false);
        assert_eq!(
            backend.probed.borrow().len(),
            1,
            "the same unchanged file is cached"
        );
        std::fs::write(&path, vec![1u8; 20]).expect("the changed file");
        video.refresh(Some(&path), false);
        assert_eq!(
            backend.probed.borrow().len(),
            2,
            "a changed file is probed again"
        );
        assert!(run_until(|| !video.pending.get()));
        video.refresh(Some(&path), true);
        assert_eq!(backend.probed.borrow().len(), 3, "a reload probes again");
        assert!(run_until(|| !video.pending.get()));
        // Another file and back: each is probed again (the cache holds one file).
        let other = video_file("other.mp4", 3);
        video.refresh(Some(&other), false);
        assert!(run_until(|| !video.pending.get()));
        video.refresh(Some(&path), false);
        assert_eq!(backend.probed.borrow().len(), 5);
    }

    #[test]
    fn an_answer_to_an_older_probe_is_ignored() {
        let _loop = event_loop();
        let (backend, video) = probe_of(Role::Wallpaper);
        let first = video_file("first.mp4", 5);
        let second = video_file("second.mp4", 6);
        backend.set_probe(
            &first,
            ProbeResult::Unplayable {
                reason: "not a video file".into(),
            },
        );
        video.refresh(Some(&first), false);
        video.refresh(Some(&second), false);
        assert!(run_until(|| !video.pending.get()));
        assert_eq!(video.content.get(), Content::Video(second.clone()));
        // Let the first answer arrive too: nothing changes.
        _loop
            .dispatch(Some(Duration::from_millis(10)))
            .expect("the loop");
        assert_eq!(video.content.get(), Content::Video(second));
    }

    #[test]
    fn without_a_backend_an_existing_file_plays() {
        let _loop = event_loop();
        let video = VideoProbe::new(Role::Wallpaper, None);
        let path = video_file("nobackend.mp4", 7);
        video.refresh(Some(&path), false);
        assert!(!video.pending.get());
        assert_eq!(video.content.get(), Content::Video(path));
        video.refresh(Some(Path::new("/nonexistent/clip.mp4")), false);
        assert_eq!(
            video.content.get(),
            Content::Notice(Notice::NotFound("/nonexistent/clip.mp4".into()))
        );
    }

    #[test]
    fn failures_after_the_start_give_notices() {
        assert_eq!(
            failure_notice(
                Path::new("/v/a.mkv"),
                &PlayerFailure::SoftwareOnly {
                    codec: "hevc".into()
                }
            ),
            Notice::Unsupported {
                path: "/v/a.mkv".into(),
                reason: "the graphics hardware cannot decode HEVC".into(),
            }
        );
        let error = failure_notice(
            Path::new("/v/a.mkv"),
            &PlayerFailure::Error("the decoder failed".into()),
        );
        assert_eq!(error.title(), "Video format not supported");
        assert_eq!(
            error,
            Notice::Unsupported {
                path: "/v/a.mkv".into(),
                reason: "the video cannot be played: the decoder failed".into(),
            }
        );
    }

    #[test]
    fn every_tone_mapping_round_trips_and_has_an_mpv_name() {
        let mut nicks = HashSet::new();
        for curve in ToneMapping::ALL {
            assert_eq!(
                ToneMapping::from_nick(curve.nick()),
                curve,
                "{}",
                curve.nick()
            );
            assert!(!curve.nick().is_empty());
            assert!(!curve.label().is_empty());
            assert!(
                nicks.insert(curve.nick()),
                "duplicate nick {}",
                curve.nick()
            );
        }
        assert_eq!(nicks.len(), 10);
        // The schema's enum, value by value (docs/SHELL-P5.md section 5).
        let schema_nicks = [
            "auto",
            "spline",
            "bt.2390",
            "bt.2446a",
            "st2094-40",
            "st2094-10",
            "hable",
            "mobius",
            "reinhard",
            "clip",
        ];
        let ours: Vec<&str> = ToneMapping::ALL.iter().map(|curve| curve.nick()).collect();
        assert_eq!(ours, schema_nicks);
        let mut modes = HashSet::new();
        for mode in HdrMode::ALL {
            assert_eq!(HdrMode::from_nick(mode.nick()), mode);
            assert!(modes.insert(mode.nick()));
            assert!(!mode.label().is_empty());
        }
        assert_eq!(HdrMode::ALL.map(HdrMode::nick), ["passthrough", "tonemap"]);
        assert_eq!(ToneMapping::from_nick("unknown"), ToneMapping::Auto);
        assert_eq!(HdrMode::from_nick("unknown"), HdrMode::Passthrough);
        assert_eq!(Role::Screensaver.label(), "screensaver");
        assert_eq!(Role::Wallpaper.label(), "wallpaper");
        assert_eq!(
            HdrSettings::default(),
            HdrSettings {
                mode: HdrMode::Passthrough,
                peak_nits: PEAK_FROM_OUTPUT,
                tone_mapping: ToneMapping::Auto,
                peak_detection: true,
            }
        );
        assert_eq!(PEAK_FROM_OUTPUT, 0);
    }

    #[test]
    fn the_fake_backend_answers_on_the_next_idle_callback() {
        let _loop = event_loop();
        let backend = FakeVideoBackend::new();
        let answer: Rc<RefCell<Option<ProbeResult>>> = Rc::new(RefCell::new(None));
        let kept = answer.clone();
        backend.probe(
            Path::new("/v/a.mp4"),
            Box::new(move |result| *kept.borrow_mut() = Some(result)),
        );
        assert!(answer.borrow().is_none(), "not at once");
        assert!(run_until(|| answer.borrow().is_some()));
        assert_eq!(
            answer.borrow().clone(),
            Some(ProbeResult::Playable {
                codec: "h264".into(),
                hdr: false
            })
        );
        let request = PlayerRequest {
            path: "/v/a.mp4".into(),
            hdr: HdrSettings::default(),
            role: Role::Wallpaper,
            screen: "DP-3".into(),
        };
        let player = backend.player(&request).expect("a fake player");
        assert_eq!(backend.live_players("DP-3").len(), 1);
        player.set_paused(true);
        assert!(player.is_paused());
        drop(player);
        assert!(backend.live_players("DP-3").is_empty());
        assert_eq!(backend.made_for("DP-3"), 1);
    }
}
