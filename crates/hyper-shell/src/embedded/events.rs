//! hyper-shell, no QML counterpart: what the embedded shell does on the compositor's overview, navigation and home
//! events (docs/SHELL-P7.md section 5), and the shell state it reports back (overlays, its own overview requests).
//!
//! | event | the shell does |
//! |---|---|
//! | `Overview { output, Opened }` | closes the drawer, the shade, the power menu and the home overlay's popups on that output; hides the keyboard |
//! | `Overview { output, Closed { launched: true } }` | leaves home on that output (as on a window's activation) |
//! | `Overview { Closed { launched: false } }` | nothing |
//! | `Navigation { output, .. }` | hides the keyboard; closes an open overlay on that output; raises nothing |
//! | `Home { output, Entering }` | the output is home (the desktop takes the keyboard at `Entered`, see below) |
//! | `Home { output, Leaving }` | the output is not home; its desktop lets the keyboard go (see below) |
//! | `Home { Entered / Left }` | the home state the dock and the desktop read (`ShellState::home_entered`, `home_screens`) |
//! | start and restart | the home state is the snapshot's: outputs whose `OutputInfo::home` is set are home as after `Entered`, every other output is not |
//!
//! The desktop takes the keyboard through its layer window, not through a Host call of its own: at `Entered`
//! (`ShellState::home_entered`) the wallpaper's desktop window turns its keyboard interactivity to exclusive, and
//! HyperTK's embedded backend gives the keyboard focus to an exclusive layer window with `Host::set_keyboard_focus`
//! at its next commit (docs/EMBEDDED.md section 5.6). Leaving home the desktop turns its keyboard interactivity off,
//! and the backend lets the keyboard go at that commit if the desktop had it; a desktop still home on another output
//! keeps the focus it has. A focus call from here would name an element the backend does not expose and would bypass
//! the focus it tracks: the backend would go on giving keys to the desktop that the compositor gave back to a window.
//!
//! The other events reach their modules through the services (P7 section 7). The shell side is behind [`Actions`] so
//! that the table is tested on its own; [`ShellActions`] is the shell's.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use hypertk::embedded::contract::home::HomeState;
use hypertk::embedded::contract::overview::OverviewState;
use hypertk::embedded::contract::{Event, OutputId};
use hypertk::embedded::services::{Change, Compositor};

use super::host_calls;
use crate::context::Shell;

/// What the table asks of the shell, per output (named by its connector, the shell's screen name).
pub trait Actions {
    /// Closes the drawer, the shade and the power menu on `screen`.
    fn close_overlays(&self, screen: &str);
    /// Closes the home overlay's popups (the item menu, the folder panel) on `screen`.
    fn close_home_overlay(&self, screen: &str);
    /// Hides the on-screen keyboard (`reason` for its log).
    fn hide_keyboard(&self, reason: &str);
    /// Sets the home state the dock and the desktop read: `home` (the windows go or are gone) and `entered` (they
    /// are gone).
    fn set_home(&self, screen: &str, home: bool, entered: bool);
    /// Takes every screen not in `screens` out of the home state.
    fn retain_home(&self, screens: &BTreeSet<String>);
}

/// Runs the table for one event.
pub fn handle(compositor: &Compositor, actions: &dyn Actions, event: &Event) {
    match event {
        Event::Overview { output, state } => {
            let Some(screen) = host_calls::output_name(compositor, *output) else {
                return;
            };
            match state {
                OverviewState::Opened => {
                    actions.close_overlays(&screen);
                    actions.close_home_overlay(&screen);
                    actions.hide_keyboard("overview");
                }
                OverviewState::Closed { launched: true } => actions.set_home(&screen, false, false),
                _ => {}
            }
        }
        Event::Navigation { output, .. } => {
            actions.hide_keyboard("navigation");
            if let Some(screen) = host_calls::output_name(compositor, *output) {
                actions.close_overlays(&screen);
            }
        }
        Event::Home { output, state } => home(compositor, actions, *output, *state),
        _ => {}
    }
}

/// `Event::Home`.
fn home(compositor: &Compositor, actions: &dyn Actions, output: OutputId, state: HomeState) {
    let Some(screen) = host_calls::output_name(compositor, output) else {
        return;
    };
    match state {
        HomeState::Entering => actions.set_home(&screen, true, false),
        HomeState::Entered => actions.set_home(&screen, true, true),
        HomeState::Leaving => actions.set_home(&screen, false, false),
        HomeState::Left => actions.set_home(&screen, false, false),
        _ => {}
    }
}

