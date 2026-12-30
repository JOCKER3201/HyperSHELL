// Ported from mpvbackground 0.0.1 (MIT):
//   crates/daemon/src/app.rs (the wallpaper: wants_wallpaper, wallpaper_reload, wallpaper_pause_reason,
//   wallpaper_status, add_wallpaper, apply_wallpaper_pauses)
//   crates/daemon/src/screen.rs (a wallpaper screen)
// See LICENSES/MIT-mpvbackground.txt.
//
// PORT: the video is an item in the shell's own wallpaper window (Modules/Wallpaper's `WallpaperWindow`, under the
// desktop's icons, in place of the image while it covers the screen) instead of a second background layer surface,
// so nothing has to order the two and home (HyperWM hides the windows over the desktop) shows the video too; the HDR
// description is the video backend's business (docs/SHELL-P5.md, "Video seam"). Settings changes apply at once (a
// change of the section remakes the players, turning it off removes them), as a reload did, and so does a switch of
// the screen between SDR and HDR (or a new peak while `hdr-peak-nits` follows it), which mpvbackground learnt from
// its surface's preferred description. Pausing also follows the idle policy's displays going off.
//
// Owner: p5-wallpaper-video.

pub mod backend;
pub mod embedded;
pub mod fullscreen;
pub mod notice;
pub mod playback;
pub mod settings;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::{Rc, Weak};

use hypertk::core::geom::Color;
use hypertk::{Item, Memo, Prop, Rectangle, Subscription};

use self::fullscreen::FullscreenOutputs;
use self::notice::{Notice, NoticeView};
use self::playback::{
    Content, HdrMode, HdrSettings, PEAK_FROM_OUTPUT, PlayerRequest, Role, VideoBackend,
    VideoPlayer, VideoProbe, failure_notice, surface_log_line, wants_hdr_path,
};
use self::settings::{WallpaperVideoSettings, WallpaperVideoValues};
use crate::context::Shell;

/// What the video wallpaper is made of (the seams); tests pass fakes.
pub struct VideoWallpaperParts {
    pub settings: Rc<WallpaperVideoSettings>,
    pub backend: Option<Rc<dyn VideoBackend>>,
    pub fullscreen: Rc<FullscreenOutputs>,
    /// The idle policy turned the displays off.
    pub displays_off: Memo<bool>,
}

/// The video wallpaper: a context singleton (`ShellContext::video_wallpaper`); the wallpaper windows take a view each.
pub struct VideoWallpaper {
    pub settings: Rc<WallpaperVideoSettings>,
    /// The outputs showing a fullscreen window (shared with the screensaver's hold-back).
    pub fullscreen: Rc<FullscreenOutputs>,
    /// The screens the screensaver covers now (the screensaver module sets it): their videos pause.
    pub under_screensaver: Prop<Vec<String>>,
    /// The probe of the wallpaper's video (not probed while it is off).
    pub probe: Rc<VideoProbe>,
    backend: Option<Rc<dyn VideoBackend>>,
    displays_off: Memo<bool>,
    views: RefCell<Vec<Weak<VideoWallpaperView>>>,
    /// The section now (tracked).
    values: Memo<WallpaperVideoValues>,
    /// The section as last applied, which the views follow (one change per settings change, so a player is made once).
    applied: Prop<Applied>,
    subscriptions: RefCell<Vec<Subscription>>,
}

impl VideoWallpaper {
    /// In a running shell: `WallpaperVideoSettings::open` on the shell's settings source, `backend::current` (the
    /// embedded backend), `FullscreenOutputs::from_hyperwm(&shell.services.hyperwm)`,
    /// `shell.idle_policy().displays_off`; headless: in-memory settings, no backend.
    pub fn new(shell: &Shell) -> Rc<VideoWallpaper> {
        let (settings, backend) = match &shell.app {
            Some(_) => (
                WallpaperVideoSettings::open_or_in_memory(shell.settings.source()),
                backend::current(shell),
            ),
            None => (WallpaperVideoSettings::in_memory(), None),
        };
        let parts = VideoWallpaperParts {
            settings,
            backend,
            fullscreen: FullscreenOutputs::from_hyperwm(&shell.services.hyperwm),
            displays_off: shell.idle_policy().displays_off.clone(),
        };
        VideoWallpaper::with_parts(shell, parts)
    }

    /// Made of `parts`.
    pub fn with_parts(shell: &Shell, parts: VideoWallpaperParts) -> Rc<VideoWallpaper> {
        let _ = shell;
        let VideoWallpaperParts {
            settings,
            backend,
            fullscreen,
            displays_off,
        } = parts;
        let values = {
            let settings = settings.clone();
            Memo::new(move || settings.values())
        };
        let applied = values.get_untracked();
        let wallpaper = Rc::new(VideoWallpaper {
            settings,
            fullscreen,
            under_screensaver: Prop::new(Vec::new()),
            probe: VideoProbe::new(Role::Wallpaper, backend.clone()),
            backend,
            displays_off,
            views: RefCell::new(Vec::new()),
            values: values.clone(),
            applied: Prop::new(Applied {
                values: applied.clone(),
                generation: 0,
            }),
            subscriptions: RefCell::new(Vec::new()),
        });
        // The probe runs only while the wallpaper is on.
        if applied.enabled {
            log::info!("wallpaper video on {}", outputs_text(&applied.outputs));
            wallpaper.probe.refresh(applied.video.as_deref(), false);
        }
        let weak = Rc::downgrade(&wallpaper);
        let subscription = values.on_change(move |new| {
            if let Some(wallpaper) = weak.upgrade() {
                wallpaper.apply(new);
            }
        });
        wallpaper.subscriptions.borrow_mut().push(subscription);
        wallpaper
    }

    /// A change of the section (mpvbackground's reload of the wallpaper section).
    fn apply(&self, new: &WallpaperVideoValues) {
        let Applied {
            values: old,
            generation,
        } = self.applied.get_untracked();
        match wallpaper_reload(&old, new) {
            WallpaperReload::Keep => return,
            WallpaperReload::Remake => {
                log::info!(
                    "wallpaper video: the settings changed; on {}",
                    outputs_text(&new.outputs)
                );
                self.probe.refresh(new.video.as_deref(), false);
            }
            WallpaperReload::Remove => {
                if old.enabled {
                    log::info!("wallpaper video: turned off in the settings");
                }
            }
        }
        self.applied.set(Applied {
            values: new.clone(),
            generation: generation + 1,
        });
    }

