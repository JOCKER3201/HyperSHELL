// Ported from hyper-shell (Apache-2.0):
//   Modules/PowerMenu/powerMenuModel.js
// See LICENSES/Apache-2.0.txt.
// The grids follow Android's (AOSP android17-qpr2-release, SystemUI res/values-*/config.xml).
//
// PORT: `tap`'s optional `windowMs` is an `Option`; the keys are `Key` (`Key::from_name`); `move` is `move_key`
// (a Rust keyword); `ACTIONS` is a constant of `Action`s.

// The logic of the power menu: its actions, the grid they stand in on each kind of screen, the two-tap confirmation
// and the keyboard's way around the grid. Plain functions, so that they can be tested without a shell.

// How long the second tap may take: Android asks for confirmation within a few seconds, here 3.
pub const CONFIRM_MS: f64 = 3000.0;

/// An action of the menu. `confirm`: needs a second tap within CONFIRM_MS (what cannot be undone: it ends the session
/// or the machine's run). The words are the interface's, in PowerMenuScreen.qml.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Action {
    pub id: &'static str,
    pub icon: &'static str,
    pub confirm: bool,
}

// The actions in their order.
pub const ACTIONS: [Action; 5] = [
    Action {
        id: "poweroff",
        icon: "power_settings_new",
        confirm: true,
    },
    Action {
        id: "reboot",
        icon: "restart_alt",
        confirm: true,
    },
    Action {
        id: "suspend",
        icon: "bedtime",
        confirm: false,
    },
    Action {
        id: "lock",
        icon: "lock",
        confirm: false,
    },
    Action {
        id: "logout",
        icon: "logout",
        confirm: true,
    },
];

pub fn actions() -> Vec<Action> {
    ACTIONS.to_vec()
}

pub fn find(id: &str) -> Option<Action> {
    ACTIONS.iter().find(|action| action.id == id).copied()
}

/// The grid the actions stand in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grid {
    pub columns: i32,
    pub rows: i32,
    pub max_columns: i32,
    pub max_rows: i32,
    pub landscape: bool,
}

// The grid, as Android's power_menu_lite_max_columns and _max_rows in SystemUI's res/values-*/config.xml: 2x4 columns
// by rows by default, 4x2 on a landscape screen, 2x3 on a portrait one that is a large screen (smallest side at least
// 600 dp) and 3x2 on a landscape large screen: the smallest width outranks the orientation. count actions fill it row
// by row, as many columns as there are actions up to the most, and as many rows as they need.
pub fn grid(width_dp: f64, height_dp: f64, smallest_dp: f64, count: i32) -> Grid {
    let landscape = width_dp > height_dp;
    let large = smallest_dp >= 600.0;
    let max_columns = if large {
        if landscape { 3 } else { 2 }
    } else if landscape {
        4
    } else {
        2
    };
    let max_rows = if large {
        if landscape { 2 } else { 3 }
    } else if landscape {
        2
    } else {
        4
    };
    let columns = max_columns.min(count).max(1);
    let rows = max_rows
        .min((f64::from(count) / f64::from(columns)).ceil() as i32)
        .max(1);
    Grid {
        columns,
        rows,
        max_columns,
        max_rows,
        landscape,
    }
}

/// A button's size and the padding around its icon, in dp.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ButtonSize {
    pub size: i32,
    pub padding: i32,
}

// The size of a button in dp: 96, and 64 on a phone in landscape (global_actions_button_size in values-land; sw410dp-land
// brings back 96), with the padding around its icon (global_actions_button_padding 38 and 20).
pub fn button_size(landscape: bool, smallest_dp: f64) -> ButtonSize {
    let small = landscape && smallest_dp < 410.0;
    ButtonSize {
        size: if small { 64 } else { 96 },
        padding: if small { 20 } else { 38 },
    }
}

/// Which button is armed, and when.
#[derive(Debug, Clone, PartialEq)]
pub struct TapState {
    pub armed: String,
    pub at: f64,
}

pub fn idle() -> TapState {
    TapState {
        armed: String::new(),
        at: 0.0,
    }
}

/// What a tap did: the new state and whether the action runs now.
#[derive(Debug, Clone, PartialEq)]
pub struct TapResult {
    pub state: TapState,
    pub run: bool,
}

