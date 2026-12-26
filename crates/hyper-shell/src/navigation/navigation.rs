// Ported from hyper-shell (Apache-2.0):
//   Modules/Navigation/Navigation.qml
// See LICENSES/Apache-2.0.txt.
//
// The gestures follow Launcher3's quickstep (AbsSwipeUpHandler, MotionPauseDetector) and SystemUI's navigation handle
// (AOSP android17-qpr2-release) as the QML file and hyper-shell-logic's `navigation::gesture` describe them.
//
// Android's gesture navigation from the bottom edge of a touchscreen. The compositor watches fingers that go down near
// the bottom edge and, once one moves up or along the edge, takes it from the window below and reports the swipe as
// the bottomswipe event (HyperDE's Hyprland). Here the swipe is decided (gesture.js) and shown on its screen: a quick
// swipe up shows no overview at all and brings the desktop over the windows once the finger lifts, as Android's home
// gesture does; a swipe up that slows down or pauses makes the desk on the screen follow the finger from then on and
// shrink into its tile in the overview (OverviewGesture.qml, drawn by the overview module), the other desks coming in from the sides once the finger pauses, and lifting the
// finger there keeps the overview open; past the overview's place the whole overview goes on following the finger,
// and lifting it there keeps the overview open only if the finger rests, else everything springs back to the desk
// (a swipe up never opens all apps); along the edge focuses the previous or the next window, a card above the finger
// showing those (NavigationWindow.qml). From an open overview, a swipe up goes back to the desk.
//
// The events, on Hyprland's event socket: bottomswipe>>begin,MONITOR,TIME,X,Y, then move,TIME,DX,DY, then
// end,TIME,DX,DY or cancel; positions in the monitor's logical pixels. With HYPER_SHELL_DEV=1,
// `hyper-shell ipc navigation swipe "<data>"` plays one without a touchscreen. The same pull started on the shell's own
// surfaces at the bottom edge comes as `ShellState::navigation_swipe` (navigation_pull.rs) and is taken the same way.
//
// PORT: `Hyprland.onRawEvent` is `HyprlandState::raw_event`'s `Event::Unknown { name: "bottomswipe", data }` (the
// service reports names it does not know as `Unknown`); the outcomes are the logic's `gesture::Outcome` (the QML's
// strings through `outcome_name`); the `Variants` of a window and a profile per screen is an `Instantiator` over
// `hypertk::per_screen` whose window makes its own profile; `Quickshell.screens.find(...)` is the context's `Screens`.
// The IPC target registers in `new`, after the windows. The second `Connections` (`ShellState.onNavigationSwipe`) is a
// subscription to `ShellState::navigation_swipe`.
//
// Owner: p3-drawer-navigation.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::navigation::gesture::{self, Action, Event as SwipeEvent, Gesture, Outcome};
use hypertk::anim::Easing;
use hypertk::{
    Anim, Animation, Instantiator, IpcHandler, IpcServer, IpcType, IpcValue, Memo, Prop,
    PropertyAnimation, Screen, Subscription, Timer,
};
use hypertk_svc_hyprland::Event;

use crate::context::Shell;
use crate::core::now_ms;
use crate::core::screen_profile::ScreenProfile;
use crate::navigation::navigation_window::NavigationWindow;
use crate::recents::overview_gesture::OverviewGesture;
use crate::shell::Module;

/// The IPC target (`qs ipc call navigation ...`).
pub const IPC_TARGET: &str = "navigation";

/// The dispatch of the "previous" outcome (Hyprland 0.57.2's Lua dispatcher form).
pub const PREVIOUS_DISPATCH: &str = "hl.dsp.focus({ last = true })";

/// The dispatch of the "next" outcome.
pub const NEXT_DISPATCH: &str = "hl.dsp.window.cycle_next({ next = true })";

/// How long a swipe without its end is kept (`staleTimer`), ms.
pub const STALE_MS: u64 = 30_000;

/// How long a window switch waits for an overlay to let go of the keyboard (`dispatchTimer`), ms.
pub const DISPATCH_DELAY_MS: u64 = 260;

/// The card's leaving (`exitAnimation`: 0 to 1, OutCubic), ms.
pub const EXIT_MS: u64 = 220;

/// The replay's timer (`replayer`), ms.
pub const REPLAY_TICK_MS: u64 = 4;

/// The answer of the dev functions without `HYPER_SHELL_DEV=1`.
const NOT_DEV: &str = "HYPER_SHELL_DEV is not set";

/// A screen's window, or none when it could not be made.
#[derive(Clone)]
struct NavigationSlot(Option<Rc<NavigationWindow>>);