    /// The view for a wallpaper window on `screen` (the wallpaper module puts its item in the window's face, under the
    /// desktop's icons). It plays while [`VideoWallpaperView::covering`] holds.
    pub fn view(self: &Rc<Self>, shell: &Shell, screen: &str) -> Rc<VideoWallpaperView> {
        let view = VideoWallpaperView::new(self, shell, screen);
        let mut views = self.views.borrow_mut();
        views.retain(|view| view.strong_count() > 0);
        views.push(Rc::downgrade(&view));
        view
    }

    /// Whether the video covers `screen`: enabled and the screen is one of its outputs (tracked).
    #[allow(
        dead_code,
        reason = "the contract's query for other modules; the views follow the applied section"
    )]
    pub fn covers(&self, screen: &str) -> bool {
        wants_wallpaper(&self.settings.values(), screen)
    }

    /// mpvbackground's `wants_hdr_path` for a wallpaper on `screen` with `hdr`: the probe's HDR video, the compositor's
    /// colour management and the output's PQ signal.
    pub(crate) fn hdr_path_on(&self, screen: &str, hdr: &HdrSettings) -> bool {
        let Some(backend) = self.backend.as_ref() else {
            return false;
        };
        wants_hdr_path(
            hdr,
            self.probe.plays_hdr(),
            backend.color_management(),
            backend.output_is_pq(screen),
        )
    }

    /// The `screensaver reload` request's part: probes the video again (even when unchanged) and remakes the players.
    pub fn reload(&self) {
        let values = self.values.get_untracked();
        if values.enabled {
            self.probe.refresh(values.video.as_deref(), true);
        }
        self.applied.update(|applied| applied.generation += 1);
    }

    /// The screens with a view that plays or pauses now, and the paused ones (for `status`).
    pub fn shown_and_paused(&self) -> Vec<(String, bool)> {
        self.live_views()
            .iter()
            .filter(|view| view.covering.get_untracked())
            .map(|view| (view.screen.clone(), view.paused.get_untracked().is_some()))
            .collect()
    }

    /// The `wallpaper` object of `screensaver status` (`connected`: the screens' names).
    pub fn status(&self, connected: &[String]) -> serde_json::Value {
        let notice = match self.probe.content.get_untracked() {
            Content::Notice(notice) => Some(notice.describe()),
            Content::Video(_) => None,
        };
        wallpaper_status(
            &hypertk::untracked(|| self.settings.values()),
            connected,
            &self.shown_and_paused(),
            self.probe.hdr.get_untracked(),
            notice,
        )
    }

    /// The views whose windows still exist, in the order they were made.
    fn live_views(&self) -> Vec<Rc<VideoWallpaperView>> {
        self.views
            .borrow()
            .iter()
            .filter_map(Weak::upgrade)
            .collect()
    }
}

/// The outputs of the settings for the log: "every screen" or the names.
fn outputs_text(outputs: &[String]) -> String {
    if outputs.is_empty() {
        "every screen".to_owned()
    } else {
        outputs.join(", ")
    }
}

/// The section the views follow, and how often every player was to be made again.
#[derive(Clone, Debug, PartialEq)]
struct Applied {
    values: WallpaperVideoValues,
    /// Bumped whenever every player is to be made again (a changed section, a reload).
    generation: u64,
}

/// What a view's player plays; a change makes a new player (`None`: no player).
#[derive(Clone, Debug, PartialEq)]
struct PlayerKey {
    path: PathBuf,
    hdr: HdrSettings,
    generation: u64,
    /// The screen's colours the player was made for: the passthrough or tone-mapped path and the target peak are
    /// chosen when it is made.
    output: OutputColor,
}

/// What of a screen's colour description a player depends on.
#[derive(Clone, Copy, Debug, PartialEq)]
struct OutputColor {
    /// The screen runs PQ (HDR): passthrough is possible.
    pq: bool,
    /// Its peak luminance, cd/m², while `hdr` is passthrough and follows it (`None` otherwise or while unknown).
    peak: Option<f64>,
}

impl OutputColor {
    /// The colours of `screen` that matter to a player with `hdr` (tracked where the backend tracks them).
    fn of(backend: &dyn VideoBackend, screen: &str, hdr: &HdrSettings) -> OutputColor {
        let pq = backend.output_is_pq(screen);
        // Only passthrough aims at the output's peak; the tone-mapped path ignores it.
        let peak = if pq && hdr.mode == HdrMode::Passthrough && hdr.peak_nits == PEAK_FROM_OUTPUT {
            backend.output_peak(screen)
        } else {
            None
        };
        OutputColor { pq, peak }
    }
}

/// A view's player and what keeps its failure followed.
struct ViewPlayer {
    player: Rc<dyn VideoPlayer>,
    path: PathBuf,
    _failure: Subscription,
}

/// The video on one screen's wallpaper window.
pub struct VideoWallpaperView {
    /// The item (fill the window's face with it; it is invisible while not covering).
    pub item: Item,
    pub screen: String,
    /// The video covers this screen now: the window's image wallpaper is not needed (its loader goes inactive).
    pub covering: Memo<bool>,
    /// Why it is paused, `None` while it plays (`pause_reason`).
    pub paused: Memo<Option<&'static str>>,
    /// The notice it shows instead of the video, if any.
    #[allow(
        dead_code,
        reason = "the view's state for other modules and the tests; its notice view binds a clone"
    )]
    pub notice: Memo<Option<Notice>>,
    wallpaper: Weak<VideoWallpaper>,
    /// What the player should play now.
    key: Memo<Option<PlayerKey>>,
    player: RefCell<Option<ViewPlayer>>,
    /// The notice of a player that gave up.
    failure: Prop<Option<Notice>>,
    /// Black while there is no player (the probe runs, no backend, the player could not start).
    black: Rectangle,
    #[allow(
        dead_code,
        reason = "kept with the view: its items live in the view's item"
    )]
    notice_view: Rc<NoticeView>,
    subscriptions: RefCell<Vec<Subscription>>,
}