// A tap on an action. state is {armed, at}; returns the new state and whether the action runs now. An action that needs
// confirmation runs on the second tap of the same button within windowMs; a tap on another button, or a late second
// tap, only arms that button.
pub fn tap(state: Option<&TapState>, id: &str, now: f64, window_ms: Option<f64>) -> TapResult {
    let Some(action) = find(id) else {
        return TapResult {
            state: state.cloned().unwrap_or_else(idle),
            run: false,
        };
    };
    if !action.confirm {
        return TapResult {
            state: idle(),
            run: true,
        };
    }
    let limit = window_ms.unwrap_or(CONFIRM_MS);
    if let Some(state) = state
        && state.armed == id
        && now - state.at <= limit
    {
        return TapResult {
            state: idle(),
            run: true,
        };
    }
    TapResult {
        state: TapState {
            armed: id.to_string(),
            at: now,
        },
        run: false,
    }
}

/// What to run for an action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// A command through loginctl.
    Exec { argv: Vec<String> },
    /// A dispatcher of the compositor (Hyprland's Lua one, which ends its session).
    Dispatch { expression: String },
    /// A request to the lock screen.
    Lock,
}

// What to run for an action: a command through loginctl, a dispatcher of the compositor (Hyprland's Lua one, which
// ends its session) or a request to the lock screen.
pub fn command(id: &str) -> Option<Command> {
    let exec = |verb: &str| {
        Some(Command::Exec {
            argv: vec!["loginctl".to_string(), verb.to_string()],
        })
    };
    match id {
        "poweroff" => exec("poweroff"),
        "reboot" => exec("reboot"),
        "suspend" => exec("suspend"),
        "logout" => Some(Command::Dispatch {
            expression: "hl.dsp.exit()".to_string(),
        }),
        "lock" => Some(Command::Lock),
        _ => None,
    }
}

// A command as one line of text, for the log of a dry run.
pub fn describe(cmd: Option<&Command>) -> String {
    match cmd {
        Some(Command::Exec { argv }) => format!("run {}", argv.join(" ")),
        Some(Command::Dispatch { expression }) => format!("dispatch {expression}"),
        Some(Command::Lock) => "request the lock screen".to_string(),
        None => "nothing".to_string(),
    }
}

/// A key that moves the keyboard focus around the buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Tab,
    Backtab,
    /// Any other key: the focus stays.
    Other,
}

impl Key {
    pub fn from_name(name: &str) -> Self {
        match name {
            "left" => Self::Left,
            "right" => Self::Right,
            "up" => Self::Up,
            "down" => Self::Down,
            "home" => Self::Home,
            "end" => Self::End,
            "tab" => Self::Tab,
            "backtab" => Self::Backtab,
            _ => Self::Other,
        }
    }
}

// The button the keyboard moves to from index in a grid of columns, count buttons in rows of columns. Arrow keys stop
// at the edges; Tab goes on to the next and wraps. Down from a column the last row lacks goes to the last button.
pub fn move_key(index: i32, key: Key, columns: i32, count: i32) -> i32 {
    if count <= 0 {
        return -1;
    }
    let current = if index < 0 { 0 } else { index.min(count - 1) };
    if index < 0 {
        return if key == Key::Backtab { count - 1 } else { 0 };
    }
    match key {
        Key::Left => {
            if current % columns == 0 {
                current
            } else {
                current - 1
            }
        }
        Key::Right => {
            if current % columns == columns - 1 || current + 1 >= count {
                current
            } else {
                current + 1
            }
        }
        Key::Up => {
            if current - columns >= 0 {
                current - columns
            } else {
                current
            }
        }
        Key::Down => {
            if current + columns < count {
                return current + columns;
            }
            if current / columns < (count - 1) / columns {
                count - 1
            } else {
                current
            }
        }
        Key::Home => 0,
        Key::End => count - 1,
        Key::Tab => (current + 1) % count,
        Key::Backtab => (current - 1 + count) % count,
        Key::Other => current,
    }
}

#[cfg(test)]
mod tests {
    use super as power;
    use super::Key;

    fn grid(w: f64, h: f64, count: i32) -> power::Grid {
        power::grid(w, h, w.min(h), count)
    }

    fn go(index: i32, key: &str, columns: i32, count: i32) -> i32 {
        power::move_key(index, Key::from_name(key), columns, count)
    }