impl PartialEq for NavigationSlot {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

impl hypertk::Dispose for NavigationSlot {
    fn dispose(&self) {
        if let Some(window) = &self.0 {
            window.close();
        }
    }
}

/// The replayer's state: `steps`, `next`, `origin`.
#[derive(Default)]
struct Replay {
    steps: Vec<(f64, String)>,
    next: usize,
    origin: f64,
}

/// Gesture navigation (`Navigation.qml`): follows Hyprland's `bottomswipe` raw events (`Event::Unknown { name:
/// "bottomswipe", data }`), decides the swipe with `gesture`, drives the overview through the `OverviewGesture`, shows
/// a `NavigationWindow` on every screen (none headless), and has the IPC target `navigation`.
pub struct Navigation {
    /// `active`: a swipe is under way.
    pub active: Prop<bool>,
    /// `screenName`.
    pub screen_name: Prop<String>,
    /// `originX`, `originY`: where the finger went down, the screen's logical px.
    pub origin_x: Prop<f64>,
    pub origin_y: Prop<f64>,
    /// `dx`, `dy`: how far it has moved, logical px.
    pub dx: Prop<f64>,
    pub dy: Prop<f64>,
    /// `screenHeight`.
    pub screen_height: Prop<f64>,
    /// `pxPerDp`.
    pub px_per_dp: Prop<f64>,
    /// `overviewDistance`: `OverviewGesture.length` while the live tile follows and it is known, else
    /// `fallbackDistance(screenHeight / pxPerDp) * pxPerDp`.
    pub overview_distance: Memo<f64>,
    /// `releaseDistance`: `fallbackDistance(screenHeight / pxPerDp) * pxPerDp`.
    pub release_distance: Memo<f64>,
    /// `target`: what lifting the finger would do now; after the swipe, what it did.
    pub target: Prop<Outcome>,
    /// `exit`: 0 to 1 while the card leaves.
    pub exit: Prop<f64>,
    /// `leaving`: the exit animation runs.
    pub leaving: Memo<bool>,
    /// `overviewOpen`: the overview was open on the swipe's screen when the finger went down.
    pub overview_open: Prop<bool>,
    /// `wantsLiveTile`: the overview may follow this swipe with its running desk (none was open on the screen when it
    /// began), and does so once the swipe is no quick one (`gesture::shows_overview`).
    pub wants_live_tile: Prop<bool>,
    /// `liveTile`: the overview follows this swipe with its running desk.
    pub live_tile: Prop<bool>,
    /// `overviewHeldBack`: a swipe up whose overview is held back (it may still be a quick one that goes home): no card
    /// above the finger either, so that a quick swipe shows nothing but the desktop coming in.
    pub overview_held_back: Prop<bool>,
    /// `tileShown`: the desk follows the finger now, or followed it when it lifted.
    pub tile_shown: Prop<bool>,
    /// `pendingDispatch`: a window to focus once an overlay has let go of the keyboard.
    pub pending_dispatch: Prop<String>,
    /// `dev`: `HYPER_SHELL_DEV=1`.
    pub dev: bool,
    /// The overview's side of the swipe (the context's `OverviewGesture`).
    pub overview: Rc<OverviewGesture>,
    /// `gesture`: the swipe under way, `None` between swipes.
    gesture: RefCell<Option<Gesture>>,
    shell: Shell,
    windows: RefCell<Option<Instantiator<NavigationSlot, Screen>>>,
    stall_timer: RefCell<Option<Timer>>,
    stale_timer: RefCell<Option<Timer>>,
    dispatch_timer: RefCell<Option<Timer>>,
    replayer: RefCell<Option<Timer>>,
    events: RefCell<Option<Subscription>>,
    /// The second `Connections`: `ShellState::navigation_swipe`.
    pulls: RefCell<Option<Subscription>>,
    ipc: RefCell<Option<IpcHandler>>,
    /// `exitAnimation`.
    exit_animation: PropertyAnimation<f64>,
    /// The replayer's steps.
    replay: RefCell<Replay>,
    /// The timers' handlers.
    subscriptions: RefCell<Vec<Subscription>>,
    /// Profiles given without a window (the tests' screens).
    extra_profiles: RefCell<Vec<Rc<ScreenProfile>>>,
    /// `Date.now()` (tests set their own clock).
    now: RefCell<Rc<dyn Fn() -> f64>>,
    /// A swipe event is being handled (the replayer's re-entrancy guard).
    handling: Cell<bool>,
}

impl Navigation {
    /// The module (the shell's module list calls it for "Navigation" with the context's `OverviewGesture`).
    pub fn new(
        shell: &Shell,
        overview: &Rc<OverviewGesture>,
    ) -> Result<Rc<Navigation>, hypertk::Error> {
        let active = Prop::new(false);
        let screen_height = Prop::new(0.0);
        let px_per_dp = Prop::new(1.0);
        let live_tile = Prop::new(false);
        let release_distance = {
            let (screen_height, px_per_dp) = (screen_height.clone(), px_per_dp.clone());
            Memo::new(move || {
                let px = px_per_dp.get();
                gesture::fallback_distance(screen_height.get() / px) * px
            })
        };
        let overview_distance = {
            let (live_tile, length, release) = (
                live_tile.clone(),
                overview.length.clone(),
                release_distance.clone(),
            );
            Memo::new(move || {
                let length = length.get();
                if live_tile.get() && length > 0.0 {
                    length
                } else {
                    release.get()
                }
            })
        };
        let exit = Prop::new(0.0);
        let exit_animation =
            PropertyAnimation::new(&exit, Anim::duration_ms(EXIT_MS).easing(Easing::OutCubic));
        exit_animation.set_from(Some(0.0));
        exit_animation.set_to(1.0);
        let leaving = exit_animation.running();
        let navigation = Rc::new(Navigation {
            active,
            screen_name: Prop::new(String::new()),
            origin_x: Prop::new(0.0),
            origin_y: Prop::new(0.0),
            dx: Prop::new(0.0),
            dy: Prop::new(0.0),
            screen_height,
            px_per_dp,
            overview_distance,
            release_distance,
            target: Prop::new(Outcome::None),
            exit,
            leaving,
            overview_open: Prop::new(false),
            wants_live_tile: Prop::new(false),
            live_tile,
            overview_held_back: Prop::new(false),
            tile_shown: Prop::new(false),
            pending_dispatch: Prop::new(String::new()),
            dev: shell.hooks.dev,
            overview: overview.clone(),
            gesture: RefCell::new(None),
            shell: shell.clone(),
            windows: RefCell::new(None),
            stall_timer: RefCell::new(None),
            stale_timer: RefCell::new(None),
            dispatch_timer: RefCell::new(None),
            replayer: RefCell::new(None),
            events: RefCell::new(None),
            pulls: RefCell::new(None),
            ipc: RefCell::new(None),
            exit_animation,
            replay: RefCell::new(Replay::default()),
            subscriptions: RefCell::new(Vec::new()),
            extra_profiles: RefCell::new(Vec::new()),
            now: RefCell::new(Rc::new(now_ms)),
            handling: Cell::new(false),
        });
        navigation.connect();
        if let Some(app) = &shell.app {
            let (creator, weak) = (shell.clone(), Rc::downgrade(&navigation));
            let windows = hypertk::per_screen(app, move |screen| {
                let Some(navigation) = weak.upgrade() else {
                    return NavigationSlot(None);
                };
                match NavigationWindow::new(&creator, &navigation, screen) {
                    Ok(window) => NavigationSlot(Some(window)),
                    Err(error) => {
                        log::warn!("{}: {error}", screen.name());
                        NavigationSlot(None)
                    }
                }
            });
            *navigation.windows.borrow_mut() = Some(windows);
        }
        if let Some(server) = &shell.ipc {
            let handler = navigation.register_ipc(server);
            *navigation.ipc.borrow_mut() = Some(handler);
        }
        Ok(navigation)
    }

    /// The timers, the raw events.
    fn connect(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let mut subscriptions = Vec::new();
        let timer = |interval: u64,
                     repeat: bool,
                     weak: &Weak<Navigation>,
                     subscriptions: &mut Vec<Subscription>,
                     f: fn(&Navigation)| {
            let timer = Timer::with_interval(Duration::from_millis(interval));
            timer.repeat.set(repeat);
            let weak = weak.clone();
            subscriptions.push(timer.triggered.connect(move |()| {
                if let Some(navigation) = weak.upgrade() {
                    f(&navigation);
                }
            }));
            timer
        };
        // A finger that stops sending motion has paused (MotionPauseDetector's FORCE_PAUSE_TIMEOUT).
        let stall = timer(
            gesture::PAUSE_TIMEOUT as u64,
            false,
            &weak,
            &mut subscriptions,
            |navigation| {
                let stalled = {
                    let mut current = navigation.gesture.borrow_mut();
                    match current.as_mut() {
                        Some(swipe) => {
                            gesture::stalled(swipe);
                            true
                        }
                        None => false,
                    }
                };
                if stalled {
                    navigation.follow();
                }
            },
        );
        // A swipe whose end never comes (the touchscreen went away mid-swipe) does nothing. A resting finger sends no
        // motion, so this waits far longer than anyone holds a swipe.
        let stale = timer(STALE_MS, false, &weak, &mut subscriptions, |navigation| {
            if navigation.gesture.borrow().is_some() {
                navigation.finish(Outcome::None, 0.0);
            }
        });
        let dispatch = timer(
            DISPATCH_DELAY_MS,
            false,
            &weak,
            &mut subscriptions,
            Navigation::run_dispatch,
        );
        let replayer = timer(
            REPLAY_TICK_MS,
            true,
            &weak,
            &mut subscriptions,
            Navigation::replay_tick,
        );
        *self.stall_timer.borrow_mut() = Some(stall);
        *self.stale_timer.borrow_mut() = Some(stale);
        *self.dispatch_timer.borrow_mut() = Some(dispatch);
        *self.replayer.borrow_mut() = Some(replayer);
        *self.subscriptions.borrow_mut() = subscriptions;

        // Connections { target: Hyprland; onRawEvent }
        let weak = Rc::downgrade(self);
        let events = self
            .shell
            .services
            .hyprland
            .raw_event
            .connect(move |event| {
                if let Event::Unknown { name, data } = event
                    && name == "bottomswipe"
                    && let Some(navigation) = weak.upgrade()
                {
                    navigation.handle(data);
                }
            });
        *self.events.borrow_mut() = Some(events);

        // The same pull started on the shell's own surfaces at the bottom edge (NavigationPull): a drag of the handle
        // does what a swipe from the edge does.
        let weak = Rc::downgrade(self);
        let pulls = self
            .shell
            .shell_state
            .navigation_swipe
            .connect(move |data| {
                if let Some(navigation) = weak.upgrade() {
                    navigation.handle(data);
                }
            });
        *self.pulls.borrow_mut() = Some(pulls);
    }