/// Start and restart (`Change::Reset`): the home state becomes the snapshot's. Every output the compositor reports
/// home is home as after `Entered`, every other listed output is not, and a screen the compositor no longer lists is
/// taken out (its home may have ended while no event was delivered).
pub fn apply_snapshot(compositor: &Compositor, actions: &dyn Actions) {
    let mut listed = BTreeSet::new();
    for output in compositor.outputs() {
        actions.set_home(&output.name, output.home, output.home);
        listed.insert(output.name);
    }
    actions.retain_home(&listed);
}

/// The table on the shell's own state.
pub struct ShellActions {
    shell: Shell,
}

impl ShellActions {
    pub fn new(shell: &Shell) -> ShellActions {
        ShellActions {
            shell: shell.clone(),
        }
    }
}

impl Actions for ShellActions {
    fn close_overlays(&self, screen: &str) {
        let state = &self.shell.shell_state;
        state.close_app_drawer(screen);
        state.hide_transient_bar(screen);
        if state.shade_screen.get_untracked() == screen {
            state.shade_screen.set(String::new());
        }
        if state.power_menu_screen.get_untracked() == screen {
            state.power_menu_screen.set(String::new());
        }
    }

    fn close_home_overlay(&self, screen: &str) {
        self.shell.home_overlay_close.emit(screen.to_owned());
    }

    fn hide_keyboard(&self, reason: &str) {
        self.shell.keyboard_state.request_hide(reason);
    }

    fn set_home(&self, screen: &str, home: bool, entered: bool) {
        let state = &self.shell.shell_state;
        let update = |set: &hypertk::Prop<BTreeSet<String>>, member: bool| {
            if set.get_untracked().contains(screen) != member {
                set.update(|screens| {
                    if member {
                        screens.insert(screen.to_owned());
                    } else {
                        screens.remove(screen);
                    }
                });
            }
        };
        update(&state.home_screens, home);
        update(&state.home_entered, entered);
    }

    fn retain_home(&self, screens: &BTreeSet<String>) {
        let state = &self.shell.shell_state;
        for set in [&state.home_screens, &state.home_entered] {
            if !set.get_untracked().is_subset(screens) {
                set.update(|home| home.retain(|screen| screens.contains(screen)));
            }
        }
    }
}

/// The shell following the compositor while it runs embedded: the event table, its own overview requests turned
/// into HyperWM's overview, and its overlays reported per output.
pub struct EmbeddedEvents {
    _subscriptions: Vec<hypertk::core::Subscription>,
    _effects: Vec<hypertk::Effect>,
}

impl EmbeddedEvents {
    /// Starts following `compositor` for `shell`: the snapshot's home outputs first, then every event.
    pub fn follow(shell: &Shell, compositor: &Compositor) -> EmbeddedEvents {
        let actions = Rc::new(ShellActions::new(shell));
        apply_snapshot(compositor, &*actions);
        let mut subscriptions = Vec::new();
        {
            let (services, actions) = (compositor.clone(), actions.clone());
            subscriptions.push(compositor.subscribe(move |change| match change {
                Change::Event(event) => handle(&services, &*actions, event),
                Change::Reset => apply_snapshot(&services, &*actions),
                _ => {}
            }));
        }
        let mut effects = Vec::new();
        // The shell's own overview (the dock's button, the IPC's `recents`) is HyperWM's: a request is
        // handed on and the shell's recents stay closed (P7 sections 3 and 5).
        {
            let (state, services) = (shell.shell_state.clone(), compositor.clone());
            effects.push(hypertk::effect(move || {
                // The screen the request chose (`ShellState::toggle_recents`) is where the overview opens.
                let screen = state.recents_screen.get();
                if !screen.is_empty() {
                    hypertk::untracked(|| {
                        state.recents_screen.set(String::new());
                        host_calls::toggle_overview(&services, &screen);
                    });
                }
            }));
        }
        // `set_shell_overlay` per output while a frame element is open there: the drawer, the shade, the power menu, the
        // transient top bar over a fullscreen window, and the on-screen keyboard in the frame (its inset in the bottom
        // band). HyperWM's overview closes, and does not open, while the flag is set.
        {
            let (state, keyboard, services) = (
                shell.shell_state.clone(),
                shell.keyboard_state.clone(),
                compositor.clone(),
            );
            let reported: RefCell<BTreeSet<String>> = RefCell::new(BTreeSet::new());
            effects.push(hypertk::effect(move || {
                let open = overlay_screens(
                    [
                        state.app_drawer_screen.get(),
                        state.shade_screen.get(),
                        state.power_menu_screen.get(),
                    ],
                    state.transient_bars.get(),
                    keyboard.frame_insets.get(),
                );
                hypertk::untracked(|| {
                    let mut reported = reported.borrow_mut();
                    for (screen, now) in overlay_changes(&reported, &open) {
                        host_calls::set_shell_overlay(&services, &screen, now);
                    }
                    *reported = open;
                });
            }));
        }
        EmbeddedEvents {
            _subscriptions: subscriptions,
            _effects: effects,
        }
    }
}