    #[test]
    fn default_grid_on_a_phone_in_portrait() {
        // 5 actions in 2 columns need 3 rows of the 4 the grid has.
        assert_eq!(power::grid(360.0, 800.0, 360.0, 5).columns, 2);
        assert_eq!(power::grid(360.0, 800.0, 360.0, 5).rows, 3);
        assert_eq!(power::grid(360.0, 800.0, 360.0, 5).max_rows, 4);
    }

    #[test]
    fn phone_in_landscape_has_four_columns() {
        let g = power::grid(800.0, 360.0, 360.0, 5);
        assert_eq!(g.columns, 4);
        assert_eq!(g.rows, 2);
        assert!(g.landscape);
    }

    #[test]
    fn large_screen_grids() {
        // smallest width 600 dp or more: portrait 2x3, landscape 3x2, whatever the orientation says otherwise.
        let portrait = power::grid(800.0, 1280.0, 800.0, 5);
        assert_eq!(portrait.max_columns, 2);
        assert_eq!(portrait.max_rows, 3);
        assert_eq!(portrait.rows, 3);
        let landscape = power::grid(1280.0, 800.0, 800.0, 5);
        assert_eq!(landscape.max_columns, 3);
        assert_eq!(landscape.max_rows, 2);
        assert_eq!(landscape.columns, 3);
        assert_eq!(landscape.rows, 2);
    }

    #[test]
    fn smallest_width_outranks_orientation() {
        // A wide desktop screen is landscape, but a large screen: 3 columns, not 4.
        assert_eq!(power::grid(1920.0, 1080.0, 1080.0, 5).max_columns, 3);
        assert_eq!(power::grid(1080.0, 1920.0, 1080.0, 5).max_columns, 2);
    }

    #[test]
    fn few_actions_need_fewer_columns_and_rows() {
        let g = power::grid(800.0, 360.0, 360.0, 2);
        assert_eq!(g.columns, 2);
        assert_eq!(g.rows, 1);
        assert_eq!(power::grid(360.0, 800.0, 360.0, 1).columns, 1);
    }

    #[test]
    fn rows_never_pass_the_most() {
        assert_eq!(power::grid(360.0, 800.0, 360.0, 40).rows, 4);
        assert_eq!(power::grid(800.0, 360.0, 360.0, 40).rows, 2);
        // The grid helper of the QML test, as a string.
        let g = grid(360.0, 800.0, 5);
        assert_eq!(format!("{}x{}", g.columns, g.rows), "2x3");
    }

    #[test]
    fn button_size() {
        assert_eq!(power::button_size(false, 360.0).size, 96);
        assert_eq!(power::button_size(false, 360.0).padding, 38);
        // A phone in landscape.
        assert_eq!(power::button_size(true, 360.0).size, 64);
        assert_eq!(power::button_size(true, 360.0).padding, 20);
        // sw410dp-land and larger bring back 96.
        assert_eq!(power::button_size(true, 411.0).size, 96);
        assert_eq!(power::button_size(true, 800.0).size, 96);
    }

    #[test]
    fn actions_in_order() {
        let ids: Vec<&str> = power::actions().iter().map(|action| action.id).collect();
        assert_eq!(ids, ["poweroff", "reboot", "suspend", "lock", "logout"]);
        let confirming: Vec<&str> = power::actions()
            .iter()
            .filter(|action| action.confirm)
            .map(|action| action.id)
            .collect();
        assert_eq!(confirming, ["poweroff", "reboot", "logout"]);
    }

    #[test]
    fn actions_are_a_copy() {
        let mut list = power::actions();
        list[0].id = "x";
        assert_eq!(power::actions()[0].id, "poweroff");
    }

    fn tap(state: &power::TapState, id: &str, now: f64) -> power::TapResult {
        power::tap(Some(state), id, now, None)
    }

    #[test]
    fn first_tap_on_power_off_only_arms() {
        let result = tap(&power::idle(), "poweroff", 1000.0);
        assert!(!result.run);
        assert_eq!(result.state.armed, "poweroff");
    }

    #[test]
    fn second_tap_within_three_seconds_runs() {
        let first = tap(&power::idle(), "poweroff", 1000.0);
        let second = tap(&first.state, "poweroff", 3999.0);
        assert!(second.run);
        assert_eq!(second.state.armed, "");
        // On the dot of 3 s it still counts.
        assert!(tap(&first.state, "poweroff", 4000.0).run);
    }

