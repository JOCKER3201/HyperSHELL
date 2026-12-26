// Ported from hyper-shell (Apache-2.0):
//   Modules/Recents/Recents.qml
// See LICENSES/Apache-2.0.txt.
//
// The overview follows Android's recents with desktop windowing (Launcher3's RecentsView, DesktopTaskView, AOSP
// android17-qpr2-release) as the QML files describe them.
//
// PORT: one `RecentsWindow` per screen over `hypertk::per_screen` (none headless); a screen whose window cannot be made
// is logged (`{screen}: {error}`) and the others go on. `pendingDesks` is a map by output of `PendingDesk`s (their
// `screen` `None`); `workspaceList` comes from the Hyprland adapter's `workspaces` (`{id, name, monitor}`, the monitor
// "" for none). The IPC functions are public methods that answer as the QML's do; `register_ipc` only adapts them.
// The played drag's `Timer` keeps the window it plays on (a weak handle) as the QML's `playedDrag.target` does.
// `Workspace` and `WorkspaceRules` are made with the module (docs/SHELL-P3.md section 9).
//
// Owner: p3-recents.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::js;
use hyper_shell_logic::recents::recents_layout::{self, PendingDesk, Side, Workspace};
use hypertk::{Instantiator, IpcHandler, IpcServer, IpcType, IpcValue, Memo, Prop, Screen, Timer};
use serde_json::{Value, json};

use crate::context::Shell;
use crate::core::now_ms;
use crate::core::workspace_rules::WorkspaceRules;
use crate::home::played_key::keysym_of;
use crate::ipc::js_json;
use crate::recents::overview_gesture::OverviewGesture;
use crate::recents::recents_window::{RecentsOverview, RecentsWindow};
use crate::recents::thumbnails::Thumbnails;
use crate::shell::Module;

/// The IPC target (`qs ipc call recents ...`).
pub const IPC_TARGET: &str = "recents";

/// The key names `recents key` takes (Recents.qml `keyNames`), in the QML's order.
pub const KEY_NAMES: [&str; 7] = [
    "left", "right", "tab", "backtab", "enter", "delete", "escape",
];

/// How long `recents hold` waits before it moves the finger (the long press is 400 ms), ms.
pub const HOLD_DELAY_MS: f64 = 500.0;

/// The played drag's step, ms (`playedDrag.interval`).
pub const PLAYER_STEP_MS: u64 = 16;

/// The answer of a dev function without `HYPER_SHELL_DEV=1`.
const NOT_DEV: &str = "HYPER_SHELL_DEV is not set";

/// The answer without an open window.
const CLOSED: &str = "recents is closed";

/// A screen's window, or none when it could not be made.
#[derive(Clone)]
struct RecentsSlot(Option<Rc<RecentsWindow>>);

impl PartialEq for RecentsSlot {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

impl hypertk::Dispose for RecentsSlot {
    fn dispose(&self) {
        if let Some(window) = &self.0 {
            window.close();
        }
    }
}

/// The drag the dev hooks `recents drag` and `recents hold` play: from (x, y) by (dx, dy) in steps of 16 ms, starting
/// at `start` (ms, `core::now_ms`), on the open window (Recents.qml's `playedDrag`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayedDrag {
    pub x: f64,
    pub y: f64,
    pub dx: f64,
    pub dy: f64,
    pub steps: i64,
    pub step: i64,
    pub start: f64,
}

/// The overview (`Recents.qml`): a `RecentsWindow` on every screen (none headless), the desks made with the add-desk
/// buttons that have no workspace yet (per output, oldest first), the workspace rules and the window pictures they
/// share, and the IPC target `recents`.
pub struct Recents {
    /// `pendingDesks`: per output `[{key, token, id}]` (`PendingDesk` with `screen` `None`).
    pub pending_desks: Prop<BTreeMap<String, Vec<PendingDesk>>>,
    /// `nextDeskToken` (starts at 1).
    pub next_desk_token: Prop<i64>,
    /// `workspaceList`: Hyprland's workspaces on every monitor, `{id, name, monitor}`.
    pub workspace_list: Memo<Vec<Workspace>>,
    /// `resolvedDesks`: the pending desks with the numbers they have now (`Layout.resolvePending`), per output.
    pub resolved_desks: Memo<BTreeMap<String, Vec<PendingDesk>>>,
    /// `WorkspaceRules`, made with the module.
    pub workspace_rules: Rc<WorkspaceRules>,
    /// The swipe gesture navigation shares with the overview (the context's).
    pub overview: Rc<OverviewGesture>,
    /// The windows' live pictures.
    pub thumbnails: Rc<Thumbnails>,
    /// `dev`: `HYPER_SHELL_DEV=1`.
    pub dev: bool,
    shell: Shell,
    windows: RefCell<Option<Instantiator<RecentsSlot, Screen>>>,
    played: RefCell<Option<PlayedDrag>>,
    player: RefCell<Option<Timer>>,
    ipc: RefCell<Option<IpcHandler>>,
    /// `playedDrag.target`.
    played_target: RefCell<Weak<RecentsOverview>>,
    /// Overviews of headless tests, standing in for windows.
    #[cfg(test)]
    test_overviews: RefCell<Vec<Rc<RecentsOverview>>>,
}

