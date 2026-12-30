// hyper-shell, no QML counterpart: the shared parts of the video seam (docs/SHELL-P5.md, "Video seam"): the backend of
// the running shell, the probe that takes turns, the pause gate and hypertk-video's names of the shell's settings
// (Vulkan Video decoding, HDR passthrough or tone mapping, mpvbackground's hardware-only rule) as its contract,
// HyperTK's docs/api/hypertk-video.md, names them. The players themselves are the embedded backend's
// (`super::embedded`, PORT-MAP P7), which hands the frames to the compositor's scene.
//
// PORT: the probe takes turns as mpvbackground's `probe::probe` does (one probe at a time per process, each bounded by
// `PROBE_TIMEOUT`); the turn passes on when a probe answers or times out. A pause asked before a player's first frame
// waits for it.
//
// Owner: p5-wallpaper-video.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use hypertk::core::{EventLoop, Registration, Sender};
use hypertk_video::{Codec, Notice as VideoNotice, StreamInfo, VideoContext};

use super::playback::{HdrMode, HdrSettings, ProbeResult, Role, ToneMapping, VideoBackend};
use crate::context::Shell;

/// The backend of a running shell: the embedded backend on the compositor's device (`super::embedded::backend`).
/// `None` in a headless context: surfaces then show black, as mpvbackground's surfaces do when mpv cannot start.
pub fn current(shell: &Shell) -> Option<Rc<dyn VideoBackend>> {
    super::embedded::backend(shell)
}

/// hypertk-video's role of a function.
pub(super) fn video_role(role: Role) -> hypertk_video::Role {
    match role {
        Role::Screensaver => hypertk_video::Role::Screensaver,
        Role::Wallpaper => hypertk_video::Role::Wallpaper,
    }
}

/// hypertk-video's HDR settings of the shell's: a curve it does not implement falls back to its default (BT.2390),
/// logged once at debug. The peak keeps its meaning: 0 follows the output in both (hypertk-video's shared output takes
/// the output's peak from `SharedOutput::set_display_peak`), any other value is the user's.
pub(super) fn video_hdr(hdr: &HdrSettings) -> hypertk_video::HdrSettings {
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
pub(super) fn notice_reason(notice: &VideoNotice) -> String {
    match notice {
        VideoNotice::Unsupported { reason, .. } => reason.clone(),
        other => other.details().join(": "),
    }
}

/// What hypertk-video's probe answers on its thread.
pub(super) type ProbeAnswer = Result<StreamInfo, VideoNotice>;

/// What a probe thread runs (`hypertk_video::probe` in a running shell).
pub(super) type ProbeRun<A> = Arc<dyn Fn(&Path) -> A + Send + Sync>;

/// What turns a thread's answer into the result, on the main thread.
pub(super) type ProbeClassify<A> = Box<dyn Fn(A) -> ProbeResult>;

/// The callback of a probe.
type ProbeDone = Box<dyn FnOnce(ProbeResult)>;

/// A probe thread's answer: the format checked against the device on the main thread (`Playable` or `SoftwareOnly`),
/// hypertk-video's notice as `Unplayable`.
pub(super) fn classify_answer(context: &VideoContext, answer: ProbeAnswer) -> ProbeResult {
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
pub(super) struct ProbeQueue<A: Send + 'static> {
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
    pub(super) fn new(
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

    pub(super) fn push(&self, path: PathBuf, done: ProbeDone) {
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

/// The pause of a player: a pause asked before the first frame waits for it (a paused player that never presented
/// would show black instead of the video's first frame); playing applies at once.
#[derive(Default)]
pub(super) struct PauseGate {
    paused: Cell<bool>,
    first_frame: Cell<bool>,
}

impl PauseGate {
    /// Asks for `paused`; returns what to apply to the player now.
    pub(super) fn set(&self, paused: bool) -> Option<bool> {
        self.paused.set(paused);
        (!paused || self.first_frame.get()).then_some(paused)
    }

    /// The first frame was shown; returns the pause that waited for it.
    pub(super) fn first_frame(&self) -> Option<bool> {
        self.first_frame.set(true);
        self.paused.get().then_some(true)
    }

    /// Paused as asked.
    pub(super) fn paused(&self) -> bool {
        self.paused.get()
    }
}

#[cfg(test)]
mod tests {
    // The shared rules without a GPU or a compositor: the probe queue on the test's loop with probe threads the test
    // answers, and the pause gate. The expectations are
    // docs/SHELL-P5.md section 7 and mpvbackground's DESIGN.md ("Notices": probes take turns, a probe first waits for
    // the running one, then gets its own timeout), never the code's own output.

    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::sync::mpsc;
    use std::time::Instant;

    use super::super::playback::PROBE_TIMEOUT;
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

    // `hdr-peak-nits` 0 lets the player take the output's peak; the user's value wins over it.
    #[test]
    fn the_target_peak_is_the_outputs_unless_the_user_set_one() {
        let follow = HdrSettings::default();
        let video = video_hdr(&follow);
        assert_eq!(video.peak_nits, 0);
        assert_eq!(video.for_display(Some(1015.0)).peak_nits, 1015);
        assert_eq!(
            hypertk_video::player::hdr::target_peak(&video.for_display(Some(1015.0))),
            1015.0
        );
        // The output's peak unknown: hypertk-video's default.
        assert_eq!(
            hypertk_video::player::hdr::target_peak(&video.for_display(None)),
            1000.0
        );
        let chosen = video_hdr(&HdrSettings {
            peak_nits: 800,
            ..follow
        });
        assert_eq!(chosen.for_display(Some(1015.0)).peak_nits, 800);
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
}