    /// `Date.now()`.
    fn now(&self) -> f64 {
        let now = self.now.borrow().clone();
        now()
    }

    fn with_timer(timer: &RefCell<Option<Timer>>, f: impl FnOnce(&Timer)) {
        if let Some(timer) = timer.borrow().as_ref() {
            f(timer);
        }
    }

    /// The windows, in the screens' order.
    pub fn windows(&self) -> Vec<Rc<NavigationWindow>> {
        self.windows
            .borrow()
            .as_ref()
            .map_or_else(Vec::new, |windows| {
                windows
                    .objects()
                    .into_iter()
                    .filter_map(|slot| slot.0)
                    .collect()
            })
    }

    /// `profileFor(name)`: the screen's profile (its window's), `None` for a screen without one.
    pub fn profile_for(&self, name: &str) -> Option<Rc<ScreenProfile>> {
        self.windows()
            .into_iter()
            .map(|window| window.profile.clone())
            .chain(self.extra_profiles.borrow().iter().cloned())
            .find(|profile| profile.screen.name == name)
    }

    /// `overlayOpenOn(name)`: recents, all apps, the shade or the power menu is open there.
    pub fn overlay_open_on(&self, name: &str) -> bool {
        let state = &self.shell.shell_state;
        state.recents_screen.get_untracked() == name
            || state.app_drawer_screen.get_untracked() == name
            || state.shade_screen.get_untracked() == name
            || state.power_menu_screen.get_untracked() == name
    }

    /// `handle(data)`: one `bottomswipe` event's data (nothing while locked or for data that does not parse).
    pub fn handle(&self, data: &str) {
        let event = gesture::parse(data);
        // Locked, the lock screen has the screen: no gestures behind it.
        let Some(event) = event else {
            return;
        };
        if self.shell.shell_state.locked.get_untracked() {
            return;
        }
        Self::with_timer(&self.stale_timer, Timer::restart);
        match event {
            SwipeEvent::Begin { monitor, x, y, .. } => {
                self.exit_animation.stop();
                self.exit.set(0.0);
                *self.gesture.borrow_mut() = Some(gesture::create());
                self.screen_name.set(monitor.clone());
                self.origin_x.set(x);
                self.origin_y.set(y);
                self.dx.set(0.0);
                self.dy.set(0.0);
                let profile = self.profile_for(&monitor);
                // `profile?.pxPerDp || 1`.
                let px_per_dp = profile
                    .as_ref()
                    .map(|profile| profile.px_per_dp.get_untracked())
                    .filter(|px| *px != 0.0 && !px.is_nan())
                    .unwrap_or(1.0);
                self.px_per_dp.set(px_per_dp);
                let height = match &profile {
                    Some(profile) => profile.screen.height.get_untracked(),
                    None => self
                        .shell
                        .screens
                        .as_ref()
                        .and_then(|screens| {
                            screens
                                .list()
                                .into_iter()
                                .find(|screen| screen.name() == monitor)
                        })
                        .map_or(0.0, |screen| f64::from(screen.height())),
                };
                self.screen_height.set(height);
                self.target.set(Outcome::None);
                self.overview_open
                    .set(self.shell.shell_state.recents_screen.get_untracked() == monitor);
                // Over another overlay the swipe only decides; the overview, if it comes, opens by itself.
                self.wants_live_tile.set(!self.overlay_open_on(&monitor));
                self.live_tile.set(false);
                self.overview_held_back.set(false);
                self.tile_shown.set(false);
                self.active.set(true);
            }
            SwipeEvent::Move { time, dx, dy } => {
                let px = self.px_per_dp.get_untracked();
                {
                    let mut current = self.gesture.borrow_mut();
                    let Some(swipe) = current.as_mut() else {
                        return;
                    };
                    gesture::move_to(swipe, time, dx / px, dy / px);
                }
                self.dx.set(dx);
                self.dy.set(dy);
                Self::with_timer(&self.stall_timer, Timer::restart);
                self.follow();
            }
            SwipeEvent::End { time, dx, dy } => {
                if self.gesture.borrow().is_none() {
                    return;
                }
                Self::with_timer(&self.stall_timer, Timer::stop);
                self.dx.set(dx);
                self.dy.set(dy);
                let px = self.px_per_dp.get_untracked();
                let height = self.height_above_edge(dy);
                let release = self.release_distance.get_untracked() / px;
                let overview_open = self.overview_open.get_untracked();
                let screen_height = self.screen_height.get_untracked() / px;
                let (outcome, velocity) = {
                    let mut current = self.gesture.borrow_mut();
                    let Some(swipe) = current.as_mut() else {
                        return;
                    };
                    let outcome = gesture::release(
                        swipe,
                        time,
                        dx / px,
                        dy / px,
                        height,
                        release,
                        overview_open,
                        Some(screen_height),
                    );
                    (outcome, -gesture::velocity(swipe).y * px)
                };
                self.finish(outcome, velocity);
            }
            SwipeEvent::Cancel => {
                Self::with_timer(&self.stall_timer, Timer::stop);
                self.finish(Outcome::None, 0.0);
            }
        }
    }

    /// `heightAboveEdge(dy)`: how far above the bottom edge the finger is, dp.
    pub fn height_above_edge(&self, dy: f64) -> f64 {
        (self.screen_height.get_untracked() - (self.origin_y.get_untracked() + dy))
            / self.px_per_dp.get_untracked()
    }