impl Recents {
    /// The module (the shell's module list calls it for "Recents" with the context's `OverviewGesture`): its
    /// `WorkspaceRules` (`WorkspaceRules::new(hooks.in_hyprland, &services.hyprland, hooks.hyprctl, loop)`), its
    /// `Thumbnails`, its windows (none headless) and its IPC target on `shell.ipc` when there is one.
    pub fn new(
        shell: &Shell,
        overview: &Rc<OverviewGesture>,
    ) -> Result<Rc<Recents>, hypertk::Error> {
        Recents::create(shell, overview, Thumbnails::new(shell))
    }

    /// The module with the pictures of a test.
    #[cfg(test)]
    pub(crate) fn with_thumbnails(
        shell: &Shell,
        overview: &Rc<OverviewGesture>,
        thumbnails: Rc<Thumbnails>,
    ) -> Rc<Recents> {
        Recents::create(shell, overview, thumbnails).expect("a headless module")
    }

    fn create(
        shell: &Shell,
        overview: &Rc<OverviewGesture>,
        thumbnails: Rc<Thumbnails>,
    ) -> Result<Rc<Recents>, hypertk::Error> {
        let event_loop = shell.app.as_ref().map(hypertk::App::event_loop);
        let workspace_rules = WorkspaceRules::new(
            shell.hooks.in_hyprland,
            &shell.services.hyprland,
            shell.hooks.hyprctl.clone(),
            event_loop.as_ref(),
        );
        let pending_desks: Prop<BTreeMap<String, Vec<PendingDesk>>> = Prop::new(BTreeMap::new());
        // Hyprland's workspaces, on every monitor: they all share one numbering.
        let workspace_list = {
            let hyprland = shell.services.hyprland.clone();
            Memo::<Vec<Workspace>>::new(move || {
                hyprland.workspaces.with(|workspaces| {
                    workspaces
                        .iter()
                        .map(|ws| Workspace {
                            id: ws.id,
                            name: Some(ws.name.clone()),
                            monitor: Some(ws.monitor.clone()),
                        })
                        .collect()
                })
            })
        };
        // The same desks with the numbers they have now: per output, in token order.
        let resolved_desks = {
            let (pending_desks, workspace_list, rules) = (
                pending_desks.clone(),
                workspace_list.clone(),
                workspace_rules.clone(),
            );
            Memo::new(move || {
                let mut entries: Vec<PendingDesk> = pending_desks.with(|all| {
                    all.iter()
                        .flat_map(|(screen, list)| {
                            list.iter().map(move |entry| PendingDesk {
                                screen: Some(screen.clone()),
                                ..entry.clone()
                            })
                        })
                        .collect()
                });
                entries.sort_by_key(|entry| entry.token);
                let range_of = |screen: Option<&str>| screen.and_then(|screen| rules.range(screen));
                let mut resolved: BTreeMap<String, Vec<PendingDesk>> = BTreeMap::new();
                for entry in recents_layout::resolve_pending(
                    &workspace_list.get(),
                    &entries,
                    Some(&range_of),
                ) {
                    resolved
                        .entry(entry.screen.clone().unwrap_or_default())
                        .or_default()
                        .push(entry);
                }
                resolved
            })
        };
        let recents = Rc::new(Recents {
            pending_desks,
            next_desk_token: Prop::new(1),
            workspace_list,
            resolved_desks,
            workspace_rules,
            overview: overview.clone(),
            thumbnails,
            dev: shell.hooks.dev,
            shell: shell.clone(),
            windows: RefCell::new(None),
            played: RefCell::new(None),
            player: RefCell::new(None),
            ipc: RefCell::new(None),
            played_target: RefCell::new(Weak::new()),
            #[cfg(test)]
            test_overviews: RefCell::new(Vec::new()),
        });
        // The windows first (the tiles must not outlive the profile they are laid out by).
        if shell.app.is_some() {
            let (creator, store) = (shell.clone(), Rc::downgrade(&recents));
            let windows = hypertk::per_screen(shell.app(), move |screen| {
                let Some(store) = store.upgrade() else {
                    return RecentsSlot(None);
                };
                match RecentsWindow::new(&creator, &store, screen) {
                    Ok(window) => RecentsSlot(Some(window)),
                    Err(error) => {
                        log::warn!("{}: {error}", screen.name());
                        RecentsSlot(None)
                    }
                }
            });
            *recents.windows.borrow_mut() = Some(windows);
        }
        // The played drag.
        let player = Timer::with_interval(Duration::from_millis(PLAYER_STEP_MS));
        player.repeat.set(true);
        {
            let weak = Rc::downgrade(&recents);
            player
                .triggered
                .connect(move |()| {
                    if let Some(recents) = weak.upgrade() {
                        recents.play_step();
                    }
                })
                .detach();
        }
        *recents.player.borrow_mut() = Some(player);
        if let Some(server) = shell.ipc.as_ref() {
            let handler = recents.register_ipc(server);
            *recents.ipc.borrow_mut() = Some(handler);
        }
        Ok(recents)
    }