impl VideoWallpaperView {
    fn new(wallpaper: &Rc<VideoWallpaper>, shell: &Shell, screen: &str) -> Rc<VideoWallpaperView> {
        let screen = screen.to_owned();
        let item = Item::new();
        item.set_debug_name("VideoWallpaper");
        let covering = {
            let (applied, screen) = (wallpaper.applied.clone(), screen.clone());
            // The embedded backend cannot show video while the host takes no images: the still wallpaper shows then.
            let usable = wallpaper
                .backend
                .as_ref()
                .and_then(|backend| backend.usable());
            Memo::new(move || {
                applied.with(|applied| wants_wallpaper(&applied.values, &screen))
                    && usable.as_ref().is_none_or(Memo::get)
            })
        };
        let paused = {
            let (covering, screen) = (covering.clone(), screen.clone());
            let (displays_off, under_screensaver, fullscreen) = (
                wallpaper.displays_off.clone(),
                wallpaper.under_screensaver.clone(),
                wallpaper.fullscreen.clone(),
            );
            Memo::new(move || {
                if !covering.get() {
                    return None;
                }
                let under = under_screensaver.with(|screens| screens.contains(&screen));
                fullscreen
                    .outputs
                    .with(|outputs| pause_reason(displays_off.get(), under, outputs, &screen))
            })
        };
        let failure: Prop<Option<Notice>> = Prop::new(None);
        let notice = {
            let (covering, content, failure) = (
                covering.clone(),
                wallpaper.probe.content.clone(),
                failure.clone(),
            );
            Memo::new(move || {
                if !covering.get() {
                    return None;
                }
                match content.get() {
                    Content::Notice(notice) => Some(notice),
                    Content::Video(_) => failure.get(),
                }
            })
        };
        let key = {
            let (covering, probe, applied) = (
                covering.clone(),
                wallpaper.probe.clone(),
                wallpaper.applied.clone(),
            );
            let (backend, screen) = (wallpaper.backend.clone(), screen.clone());
            Memo::new(move || {
                let backend = backend.as_ref()?;
                if !covering.get() || probe.pending.get() {
                    return None;
                }
                let Content::Video(path) = probe.content.get() else {
                    return None;
                };
                let (hdr, generation) =
                    applied.with(|applied| (applied.values.hdr, applied.generation));
                Some(PlayerKey {
                    path,
                    hdr,
                    generation,
                    output: OutputColor::of(&**backend, &screen, &hdr),
                })
            })
        };
        item.visible.bind({
            let covering = covering.clone();
            move || covering.get()
        });

        let black = Rectangle::new();
        item.add_child(&black);
        black.anchors().fill(Some(&item));
        black.color.set(Color::BLACK);

        let notice_view = NoticeView::new(shell);
        item.add_child(&notice_view.item);
        notice_view.item.anchors().fill(Some(&item));
        notice_view.notice.bind({
            let notice = notice.clone();
            move || notice.get()
        });
        notice_view.item.visible.bind({
            let notice = notice.clone();
            move || notice.with(Option::is_some)
        });

        let view = Rc::new(VideoWallpaperView {
            item,
            screen,
            covering,
            paused,
            notice,
            wallpaper: Rc::downgrade(wallpaper),
            key,
            player: RefCell::new(None),
            failure,
            black,
            notice_view,
            subscriptions: RefCell::new(Vec::new()),
        });
        let weak = Rc::downgrade(&view);
        let on_key = view.key.on_change(move |key| {
            if let Some(view) = weak.upgrade() {
                view.make_player(key.as_ref());
            }
        });
        let weak = Rc::downgrade(&view);
        let on_paused = view.paused.on_change(move |reason| {
            if let Some(view) = weak.upgrade() {
                view.apply_pause(*reason, true);
            }
        });
        // A notice shown on the screen is logged as mpvbackground logs a surface that shows one.
        let screen = view.screen.clone();
        let on_notice = view.notice.on_change(move |notice| {
            if let Some(notice) = notice {
                log_notice(&screen, notice);
            }
        });
        if let Some(notice) = view.notice.get_untracked() {
            log_notice(&view.screen, &notice);
        }
        view.subscriptions
            .borrow_mut()
            .extend([on_key, on_paused, on_notice]);
        view.make_player(view.key.get_untracked().as_ref());
        view
    }

    /// Drops the player and makes the one `key` asks for (mpvbackground's remove and add of a wallpaper surface).
    fn make_player(&self, key: Option<&PlayerKey>) {
        if let Some(old) = self.player.borrow_mut().take() {
            old.player.item().set_parent(None);
            drop(old);
        }
        self.failure.set(None);
        self.black.visible.set(true);
        let Some(key) = key else {
            return;
        };
        let Some(wallpaper) = self.wallpaper.upgrade() else {
            return;
        };
        let Some(backend) = wallpaper.backend.clone() else {
            return;
        };
        let request = PlayerRequest {
            path: key.path.clone(),
            hdr: key.hdr,
            role: Role::Wallpaper,
            screen: self.screen.clone(),
        };
        let player = match backend.player(&request) {
            Ok(player) => player,
            Err(error) => {
                log::warn!(
                    "wallpaper video on {}: {error}; the screen shows black",
                    self.screen
                );
                return;
            }
        };
        // mpvbackground's line of a new wallpaper surface: the path it asks for.
        log::info!(
            "wallpaper video: {}: {}",
            self.screen,
            surface_log_line(
                &Content::Video(key.path.clone()),
                wallpaper.hdr_path_on(&self.screen, &key.hdr)
            )
        );
        let player_item = player.item();
        // Above the black and under the notice.
        self.item.insert_child(1, &player_item);
        player_item.anchors().fill(Some(&self.item));
        self.black.visible.set(false);
        let failure = {
            let (path, notice) = (key.path.clone(), self.failure.clone());
            player.failure().on_change(move |failure| {
                notice.set(
                    failure
                        .as_ref()
                        .map(|failure| failure_notice(&path, failure)),
                );
            })
        };
        if let Some(failure) = player.failure().get_untracked() {
            self.failure.set(Some(failure_notice(&key.path, &failure)));
        }
        *self.player.borrow_mut() = Some(ViewPlayer {
            player,
            path: key.path.clone(),
            _failure: failure,
        });
        self.apply_pause(self.paused.get_untracked(), false);
    }

    /// Pauses or resumes the player for `reason` (logged when it changes).
    fn apply_pause(&self, reason: Option<&'static str>, log_change: bool) {
        let player = self.player.borrow();
        let Some(player) = player.as_ref() else {
            return;
        };
        let paused = reason.is_some();
        if player.player.is_paused() == paused && log_change {
            return;
        }
        match reason {
            Some(reason) => log::debug!("wallpaper video: paused on {}: {reason}", self.screen),
            None => log::debug!(
                "wallpaper video: playing on {} ({})",
                self.screen,
                player.path.display()
            ),
        }
        player.player.set_paused(paused);
    }

