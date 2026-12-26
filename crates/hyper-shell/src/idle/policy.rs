// hyper-shell, no QML counterpart: the idle policy's timeline, a pure state machine without I/O (docs/SHELL-P5.md,
// "The idle policy"). Its stages, the inhibitor gate that re-arms every watch when it lifts, the wake watch while the
// displays are off, the fade before locking and before the displays go off, and the suspend retried when logind's
// sleep inhibitor goes away follow DankMaterialShell's IdleService.qml and FadeOverlayWindow.qml (MIT,
// LICENSES/MIT-DankMaterialShell.txt); gnome-settings-daemon is GPL and was not read for code.
//
// Owner: idle-policy.

/// A stage of the policy. The screensaver's stage is the screensaver module's own idle timer (it keeps mpvbackground's
/// state machine); the policy only gives it its timeout.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Stage {
    Dim,
    Lock,
    DisplaysOff,
    Suspend,
    /// The displays going off while the lock screen is up (`locked-displays-off`).
    LockedDisplaysOff,
}

impl Stage {
    /// The name in `idle status` and in the log: `dim`, `lock`, `displays-off`, `suspend`, `locked-displays-off`.
    pub fn name(self) -> &'static str {
        match self {
            Stage::Dim => "dim",
            Stage::Lock => "lock",
            Stage::DisplaysOff => "displays-off",
            Stage::Suspend => "suspend",
            Stage::LockedDisplaysOff => "locked-displays-off",
        }
    }
}

/// The timeouts of the current power source, seconds without input; 0 = the stage is off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Timeouts {
    pub dim: u32,
    pub screensaver: u32,
    pub lock: u32,
    pub displays_off: u32,
    pub suspend: u32,
    pub locked_displays_off: u32,
}

impl Timeouts {
    /// The timeout of a stage.
    pub fn of(&self, stage: Stage) -> u32 {
        match stage {
            Stage::Dim => self.dim,
            Stage::Lock => self.lock,
            Stage::DisplaysOff => self.displays_off,
            Stage::Suspend => self.suspend,
            Stage::LockedDisplaysOff => self.locked_displays_off,
        }
    }
}

/// What a fade leads to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FadeKind {
    Lock,
    DisplaysOff,
}

/// Something that happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicyInput {
    /// A stage's watch turned idle.
    StageIdle(Stage),
    /// Input after idle (a stage's watch resumed, or input on a fade overlay).
    Active,
    /// The fade reached black.
    FadeDone,
    /// Gamepad activity (debounced by the service).
    Gamepad,
    /// The wake watch (input-only, 1 s) resumed while the displays are off.
    Wake,
    /// The explicit inhibitor gate (Keep awake, org.freedesktop.ScreenSaver inhibitors, logind's `idle` block, the
    /// policy turned off) closed or opened.
    Inhibited(bool),
    /// The lock screen came up or went away.
    Locked(bool),
    /// logind's `BlockInhibited` gained or lost `sleep`.
    SleepBlocked(bool),
    /// The screensaver was shown or hidden.
    ScreensaverShown(bool),
    /// A timeout, the power source, `fade-seconds` or `lock-before-suspend` changed.
    Reconfigured,
}

/// What the caller does, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicyAction {
    /// Dim (fade the dim overlays in to `dim-level`) or undim.
    Dim(bool),
    /// Fade to black over `fade-seconds`; `FadeDone` follows.
    StartFade(FadeKind),
    /// Take the fade away (input during it, the gate closing).
    CancelFade,
    /// Ask the lock screen to lock.
    Lock,
    DisplaysOff,
    DisplaysOn,
    /// Hide the screensaver (the displays go off, or the lock comes up).
    HideScreensaver,
    /// Ask logind to suspend with the power source's action.
    Suspend,
    /// Drop every stage watch and make the ones [`Timeline::armed`] names, so that each counts again from now.
    RearmAll,
    /// logind's session `IdleHint`.
    IdleHint(bool),
}

/// The timeline's state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timeline {
    fade_seconds: u32,
    lock_before_suspend: bool,
    inhibited: bool,
    locked: bool,
    dimmed: bool,
    fading: Option<FadeKind>,
    displays_off: bool,
    screensaver_shown: bool,
    sleep_blocked: bool,
    /// The suspend stage fired while sleep was blocked, or while waiting for the lock (`lock-before-suspend`).
    suspend_pending: bool,
    /// The fade in `fading` reached black and holds (DMS's `holdsAfterCompletion`).
    faded: bool,
}