    /// The windows, in the screens' order.
    pub fn windows(&self) -> Vec<Rc<RecentsWindow>> {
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

    /// `openWindow`: the window of the screen the overview is open on, `None` when closed.
    pub fn open_window(&self) -> Option<Rc<RecentsWindow>> {
        self.windows()
            .into_iter()
            .find(|window| window.overview.open.get())
    }

    /// The overview of the open window (the windows' contents, and in tests the headless ones).
    fn open_overview(&self) -> Option<Rc<RecentsOverview>> {
        if let Some(window) = self.open_window() {
            return Some(window.overview.clone());
        }
        #[cfg(test)]
        if let Some(overview) = self
            .test_overviews
            .borrow()
            .iter()
            .find(|overview| overview.open.get())
        {
            return Some(overview.clone());
        }
        None
    }

    /// An overview of a headless test, standing in for a screen's window.
    #[cfg(test)]
    pub(crate) fn add_test_overview(&self, overview: Rc<RecentsOverview>) {
        self.test_overviews.borrow_mut().push(overview);
    }

    /// `addDesk(screen, id)`: a desk on `screen` that will be workspace `id`; its key (`new:<token>`).
    pub fn add_desk(&self, screen: &str, id: i64) -> String {
        let token = self.next_desk_token.get_untracked();
        self.next_desk_token.set(token + 1);
        let key = format!("new:{token}");
        let mut desks = self.pending_desks.get_untracked();
        desks
            .entry(screen.to_owned())
            .or_default()
            .push(PendingDesk {
                key: key.clone(),
                token,
                id,
                screen: None,
            });
        self.pending_desks.set(desks);
        key
    }

    /// `removeDesk(screen, key)`.
    pub fn remove_desk(&self, screen: &str, key: &str) {
        let mut desks = self.pending_desks.get_untracked();
        let Some(list) = desks.get_mut(screen) else {
            return;
        };
        if !list.iter().any(|entry| entry.key == key) {
            return;
        }
        list.retain(|entry| entry.key != key);
        self.pending_desks.set(desks);
    }

    /// `keepDeskNumber(screen, key, id)`.
    pub fn keep_desk_number(&self, screen: &str, key: &str, id: i64) {
        let mut desks = self.pending_desks.get_untracked();
        let Some(list) = desks.get_mut(screen) else {
            return;
        };
        if !list.iter().any(|entry| entry.key == key && entry.id != id) {
            return;
        }
        for entry in list.iter_mut().filter(|entry| entry.key == key) {
            entry.id = id;
        }
        self.pending_desks.set(desks);
    }

    /// `clearDesks(screen)`.
    pub fn clear_desks(&self, screen: &str) {
        let mut desks = self.pending_desks.get_untracked();
        match desks.get_mut(screen) {
            Some(list) if !list.is_empty() => list.clear(),
            _ => return,
        }
        self.pending_desks.set(desks);
    }

    /// `allPending()`: every screen's resolved desks together.
    #[allow(
        dead_code,
        reason = "Recents.qml's allPending(); the windows read the same through their own memo"
    )]
    pub fn all_pending(&self) -> Vec<PendingDesk> {
        self.resolved_desks
            .with(|all| all.values().flatten().cloned().collect())
    }

    /// Registers the target `recents` (`key`, `drag`, `hold`, `add`, `state`).
    pub fn register_ipc(self: &Rc<Self>, server: &IpcServer) -> IpcHandler {
        let handler = IpcHandler::new(server, IPC_TARGET);
        let text = |args: &[IpcValue], index: usize| match args.get(index) {
            Some(IpcValue::String(text)) => text.clone(),
            _ => String::new(),
        };
        let real = |args: &[IpcValue], index: usize| match args.get(index) {
            Some(IpcValue::Real(value)) => *value,
            Some(IpcValue::Int(value)) => *value as f64,
            _ => 0.0,
        };
        let int = |args: &[IpcValue], index: usize| match args.get(index) {
            Some(IpcValue::Int(value)) => *value,
            Some(IpcValue::Real(value)) => *value as i64,
            _ => 0,
        };
        let weak = Rc::downgrade(self);
        handler.function(
            "key",
            &[("name", IpcType::String)],
            IpcType::String,
            move |args| {
                IpcValue::String(
                    weak.upgrade()
                        .map_or_else(String::new, |recents| recents.key(&text(args, 0))),
                )
            },
        );
        let drag_params: [(&str, IpcType); 5] = [
            ("x", IpcType::Real),
            ("y", IpcType::Real),
            ("dx", IpcType::Real),
            ("dy", IpcType::Real),
            ("ms", IpcType::Int),
        ];
        let weak = Rc::downgrade(self);
        handler.function("drag", &drag_params, IpcType::String, move |args| {
            IpcValue::String(weak.upgrade().map_or_else(String::new, |recents| {
                recents.drag(
                    real(args, 0),
                    real(args, 1),
                    real(args, 2),
                    real(args, 3),
                    int(args, 4),
                )
            }))
        });
        let weak = Rc::downgrade(self);
        handler.function("hold", &drag_params, IpcType::String, move |args| {
            IpcValue::String(weak.upgrade().map_or_else(String::new, |recents| {
                recents.hold(
                    real(args, 0),
                    real(args, 1),
                    real(args, 2),
                    real(args, 3),
                    int(args, 4),
                )
            }))
        });
        let weak = Rc::downgrade(self);
        handler.function(
            "add",
            &[("side", IpcType::String)],
            IpcType::String,
            move |args| {
                IpcValue::String(
                    weak.upgrade()
                        .map_or_else(String::new, |recents| recents.add(&text(args, 0))),
                )
            },
        );
        let weak = Rc::downgrade(self);
        handler.function("state", &[], IpcType::String, move |_| {
            IpcValue::String(
                weak.upgrade()
                    .map_or_else(String::new, |recents| recents.state_json()),
            )
        });
        handler
    }

    /// The dev functions' refusals: `Err(answer)` without `HYPER_SHELL_DEV=1` or an open window.
    fn dev_window(&self) -> Result<Rc<RecentsOverview>, String> {
        if !self.dev {
            return Err(NOT_DEV.to_owned());
        }
        self.open_overview().ok_or_else(|| CLOSED.to_owned())
    }

    /// `key(name)` (dev).
    pub fn key(&self, name: &str) -> String {
        let overview = match self.dev_window() {
            Ok(overview) => overview,
            Err(answer) => return answer,
        };
        let Some(keysym) = KEY_NAMES.contains(&name).then(|| keysym_of(name)).flatten() else {
            return format!("unknown key {name}");
        };
        overview.press_key(keysym);
        "ok".to_owned()
    }

    /// Starts a played drag on `overview` (both `drag` and `hold`).
    fn play(&self, overview: &Rc<RecentsOverview>, drag: PlayedDrag) {
        if let Some(player) = self.player.borrow().as_ref() {
            player.stop();
        }
        *self.played_target.borrow_mut() = Rc::downgrade(overview);
        *self.played.borrow_mut() = Some(drag);
    }

    /// `playedDrag.restart()`.
    fn restart_player(&self) {
        if let Some(player) = self.player.borrow().as_ref() {
            player.restart();
        }
    }

    /// `playedDrag.onTriggered`.
    fn play_step(&self) {
        let Some(target) = self.played_target.borrow().upgrade() else {
            if let Some(player) = self.player.borrow().as_ref() {
                player.stop();
            }
            return;
        };
        let now = now_ms();
        let step = {
            let mut played = self.played.borrow_mut();
            let Some(drag) = played.as_mut() else {
                return;
            };
            if now < drag.start {
                return;
            }
            drag.step += 1;
            drag.clone()
        };
        let f = (step.step as f64 / step.steps as f64).min(1.0);
        if f < 1.0 {
            target.pointer_move(step.x + step.dx * f, step.y + step.dy * f, now);
        } else {
            if let Some(player) = self.player.borrow().as_ref() {
                player.stop();
            }
            target.pointer_move(step.x + step.dx, step.y + step.dy, now);
            target.pointer_release(step.x + step.dx, step.y + step.dy, now);
        }
    }

    /// `drag(x, y, dx, dy, ms)` (dev): window coordinates of the open overview; no movement is a tap.
    pub fn drag(&self, x: f64, y: f64, dx: f64, dy: f64, ms: i64) -> String {
        let overview = match self.dev_window() {
            Ok(overview) => overview,
            Err(answer) => return answer,
        };
        let start = now_ms();
        self.play(
            &overview,
            PlayedDrag {
                x,
                y,
                dx,
                dy,
                steps: steps_of(ms),
                step: 0,
                start,
            },
        );
        overview.pointer_press(x, y, start, true);
        if dx == 0.0 && dy == 0.0 {
            overview.pointer_release(x, y, start + ms.max(1) as f64);
            return "ok".to_owned();
        }
        self.restart_player();
        "ok".to_owned()
    }

    /// `hold(x, y, dx, dy, ms)` (dev): a press held past the long press, then moved and lifted.
    pub fn hold(&self, x: f64, y: f64, dx: f64, dy: f64, ms: i64) -> String {
        let overview = match self.dev_window() {
            Ok(overview) => overview,
            Err(answer) => return answer,
        };
        let now = now_ms();
        self.play(
            &overview,
            PlayedDrag {
                x,
                y,
                dx,
                dy,
                steps: steps_of(ms),
                step: 0,
                // The long press is 400 ms: the movement starts after it.
                start: now + HOLD_DELAY_MS,
            },
        );
        overview.pointer_press(x, y, now, true);
        self.restart_player();
        "ok".to_owned()
    }

    /// `add(side)` (dev): the add-desk button at that end ("left", anything else right).
    pub fn add(&self, side: &str) -> String {
        let overview = match self.dev_window() {
            Ok(overview) => overview,
            Err(answer) => return answer,
        };
        overview.add_desk(if side == "left" {
            Side::Left
        } else {
            Side::Right
        });
        "ok".to_owned()
    }

    /// `state()` (dev): "closed", or `JSON.stringify({screen, large, phase, desks: [{key, name, current, windows}],
    /// tiles, focus, scroll, maxScroll})`.
    pub fn state_json(&self) -> String {
        if !self.dev {
            return NOT_DEV.to_owned();
        }
        let Some(window) = self.open_overview() else {
            return "closed".to_owned();
        };
        let result = window.result.get();
        let desks: Vec<Value> = window
            .desks
            .get()
            .iter()
            .map(|desk| {
                json!({
                    "key": desk.desk.key,
                    "name": desk.desk.name,
                    "current": desk.desk.current,
                    "windows": desk
                        .windows
                        .iter()
                        .map(|w| if w.title.is_empty() { w.window.address.clone() } else { w.title.clone() })
                        .collect::<Vec<_>>(),
                })
            })
            .collect();
        let round = |value: f64| js::round(value) as i64;
        let tiles: Vec<Value> = result
            .tiles
            .iter()
            .map(|t| json!([round(t.x), round(t.y), round(t.width), round(t.height)]))
            .collect();
        js_json(&json!({
            "screen": window.screen_name,
            "large": result.large,
            "phase": window.phase.get().name(),
            "desks": desks,
            "tiles": tiles,
            "focus": window.focus_index.get(),
            "scroll": round(window.scroll_value.get()),
            "maxScroll": round(result.max_scroll),
        }))
    }

    /// The played drag under way (tests).
    #[cfg(test)]
    fn played(&self) -> Option<PlayedDrag> {
        self.played.borrow().clone()
    }

    /// The shell this module belongs to.
    #[allow(
        dead_code,
        reason = "the module keeps its context as the QML module keeps its scope"
    )]
    fn shell(&self) -> &Shell {
        &self.shell
    }
}

/// `Math.max(1, Math.round(ms / 16))`.
pub fn steps_of(ms: i64) -> i64 {
    (js::round(ms as f64 / PLAYER_STEP_MS as f64) as i64).max(1)
}

impl Module for Recents {
    fn close(&self) {
        if let Some(player) = self.player.borrow().as_ref() {
            player.stop();
        }
        let windows = self.windows.borrow_mut().take();
        drop(windows);
        self.ipc.borrow_mut().take();
    }
}

#[cfg(test)]
mod tests;