    /// The player shown now (tests).
    #[cfg(test)]
    fn current_player(&self) -> Option<Rc<dyn VideoPlayer>> {
        self.player
            .borrow()
            .as_ref()
            .map(|player| player.player.clone())
    }
}

/// The log line of a notice a wallpaper screen shows (mpvbackground's `new_screen` line, always the SDR path).
fn log_notice(screen: &str, notice: &Notice) {
    log::info!(
        "wallpaper video: {screen}: {}",
        surface_log_line(&Content::Notice(notice.clone()), false)
    );
}

/// mpvbackground's `wants_wallpaper`: the wallpaper is on and covers the output.
pub fn wants_wallpaper(values: &WallpaperVideoValues, screen: &str) -> bool {
    values.enabled && values.covers(screen)
}

/// What a change of the section does to the views' players.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WallpaperReload {
    /// Unchanged: they keep playing.
    Keep,
    /// Changed while on: every player is made again.
    Remake,
    /// Turned off (or changed while off): the players go.
    Remove,
}

/// mpvbackground's `wallpaper_reload`.
pub fn wallpaper_reload(old: &WallpaperVideoValues, new: &WallpaperVideoValues) -> WallpaperReload {
    if old == new {
        WallpaperReload::Keep
    } else if new.enabled {
        WallpaperReload::Remake
    } else {
        WallpaperReload::Remove
    }
}

/// mpvbackground's `wallpaper_pause_reason`, with the displays: "the displays are off", "the screensaver covers it",
/// "a fullscreen window is on it", in that order; `None` = it plays.
pub fn pause_reason(
    displays_off: bool,
    under_screensaver: bool,
    fullscreen: &[String],
    screen: &str,
) -> Option<&'static str> {
    if displays_off {
        Some("the displays are off")
    } else if under_screensaver {
        Some("the screensaver covers it")
    } else if fullscreen.iter().any(|output| output == screen) {
        Some("a fullscreen window is on it")
    } else {
        None
    }
}