    /// `follow()`.
    pub fn follow(&self) {
        let Some(swipe) = self.gesture.borrow().clone() else {
            return;
        };
        let follows = gesture::follows_overview(&swipe);
        let wants = self.wants_live_tile.get_untracked();
        // The overview comes in once the swipe is no quick one, and then stays.
        if wants && !self.live_tile.get_untracked() && gesture::shows_overview(&swipe) {
            self.live_tile.set(true);
            self.overview.begin(&self.screen_name.get_untracked());
        }
        let live = self.live_tile.get_untracked();
        self.overview_held_back.set(wants && !live && follows);
        // The overview first: it tells where its place is (overviewDistance, where the card stops) before the swipe is
        // judged. The other desks come in once the finger has paused, and stay (mHasMotionEverBeenPaused).
        if live {
            self.overview.update(
                self.dx.get_untracked(),
                0.0_f64.max(-self.dy.get_untracked()),
                swipe.ever_paused,
                follows,
            );
        }
        let px = self.px_per_dp.get_untracked();
        self.target.set(gesture::predicted(
            &swipe,
            self.height_above_edge(self.dy.get_untracked()),
            self.release_distance.get_untracked() / px,
            self.overview_open.get_untracked(),
            Some(self.screen_height.get_untracked() / px),
        ));
        self.tile_shown.set(live && follows);
    }

    /// `finish(outcome, velocity)`: the finger lifted (velocity: logical px per ms upwards).
    pub fn finish(&self, outcome: Outcome, velocity: f64) {
        Self::with_timer(&self.stale_timer, Timer::stop);
        let live = self.live_tile.get_untracked();
        let following = live
            && self
                .gesture
                .borrow()
                .as_ref()
                .is_some_and(gesture::follows_overview);
        *self.gesture.borrow_mut() = None;
        self.target.set(outcome);
        self.active.set(false);
        self.tile_shown
            .set(following && matches!(outcome, Outcome::Recents | Outcome::None | Outcome::Home));
        self.exit_animation.start();
        // The overview settles first, so that it goes on from where the finger left the desk.
        if self.live_tile.get_untracked() {
            self.overview.release(outcome, velocity);
        }
        let state = &self.shell.shell_state;
        let screen = self.screen_name.get_untracked();
        let overlay_open = !state.recents_screen.get_untracked().is_empty()
            || !state.app_drawer_screen.get_untracked().is_empty()
            || !state.shade_screen.get_untracked().is_empty()
            || !state.power_menu_screen.get_untracked().is_empty();
        match gesture::overview_action(outcome, self.overview_open.get_untracked()) {
            Action::OpenOverview => {
                if state.recents_screen.get_untracked() != screen {
                    state.toggle_recents(&screen);
                }
            }
            Action::CloseOverview => {
                if state.recents_screen.get_untracked() == screen {
                    state.close_all();
                }
            }
            Action::Home => {
                // The overview's running desk fades into the desktop (RecentsWindow), which brings it; without the
                // live tile the desktop comes at once, or, already over the windows, goes back and the windows are
                // there again. All apps or the shade open over the desktop are what the swipe closes: the desktop
                // stays (Android's home gesture closes all apps on the home screen).
                if overlay_open && hypertk::untracked(|| state.is_home(&screen)) {
                    state.close_all();
                } else if !live {
                    state.toggle_home(&screen);
                }
            }
            Action::Switch => {
                // An overlay holding the keyboard keeps Hyprland from focusing a window: leave it first.
                self.pending_dispatch.set(
                    if outcome == Outcome::Previous {
                        PREVIOUS_DISPATCH
                    } else {
                        NEXT_DISPATCH
                    }
                    .to_owned(),
                );
                if overlay_open {
                    state.close_all();
                    Self::with_timer(&self.dispatch_timer, Timer::restart);
                } else {
                    self.run_dispatch();
                }
            }
            Action::None => {}
        }
        self.live_tile.set(false);
        self.wants_live_tile.set(false);
        // A quick swipe that went home leaves without a card, as it came; any other shows where it went.
        if outcome != Outcome::Home {
            self.overview_held_back.set(false);
        }
        // A swipe that does something is Android's back for the on-screen keyboard on its screen (the input method
        // hides with the gesture, InsetsController's IME animation): only a swipe that springs back leaves it.
        let keyboard = &self.shell.keyboard_state;
        if outcome != Outcome::None && keyboard.screen.get_untracked() == screen {
            keyboard.request_hide("back");
        }
    }

    /// `runDispatch()`.
    pub fn run_dispatch(&self) {
        let pending = self.pending_dispatch.get_untracked();
        if !pending.is_empty() {
            self.shell.services.hyprland.dispatch(&pending);
        }
        self.pending_dispatch.set(String::new());
    }

    /// Registers the target `navigation` (`swipe`, `replay`).
    pub fn register_ipc(self: &Rc<Self>, server: &IpcServer) -> IpcHandler {
        let handler = IpcHandler::new(server, IPC_TARGET);
        let string = |args: &[IpcValue], index: usize| match args.get(index) {
            Some(IpcValue::String(text)) => text.clone(),
            _ => String::new(),
        };
        let weak = Rc::downgrade(self);
        handler.function(
            "swipe",
            &[("data", IpcType::String)],
            IpcType::String,
            move |args| {
                IpcValue::String(
                    weak.upgrade()
                        .map(|navigation| navigation.swipe(&string(args, 0)))
                        .unwrap_or_default(),
                )
            },
        );
        let weak = Rc::downgrade(self);
        handler.function(
            "replay",
            &[("screen", IpcType::String), ("recording", IpcType::String)],
            IpcType::String,
            move |args| {
                IpcValue::String(
                    weak.upgrade()
                        .map(|navigation| navigation.replay(&string(args, 0), &string(args, 1)))
                        .unwrap_or_default(),
                )
            },
        );
        handler
    }

    /// `swipe(data)` (dev): plays one event and answers `target` (`outcome_name`).
    pub fn swipe(&self, data: &str) -> String {
        if !self.dev {
            return NOT_DEV.to_owned();
        }
        self.handle(data);
        outcome_name(self.target.get_untracked()).to_owned()
    }

    /// `replay(screen, recording)` (dev): plays a recording at its own pace; answers `N events over M ms` or the
    /// QML's refusals.
    pub fn replay(&self, screen: &str, recording: &str) -> String {
        if !self.dev {
            return NOT_DEV.to_owned();
        }
        let steps = replay_steps(screen, recording);
        let (Some(first), Some(last)) = (steps.first(), steps.last()) else {
            return "no bottomswipe lines".to_owned();
        };
        let answer = format!(
            "{} events over {} ms",
            steps.len(),
            hyper_shell_logic::js::number_to_string(hyper_shell_logic::js::round(last.0 - first.0))
        );
        let origin = self.now() - first.0;
        *self.replay.borrow_mut() = Replay {
            steps,
            next: 0,
            origin,
        };
        Self::with_timer(&self.replayer, Timer::restart);
        answer
    }

    /// `replayer.onTriggered`: plays every step that is due.
    fn replay_tick(&self) {
        if self.handling.replace(true) {
            return;
        }
        let now = self.now() - self.replay.borrow().origin;
        loop {
            let step = {
                let mut replay = self.replay.borrow_mut();
                match replay.steps.get(replay.next) {
                    Some((at, data)) if *at <= now => {
                        let data = data.clone();
                        replay.next += 1;
                        Some(data)
                    }
                    _ => None,
                }
            };
            let Some(data) = step else {
                break;
            };
            self.handle(&data);
        }
        let done = {
            let replay = self.replay.borrow();
            replay.next >= replay.steps.len()
        };
        if done {
            Self::with_timer(&self.replayer, Timer::stop);
        }
        self.handling.set(false);
    }