impl Timeline {
    /// Waiting, nothing dimmed, displays on, not locked, not inhibited.
    pub fn new(fade_seconds: u32, lock_before_suspend: bool) -> Timeline {
        Timeline {
            fade_seconds,
            lock_before_suspend,
            inhibited: false,
            locked: false,
            dimmed: false,
            fading: None,
            displays_off: false,
            screensaver_shown: false,
            sleep_blocked: false,
            suspend_pending: false,
            faded: false,
        }
    }

    /// Applies changed `fade-seconds` and `lock-before-suspend` (the caller sends `Reconfigured` after).
    pub fn configure(&mut self, fade_seconds: u32, lock_before_suspend: bool) {
        self.fade_seconds = fade_seconds;
        self.lock_before_suspend = lock_before_suspend;
    }

    /// The table of docs/SHELL-P5.md, "The idle policy": the actions for `input`, in order.
    pub fn handle(&mut self, input: PolicyInput) -> Vec<PolicyAction> {
        use PolicyAction as A;
        let mut actions = Vec::new();
        match input {
            PolicyInput::StageIdle(Stage::Dim) => {
                if !self.inhibited
                    && !self.locked
                    && !self.dimmed
                    && self.fading.is_none()
                    && !self.displays_off
                    && !self.screensaver_shown
                {
                    actions.push(A::Dim(true));
                    self.dimmed = true;
                }
            }
            PolicyInput::StageIdle(Stage::Lock) => {
                // A fade to displays-off (running, or its black held while the displays are off) does not keep the
                // lock away: the stage would never fire again, and the session would stay unlocked behind the dark
                // displays. Nobody sees a fade there, so it locks at once.
                if !self.inhibited && !self.locked && self.fading != Some(FadeKind::Lock) {
                    if self.fade_seconds > 0 && self.fading.is_none() && !self.displays_off {
                        actions.push(A::StartFade(FadeKind::Lock));
                        self.start_fade(FadeKind::Lock);
                    } else {
                        self.undim(&mut actions);
                        actions.push(A::Lock);
                    }
                }
            }
            PolicyInput::StageIdle(Stage::DisplaysOff) => {
                if !self.inhibited && !self.displays_off && self.fading.is_none() {
                    if self.fade_seconds > 0 && !self.locked {
                        actions.push(A::StartFade(FadeKind::DisplaysOff));
                        self.start_fade(FadeKind::DisplaysOff);
                    } else {
                        self.undim(&mut actions);
                        self.turn_displays_off(&mut actions);
                    }
                }
            }
            PolicyInput::StageIdle(Stage::LockedDisplaysOff) => {
                if self.locked && !self.displays_off {
                    self.turn_displays_off(&mut actions);
                }
            }
            PolicyInput::StageIdle(Stage::Suspend) => {
                // Lock before suspend locks first also while sleep is blocked (DMS's `runSleepAction` locks before it
                // tries): the suspend then waits for the lock and for the block to go.
                if self.lock_before_suspend && !self.locked {
                    actions.push(A::Lock);
                    self.suspend_pending = true;
                } else if self.sleep_blocked {
                    self.suspend_pending = true;
                } else {
                    actions.push(A::Suspend);
                    self.suspend_pending = false;
                }
            }
            PolicyInput::FadeDone => match (self.fading, self.faded) {
                (Some(FadeKind::Lock), false) => {
                    actions.push(A::Lock);
                    self.faded = true;
                }
                (Some(FadeKind::DisplaysOff), false) => {
                    self.turn_displays_off(&mut actions);
                    self.faded = true;
                }
                _ => {}
            },
            PolicyInput::Active => {
                if self.fading.is_some() && !self.faded {
                    actions.push(A::CancelFade);
                    self.end_fade();
                }
                self.undim(&mut actions);
                self.suspend_pending = false;
            }
            PolicyInput::Wake => {
                if self.displays_off {
                    self.wake(&mut actions);
                    actions.push(A::RearmAll);
                }
            }
            PolicyInput::Gamepad => {
                if self.displays_off {
                    self.wake(&mut actions);
                }
                let black_displays_off = self.faded && self.fading == Some(FadeKind::DisplaysOff);
                if self.fading.is_some() && (!self.faded || black_displays_off) {
                    actions.push(A::CancelFade);
                    self.end_fade();
                }
                self.undim(&mut actions);
                actions.push(A::RearmAll);
                self.suspend_pending = false;
            }
            PolicyInput::Inhibited(inhibited) => {
                if inhibited {
                    if self.fading.is_some() && !self.faded {
                        actions.push(A::CancelFade);
                        self.end_fade();
                    }
                    self.undim(&mut actions);
                    self.suspend_pending = false;
                }
                actions.push(A::RearmAll);
                self.inhibited = inhibited;
            }
            PolicyInput::Locked(locked) => {
                self.locked = locked;
                if locked {
                    let black_lock = self.faded && self.fading == Some(FadeKind::Lock);
                    if self.fading.is_some() && (!self.faded || black_lock) {
                        actions.push(A::CancelFade);
                        self.end_fade();
                    }
                    self.undim(&mut actions);
                    actions.push(A::HideScreensaver);
                    actions.push(A::RearmAll);
                    if self.suspend_pending && !self.sleep_blocked {
                        actions.push(A::Suspend);
                        self.suspend_pending = false;
                    }
                } else {
                    actions.push(A::RearmAll);
                }
            }
            PolicyInput::SleepBlocked(blocked) => {
                self.sleep_blocked = blocked;
                if !blocked && self.suspend_pending {
                    if !self.lock_before_suspend || self.locked {
                        actions.push(A::Suspend);
                        self.suspend_pending = false;
                    } else {
                        // The lock asked for earlier has not come up: ask again (DMS retries the whole sleep action
                        // when the inhibitor goes); `Locked(true)` sends the suspend.
                        actions.push(A::Lock);
                    }
                }
            }
            PolicyInput::ScreensaverShown(shown) => {
                self.screensaver_shown = shown;
                if shown {
                    self.undim(&mut actions);
                    actions.push(A::IdleHint(true));
                } else if !self.displays_off {
                    actions.push(A::IdleHint(false));
                }
            }
            PolicyInput::Reconfigured => actions.push(A::RearmAll),
        }
        actions
    }