/// The screens with a frame element open: the named screens of the drawer, the shade and the power menu (empty:
/// none), the screens that show the transient top bar, and those where the on-screen keyboard takes room in the
/// frame (`frame_insets` holds only screens with a positive inset).
pub fn overlay_screens(
    named: [String; 3],
    bars: BTreeSet<String>,
    keyboard_insets: std::collections::BTreeMap<String, f64>,
) -> BTreeSet<String> {
    let mut open: BTreeSet<String> = named.into_iter().filter(|name| !name.is_empty()).collect();
    open.extend(bars);
    open.extend(
        keyboard_insets
            .into_iter()
            .filter(|(_, inset)| *inset > 0.0)
            .map(|(screen, _)| screen),
    );
    open
}

/// The overlay flags to send going from `before` to `after` (screens with an overlay open), in screen order.
pub fn overlay_changes(before: &BTreeSet<String>, after: &BTreeSet<String>) -> Vec<(String, bool)> {
    let mut changes: Vec<(String, bool)> = before
        .difference(after)
        .map(|screen| (screen.clone(), false))
        .chain(
            after
                .difference(before)
                .map(|screen| (screen.clone(), true)),
        )
        .collect();
    changes.sort();
    changes
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use hypertk::embedded::contract::overview::NavigationOutcome;

    use super::*;
    use crate::embedded::host_calls::testing::{compositor, output};

    #[derive(Default)]
    struct Recorder {
        calls: RefCell<Vec<String>>,
    }

    impl Recorder {
        fn take(&self) -> Vec<String> {
            std::mem::take(&mut *self.calls.borrow_mut())
        }
    }

    impl Actions for Recorder {
        fn close_overlays(&self, screen: &str) {
            self.calls.borrow_mut().push(format!("close {screen}"));
        }

        fn close_home_overlay(&self, screen: &str) {
            self.calls
                .borrow_mut()
                .push(format!("close home overlay {screen}"));
        }

        fn hide_keyboard(&self, reason: &str) {
            self.calls
                .borrow_mut()
                .push(format!("hide keyboard {reason}"));
        }

        fn set_home(&self, screen: &str, home: bool, entered: bool) {
            self.calls
                .borrow_mut()
                .push(format!("home {screen} {home} {entered}"));
        }

        fn retain_home(&self, screens: &BTreeSet<String>) {
            let screens: Vec<&str> = screens.iter().map(String::as_str).collect();
            self.calls
                .borrow_mut()
                .push(format!("retain home {}", screens.join(" ")));
        }
    }

    fn outputs() -> Vec<hypertk::embedded::contract::output::OutputInfo> {
        vec![output(1, "DP-1", false), output(2, "HDMI-A-1", false)]
    }

    #[test]
    fn the_overview_closes_the_overlays_and_a_launch_leaves_home() {
        let (_host, services) = compositor(outputs());
        let actions = Recorder::default();
        let overview = |output, state| Event::Overview {
            output: OutputId(output),
            state,
        };
        handle(&services, &actions, &overview(2, OverviewState::Opened));
        assert_eq!(
            actions.take(),
            [
                "close HDMI-A-1",
                "close home overlay HDMI-A-1",
                "hide keyboard overview"
            ]
        );
        handle(
            &services,
            &actions,
            &overview(2, OverviewState::Closed { launched: false }),
        );
        assert!(actions.take().is_empty());
        handle(
            &services,
            &actions,
            &overview(1, OverviewState::Closed { launched: true }),
        );
        assert_eq!(actions.take(), ["home DP-1 false false"]);
        // An output the compositor does not list is nobody's.
        handle(&services, &actions, &overview(9, OverviewState::Opened));
        assert!(actions.take().is_empty());
    }

    #[test]
    fn navigation_hides_the_keyboard_and_closes_the_overlay_and_raises_nothing() {
        let (host, services) = compositor(outputs());
        let actions = Recorder::default();
        for outcome in [
            NavigationOutcome::Home,
            NavigationOutcome::Overview,
            NavigationOutcome::Previous,
            NavigationOutcome::Next,
        ] {
            handle(
                &services,
                &actions,
                &Event::Navigation {
                    output: OutputId(1),
                    outcome,
                },
            );
            assert_eq!(actions.take(), ["hide keyboard navigation", "close DP-1"]);
        }
        assert!(host.take_calls().is_empty());
    }

    #[test]
    fn home_moves_the_keyboard_and_the_home_state() {
        let (host, services) = compositor(outputs());
        let actions = Recorder::default();
        let home = |output, state| Event::Home {
            output: OutputId(output),
            state,
        };
        for state in [HomeState::Entering, HomeState::Entered] {
            let event = home(1, state);
            services.handle_event(&event);
            handle(&services, &actions, &event);
        }
        assert_eq!(
            actions.take(),
            ["home DP-1 true false", "home DP-1 true true"]
        );
        // The desktop's layer window takes the keyboard through HyperTK's backend, not through a call from here.
        assert!(host.take_calls().is_empty());

        // Leaving home makes no keyboard call either: the desktop's layer window lets the keyboard go through the
        // backend, so that the backend and the compositor agree about who has it.
        let event = home(2, HomeState::Entering);
        services.handle_event(&event);
        handle(&services, &actions, &event);
        host.take_calls();
        actions.take();
        let event = home(1, HomeState::Leaving);
        services.handle_event(&event);
        handle(&services, &actions, &event);
        assert_eq!(actions.take(), ["home DP-1 false false"]);
        assert!(host.take_calls().is_empty());
        let event = home(2, HomeState::Leaving);
        services.handle_event(&event);
        handle(&services, &actions, &event);
        assert!(host.take_calls().is_empty());
        let event = home(2, HomeState::Left);
        handle(&services, &actions, &event);
        assert_eq!(
            actions.take(),
            ["home HDMI-A-1 false false", "home HDMI-A-1 false false"]
        );
    }

    #[test]
    fn a_restart_finds_the_home_outputs_in_the_snapshot() {
        let (_host, services) =
            compositor(vec![output(1, "DP-1", true), output(2, "HDMI-A-1", false)]);
        let actions = Recorder::default();
        apply_snapshot(&services, &actions);
        assert_eq!(
            actions.take(),
            [
                "home DP-1 true true",
                "home HDMI-A-1 false false",
                "retain home DP-1 HDMI-A-1"
            ]
        );
    }

    #[test]
    fn a_reset_ends_the_home_the_snapshot_no_longer_reports() {
        // DP-1 was home and HEADLESS-2 was listed before the events stopped; the snapshot after the reset has DP-1
        // no longer home and HEADLESS-2 gone.
        let shell =
            crate::context::ShellContext::headless(crate::context::HeadlessOptions::default());
        let actions = ShellActions::new(&shell);
        actions.set_home("DP-1", true, true);
        actions.set_home("HEADLESS-2", true, true);
        let (_host, services) =
            compositor(vec![output(1, "DP-1", false), output(2, "HDMI-A-1", true)]);
        apply_snapshot(&services, &actions);
        let state = &shell.shell_state;
        assert_eq!(
            state.home_screens.get_untracked(),
            BTreeSet::from(["HDMI-A-1".to_owned()])
        );
        assert_eq!(
            state.home_entered.get_untracked(),
            BTreeSet::from(["HDMI-A-1".to_owned()])
        );
    }

    #[test]
    fn following_the_compositor_reports_overlays_hands_on_recents_and_resets_home() {
        let shell =
            crate::context::ShellContext::headless(crate::context::HeadlessOptions::default());
        let (host, services) =
            compositor(vec![output(1, "DP-1", true), output(2, "HDMI-A-1", false)]);
        let events = EmbeddedEvents::follow(&shell, &services);
        let state = &shell.shell_state;
        // The snapshot at start: DP-1 is home.
        assert_eq!(
            state.home_screens.get_untracked(),
            BTreeSet::from(["DP-1".to_owned()])
        );
        host.take_calls();

        // An overlay opening and closing on an output, one flag each way.
        state.app_drawer_screen.set("HDMI-A-1".to_owned());
        assert_eq!(host.take_calls(), ["set_shell_overlay 2 true"]);
        state.power_menu_screen.set("HDMI-A-1".to_owned());
        assert!(host.take_calls().is_empty());
        state.app_drawer_screen.set(String::new());
        state.power_menu_screen.set(String::new());
        assert_eq!(host.take_calls(), ["set_shell_overlay 2 false"]);

        // The transient top bar and the keyboard in the frame count too, each on its own screen.
        state.show_transient_bar("HDMI-A-1");
        assert_eq!(host.take_calls(), ["set_shell_overlay 2 true"]);
        shell.keyboard_state.publish_frame_inset("HDMI-A-1", 200.0);
        assert!(host.take_calls().is_empty());
        state.hide_transient_bar("HDMI-A-1");
        assert!(host.take_calls().is_empty(), "the keyboard still holds it");
        shell.keyboard_state.publish_frame_inset("HDMI-A-1", 0.0);
        assert_eq!(host.take_calls(), ["set_shell_overlay 2 false"]);
        // A floating keyboard publishes no inset: no flag.
        shell.keyboard_state.publish_frame_inset("DP-1", 0.0);
        assert!(host.take_calls().is_empty());

        // The shell's own overview request goes to HyperWM's overview on the screen it chose; the shell's recents stay
        // closed.
        state.recents_screen.set("DP-1".to_owned());
        assert_eq!(host.take_calls(), ["dispatch overview toggle DP-1"]);
        assert!(state.recents_screen.get_untracked().is_empty());

        // An event through the services reaches the table.
        services.handle_event(&Event::Home {
            output: OutputId(2),
            state: HomeState::Entering,
        });
        assert!(state.is_home("HDMI-A-1"));

        // A reset (the shell registered again) takes the snapshot's home.
        let mut snapshot = hypertk::embedded::contract::Snapshot::default();
        snapshot.outputs = vec![output(1, "DP-1", false), output(2, "HDMI-A-1", false)];
        services.reset(snapshot);
        assert!(state.home_screens.get_untracked().is_empty());
        assert!(state.home_entered.get_untracked().is_empty());

        // Dropped, it follows nothing.
        drop(events);
        state.app_drawer_screen.set("DP-1".to_owned());
        assert!(host.take_calls().is_empty());
    }

    #[test]
    fn overlay_flags_are_sent_only_when_they_change() {
        let set = |screens: &[&str]| -> BTreeSet<String> {
            screens.iter().map(|screen| (*screen).to_owned()).collect()
        };
        assert_eq!(
            overlay_changes(&set(&[]), &set(&["DP-1"])),
            [("DP-1".to_owned(), true)]
        );
        assert_eq!(
            overlay_changes(&set(&["DP-1"]), &set(&["HDMI-A-1"])),
            [("DP-1".to_owned(), false), ("HDMI-A-1".to_owned(), true)]
        );
        assert!(overlay_changes(&set(&["DP-1"]), &set(&["DP-1"])).is_empty());
    }

    #[test]
    fn the_shell_actions_keep_the_home_state_the_dock_reads() {
        let shell =
            crate::context::ShellContext::headless(crate::context::HeadlessOptions::default());
        let actions = ShellActions::new(&shell);
        actions.set_home("HEADLESS-1", true, false);
        assert!(shell.shell_state.is_home("HEADLESS-1"));
        assert!(!shell.shell_state.home_entered("HEADLESS-1"));
        actions.set_home("HEADLESS-1", true, true);
        assert!(shell.shell_state.home_entered("HEADLESS-1"));
        actions.set_home("HEADLESS-1", false, false);
        assert!(!shell.shell_state.is_home("HEADLESS-1"));
        shell.shell_state.power_menu_screen.set("HEADLESS-1".into());
        actions.close_overlays("HEADLESS-1");
        assert_eq!(shell.shell_state.power_menu_screen.get_untracked(), "");
        let asked = Rc::new(RefCell::new(Vec::new()));
        let _subscription = {
            let asked = asked.clone();
            shell
                .home_overlay_close
                .connect(move |screen: &String| asked.borrow_mut().push(screen.clone()))
        };
        actions.close_home_overlay("HEADLESS-1");
        assert_eq!(*asked.borrow(), ["HEADLESS-1"]);
    }
}