/// mpvbackground's `wallpaper_status`: `{"enabled", "outputs" (connected outputs it covers, also while off),
/// "shown_on", "paused_on", "video", "video_hdr" (false while off), "notice" (null while off)}`, members sorted as
/// serde_json's map sorts them (inserted in that order: the workspace's serde_json keeps the insertion order).
pub fn wallpaper_status(
    values: &WallpaperVideoValues,
    connected: &[String],
    views: &[(String, bool)],
    video_hdr: bool,
    notice: Option<String>,
) -> serde_json::Value {
    let outputs: Vec<&String> = connected
        .iter()
        .filter(|name| values.covers(name))
        .collect();
    let shown_on: Vec<&str> = views.iter().map(|(name, _)| name.as_str()).collect();
    let paused_on: Vec<&str> = views
        .iter()
        .filter(|(_, paused)| *paused)
        .map(|(name, _)| name.as_str())
        .collect();
    // Members in sorted order, as mpvbackground's answers had them (the workspace's serde_json keeps the order given).
    serde_json::json!({
        "enabled": values.enabled,
        "notice": if values.enabled { notice } else { None },
        "outputs": outputs,
        "paused_on": paused_on,
        "shown_on": shown_on,
        "video": values.video.as_ref().map(|path| path.to_string_lossy().into_owned()),
        "video_hdr": values.enabled && video_hdr,
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::{Duration, Instant};

    use hypertk::core::EventLoop;
    use hypertk::core::geom::Size;
    use hypertk::testing::HeadlessWindow;

    use super::playback::fake::FakeVideoBackend;
    use super::playback::{PlayerFailure, ProbeResult};
    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| (*name).to_owned()).collect()
    }

    fn values_on() -> WallpaperVideoValues {
        WallpaperVideoValues {
            enabled: true,
            outputs: Vec::new(),
            video: Some("/v/loop.mkv".into()),
            hdr: HdrSettings::default(),
        }
    }

    #[test]
    fn wallpapers_go_to_the_selected_outputs_while_on() {
        let mut settings = WallpaperVideoSettings::in_memory().values();
        assert!(!wants_wallpaper(&settings, "DP-3"), "off by default");
        settings.enabled = true;
        assert!(
            wants_wallpaper(&settings, "DP-3"),
            "empty list = every output"
        );
        assert!(wants_wallpaper(&settings, "HDMI-A-1"));
        settings.outputs = names(&["DP-3"]);
        assert!(wants_wallpaper(&settings, "DP-3"));
        assert!(!wants_wallpaper(&settings, "HDMI-A-1"));
        settings.enabled = false;
        assert!(!wants_wallpaper(&settings, "DP-3"));
    }

    #[test]
    fn reload_remakes_wallpapers_only_when_their_section_changed() {
        let on = values_on();
        assert_eq!(wallpaper_reload(&on, &on.clone()), WallpaperReload::Keep);
        let off = WallpaperVideoValues {
            enabled: false,
            ..on.clone()
        };
        assert_eq!(wallpaper_reload(&off, &off.clone()), WallpaperReload::Keep);
        let other_video = WallpaperVideoValues {
            video: Some("/v/other.mkv".into()),
            ..on.clone()
        };
        assert_eq!(wallpaper_reload(&on, &other_video), WallpaperReload::Remake);
        let other_outputs = WallpaperVideoValues {
            outputs: names(&["DP-3"]),
            ..on.clone()
        };
        assert_eq!(
            wallpaper_reload(&on, &other_outputs),
            WallpaperReload::Remake
        );
        let mut other_hdr = on.clone();
        other_hdr.hdr.peak_nits = 600;
        assert_eq!(wallpaper_reload(&on, &other_hdr), WallpaperReload::Remake);
        assert_eq!(
            wallpaper_reload(&off, &on),
            WallpaperReload::Remake,
            "turned on"
        );
        assert_eq!(
            wallpaper_reload(&on, &off),
            WallpaperReload::Remove,
            "turned off"
        );
        let off_other_video = WallpaperVideoValues {
            video: None,
            ..off.clone()
        };
        assert_eq!(
            wallpaper_reload(&off, &off_other_video),
            WallpaperReload::Remove,
            "changed while off: nothing to make"
        );
    }

    #[test]
    fn wallpapers_pause_under_the_screensaver_and_under_fullscreen_windows() {
        let fullscreen = names(&["DP-3"]);
        assert_eq!(pause_reason(false, false, &[], "DP-3"), None);
        assert_eq!(
            pause_reason(false, false, &fullscreen, "HDMI-A-1"),
            None,
            "fullscreen elsewhere"
        );
        assert_eq!(
            pause_reason(false, false, &fullscreen, "DP-3"),
            Some("a fullscreen window is on it")
        );
        assert_eq!(
            pause_reason(false, true, &[], "HDMI-A-1"),
            Some("the screensaver covers it")
        );
        assert_eq!(
            pause_reason(false, true, &fullscreen, "DP-3"),
            Some("the screensaver covers it")
        );
        // The displays going off come first.
        assert_eq!(
            pause_reason(true, false, &[], "DP-3"),
            Some("the displays are off")
        );
        assert_eq!(
            pause_reason(true, true, &fullscreen, "DP-3"),
            Some("the displays are off")
        );
    }

    #[test]
    fn wallpaper_status_fields() {
        let settings = WallpaperVideoValues {
            enabled: true,
            outputs: names(&["DP-3", "DP-9"]),
            video: Some("/v/loop.mkv".into()),
            hdr: HdrSettings::default(),
        };
        let connected = names(&["HDMI-A-1", "DP-3"]);
        let status = wallpaper_status(&settings, &connected, &[("DP-3".into(), true)], true, None);
        assert_eq!(
            status,
            serde_json::json!({
                "enabled": true,
                "outputs": ["DP-3"],
                "shown_on": ["DP-3"],
                "paused_on": ["DP-3"],
                "video": "/v/loop.mkv",
                "video_hdr": true,
                "notice": null,
            })
        );
        // The members in sorted order.
        let members: Vec<&String> = status.as_object().unwrap().keys().collect();
        assert_eq!(
            members,
            [
                "enabled",
                "notice",
                "outputs",
                "paused_on",
                "shown_on",
                "video",
                "video_hdr"
            ]
        );
        let all = WallpaperVideoValues {
            enabled: true,
            ..WallpaperVideoSettings::in_memory().values()
        };
        let status = wallpaper_status(
            &all,
            &connected,
            &[("HDMI-A-1".into(), false), ("DP-3".into(), false)],
            false,
            Some("No video selected".into()),
        );
        assert_eq!(status["outputs"], serde_json::json!(["HDMI-A-1", "DP-3"]));
        assert_eq!(status["shown_on"], serde_json::json!(["HDMI-A-1", "DP-3"]));
        assert_eq!(status["paused_on"], serde_json::json!([]));
        assert_eq!(status["video"], serde_json::Value::Null);
        assert_eq!(status["notice"], "No video selected");
        let off = WallpaperVideoValues {
            enabled: false,
            ..settings
        };
        let status = wallpaper_status(&off, &connected, &[], true, Some("stale".into()));
        assert_eq!(status["enabled"], false);
        assert_eq!(
            status["outputs"],
            serde_json::json!(["DP-3"]),
            "also while off"
        );
        assert_eq!(status["shown_on"], serde_json::json!([]));
        assert_eq!(status["video_hdr"], false, "nothing is probed while off");
        assert_eq!(status["notice"], serde_json::Value::Null);
    }

    fn event_loop() -> EventLoop {
        EventLoop::current().unwrap_or_else(|| EventLoop::new().expect("an event loop"))
    }

    /// Runs the loop until `done` holds, at most 3 s.
    fn run_until(done: impl Fn() -> bool) -> bool {
        let event_loop = EventLoop::current().expect("the fixture's loop");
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

    /// A file standing in for a video under the test's directory.
    fn video_file(name: &str) -> PathBuf {
        let path = super::playback::fake::test_dir("views").join(name);
        std::fs::write(&path, b"not decoded by the fake").expect("the test file");
        path
    }

    struct Fixture {
        /// The thread's loop, kept for the test.
        _event_loop: EventLoop,
        shell: Shell,
        backend: Rc<FakeVideoBackend>,
        fullscreen: Prop<Vec<String>>,
        displays_off: Prop<bool>,
        wallpaper: Rc<VideoWallpaper>,
        /// A wallpaper window per screen with its view.
        screens: Vec<(HeadlessWindow, Rc<VideoWallpaperView>)>,
    }

    impl Fixture {
        fn view(&self, screen: &str) -> &Rc<VideoWallpaperView> {
            &self
                .screens
                .iter()
                .find(|(_, view)| view.screen == screen)
                .unwrap()
                .1
        }

        fn player_count(&self, screen: &str) -> usize {
            self.backend.live_players(screen).len()
        }
    }

    /// The video wallpaper on fakes with views on DP-3 and HDMI-A-1.
    fn fixture() -> Fixture {
        let event_loop = event_loop();
        let shell = ShellContext::headless(HeadlessOptions::default());
        let backend = FakeVideoBackend::new();
        let fullscreen = Prop::new(Vec::new());
        let displays_off = Prop::new(false);
        let wallpaper = VideoWallpaper::with_parts(
            &shell,
            VideoWallpaperParts {
                settings: WallpaperVideoSettings::in_memory(),
                backend: Some(backend.clone() as Rc<dyn VideoBackend>),
                fullscreen: FullscreenOutputs::fixed(fullscreen.clone()),
                displays_off: displays_off.read_only(),
            },
        );
        let screens = ["DP-3", "HDMI-A-1"]
            .into_iter()
            .map(|screen| {
                let window = HeadlessWindow::new(Size::new(1280.0, 720.0));
                let view = wallpaper.view(&shell, screen);
                window.content_item().add_child(&view.item);
                view.item.anchors().fill(Some(&window.content_item()));
                window.frame(Duration::from_millis(16));
                (window, view)
            })
            .collect();
        Fixture {
            _event_loop: event_loop,
            shell,
            backend,
            fullscreen,
            displays_off,
            wallpaper,
            screens,
        }
    }

    /// Turns the wallpaper on with `video` and waits for its probe.
    fn turn_on(f: &Fixture, video: &Path) {
        f.wallpaper.settings.video.set(video.display().to_string());
        f.wallpaper.settings.enabled.set(true);
        assert!(
            run_until(|| !f.wallpaper.probe.pending.get()),
            "the probe answers"
        );
    }

    #[test]
    fn views_cover_only_their_screens_and_make_a_player_each() {
        let f = fixture();
        for (_, view) in &f.screens {
            assert!(!view.covering.get(), "off by default");
            assert!(!view.item.visible.get());
            assert_eq!(view.notice.get(), None);
        }
        assert!(f.backend.probed.borrow().is_empty(), "no probe while off");
        let video = video_file("covers.mp4");
        f.wallpaper.settings.outputs.set(names(&["DP-3"]));
        turn_on(&f, &video);
        assert!(f.view("DP-3").covering.get());
        assert!(f.view("DP-3").item.visible.get());
        assert!(!f.view("HDMI-A-1").covering.get(), "not one of its outputs");
        assert!(!f.view("HDMI-A-1").item.visible.get());
        assert!(f.wallpaper.covers("DP-3"));
        assert!(!f.wallpaper.covers("HDMI-A-1"));
        assert_eq!(f.player_count("DP-3"), 1);
        assert_eq!(f.player_count("HDMI-A-1"), 0);
        let player = f.backend.live_players("DP-3").remove(0);
        assert_eq!(player.request.path, video);
        assert_eq!(player.request.role, Role::Wallpaper);
        assert_eq!(player.request.hdr, HdrSettings::default());
        assert!(!player.paused.get());
        // The player's item fills the view, above the black, which goes.
        assert_eq!(
            player.item.parent().map(|parent| parent.id()),
            Some(f.view("DP-3").item.id())
        );
        assert!(!f.view("DP-3").black.visible.get());
        assert!(f.view("DP-3").current_player().is_some());
        drop(player);
        // Every screen: a player each (the section changed: made again).
        f.wallpaper.settings.outputs.set(Vec::new());
        assert_eq!(f.player_count("DP-3"), 1);
        assert_eq!(f.backend.made_for("DP-3"), 2);
        assert_eq!(f.player_count("HDMI-A-1"), 1);
        assert_eq!(
            f.wallpaper.shown_and_paused(),
            [("DP-3".to_owned(), false), ("HDMI-A-1".to_owned(), false)]
        );
    }

    /// docs/SHELL-P7.md section 7.4: a backend that cannot show video now (the embedded host takes no images) leaves
    /// the still wallpaper: the view does not cover, makes no player, and covers again when the host can.
    #[test]
    fn a_backend_that_cannot_show_video_leaves_the_still_wallpaper() {
        let f = fixture();
        f.backend.usable.set(false);
        turn_on(&f, &video_file("unusable.mp4"));
        for (_, view) in &f.screens {
            assert!(!view.covering.get(), "the still shows");
            assert!(!view.item.visible.get());
        }
        assert_eq!(f.backend.made_for("DP-3"), 0, "no player is made");
        assert!(f.wallpaper.shown_and_paused().is_empty());
        // The host takes images now (a device came): the video covers and plays.
        f.backend.usable.set(true);
        assert!(f.view("DP-3").covering.get());
        assert_eq!(f.player_count("DP-3"), 1);
    }

    /// docs/SHELL-P5.md section 7 and mpvbackground's `new_screen` line (`{name}: wallpaper playing {path} (HDR path)`,
    /// `... showing the notice "{notice}" (SDR path)`): every wallpaper screen logs the path it asks for when its
    /// player is made (`wants_hdr_path`), and the notice it shows (the wallpaper logged neither before).
    #[test]
    fn every_screen_logs_its_hdr_or_sdr_path_and_its_notice() {
        let f = fixture();
        let video = video_file("hdr10.mkv");
        f.backend.set_probe(
            &video,
            ProbeResult::Playable {
                codec: "hevc".into(),
                hdr: true,
            },
        );
        f.backend.color_management.set(true);
        f.backend.pq_screens.borrow_mut().push("DP-3".to_owned());
        let lines = super::playback::fake::capture_log_lines();
        turn_on(&f, &video);
        assert_eq!(f.player_count("DP-3"), 1);
        assert_eq!(f.player_count("HDMI-A-1"), 1);
        let hdr = HdrSettings::default();
        assert!(f.wallpaper.hdr_path_on("DP-3", &hdr));
        assert!(!f.wallpaper.hdr_path_on("HDMI-A-1", &hdr), "an SDR output");
        assert!(
            !f.wallpaper.hdr_path_on(
                "DP-3",
                &HdrSettings {
                    mode: HdrMode::Tonemap,
                    ..hdr
                }
            ),
            "tone-map mode"
        );
        f.backend.color_management.set(false);
        assert!(
            !f.wallpaper.hdr_path_on("DP-3", &hdr),
            "no colour management"
        );
        f.backend.color_management.set(true);
        // A missing file: the notice on both screens.
        let missing = video.with_file_name("gone.mkv");
        f.wallpaper
            .settings
            .video
            .set(missing.display().to_string());
        assert!(f.view("DP-3").notice.get().is_some());
        assert!(!f.wallpaper.hdr_path_on("DP-3", &hdr), "a notice is SDR");
        let Some(lines) = lines else {
            println!("skipped: another logger is installed, the log lines are not seen");
            return;
        };
        let lines = lines();
        let has = |text: String| {
            assert!(
                lines.iter().any(|line| line.contains(&text)),
                "{text:?} in {lines:?}"
            )
        };
        has(format!(
            "wallpaper video: DP-3: playing {} (HDR path)",
            video.display()
        ));
        has(format!(
            "wallpaper video: HDMI-A-1: playing {} (SDR path)",
            video.display()
        ));
        for screen in ["DP-3", "HDMI-A-1"] {
            has(format!(
                "wallpaper video: {screen}: showing the notice \"Video file not found ({})\" (SDR path)",
                missing.display()
            ));
        }
    }

    #[test]
    fn black_until_the_probe_answers() {
        let f = fixture();
        f.backend.hold_probes.set(true);
        let video = video_file("pending.mp4");
        f.wallpaper.settings.video.set(video.display().to_string());
        f.wallpaper.settings.enabled.set(true);
        let view = f.view("DP-3");
        assert!(view.covering.get());
        assert!(f.wallpaper.probe.pending.get());
        assert_eq!(f.player_count("DP-3"), 0, "no player while the probe runs");
        assert!(view.black.visible.get());
        assert_eq!(view.notice.get(), None);
        // The wait limit passes: the video plays.
        f.wallpaper.probe.expire_overdue();
        assert!(f.wallpaper.probe.pending.get(), "not yet");
    }

    #[test]
    fn players_pause_and_resume_with_the_screensaver_fullscreen_windows_and_the_displays() {
        let f = fixture();
        turn_on(&f, &video_file("pauses.mp4"));
        let dp3 = f.backend.live_players("DP-3").remove(0);
        let hdmi = f.backend.live_players("HDMI-A-1").remove(0);

        f.wallpaper.under_screensaver.set(names(&["DP-3"]));
        assert_eq!(
            f.view("DP-3").paused.get(),
            Some("the screensaver covers it")
        );
        assert!(dp3.paused.get());
        assert!(
            !hdmi.paused.get(),
            "with manual control the other screens play on"
        );
        f.wallpaper.under_screensaver.set(Vec::new());
        assert_eq!(f.view("DP-3").paused.get(), None);
        assert!(
            !dp3.paused.get(),
            "the player resumes when the reason is gone"
        );

        f.fullscreen.set(names(&["HDMI-A-1"]));
        assert_eq!(
            f.view("HDMI-A-1").paused.get(),
            Some("a fullscreen window is on it")
        );
        assert!(hdmi.paused.get());
        assert!(!dp3.paused.get());
        assert_eq!(
            f.wallpaper.shown_and_paused(),
            [("DP-3".to_owned(), false), ("HDMI-A-1".to_owned(), true)]
        );
        f.fullscreen.set(Vec::new());
        assert!(!hdmi.paused.get());

        f.displays_off.set(true);
        assert_eq!(f.view("DP-3").paused.get(), Some("the displays are off"));
        assert!(dp3.paused.get() && hdmi.paused.get());
        f.displays_off.set(false);
        assert!(!dp3.paused.get() && !hdmi.paused.get());
        assert_eq!(*dp3.pauses.borrow(), [false, true, false, true, false]);
        // Still the same players: pausing never remakes them.
        assert_eq!(f.backend.made_for("DP-3"), 1);
    }

    #[test]
    fn a_player_made_under_a_fullscreen_window_starts_paused() {
        let f = fixture();
        f.fullscreen.set(names(&["DP-3"]));
        turn_on(&f, &video_file("paused-start.mp4"));
        let dp3 = f.backend.live_players("DP-3").remove(0);
        assert!(dp3.paused.get());
        assert!(!f.backend.live_players("HDMI-A-1")[0].paused.get());
    }

    #[test]
    fn notices_for_no_video_a_missing_file_and_an_unplayable_one() {
        let f = fixture();
        f.wallpaper.settings.enabled.set(true);
        let view = f.view("DP-3");
        assert_eq!(view.notice.get(), Some(Notice::NoVideo(Role::Wallpaper)));
        assert!(view.notice_view.item.visible.get());
        assert_eq!(
            view.notice_view.notice.get(),
            Some(Notice::NoVideo(Role::Wallpaper))
        );
        assert_eq!(f.player_count("DP-3"), 0);

        f.wallpaper
            .settings
            .video
            .set("/nonexistent/clip.mp4".to_owned());
        assert_eq!(
            view.notice.get(),
            Some(Notice::NotFound("/nonexistent/clip.mp4".into()))
        );
        assert_eq!(f.player_count("DP-3"), 0);
        let status = f.wallpaper.status(&names(&["DP-3", "HDMI-A-1"]));
        assert_eq!(
            status["notice"],
            "Video file not found (/nonexistent/clip.mp4)"
        );
        assert_eq!(status["shown_on"], serde_json::json!(["DP-3", "HDMI-A-1"]));

        let unplayable = video_file("song.flac");
        f.backend.set_probe(
            &unplayable,
            ProbeResult::Unplayable {
                reason: "the file has no video track".into(),
            },
        );
        turn_on(&f, &unplayable);
        assert_eq!(
            view.notice.get(),
            Some(Notice::Unsupported {
                path: unplayable.clone(),
                reason: "the file has no video track".into(),
            })
        );
        assert_eq!(f.player_count("DP-3"), 0);

        let video = video_file("plays.mp4");
        f.wallpaper.settings.video.set(video.display().to_string());
        assert!(run_until(|| !f.wallpaper.probe.pending.get()));
        assert_eq!(view.notice.get(), None);
        assert!(!view.notice_view.item.visible.get());
        assert_eq!(f.player_count("DP-3"), 1);
        // A player that gives up shows the notice.
        f.backend.live_players("DP-3")[0].fail(PlayerFailure::SoftwareOnly {
            codec: "av1".into(),
        });
        assert_eq!(
            view.notice.get(),
            Some(Notice::Unsupported {
                path: video.clone(),
                reason: "the graphics hardware cannot decode AV1".into(),
            })
        );
    }

    #[test]
    fn a_settings_change_remakes_the_players_and_turning_it_off_drops_them() {
        let f = fixture();
        turn_on(&f, &video_file("remake.mp4"));
        assert_eq!(f.backend.made_for("DP-3"), 1);
        f.wallpaper
            .settings
            .hdr_mode
            .set(HdrMode::Tonemap.nick().to_owned());
        assert_eq!(
            f.backend.made_for("DP-3"),
            2,
            "a change of the section remakes"
        );
        assert_eq!(f.player_count("DP-3"), 1, "the old player is gone");
        assert_eq!(
            f.backend.live_players("DP-3")[0].request.hdr.mode,
            HdrMode::Tonemap
        );
        assert_eq!(
            f.backend.probed.borrow().len(),
            1,
            "the unchanged file stays probed"
        );
        // Another video: probed, then played.
        let other = video_file("remake-other.mp4");
        f.wallpaper.settings.video.set(other.display().to_string());
        assert!(run_until(|| !f.wallpaper.probe.pending.get()));
        assert_eq!(f.backend.live_players("DP-3")[0].request.path, other);
        // Off: the players go, the item hides.
        f.wallpaper.settings.enabled.set(false);
        assert_eq!(f.player_count("DP-3"), 0);
        assert_eq!(f.player_count("HDMI-A-1"), 0);
        assert!(!f.view("DP-3").item.visible.get());
        assert!(f.wallpaper.shown_and_paused().is_empty());
        let status = f.wallpaper.status(&names(&["DP-3"]));
        assert_eq!(status["enabled"], false);
        assert_eq!(status["notice"], serde_json::Value::Null);
    }

    // The audit's finding: the player chose passthrough or tone mapping once, from the screen's colours when it was
    // made, and kept that path when the screen switched between SDR and HDR.
    #[test]
    fn a_switch_between_sdr_and_hdr_remakes_that_screens_player() {
        let f = fixture();
        turn_on(&f, &video_file("switch.mkv"));
        assert_eq!(f.backend.made_for("DP-3"), 1);
        assert_eq!(f.backend.made_for("HDMI-A-1"), 1);
        let key = |screen: &str| f.view(screen).key.get_untracked().expect("a key");
        assert_eq!(
            key("DP-3").output,
            OutputColor {
                pq: false,
                peak: None
            }
        );
        // DP-3 turns HDR on: its player is made again for the PQ output, the other screen's is kept.
        f.backend.set_output_hdr("DP-3", true, Some(1000.0));
        assert_eq!(f.backend.made_for("DP-3"), 2, "remade for HDR");
        assert_eq!(f.player_count("DP-3"), 1, "the SDR player is gone");
        assert_eq!(f.backend.made_for("HDMI-A-1"), 1, "another screen is kept");
        assert_eq!(
            key("DP-3").output,
            OutputColor {
                pq: true,
                peak: Some(1000.0)
            }
        );
        // The same state again changes nothing.
        f.backend.set_output_hdr("DP-3", true, Some(1000.0));
        assert_eq!(f.backend.made_for("DP-3"), 2);
        // Back to SDR: made again.
        f.backend.set_output_hdr("DP-3", false, None);
        assert_eq!(f.backend.made_for("DP-3"), 3, "remade for SDR");
        assert!(!key("DP-3").output.pq);
    }

    // `hdr-peak-nits` 0 (the default) follows the screen's peak: a new peak makes the player again with it; an
    // explicit peak is the user's and the screen's peak no longer matters.
    #[test]
    fn the_target_peak_follows_the_screen_unless_the_user_set_one() {
        let f = fixture();
        f.backend.set_output_hdr("DP-3", true, Some(1000.0));
        turn_on(&f, &video_file("peak.mkv"));
        assert_eq!(
            f.wallpaper.settings.hdr_peak_nits.get(),
            0,
            "the default follows"
        );
        assert_eq!(f.backend.made_for("DP-3"), 1);
        assert_eq!(key_peak(&f, "DP-3"), Some(1000.0));
        f.backend.set_output_hdr("DP-3", true, Some(600.0));
        assert_eq!(f.backend.made_for("DP-3"), 2, "a new peak to follow");
        assert_eq!(key_peak(&f, "DP-3"), Some(600.0));
        // The user's peak: the request carries it, and the screen's peak is no longer part of the key.
        f.wallpaper.settings.hdr_peak_nits.set(800);
        assert_eq!(f.backend.made_for("DP-3"), 3);
        assert_eq!(f.backend.live_players("DP-3")[0].request.hdr.peak_nits, 800);
        assert_eq!(key_peak(&f, "DP-3"), None);
        f.backend.set_output_hdr("DP-3", true, Some(1500.0));
        assert_eq!(
            f.backend.made_for("DP-3"),
            3,
            "an explicit peak ignores the screen's"
        );
        // Following again.
        f.wallpaper.settings.hdr_peak_nits.set(PEAK_FROM_OUTPUT);
        assert_eq!(f.backend.made_for("DP-3"), 4);
        assert_eq!(f.backend.live_players("DP-3")[0].request.hdr.peak_nits, 0);
        assert_eq!(key_peak(&f, "DP-3"), Some(1500.0));
        // Tone mapping does not aim at the screen's peak, so a new one keeps the player.
        f.wallpaper
            .settings
            .hdr_mode
            .set(HdrMode::Tonemap.nick().to_owned());
        assert_eq!(f.backend.made_for("DP-3"), 5);
        assert_eq!(key_peak(&f, "DP-3"), None);
        f.backend.set_output_hdr("DP-3", true, Some(700.0));
        assert_eq!(
            f.backend.made_for("DP-3"),
            5,
            "the tone-mapped path ignores the screen's peak"
        );
    }

    fn key_peak(f: &Fixture, screen: &str) -> Option<f64> {
        f.view(screen)
            .key
            .get_untracked()
            .expect("a key")
            .output
            .peak
    }

    #[test]
    fn reload_probes_again_and_remakes() {
        let f = fixture();
        let video = video_file("reload.mp4");
        turn_on(&f, &video);
        assert_eq!(f.backend.probed.borrow().len(), 1);
        f.wallpaper.reload();
        assert!(f.wallpaper.probe.pending.get());
        assert!(run_until(|| !f.wallpaper.probe.pending.get()));
        assert_eq!(f.backend.probed.borrow().len(), 2, "forced");
        assert_eq!(f.backend.made_for("DP-3"), 2);
        assert_eq!(f.player_count("DP-3"), 1);
        // A view made later (a screen that appears) plays at once.
        let window = HeadlessWindow::new(Size::new(800.0, 600.0));
        let late = f.wallpaper.view(&f.shell, "DP-4");
        window.content_item().add_child(&late.item);
        assert!(late.covering.get());
        assert_eq!(f.player_count("DP-4"), 1);
        drop(late);
        assert_eq!(f.player_count("DP-4"), 0, "a view's players go with it");
    }

    #[test]
    fn status_of_the_wallpaper() {
        let f = fixture();
        let video = video_file("status.mkv");
        f.backend.set_probe(
            &video,
            ProbeResult::Playable {
                codec: "hevc".into(),
                hdr: true,
            },
        );
        f.wallpaper.settings.outputs.set(names(&["DP-3"]));
        turn_on(&f, &video);
        f.fullscreen.set(names(&["DP-3"]));
        let status = f.wallpaper.status(&names(&["DP-3", "HDMI-A-1"]));
        assert_eq!(
            status,
            serde_json::json!({
                "enabled": true,
                "notice": null,
                "outputs": ["DP-3"],
                "paused_on": ["DP-3"],
                "shown_on": ["DP-3"],
                "video": video.display().to_string(),
                "video_hdr": true,
            })
        );
    }

    #[test]
    fn a_player_that_cannot_start_leaves_black() {
        let f = fixture();
        *f.backend.player_error.borrow_mut() = Some("no decoder".to_owned());
        turn_on(&f, &video_file("no-start.mp4"));
        let view = f.view("DP-3");
        assert!(view.covering.get());
        assert!(view.current_player().is_none());
        assert!(view.black.visible.get());
        assert_eq!(view.notice.get(), None);
    }
}