    #[test]
    fn late_second_tap_arms_again() {
        let first = tap(&power::idle(), "reboot", 1000.0);
        let late = tap(&first.state, "reboot", 4001.0);
        assert!(!late.run);
        assert_eq!(late.state.armed, "reboot");
        assert_eq!(late.state.at, 4001.0);
    }

    #[test]
    fn tap_on_another_button_moves_the_arming() {
        let first = tap(&power::idle(), "poweroff", 1000.0);
        let other = tap(&first.state, "logout", 1500.0);
        assert!(!other.run);
        assert_eq!(other.state.armed, "logout");
        // The first one is no longer armed: its next tap only arms it.
        assert!(!tap(&other.state, "poweroff", 1600.0).run);
    }

    #[test]
    fn actions_without_confirmation_run_at_once() {
        assert!(tap(&power::idle(), "suspend", 0.0).run);
        assert!(tap(&power::idle(), "lock", 0.0).run);
        // And they disarm what was armed.
        let armed = tap(&power::idle(), "poweroff", 0.0).state;
        assert_eq!(tap(&armed, "lock", 10.0).state.armed, "");
    }

    #[test]
    fn unknown_action_does_nothing() {
        assert!(!tap(&power::idle(), "format", 0.0).run);
    }

    #[test]
    fn commands() {
        let exec = |verb: &str| {
            Some(power::Command::Exec {
                argv: vec!["loginctl".to_string(), verb.to_string()],
            })
        };
        assert_eq!(power::command("poweroff"), exec("poweroff"));
        assert_eq!(power::command("reboot"), exec("reboot"));
        assert_eq!(power::command("suspend"), exec("suspend"));
        assert_eq!(
            power::command("logout"),
            Some(power::Command::Dispatch {
                expression: "hl.dsp.exit()".to_string()
            })
        );
        assert_eq!(power::command("lock"), Some(power::Command::Lock));
        assert_eq!(power::command("nothing"), None);
    }

    #[test]
    fn describe_for_the_dry_run_log() {
        assert_eq!(
            power::describe(power::command("poweroff").as_ref()),
            "run loginctl poweroff"
        );
        assert_eq!(
            power::describe(power::command("logout").as_ref()),
            "dispatch hl.dsp.exit()"
        );
        assert_eq!(
            power::describe(power::command("lock").as_ref()),
            "request the lock screen"
        );
        assert_eq!(power::describe(None), "nothing");
    }

    #[test]
    fn arrow_keys_stay_in_the_grid() {
        // 5 buttons in 2 columns: rows (0 1) (2 3) (4).
        assert_eq!(go(0, "right", 2, 5), 1);
        assert_eq!(go(1, "right", 2, 5), 1);
        assert_eq!(go(0, "left", 2, 5), 0);
        assert_eq!(go(0, "down", 2, 5), 2);
        assert_eq!(go(2, "up", 2, 5), 0);
        assert_eq!(go(0, "up", 2, 5), 0);
        assert_eq!(go(3, "down", 2, 5), 4);
        assert_eq!(go(4, "down", 2, 5), 4);
        assert_eq!(go(1, "down", 2, 5), 3);
    }

    #[test]
    fn down_from_a_column_the_last_row_lacks() {
        // 5 buttons in 4 columns: rows (0 1 2 3) (4).
        assert_eq!(go(2, "down", 4, 5), 4);
        assert_eq!(go(0, "down", 4, 5), 4);
        assert_eq!(go(4, "up", 4, 5), 0);
    }

    #[test]
    fn tab_wraps() {
        assert_eq!(go(4, "tab", 2, 5), 0);
        assert_eq!(go(0, "backtab", 2, 5), 4);
        assert_eq!(go(1, "tab", 2, 5), 2);
    }

    #[test]
    fn first_key_starts_at_the_first_button() {
        assert_eq!(go(-1, "down", 2, 5), 0);
        assert_eq!(go(-1, "backtab", 2, 5), 4);
        assert_eq!(go(-1, "right", 2, 0), -1);
    }

    #[test]
    fn home_and_end() {
        assert_eq!(go(3, "home", 2, 5), 0);
        assert_eq!(go(1, "end", 2, 5), 4);
    }
}