    /// A profile for a screen without a window (the tests' screens).
    #[cfg(test)]
    pub(crate) fn add_profile(&self, profile: Rc<ScreenProfile>) {
        self.extra_profiles.borrow_mut().push(profile);
    }

    /// Replaces `Date.now()` (tests).
    #[cfg(test)]
    fn set_clock(&self, now: impl Fn() -> f64 + 'static) {
        *self.now.borrow_mut() = Rc::new(now);
    }
}

impl Module for Navigation {
    fn close(&self) {
        let windows = self.windows.borrow_mut().take();
        drop(windows);
        self.events.borrow_mut().take();
        self.pulls.borrow_mut().take();
        self.ipc.borrow_mut().take();
    }
}

/// An outcome as the QML names it (`target`, the answer of `navigation swipe`): "previous", "next", "home",
/// "recents" or "none".
pub fn outcome_name(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Previous => "previous",
        Outcome::Next => "next",
        Outcome::Home => "home",
        Outcome::Recents => "recents",
        Outcome::None => "none",
    }
}

/// `iconFor(outcome)`: `grid_view`, `arrow_back`, `arrow_forward`, else `expand_less`.
pub fn icon_for(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Recents => "grid_view",
        Outcome::Previous => "arrow_back",
        Outcome::Next => "arrow_forward",
        _ => "expand_less",
    }
}

/// `labelFor(outcome)`: "Recent apps", "Previous window", "Next window", else "".
pub fn label_for(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Recents => "Recent apps",
        Outcome::Previous => "Previous window",
        Outcome::Next => "Next window",
        _ => "",
    }
}

/// The steps of a recording for `replay`: each line `SECONDS bottomswipe>>DATA` (`/^\s*([0-9.]+)\s+bottomswipe>>(.*)$/`)
/// as (ms, data trimmed), the monitor of a `begin,` replaced by `screen`; other lines skipped.
pub fn replay_steps(screen: &str, recording: &str) -> Vec<(f64, String)> {
    let mut steps = Vec::new();
    for line in recording.split('\n') {
        let Some((seconds, data)) = match_step(line) else {
            continue;
        };
        let mut data = hyper_shell_logic::js::trim(data).to_owned();
        // `data.replace(/^begin,[^,]*,/, `begin,${screen},`)`: only when a second comma follows the monitor.
        if let Some(rest) = data.strip_prefix("begin,")
            && let Some(comma) = rest.find(',')
        {
            data = format!("begin,{screen},{}", &rest[comma + 1..]);
        }
        steps.push((parse_float(seconds) * 1000.0, data));
    }
    steps
}

/// `/^\s*([0-9.]+)\s+bottomswipe>>(.*)$/.exec(line)`: the seconds and the data, `None` for a line that does not match.
/// JS's `\s` is `js::is_space`; `.` matches anything but line terminators, and `$` needs the end of the line (no
/// `m` flag), so a line holding a carriage return or another terminator in its data does not match.
fn match_step(line: &str) -> Option<(&str, &str)> {
    let rest = line.trim_start_matches(hyper_shell_logic::js::is_space);
    let digits = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(rest.len());
    if digits == 0 {
        return None;
    }
    let (seconds, rest) = rest.split_at(digits);
    let after = rest.trim_start_matches(hyper_shell_logic::js::is_space);
    if after.len() == rest.len() {
        return None;
    }
    let data = after.strip_prefix("bottomswipe>>")?;
    if data.contains(['\r', '\u{2028}', '\u{2029}']) {
        return None;
    }
    Some((seconds, data))
}