    /// `Dim(false)` when dimmed.
    fn undim(&mut self, actions: &mut Vec<PolicyAction>) {
        if self.dimmed {
            actions.push(PolicyAction::Dim(false));
            self.dimmed = false;
        }
    }

    /// A fade starts; it takes the dim's overlays.
    fn start_fade(&mut self, kind: FadeKind) {
        self.fading = Some(kind);
        self.faded = false;
        self.dimmed = false;
    }

    fn end_fade(&mut self) {
        self.fading = None;
        self.faded = false;
    }

    /// The displays go off (the screensaver hidden first).
    fn turn_displays_off(&mut self, actions: &mut Vec<PolicyAction>) {
        actions.push(PolicyAction::HideScreensaver);
        actions.push(PolicyAction::DisplaysOff);
        actions.push(PolicyAction::IdleHint(true));
        self.displays_off = true;
    }

    /// The displays come back (a held black of the displays going off goes with them); no re-arming.
    fn wake(&mut self, actions: &mut Vec<PolicyAction>) {
        if self.faded && self.fading == Some(FadeKind::DisplaysOff) {
            actions.push(PolicyAction::CancelFade);
            self.end_fade();
        }
        actions.push(PolicyAction::DisplaysOn);
        actions.push(PolicyAction::IdleHint(false));
        self.displays_off = false;
    }

    /// The stage watches that exist now with these timeouts, in [`Stage`] order: none while inhibited; a stage with
    /// timeout 0 never; `Dim` and `Lock` and `DisplaysOff` only while not locked (`DisplaysOff` also while locked when
    /// `locked_displays_off` is 0); `LockedDisplaysOff` only while locked; `Suspend` always.
    pub fn armed(&self, timeouts: &Timeouts) -> Vec<(Stage, u32)> {
        if self.inhibited {
            return Vec::new();
        }
        [
            Stage::Dim,
            Stage::Lock,
            Stage::DisplaysOff,
            Stage::Suspend,
            Stage::LockedDisplaysOff,
        ]
        .into_iter()
        .filter(|stage| match stage {
            Stage::Dim | Stage::Lock => !self.locked,
            Stage::DisplaysOff => !self.locked || timeouts.locked_displays_off == 0,
            Stage::LockedDisplaysOff => self.locked,
            Stage::Suspend => true,
        })
        .map(|stage| (stage, timeouts.of(stage)))
        .filter(|(_, seconds)| *seconds > 0)
        .collect()
    }

    pub fn dimmed(&self) -> bool {
        self.dimmed
    }

    pub fn fading(&self) -> Option<FadeKind> {
        self.fading
    }

    pub fn displays_off(&self) -> bool {
        self.displays_off
    }

    #[allow(dead_code, reason = "the timeline's state, read by its tests")]
    pub fn locked(&self) -> bool {
        self.locked
    }

    #[allow(dead_code, reason = "the timeline's state, read by its tests")]
    pub fn inhibited(&self) -> bool {
        self.inhibited
    }

    pub fn suspend_pending(&self) -> bool {
        self.suspend_pending
    }