/// `parseFloat(text)` of a run of digits and dots: the longest prefix that is a decimal number (`NaN` for none).
fn parse_float(text: &str) -> f64 {
    let mut end = 0;
    let mut dot = false;
    for (index, c) in text.char_indices() {
        if c == '.' {
            if dot {
                break;
            }
            dot = true;
        }
        end = index + c.len_utf8();
    }
    let number = &text[..end];
    let trimmed = number.strip_suffix('.').unwrap_or(number);
    if trimmed.is_empty() || trimmed == "." {
        return f64::NAN;
    }
    trimmed.parse().unwrap_or(f64::NAN)
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use hypertk::core::EventLoop;

    use super::*;
    use crate::context::{DevHooks, HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;

    const SCREEN: &str = "HEADLESS-1";
    const TOUCH: &str =
        r#"{"touch": true, "pointer": false, "keyboard": false, "tabletMode": false}"#;

    thread_local! {
        /// The thread's loop, kept for the timers.
        static LOOP: RefCell<Option<EventLoop>> = const { RefCell::new(None) };
    }

    /// The thread's event loop (made and kept first: timers start their countdowns on it).
    fn event_loop() -> EventLoop {
        let event_loop =
            EventLoop::current().unwrap_or_else(|| EventLoop::new().expect("an event loop"));
        LOOP.with(|kept| *kept.borrow_mut() = Some(event_loop.clone()));
        event_loop
    }

    /// Runs the loop for `duration`.
    fn run_for(duration: Duration) {
        let event_loop = event_loop();
        let deadline = Instant::now() + duration;
        while Instant::now() < deadline {
            event_loop
                .dispatch(Some(Duration::from_millis(2)))
                .expect("the loop");
        }
    }

    struct Fixture {
        shell: Shell,
        navigation: Rc<Navigation>,
        profile: Rc<ScreenProfile>,
    }

    /// A 720 × 1280 touch screen (its px/dp the profile's: P0's profile of a phone-like screen).
    fn fixture(dev: bool) -> Fixture {
        let _ = event_loop();
        let shell = ShellContext::headless(HeadlessOptions {
            input: Some(TOUCH.to_owned()),
            hooks: DevHooks {
                dev,
                ..DevHooks::default()
            },
            screen_names: vec![SCREEN.to_owned()],
            ..HeadlessOptions::default()
        });
        let overview = shell.overview_gesture.clone();
        let navigation = Navigation::new(&shell, &overview).expect("the module");
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed(SCREEN, 720.0, 1280.0, 1.0));
        navigation.add_profile(profile.clone());
        Fixture {
            shell,
            navigation,
            profile,
        }
    }

    /// The swipe the logic would decide for the same samples (dp), from `gesture` itself.
    fn expected(
        px: f64,
        height: f64,
        origin_y: f64,
        moves: &[(f64, f64, f64)],
        end: (f64, f64, f64),
        overview_open: bool,
    ) -> Outcome {
        let mut swipe = gesture::create();
        for &(t, dx, dy) in moves {
            gesture::move_to(&mut swipe, t, dx / px, dy / px);
        }
        let release = gesture::fallback_distance(height / px);
        gesture::release(
            &mut swipe,
            end.0,
            end.1 / px,
            end.2 / px,
            (height - (origin_y + end.2)) / px,
            release,
            overview_open,
            Some(height / px),
        )
    }

    #[test]
    fn names_icons_and_labels_are_the_qml_texts() {
        let all = [
            Outcome::Previous,
            Outcome::Next,
            Outcome::Home,
            Outcome::Recents,
            Outcome::None,
        ];
        assert_eq!(
            all.map(outcome_name),
            ["previous", "next", "home", "recents", "none"]
        );
        assert_eq!(
            all.map(icon_for),
            [
                "arrow_back",
                "arrow_forward",
                "expand_less",
                "grid_view",
                "expand_less"
            ]
        );
        assert_eq!(
            all.map(label_for),
            ["Previous window", "Next window", "", "Recent apps", ""]
        );
    }

    #[test]
    fn replay_steps_parse_as_the_qml_regex() {
        let recording = "  0.000 bottomswipe>>begin,eDP-1,0,360,1270\n\
                         0.016\tbottomswipe>>move,16,0,-60 \n\
                         junk line\n\
                         0.2bottomswipe>>move,1,1,1\n\
                         .5 bottomswipe>>end,200,0,-160\n\
                         1.5 other>>x\n\
                         2 bottomswipe>>begin,DP-1\n";
        assert_eq!(
            replay_steps("HEADLESS-1", recording),
            vec![
                (0.0, "begin,HEADLESS-1,0,360,1270".to_owned()),
                (16.0, "move,16,0,-60".to_owned()),
                (500.0, "end,200,0,-160".to_owned()),
                // No comma after the monitor: the QML's replace does not match.
                (2000.0, "begin,DP-1".to_owned()),
            ]
        );
        assert!(replay_steps("X", "nothing here").is_empty());
        // `parseFloat("1.2.3")` is 1.2.
        assert_eq!(replay_steps("X", "1.2.3 bottomswipe>>cancel")[0].0, 1200.0);
    }

    #[test]
    fn a_slow_swipe_up_with_a_rest_opens_the_overview() {
        let f = fixture(true);
        let px = f.profile.px_per_dp.get_untracked();
        let height = 1280.0;
        f.navigation.handle("begin,HEADLESS-1,0,360,1275");
        assert!(f.navigation.active.get());
        assert!(f.navigation.wants_live_tile.get(), "no overlay was open");
        assert!(
            !f.navigation.live_tile.get(),
            "the overview waits for the swipe to be no quick one"
        );
        assert_eq!(f.shell.overview_gesture.screen.get(), "");
        assert_eq!(f.navigation.px_per_dp.get(), px);
        assert_eq!(f.navigation.screen_height.get(), height);
        let moves = [
            (16.0, 0.0, -40.0 * px),
            (32.0, 0.0, -80.0 * px),
            (48.0, 0.0, -120.0 * px),
            (300.0, 0.0, -121.0 * px),
            (600.0, 0.0, -121.0 * px),
        ];
        for (index, &(t, dx, dy)) in moves.iter().enumerate() {
            f.navigation.handle(&format!("move,{t},{dx},{dy}"));
            if index == 2 {
                // 2.5 dp per ms: held back, no card either.
                assert!(!f.navigation.live_tile.get());
                assert!(f.navigation.overview_held_back.get());
                assert_eq!(f.shell.overview_gesture.screen.get(), "");
            }
            if index == 3 {
                // Slowed down past the pause slop: the overview comes in and stays.
                assert!(f.navigation.live_tile.get());
                assert!(!f.navigation.overview_held_back.get());
                assert_eq!(f.shell.overview_gesture.screen.get(), SCREEN);
            }
        }
        let end = (700.0, 0.0, -121.0 * px);
        let outcome = expected(px, height, 1275.0, &moves, end, false);
        assert_eq!(outcome, Outcome::Recents);
        f.navigation
            .handle(&format!("end,{},{},{}", end.0, end.1, end.2));
        assert_eq!(f.navigation.target.get(), Outcome::Recents);
        assert!(!f.navigation.active.get());
        assert_eq!(f.shell.shell_state.recents_screen.get(), SCREEN);
        assert_eq!(f.shell.overview_gesture.screen.get(), "", "released");
        assert!(!f.navigation.live_tile.get());
        assert!(
            f.navigation.tile_shown.get(),
            "the desk followed the finger"
        );
        assert!(f.navigation.leaving.get(), "the card leaves");
    }

    #[test]
    fn a_fast_swipe_up_goes_home_and_without_the_live_tile_brings_the_desktop() {
        let f = fixture(true);
        let px = f.profile.px_per_dp.get_untracked();
        // The shade open on the screen: no live tile, the swipe only decides.
        f.shell.shell_state.shade_screen.set(SCREEN.to_owned());
        f.navigation.handle("begin,HEADLESS-1,0,360,1275");
        assert!(!f.navigation.live_tile.get());
        let moves = [(16.0, 0.0, -30.0 * px), (32.0, 0.0, -90.0 * px)];
        for &(t, dx, dy) in &moves {
            f.navigation.handle(&format!("move,{t},{dx},{dy}"));
        }
        let end = (48.0, 0.0, -160.0 * px);
        assert_eq!(
            expected(px, 1280.0, 1275.0, &moves, end, false),
            Outcome::Home
        );
        f.navigation
            .handle(&format!("end,{},{},{}", end.0, end.1, end.2));
        assert_eq!(f.navigation.target.get(), Outcome::Home);
        assert!(
            f.shell.shell_state.is_home(SCREEN),
            "the desktop comes at once (toggle_home)"
        );
        assert_eq!(f.shell.shell_state.shade_screen.get(), "");

        // A second quick swipe, with nothing open: the overview never shows, and the windows come back.
        f.navigation.handle("begin,HEADLESS-1,0,360,1275");
        assert!(f.navigation.wants_live_tile.get());
        for &(t, dx, dy) in &moves {
            f.navigation.handle(&format!("move,{t},{dx},{dy}"));
            assert!(!f.navigation.live_tile.get());
            assert!(f.navigation.overview_held_back.get(), "no card");
        }
        f.navigation
            .handle(&format!("end,{},{},{}", end.0, end.1, end.2));
        assert_eq!(f.navigation.target.get(), Outcome::Home);
        assert_eq!(
            f.shell.overview_gesture.screen.get(),
            "",
            "the overview never began"
        );
        assert!(
            !f.shell.shell_state.is_home(SCREEN),
            "on the desktop the quick swipe brings the windows back"
        );
        assert!(
            f.navigation.overview_held_back.get(),
            "a quick swipe that went home leaves without a card"
        );
        assert!(!f.navigation.wants_live_tile.get());
    }

    #[test]
    fn the_overview_starts_only_past_the_slop_at_an_ordinary_pace() {
        let f = fixture(true);
        let px = f.profile.px_per_dp.get_untracked();
        f.navigation.handle("begin,HEADLESS-1,0,360,1275");
        // 0.5 dp per ms, still short of the pause slop (36 dp): held back.
        for i in 1..=4 {
            let i = f64::from(i);
            f.navigation
                .handle(&format!("move,{},0,{}", i * 16.0, -8.0 * i * px));
            assert!(!f.navigation.live_tile.get(), "{i}");
            assert!(f.navigation.overview_held_back.get());
            assert_eq!(
                f.navigation.target.get(),
                Outcome::None,
                "shorter than the pause slop"
            );
        }
        assert_eq!(f.shell.overview_gesture.screen.get(), "");
        // Past it at the same pace: the overview comes in and follows.
        for i in 5..=10 {
            let i = f64::from(i);
            f.navigation
                .handle(&format!("move,{},0,{}", i * 16.0, -8.0 * i * px));
        }
        assert!(f.navigation.live_tile.get());
        assert!(!f.navigation.overview_held_back.get());
        assert!(f.navigation.tile_shown.get());
        assert_eq!(f.shell.overview_gesture.screen.get(), SCREEN);
        assert_eq!(f.navigation.target.get(), Outcome::Recents);
        f.navigation.handle("cancel");
        assert!(!f.navigation.overview_held_back.get());
    }

    #[test]
    fn a_quick_swipe_with_all_apps_open_at_home_closes_it_and_stays_home() {
        let f = fixture(true);
        let px = f.profile.px_per_dp.get_untracked();
        let state = &f.shell.shell_state;
        state.go_home(SCREEN);
        state.open_app_drawer(SCREEN);
        assert!(state.is_home(SCREEN));
        assert_eq!(state.app_drawer_screen.get(), SCREEN);
        f.navigation.handle("begin,HEADLESS-1,0,360,1275");
        assert!(!f.navigation.wants_live_tile.get(), "all apps is open");
        f.navigation.handle(&format!("move,16,0,{}", -30.0 * px));
        f.navigation.handle(&format!("move,32,0,{}", -90.0 * px));
        f.navigation.handle(&format!("end,48,0,{}", -160.0 * px));
        assert_eq!(f.navigation.target.get(), Outcome::Home);
        assert_eq!(state.app_drawer_screen.get(), "", "all apps closed");
        assert!(state.is_home(SCREEN), "the desktop stays");
    }

    #[test]
    fn navigation_swipe_events_are_handled_as_the_compositors() {
        let f = fixture(true);
        let px = f.profile.px_per_dp.get_untracked();
        let swipe = &f.shell.shell_state.navigation_swipe;
        swipe.emit("begin,HEADLESS-1,0,360,1275".to_owned());
        assert!(f.navigation.active.get());
        assert_eq!(f.navigation.screen_name.get(), SCREEN);
        swipe.emit(format!("move,16,{},{}", -60.0 * px, 0.0));
        assert_eq!(f.navigation.dx.get(), -60.0 * px);
        swipe.emit(format!("end,300,{},{}", -60.0 * px, 0.0));
        assert!(!f.navigation.active.get());
        assert_eq!(f.navigation.target.get(), Outcome::Next);
        assert_eq!(f.shell.services.hyprland.dispatched(), [NEXT_DISPATCH]);
        swipe.emit("begin,HEADLESS-1,0,360,1275".to_owned());
        swipe.emit("cancel".to_owned());
        assert!(!f.navigation.active.get());
        assert_eq!(f.navigation.target.get(), Outcome::None);
        // Closed: no longer followed.
        f.navigation.close();
        swipe.emit("begin,HEADLESS-1,0,360,1275".to_owned());
        assert!(!f.navigation.active.get());
    }

    #[test]
    fn along_the_edge_switches_windows_through_the_lua_dispatch() {
        let f = fixture(true);
        let px = f.profile.px_per_dp.get_untracked();
        f.navigation.handle("begin,HEADLESS-1,0,360,1275");
        f.navigation
            .handle(&format!("move,16,{},{}", 30.0 * px, -px));
        f.navigation
            .handle(&format!("move,200,{},{}", 60.0 * px, -2.0 * px));
        assert_eq!(f.navigation.target.get(), Outcome::Previous);
        f.navigation
            .handle(&format!("end,400,{},{}", 60.0 * px, -2.0 * px));
        assert_eq!(f.shell.services.hyprland.dispatched(), [PREVIOUS_DISPATCH]);
        assert_eq!(f.navigation.pending_dispatch.get(), "");
        // Leftwards: the next window.
        f.navigation.handle("begin,HEADLESS-1,0,360,1275");
        f.navigation
            .handle(&format!("move,16,{},{}", -60.0 * px, 0.0));
        f.navigation
            .handle(&format!("end,300,{},{}", -60.0 * px, 0.0));
        assert_eq!(f.navigation.target.get(), Outcome::Next);
        assert_eq!(
            f.shell.services.hyprland.dispatched(),
            [PREVIOUS_DISPATCH, NEXT_DISPATCH]
        );
    }

    #[test]
    fn a_switch_with_an_overlay_open_closes_it_and_dispatches_after_260_ms() {
        let f = fixture(true);
        let px = f.profile.px_per_dp.get_untracked();
        f.shell
            .shell_state
            .power_menu_screen
            .set("OTHER".to_owned());
        f.navigation.handle("begin,HEADLESS-1,0,360,1275");
        f.navigation
            .handle(&format!("move,16,{},{}", -60.0 * px, 0.0));
        f.navigation
            .handle(&format!("end,300,{},{}", -60.0 * px, 0.0));
        assert_eq!(f.shell.shell_state.power_menu_screen.get(), "", "closed");
        assert!(f.shell.services.hyprland.dispatched().is_empty());
        assert_eq!(f.navigation.pending_dispatch.get(), NEXT_DISPATCH);
        run_for(Duration::from_millis(150));
        assert!(f.shell.services.hyprland.dispatched().is_empty(), "not yet");
        run_for(Duration::from_millis(250));
        assert_eq!(f.shell.services.hyprland.dispatched(), [NEXT_DISPATCH]);
    }

    #[test]
    fn the_stall_timer_pauses_a_resting_finger_after_300_ms() {
        let f = fixture(true);
        let px = f.profile.px_per_dp.get_untracked();
        f.navigation.handle("begin,HEADLESS-1,0,360,1275");
        // Far above the release distance without a pause: springs back.
        let up = -(gesture::fallback_distance(1280.0 / px) + 40.0) * px;
        f.navigation.handle(&format!("move,16,0,{}", up / 2.0));
        f.navigation.handle(&format!("move,32,0,{up}"));
        assert_eq!(f.navigation.target.get(), Outcome::None);
        assert!(!f.shell.overview_gesture.attached.get());
        run_for(Duration::from_millis(200));
        assert_eq!(f.navigation.target.get(), Outcome::None, "not paused yet");
        run_for(Duration::from_millis(200));
        // gesture::stalled: paused, ever paused; the target is recents and the other desks come in.
        assert_eq!(f.navigation.target.get(), Outcome::Recents);
        assert!(f.shell.overview_gesture.attached.get());
        f.navigation.handle("cancel");
        assert_eq!(f.navigation.target.get(), Outcome::None);
    }

    #[test]
    fn a_swipe_that_does_something_hides_the_keyboard_on_its_screen() {
        let f = fixture(true);
        let px = f.profile.px_per_dp.get_untracked();
        let hides: Rc<RefCell<Vec<String>>> = Rc::default();
        let _hides = {
            let hides = hides.clone();
            f.shell
                .keyboard_state
                .hide_requested
                .connect(move |reason| hides.borrow_mut().push(reason.clone()))
        };
        f.shell.keyboard_state.screen.set(SCREEN.to_owned());
        // A swipe that springs back leaves it.
        f.navigation.handle("begin,HEADLESS-1,0,360,1275");
        f.navigation.handle("cancel");
        assert!(hides.borrow().is_empty());
        f.navigation.handle("begin,HEADLESS-1,0,360,1275");
        f.navigation
            .handle(&format!("move,16,{},{}", -60.0 * px, 0.0));
        f.navigation
            .handle(&format!("end,300,{},{}", -60.0 * px, 0.0));
        assert_eq!(*hides.borrow(), ["back"]);
        // On another screen it stays.
        f.shell.keyboard_state.screen.set("OTHER".to_owned());
        f.navigation.handle("begin,HEADLESS-1,0,360,1275");
        f.navigation
            .handle(&format!("move,16,{},{}", -60.0 * px, 0.0));
        f.navigation
            .handle(&format!("end,300,{},{}", -60.0 * px, 0.0));
        assert_eq!(hides.borrow().len(), 1);
    }

    #[test]
    fn locked_ignores_everything_and_garbage_does_not_parse() {
        let f = fixture(true);
        f.shell.shell_state.locked.set(true);
        f.navigation.handle("begin,HEADLESS-1,0,360,1275");
        assert!(!f.navigation.active.get());
        f.shell.shell_state.locked.set(false);
        f.navigation.handle("nonsense,1,2");
        assert!(!f.navigation.active.get());
        // A move without a begin is nothing.
        f.navigation.handle("move,16,0,-60");
        assert_eq!(f.navigation.target.get(), Outcome::None);
    }

    #[test]
    fn from_an_open_overview_a_swipe_up_closes_it() {
        let f = fixture(true);
        let px = f.profile.px_per_dp.get_untracked();
        f.shell.shell_state.toggle_recents(SCREEN);
        assert_eq!(f.shell.shell_state.recents_screen.get(), SCREEN);
        f.navigation.handle("begin,HEADLESS-1,0,360,1275");
        assert!(f.navigation.overview_open.get());
        assert!(!f.navigation.live_tile.get(), "recents is an overlay");
        // Only past OVERVIEW_CLOSE_FRACTION of the screen's height (dp) or on an upward fling.
        let threshold = gesture::OVERVIEW_CLOSE_FRACTION * 1280.0 / px;
        assert!(threshold > gesture::MIN_UP_DISTANCE / 0.8, "{threshold}");
        let short = threshold * 0.8;
        f.navigation.handle(&format!("move,16,0,{}", -short * px));
        assert_eq!(f.navigation.target.get(), Outcome::None, "short of it");
        f.navigation.handle(&format!("end,400,0,{}", -short * px));
        assert_eq!(
            f.shell.shell_state.recents_screen.get(),
            SCREEN,
            "the overview stays open"
        );
        let past = threshold * 1.2;
        f.navigation.handle("begin,HEADLESS-1,0,360,1275");
        f.navigation.handle(&format!("move,16,0,{}", -past * px));
        assert_eq!(f.navigation.target.get(), Outcome::Recents);
        f.navigation.handle(&format!("end,400,0,{}", -past * px));
        assert_eq!(f.shell.shell_state.recents_screen.get(), "");
    }

    #[test]
    fn the_overview_distance_follows_the_overview_while_it_is_live() {
        let f = fixture(true);
        let px = f.profile.px_per_dp.get_untracked();
        let fallback = gesture::fallback_distance(1280.0 / px) * px;
        f.navigation.handle("begin,HEADLESS-1,0,360,1275");
        assert_eq!(f.navigation.release_distance.get(), fallback);
        assert_eq!(f.navigation.overview_distance.get(), fallback, "length 0");
        f.shell.overview_gesture.length.set(300.0);
        assert_eq!(
            f.navigation.overview_distance.get(),
            fallback,
            "the overview is held back"
        );
        // A swipe at an ordinary pace past the pause slop: the live tile follows.
        for i in 1..=10 {
            let i = f64::from(i);
            f.navigation
                .handle(&format!("move,{},0,{}", i * 16.0, -8.0 * i * px));
        }
        assert!(f.navigation.live_tile.get());
        f.shell.overview_gesture.length.set(300.0);
        assert_eq!(f.navigation.overview_distance.get(), 300.0);
        f.navigation.handle("cancel");
        assert_eq!(f.navigation.overview_distance.get(), fallback);
    }

    #[test]
    fn the_dev_functions_answer_the_qml_texts() {
        let f = fixture(false);
        assert_eq!(f.navigation.swipe("begin,HEADLESS-1,0,360,1275"), NOT_DEV);
        assert_eq!(
            f.navigation.replay(SCREEN, "0 bottomswipe>>cancel"),
            NOT_DEV
        );
        let f = fixture(true);
        assert_eq!(f.navigation.swipe("begin,HEADLESS-1,0,360,1275"), "none");
        assert_eq!(
            f.navigation.replay(SCREEN, "nothing"),
            "no bottomswipe lines"
        );
    }

    #[test]
    fn a_replay_plays_its_steps_at_their_own_pace() {
        let f = fixture(true);
        let clock = Rc::new(Cell::new(1_000_000.0));
        {
            let clock = clock.clone();
            f.navigation.set_clock(move || clock.get());
        }
        let recording = "10.000 bottomswipe>>begin,eDP-1,0,360,1275\n\
                         10.016 bottomswipe>>move,16,-30,0\n\
                         10.3004 bottomswipe>>move,300,-60,0\n\
                         10.4 bottomswipe>>end,400,-60,0\n";
        assert_eq!(
            f.navigation.replay(SCREEN, recording),
            "4 events over 400 ms"
        );
        run_for(Duration::from_millis(20));
        assert!(f.navigation.active.get(), "the begin is due at once");
        assert_eq!(f.navigation.screen_name.get(), SCREEN);
        assert_eq!(f.navigation.dx.get(), 0.0);
        clock.set(1_000_016.0);
        run_for(Duration::from_millis(20));
        assert_eq!(f.navigation.dx.get(), -30.0);
        clock.set(1_000_400.0);
        run_for(Duration::from_millis(20));
        assert!(!f.navigation.active.get());
        assert_eq!(f.navigation.target.get(), Outcome::Next);
    }

    #[test]
    fn the_raw_event_bottomswipe_is_followed() {
        let f = fixture(true);
        f.shell.services.hyprland.raw_event.emit(Event::Unknown {
            name: "bottomswipe".to_owned(),
            data: "begin,HEADLESS-1,0,360,1275".to_owned(),
        });
        assert!(f.navigation.active.get());
        f.shell.services.hyprland.raw_event.emit(Event::Unknown {
            name: "other".to_owned(),
            data: "cancel".to_owned(),
        });
        assert!(f.navigation.active.get(), "another event is not a swipe");
        f.navigation.close();
        f.shell.services.hyprland.raw_event.emit(Event::Unknown {
            name: "bottomswipe".to_owned(),
            data: "cancel".to_owned(),
        });
        assert!(f.navigation.active.get(), "closed: no longer followed");
    }

    #[test]
    fn the_stale_timer_is_thirty_seconds() {
        assert_eq!(STALE_MS, 30_000);
        assert_eq!(DISPATCH_DELAY_MS, 260);
        assert_eq!(EXIT_MS, 220);
        assert_eq!(REPLAY_TICK_MS, 4);
    }
}