    /// Whether the fade reached black and holds.
    #[allow(dead_code, reason = "the timeline's state, read by its tests")]
    pub fn faded(&self) -> bool {
        self.faded
    }

    /// logind's `sleep` block, as the timeline last heard it.
    pub fn sleep_blocked(&self) -> bool {
        self.sleep_blocked
    }

    /// The screensaver is shown, as the timeline last heard it.
    pub fn screensaver_shown(&self) -> bool {
        self.screensaver_shown
    }

    /// `active`, `dimmed`, `fading`, `displays-off` (the most advanced that holds), for `idle status`.
    pub fn state_name(&self) -> &'static str {
        if self.displays_off {
            "displays-off"
        } else if self.fading.is_some() {
            "fading"
        } else if self.dimmed {
            "dimmed"
        } else {
            "active"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::PolicyAction::*;
    use super::*;

    // Every expectation below is a row of docs/SHELL-P5.md's table ("The idle policy"), which follows DMS's
    // IdleService.qml (the gate, the wake watch, the suspend retried when the sleep block goes) and
    // FadeOverlayWindow.qml (the fade before locking and before the displays go off).

    fn timeline(fade: u32) -> Timeline {
        Timeline::new(fade, false)
    }

    fn dimmed() -> Timeline {
        let mut timeline = timeline(0);
        assert_eq!(
            timeline.handle(PolicyInput::StageIdle(Stage::Dim)),
            [Dim(true)]
        );
        timeline
    }

    fn fading(kind: FadeKind) -> Timeline {
        let mut timeline = timeline(5);
        let stage = match kind {
            FadeKind::Lock => Stage::Lock,
            FadeKind::DisplaysOff => Stage::DisplaysOff,
        };
        assert_eq!(
            timeline.handle(PolicyInput::StageIdle(stage)),
            [StartFade(kind)]
        );
        timeline
    }

    fn black(kind: FadeKind) -> Timeline {
        let mut timeline = fading(kind);
        timeline.handle(PolicyInput::FadeDone);
        assert!(timeline.faded());
        timeline
    }

    fn displays_off() -> Timeline {
        let mut timeline = timeline(0);
        timeline.handle(PolicyInput::StageIdle(Stage::DisplaysOff));
        assert!(timeline.displays_off());
        timeline
    }

    fn timeouts() -> Timeouts {
        Timeouts {
            dim: 120,
            screensaver: 180,
            lock: 240,
            displays_off: 300,
            suspend: 900,
            locked_displays_off: 60,
        }
    }

    #[test]
    fn the_dim_stage_dims_only_when_nothing_else_holds() {
        let mut timeline = timeline(0);
        assert_eq!(
            timeline.handle(PolicyInput::StageIdle(Stage::Dim)),
            [Dim(true)]
        );
        assert!(timeline.dimmed());
        assert_eq!(timeline.state_name(), "dimmed");
        // Already dimmed.
        assert_eq!(timeline.handle(PolicyInput::StageIdle(Stage::Dim)), []);
        // Gate closed, locked, fading, displays off, screensaver shown: nothing.
        let mut gated = Timeline::new(0, false);
        gated.handle(PolicyInput::Inhibited(true));
        assert_eq!(gated.handle(PolicyInput::StageIdle(Stage::Dim)), []);
        let mut locked = Timeline::new(0, false);
        locked.handle(PolicyInput::Locked(true));
        assert_eq!(locked.handle(PolicyInput::StageIdle(Stage::Dim)), []);
        assert_eq!(
            fading(FadeKind::Lock).handle(PolicyInput::StageIdle(Stage::Dim)),
            []
        );
        assert_eq!(
            displays_off().handle(PolicyInput::StageIdle(Stage::Dim)),
            []
        );
        let mut shown = Timeline::new(0, false);
        shown.handle(PolicyInput::ScreensaverShown(true));
        assert_eq!(shown.handle(PolicyInput::StageIdle(Stage::Dim)), []);
        assert!(!shown.dimmed());
    }

    #[test]
    fn the_lock_stage_fades_first_or_locks_at_once() {
        let mut faded = Timeline::new(5, false);
        faded.handle(PolicyInput::StageIdle(Stage::Dim));
        // The fade takes the dim's overlays: no Dim(false), not dimmed after.
        assert_eq!(
            faded.handle(PolicyInput::StageIdle(Stage::Lock)),
            [StartFade(FadeKind::Lock)]
        );
        assert_eq!(faded.fading(), Some(FadeKind::Lock));
        assert!(!faded.dimmed());
        assert_eq!(faded.state_name(), "fading");
        // A second stage event while fading does nothing.
        assert_eq!(faded.handle(PolicyInput::StageIdle(Stage::Lock)), []);

        let mut at_once = dimmed();
        assert_eq!(
            at_once.handle(PolicyInput::StageIdle(Stage::Lock)),
            [Dim(false), Lock]
        );
        assert!(!at_once.dimmed());
        assert_eq!(
            timeline_with_lock(0).handle(PolicyInput::StageIdle(Stage::Lock)),
            [Lock]
        );

        // Gate closed or locked: nothing.
        let mut gated = timeline(0);
        gated.handle(PolicyInput::Inhibited(true));
        assert_eq!(gated.handle(PolicyInput::StageIdle(Stage::Lock)), []);
        let mut locked = timeline(0);
        locked.handle(PolicyInput::Locked(true));
        assert_eq!(locked.handle(PolicyInput::StageIdle(Stage::Lock)), []);
    }

    fn timeline_with_lock(fade: u32) -> Timeline {
        Timeline::new(fade, true)
    }

    #[test]
    fn the_displays_off_stage_fades_first_unless_locked() {
        let mut faded = Timeline::new(5, false);
        assert_eq!(
            faded.handle(PolicyInput::StageIdle(Stage::DisplaysOff)),
            [StartFade(FadeKind::DisplaysOff)]
        );
        assert!(!faded.displays_off());

        let mut at_once = dimmed();
        assert_eq!(
            at_once.handle(PolicyInput::StageIdle(Stage::DisplaysOff)),
            [Dim(false), HideScreensaver, DisplaysOff, IdleHint(true)]
        );
        assert!(at_once.displays_off());
        assert_eq!(at_once.state_name(), "displays-off");
        // Already off.
        assert_eq!(
            at_once.handle(PolicyInput::StageIdle(Stage::DisplaysOff)),
            []
        );

        // Locked (with locked-displays-off 0 the stage stays armed): no fade even with F > 0.
        let mut locked = Timeline::new(5, false);
        locked.handle(PolicyInput::Locked(true));
        assert_eq!(
            locked.handle(PolicyInput::StageIdle(Stage::DisplaysOff)),
            [HideScreensaver, DisplaysOff, IdleHint(true)]
        );
        // Gate closed or a fade running: nothing.
        let mut gated = timeline(0);
        gated.handle(PolicyInput::Inhibited(true));
        assert_eq!(gated.handle(PolicyInput::StageIdle(Stage::DisplaysOff)), []);
        assert_eq!(
            fading(FadeKind::Lock).handle(PolicyInput::StageIdle(Stage::DisplaysOff)),
            []
        );
    }

    #[test]
    fn the_locked_displays_off_stage_needs_the_lock() {
        let mut locked = timeline(5);
        locked.handle(PolicyInput::Locked(true));
        assert_eq!(
            locked.handle(PolicyInput::StageIdle(Stage::LockedDisplaysOff)),
            [HideScreensaver, DisplaysOff, IdleHint(true)]
        );
        assert!(locked.displays_off());
        assert_eq!(
            locked.handle(PolicyInput::StageIdle(Stage::LockedDisplaysOff)),
            []
        );
        assert_eq!(
            timeline(0).handle(PolicyInput::StageIdle(Stage::LockedDisplaysOff)),
            []
        );
    }

    #[test]
    fn the_suspend_stage_waits_for_the_block_and_the_lock() {
        // Sleep blocked: pending, nothing sent.
        let mut blocked = timeline(0);
        blocked.handle(PolicyInput::SleepBlocked(true));
        assert_eq!(blocked.handle(PolicyInput::StageIdle(Stage::Suspend)), []);
        assert!(blocked.suspend_pending());
        // The block goes: suspended.
        assert_eq!(blocked.handle(PolicyInput::SleepBlocked(false)), [Suspend]);
        assert!(!blocked.suspend_pending());

        // Lock before suspend: lock first, suspend once locked.
        let mut lock_first = timeline_with_lock(0);
        assert!(!lock_first.sleep_blocked());
        assert_eq!(
            lock_first.handle(PolicyInput::StageIdle(Stage::Suspend)),
            [Lock]
        );
        assert!(lock_first.suspend_pending());
        assert_eq!(
            lock_first.handle(PolicyInput::Locked(true)),
            [HideScreensaver, RearmAll, Suspend]
        );
        assert!(!lock_first.suspend_pending());

        // Otherwise at once (and when already locked).
        assert_eq!(
            timeline(0).handle(PolicyInput::StageIdle(Stage::Suspend)),
            [Suspend]
        );
        let mut locked = timeline_with_lock(0);
        locked.handle(PolicyInput::Locked(true));
        assert_eq!(
            locked.handle(PolicyInput::StageIdle(Stage::Suspend)),
            [Suspend]
        );
    }

    #[test]
    fn a_pending_suspend_waits_for_the_lock_after_the_block_goes() {
        // Review fix: lock before suspend locks first also while sleep is blocked (DMS's runSleepAction), and a block
        // that goes before the lock came up asks for the lock again instead of leaving the suspend pending for good.
        let mut timeline = timeline_with_lock(0);
        timeline.handle(PolicyInput::SleepBlocked(true));
        assert_eq!(
            timeline.handle(PolicyInput::StageIdle(Stage::Suspend)),
            [Lock]
        );
        assert!(timeline.suspend_pending());
        // Not locked yet: the block going asks for the lock again; the suspend stays pending for `Locked(true)`.
        assert_eq!(timeline.handle(PolicyInput::SleepBlocked(false)), [Lock]);
        assert!(timeline.suspend_pending());
        assert_eq!(
            timeline.handle(PolicyInput::Locked(true)),
            [HideScreensaver, RearmAll, Suspend]
        );
        assert!(!timeline.suspend_pending());
        // Locked while sleep is blocked: held.
        let mut held = timeline_with_lock(0);
        held.handle(PolicyInput::SleepBlocked(true));
        assert_eq!(held.handle(PolicyInput::StageIdle(Stage::Suspend)), [Lock]);
        assert_eq!(
            held.handle(PolicyInput::Locked(true)),
            [HideScreensaver, RearmAll]
        );
        assert_eq!(held.handle(PolicyInput::SleepBlocked(false)), [Suspend]);
        // A block appearing changes nothing else.
        assert_eq!(held.handle(PolicyInput::SleepBlocked(true)), []);
        // Without lock before suspend, a blocked suspend waits for the block only.
        let mut plain = Timeline::new(0, false);
        plain.handle(PolicyInput::SleepBlocked(true));
        assert_eq!(plain.handle(PolicyInput::StageIdle(Stage::Suspend)), []);
        assert_eq!(plain.handle(PolicyInput::SleepBlocked(false)), [Suspend]);
    }

    #[test]
    fn the_lock_stage_locks_while_the_displays_are_off_after_a_fade() {
        // Review fix: with fade-seconds > 0 the displays go off through a fade whose black is held while they are off;
        // a lock stage that fires then (lock timeout > displays-off timeout) must still lock, at once.
        let mut off = black(FadeKind::DisplaysOff);
        assert!(off.displays_off());
        assert_eq!(off.handle(PolicyInput::StageIdle(Stage::Lock)), [Lock]);
        assert_eq!(
            off.fading(),
            Some(FadeKind::DisplaysOff),
            "the black stays with the displays"
        );
        // The lock coming up keeps the held black of the displays; waking takes it away.
        assert_eq!(
            off.handle(PolicyInput::Locked(true)),
            [HideScreensaver, RearmAll]
        );
        assert_eq!(
            off.handle(PolicyInput::Wake),
            [CancelFade, DisplaysOn, IdleHint(false), RearmAll]
        );
        // A fade to displays-off still running: lock at once too (the lock screen takes over; Locked(true) cancels
        // the fade and the locked displays-off stage counts from then).
        let mut running = fading(FadeKind::DisplaysOff);
        assert_eq!(running.handle(PolicyInput::StageIdle(Stage::Lock)), [Lock]);
        assert_eq!(
            running.handle(PolicyInput::Locked(true)),
            [CancelFade, HideScreensaver, RearmAll]
        );
        // Displays off without a fade (they went off while locked, then the session was unlocked from elsewhere):
        // no fade on dark displays either.
        let mut dark = Timeline::new(5, false);
        dark.handle(PolicyInput::Locked(true));
        dark.handle(PolicyInput::StageIdle(Stage::LockedDisplaysOff));
        dark.handle(PolicyInput::Locked(false));
        assert!(dark.displays_off());
        assert_eq!(dark.handle(PolicyInput::StageIdle(Stage::Lock)), [Lock]);
        // A fade to lock already running or held: nothing more.
        assert_eq!(
            fading(FadeKind::Lock).handle(PolicyInput::StageIdle(Stage::Lock)),
            []
        );
        assert_eq!(
            black(FadeKind::Lock).handle(PolicyInput::StageIdle(Stage::Lock)),
            []
        );
    }

    #[test]
    fn a_completed_fade_locks_or_turns_the_displays_off_and_holds_black() {
        let mut lock = fading(FadeKind::Lock);
        assert_eq!(lock.handle(PolicyInput::FadeDone), [Lock]);
        assert!(lock.faded());
        assert_eq!(lock.fading(), Some(FadeKind::Lock));
        // A second completion does nothing.
        assert_eq!(lock.handle(PolicyInput::FadeDone), []);

        let mut off = fading(FadeKind::DisplaysOff);
        assert_eq!(
            off.handle(PolicyInput::FadeDone),
            [HideScreensaver, DisplaysOff, IdleHint(true)]
        );
        assert!(off.displays_off());
        assert!(off.faded());
        // Without a fade: nothing.
        assert_eq!(timeline(0).handle(PolicyInput::FadeDone), []);
    }

    #[test]
    fn input_cancels_a_fade_and_undims_but_never_wakes_the_displays() {
        let mut running = fading(FadeKind::Lock);
        assert_eq!(running.handle(PolicyInput::Active), [CancelFade]);
        assert_eq!(running.fading(), None);
        assert_eq!(dimmed().handle(PolicyInput::Active), [Dim(false)]);
        // A held black Lock stays; the displays stay off until Wake.
        let mut black_lock = black(FadeKind::Lock);
        assert_eq!(black_lock.handle(PolicyInput::Active), []);
        assert_eq!(black_lock.fading(), Some(FadeKind::Lock));
        let mut off = displays_off();
        assert_eq!(off.handle(PolicyInput::Active), []);
        assert!(off.displays_off());
        // A pending suspend is dropped.
        let mut pending = timeline_with_lock(0);
        pending.handle(PolicyInput::StageIdle(Stage::Suspend));
        assert_eq!(pending.handle(PolicyInput::Active), []);
        assert!(!pending.suspend_pending());
    }

    #[test]
    fn wake_turns_the_displays_on_and_rearms() {
        let mut off = displays_off();
        assert_eq!(
            off.handle(PolicyInput::Wake),
            [DisplaysOn, IdleHint(false), RearmAll]
        );
        assert!(!off.displays_off());
        assert_eq!(off.state_name(), "active");
        let mut black_off = black(FadeKind::DisplaysOff);
        assert_eq!(
            black_off.handle(PolicyInput::Wake),
            [CancelFade, DisplaysOn, IdleHint(false), RearmAll]
        );
        assert_eq!(black_off.fading(), None);
        // Displays on: nothing.
        assert_eq!(timeline(0).handle(PolicyInput::Wake), []);
    }

    #[test]
    fn gamepad_activity_wakes_cancels_undims_and_rearms() {
        let mut off = displays_off();
        assert_eq!(
            off.handle(PolicyInput::Gamepad),
            [DisplaysOn, IdleHint(false), RearmAll]
        );
        let mut black_off = black(FadeKind::DisplaysOff);
        assert_eq!(
            black_off.handle(PolicyInput::Gamepad),
            [CancelFade, DisplaysOn, IdleHint(false), RearmAll]
        );
        assert_eq!(
            fading(FadeKind::DisplaysOff).handle(PolicyInput::Gamepad),
            [CancelFade, RearmAll]
        );
        assert_eq!(
            dimmed().handle(PolicyInput::Gamepad),
            [Dim(false), RearmAll]
        );
        // A held black Lock holds.
        assert_eq!(
            black(FadeKind::Lock).handle(PolicyInput::Gamepad),
            [RearmAll]
        );
        let mut pending = timeline(0);
        pending.handle(PolicyInput::SleepBlocked(true));
        pending.handle(PolicyInput::StageIdle(Stage::Suspend));
        assert_eq!(pending.handle(PolicyInput::Gamepad), [RearmAll]);
        assert!(!pending.suspend_pending());
    }

    #[test]
    fn the_gate_cancels_undims_and_rearms() {
        let mut running = fading(FadeKind::DisplaysOff);
        assert_eq!(
            running.handle(PolicyInput::Inhibited(true)),
            [CancelFade, RearmAll]
        );
        assert!(running.inhibited());
        assert_eq!(
            dimmed().handle(PolicyInput::Inhibited(true)),
            [Dim(false), RearmAll]
        );
        // A held black stays.
        assert_eq!(
            black(FadeKind::Lock).handle(PolicyInput::Inhibited(true)),
            [RearmAll]
        );
        let mut pending = timeline(0);
        pending.handle(PolicyInput::SleepBlocked(true));
        pending.handle(PolicyInput::StageIdle(Stage::Suspend));
        assert_eq!(pending.handle(PolicyInput::Inhibited(true)), [RearmAll]);
        assert!(!pending.suspend_pending());
        assert_eq!(pending.handle(PolicyInput::Inhibited(false)), [RearmAll]);
        assert!(!pending.inhibited());
    }

    #[test]
    fn the_lock_coming_up_clears_the_way() {
        assert_eq!(
            fading(FadeKind::Lock).handle(PolicyInput::Locked(true)),
            [CancelFade, HideScreensaver, RearmAll]
        );
        let mut black_lock = black(FadeKind::Lock);
        assert_eq!(
            black_lock.handle(PolicyInput::Locked(true)),
            [CancelFade, HideScreensaver, RearmAll]
        );
        assert_eq!(black_lock.fading(), None);
        assert!(black_lock.locked());
        assert_eq!(
            dimmed().handle(PolicyInput::Locked(true)),
            [Dim(false), HideScreensaver, RearmAll]
        );
        // A held black of the displays going off stays with the displays.
        let mut black_off = black(FadeKind::DisplaysOff);
        assert_eq!(
            black_off.handle(PolicyInput::Locked(true)),
            [HideScreensaver, RearmAll]
        );
        assert_eq!(black_off.fading(), Some(FadeKind::DisplaysOff));
        assert_eq!(black_off.handle(PolicyInput::Locked(false)), [RearmAll]);
        assert!(!black_off.locked());
    }

    #[test]
    fn the_screensaver_undims_and_sets_the_idle_hint() {
        let mut timeline = dimmed();
        assert_eq!(
            timeline.handle(PolicyInput::ScreensaverShown(true)),
            [Dim(false), IdleHint(true)]
        );
        assert_eq!(
            timeline.handle(PolicyInput::ScreensaverShown(false)),
            [IdleHint(false)]
        );
        let mut off = displays_off();
        off.handle(PolicyInput::ScreensaverShown(true));
        assert_eq!(off.handle(PolicyInput::ScreensaverShown(false)), []);
    }

    #[test]
    fn reconfiguring_rearms() {
        let mut timeline = timeline(0);
        timeline.configure(3, true);
        assert_eq!(timeline.handle(PolicyInput::Reconfigured), [RearmAll]);
        assert_eq!(
            timeline.handle(PolicyInput::StageIdle(Stage::Lock)),
            [StartFade(FadeKind::Lock)]
        );
    }

    #[test]
    fn armed_stages_follow_the_gate_the_lock_and_the_timeouts() {
        let open = timeline(0);
        assert_eq!(
            open.armed(&timeouts()),
            [
                (Stage::Dim, 120),
                (Stage::Lock, 240),
                (Stage::DisplaysOff, 300),
                (Stage::Suspend, 900)
            ]
        );
        // A timeout of 0 turns its stage off.
        let mut some = timeouts();
        some.dim = 0;
        some.suspend = 0;
        assert_eq!(
            open.armed(&some),
            [(Stage::Lock, 240), (Stage::DisplaysOff, 300)]
        );
        assert_eq!(open.armed(&Timeouts::default()), []);
        // Gate closed: nothing.
        let mut gated = timeline(0);
        gated.handle(PolicyInput::Inhibited(true));
        assert_eq!(gated.armed(&timeouts()), []);
        // Locked: the locked displays-off stage replaces dim, lock and displays off.
        let mut locked = timeline(0);
        locked.handle(PolicyInput::Locked(true));
        assert_eq!(
            locked.armed(&timeouts()),
            [(Stage::Suspend, 900), (Stage::LockedDisplaysOff, 60)]
        );
        // Locked with locked-displays-off 0: displays off stays armed.
        let mut no_locked_off = timeouts();
        no_locked_off.locked_displays_off = 0;
        assert_eq!(
            locked.armed(&no_locked_off),
            [(Stage::DisplaysOff, 300), (Stage::Suspend, 900)]
        );
        // Locked and gated: nothing.
        locked.handle(PolicyInput::Inhibited(true));
        assert_eq!(locked.armed(&timeouts()), []);
    }

    #[test]
    fn state_names_and_stage_names() {
        assert_eq!(timeline(0).state_name(), "active");
        assert_eq!(dimmed().state_name(), "dimmed");
        assert_eq!(fading(FadeKind::Lock).state_name(), "fading");
        assert_eq!(black(FadeKind::Lock).state_name(), "fading");
        assert_eq!(displays_off().state_name(), "displays-off");
        assert_eq!(black(FadeKind::DisplaysOff).state_name(), "displays-off");
        let names: Vec<_> = [
            Stage::Dim,
            Stage::Lock,
            Stage::DisplaysOff,
            Stage::Suspend,
            Stage::LockedDisplaysOff,
        ]
        .into_iter()
        .map(Stage::name)
        .collect();
        assert_eq!(
            names,
            [
                "dim",
                "lock",
                "displays-off",
                "suspend",
                "locked-displays-off"
            ]
        );
        assert_eq!(timeouts().of(Stage::LockedDisplaysOff), 60);
    }
}
