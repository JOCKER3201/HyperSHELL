// Ported from hyper-shell (Apache-2.0):
//   Modules/PowerMenu/PowerMenuScreen.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the window is a `LayerWindow` (overlay layer, all anchors, exclusive zone -1, keyboard exclusive while wanted
// else none, namespace `hyper-shell:power-menu`, transparent), made while wanted or fading (LazyLoader). The Column of
// Rows of the Repeaters is laid out here: one button per action, placed by `grid` (rows of `columns`, a short last row
// centred). The card's `layer.effect: MultiEffect` shadow is a `MultiEffect` item around the card. The MouseAreas are
// a `TapHandler` on the scrim (`onClicked`) and an exclusive `PointHandler` on an item filling the card under the
// buttons (taps on the card stay on it). `Date.now()` is the system clock in ms.
//
// Owner: p2-osd-power-tray-dialogs.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hyper_shell_logic::power_menu::power_menu_model::{
    self, Action, ButtonSize, Grid, Key, TapState,
};
use hypertk::anim::Easing;
use hypertk::core::geom::{Color, Size};
use hypertk::input::{KeyEvent, Keysym};
use hypertk::{
    Anchors, Anim, Behavior, Item, KeyboardInteractivity, Layer, LayerWindow, LayerWindowOptions,
    Memo, MultiEffect, PointHandler, Prop, Rectangle, Screen, Subscription, TapHandler, Timer,
};

use crate::context::Shell;
use crate::core::screen_profile::{ScreenInfo, ScreenProfile};
use crate::core::theme::Theme;
use crate::power_menu::power_menu::PowerMenu;
use crate::power_menu::power_menu_button::PowerMenuButton;

/// The namespace of the power menu's windows.
pub const NAMESPACE: &str = "hyper-shell:power-menu";

/// `labels`: an action's name.
pub fn label_of(id: &str) -> &'static str {
    match id {
        "poweroff" => "Power off",
        "reboot" => "Restart",
        "suspend" => "Suspend",
        "lock" => "Lock",
        "logout" => "Log out",
        _ => "",
    }
}

/// `armedLabels`: what an armed button says the next tap does ("" for the actions without confirmation).
pub fn armed_label_of(id: &str) -> &'static str {
    match id {
        "poweroff" => "Tap again to power off",
        "reboot" => "Tap again to restart",
        "logout" => "Tap again to log out",
        _ => "",
    }
}

/// `Date.now()`.
fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |since| since.as_secs_f64() * 1000.0)
}

/// The power menu on one screen (made by `PowerMenu` for every screen).
pub struct PowerMenuScreen {
    pub profile: Rc<ScreenProfile>,
    /// `wanted`.
    pub wanted: Memo<bool>,
    /// `appear`: 0 to 1 (200 ms in, 140 ms out, OutCubic).
    pub appear: Prop<f64>,
    /// `actions`.
    pub actions: Vec<Action>,
    /// `grid`.
    pub grid: Memo<Grid>,
    /// `sizes`.
    pub sizes: Memo<ButtonSize>,
    /// `tapState`.
    pub tap_state: Prop<TapState>,
    /// `currentIndex`.
    pub current_index: Prop<i32>,
    /// `keyboardActive`.
    pub keyboard_active: Prop<bool>,
    shell: Shell,
    menu: Weak<PowerMenu>,
    screen_name: String,
    appear_behavior: Behavior,
    confirm_timer: Timer,
    /// `wanted || appear > 0`: the LazyLoader's `active` (kept: its change makes or closes the window).
    active: RefCell<Option<Memo<bool>>>,
    window: RefCell<Option<MenuWindow>>,
    subscriptions: RefCell<Vec<Subscription>>,
}

/// The window and what fills it (the LazyLoader's item).
#[allow(
    dead_code,
    reason = "the QML file's properties (docs/SHELL.md section 22), read by its tests; the children live as long as it"
)]
struct MenuWindow {
    window: LayerWindow,
    content: Rc<MenuContent>,
}

impl PowerMenuScreen {
    pub fn new(
        shell: &Shell,
        screen: &Screen,
        menu: &Rc<PowerMenu>,
    ) -> Result<Rc<PowerMenuScreen>, hypertk::Error> {
        let profile = ScreenProfile::new(shell, ScreenInfo::from_screen(screen));
        Ok(PowerMenuScreen::with_profile(shell, profile, menu))
    }

    /// The menu on the screen of a profile.
    pub(crate) fn with_profile(
        shell: &Shell,
        profile: Rc<ScreenProfile>,
        menu: &Rc<PowerMenu>,
    ) -> Rc<PowerMenuScreen> {
        let screen_name = profile.screen.name.clone();
        let wanted = {
            let (state, name) = (shell.shell_state.clone(), screen_name.clone());
            Memo::new(move || state.power_menu_screen.with(|screen| *screen == name))
        };
        let appear = Prop::new(if wanted.get_untracked() { 1.0 } else { 0.0 });
        let appear_behavior = appear.behavior(Anim::duration_ms(200).easing(Easing::OutCubic));
        let actions = power_menu_model::actions();
        let grid = {
            let (profile, count) = (profile.clone(), actions.len() as i32);
            Memo::new(move || {
                let metrics = profile.metrics.get();
                power_menu_model::grid(
                    metrics.width_dp,
                    metrics.height_dp,
                    metrics.smallest_dp,
                    count,
                )
            })
        };
        let sizes = {
            let (profile, grid) = (profile.clone(), grid.clone());
            Memo::new(move || {
                power_menu_model::button_size(
                    grid.get().landscape,
                    profile.metrics.get().smallest_dp,
                )
            })
        };
        let tap_state = Prop::new(power_menu_model::idle());
        let confirm_timer =
            Timer::with_interval(Duration::from_millis(power_menu_model::CONFIRM_MS as u64));
        {
            let tap_state = tap_state.clone();
            confirm_timer
                .triggered
                .connect(move |_| tap_state.set(power_menu_model::idle()))
                .detach();
        }
        let screen = Rc::new(PowerMenuScreen {
            profile,
            wanted,
            appear,
            actions,
            grid,
            sizes,
            tap_state,
            current_index: Prop::new(-1),
            keyboard_active: Prop::new(false),
            shell: shell.clone(),
            menu: Rc::downgrade(menu),
            screen_name,
            appear_behavior,
            confirm_timer,
            active: RefCell::new(None),
            window: RefCell::new(None),
            subscriptions: RefCell::new(Vec::new()),
        });
        let mut subscriptions = Vec::new();
        {
            let weak = Rc::downgrade(&screen);
            subscriptions.push(screen.wanted.on_change(move |&wanted| {
                let Some(screen) = weak.upgrade() else {
                    return;
                };
                hypertk::batch(|| {
                    screen.tap_state.set(power_menu_model::idle());
                    screen.current_index.set(-1);
                    screen.keyboard_active.set(false);
                    screen.confirm_timer.stop();
                    screen.appear_behavior.set_anim(
                        Anim::duration_ms(if wanted { 200 } else { 140 }).easing(Easing::OutCubic),
                    );
                    screen.appear.set(if wanted { 1.0 } else { 0.0 });
                });
            }));
        }
        // The window exists only while the menu is up (or fading), so that nothing of it is built on idle screens.
        let active = {
            let (wanted, appear) = (screen.wanted.clone(), screen.appear.clone());
            Memo::new(move || wanted.get() || appear.get() > 0.0)
        };
        {
            let weak = Rc::downgrade(&screen);
            subscriptions.push(active.on_change(move |&active| {
                if let Some(screen) = weak.upgrade() {
                    screen.set_window(active);
                }
            }));
        }
        if active.get_untracked() {
            screen.set_window(true);
        }
        *screen.active.borrow_mut() = Some(active);
        screen.subscriptions.borrow_mut().extend(subscriptions);
        screen
    }

    /// `close()`.
    pub fn close_menu(&self) {
        let state = &self.shell.shell_state;
        if state.power_menu_screen.get_untracked() == self.screen_name {
            state.power_menu_screen.set(String::new());
        }
    }

    /// `activate(id)`.
    pub fn activate(&self, id: &str) {
        self.activate_at(id, now_ms());
    }

    /// `activate(id)` at a time (ms).
    fn activate_at(&self, id: &str, now: f64) {
        let result = power_menu_model::tap(Some(&self.tap_state.get_untracked()), id, now, None);
        self.tap_state.set(result.state);
        if result.run {
            self.confirm_timer.stop();
            if let Some(menu) = self.menu.upgrade() {
                menu.run(id);
            }
        } else {
            self.confirm_timer.restart();
        }
    }

    /// The window's `Keys.onPressed`: true when the key was the menu's.
    pub fn handle_key(&self, event: &KeyEvent) -> bool {
        if !hypertk::focus::is_press(event) {
            return false;
        }
        let shift = event.modifiers.shift();
        let key = match event.keysym {
            Keysym::LEFT => Some(Key::Left),
            Keysym::RIGHT => Some(Key::Right),
            Keysym::UP => Some(Key::Up),
            Keysym::DOWN => Some(Key::Down),
            Keysym::HOME => Some(Key::Home),
            Keysym::END => Some(Key::End),
            Keysym::TAB if shift => Some(Key::Backtab),
            Keysym::TAB => Some(Key::Tab),
            Keysym::ISO_LEFT_TAB => Some(Key::Backtab),
            _ => None,
        };
        if event.keysym == Keysym::ESCAPE {
            self.close_menu();
        } else if let Some(key) = key {
            self.keyboard_active.set(true);
            self.current_index.set(power_menu_model::move_key(
                self.current_index.get_untracked(),
                key,
                self.grid.get_untracked().columns,
                self.actions.len() as i32,
            ));
        } else if matches!(
            event.keysym,
            Keysym::RETURN | Keysym::KP_ENTER | Keysym::SPACE
        ) {
            self.keyboard_active.set(true);
            let index = self.current_index.get_untracked();
            if index < 0 {
                self.current_index.set(0);
            } else if let Some(action) = self.actions.get(index as usize) {
                self.activate(action.id);
            }
        } else {
            return false;
        }
        true
    }

    /// Makes or closes the window.
    fn set_window(self: &Rc<Self>, active: bool) {
        if !active {
            if let Some(window) = self.window.borrow_mut().take() {
                window.window.close();
            }
            return;
        }
        // A headless context (tests) has no App to make windows on.
        if self.window.borrow().is_some() || self.shell.app.is_none() {
            return;
        }
        match self.make_window() {
            Ok(window) => *self.window.borrow_mut() = Some(window),
            Err(error) => log::warn!("{}: {error}", self.screen_name),
        }
    }

    fn make_window(self: &Rc<Self>) -> Result<MenuWindow, hypertk::Error> {
        let window = LayerWindow::new(
            self.shell.app(),
            LayerWindowOptions {
                layer: Layer::Overlay,
                anchors: Anchors::ALL,
                size: Size::new(0.0, 0.0),
                exclusive_zone: -1,
                keyboard: if self.wanted.get_untracked() {
                    KeyboardInteractivity::Exclusive
                } else {
                    KeyboardInteractivity::None
                },
                namespace: NAMESPACE.to_owned(),
                output: Some(self.screen_name.clone()),
                ..LayerWindowOptions::default()
            },
        )?;
        window.window().color().set(Color::TRANSPARENT);
        {
            let wanted = self.wanted.clone();
            window.props().keyboard.bind(move || {
                if wanted.get() {
                    KeyboardInteractivity::Exclusive
                } else {
                    KeyboardInteractivity::None
                }
            });
        }
        let content = MenuContent::build(self, &window.window().content_item());
        Ok(MenuWindow { window, content })
    }

    /// Closes the window (screen gone, shutdown).
    pub fn close(&self) {
        self.subscriptions.borrow_mut().clear();
        self.confirm_timer.stop();
        if let Some(window) = self.window.borrow_mut().take() {
            window.window.close();
        }
    }
}

/// The window's items: the scrim, the card with its shadow, the buttons.
#[allow(
    dead_code,
    reason = "the children and handlers live as long as the window"
)]
struct MenuContent {
    content: Item,
    scrim: Rectangle,
    scrim_tap: TapHandler,
    effect: MultiEffect,
    card: Rectangle,
    card_points: PointHandler,
    grid_item: Item,
    buttons: Vec<Rc<PowerMenuButton>>,
}

impl MenuContent {
    fn build(screen: &Rc<PowerMenuScreen>, parent: &Item) -> Rc<MenuContent> {
        let shell = &screen.shell;
        let theme = shell.theme.clone();
        let profile = screen.profile.clone();
        let content = Item::new();
        parent.add_child(&content);
        content.anchors().fill(Some(parent));
        {
            let weak = Rc::downgrade(screen);
            content
                .on_key(move |event| {
                    weak.upgrade()
                        .is_some_and(|screen| screen.handle_key(event))
                })
                .detach();
        }
        content.force_active_focus();

        // A tap outside the card closes the menu.
        let scrim = Rectangle::new();
        content.add_child(&scrim);
        scrim.anchors().fill(Some(&content));
        {
            let (theme, appear) = (theme.clone(), screen.appear.clone());
            scrim
                .color
                .bind(move || Theme::with_alpha(theme.scrim.get(), (0.32 * appear.get()) as f32));
        }
        let scrim_tap = TapHandler::new(&scrim);
        {
            let weak = Rc::downgrade(screen);
            scrim_tap
                .tapped
                .connect(move |_| {
                    if let Some(screen) = weak.upgrade() {
                        screen.close_menu();
                    }
                })
                .detach();
        }

        // The buttons, rows of `grid.columns`, a short last row centred under the others.
        let grid_item = Item::new();
        let mut buttons = Vec::new();
        let gap = {
            let profile = profile.clone();
            Memo::new(move || profile.dp(24.0))
        };
        for (slot, action) in screen.actions.iter().enumerate() {
            let button = PowerMenuButton::new(shell, profile.clone());
            grid_item.add_child(&button.item);
            let slot = slot as i32;
            {
                let sizes = screen.sizes.clone();
                button.button_dp.bind(move || f64::from(sizes.get().size));
            }
            {
                let sizes = screen.sizes.clone();
                button
                    .padding_dp
                    .bind(move || f64::from(sizes.get().padding));
            }
            button.icon.set(action.icon.to_owned());
            button.label.set(label_of(action.id).to_owned());
            button.armed_label.set(armed_label_of(action.id).to_owned());
            {
                let (tap_state, id) = (screen.tap_state.clone(), action.id);
                button
                    .armed
                    .bind(move || tap_state.with(|state| state.armed == id));
            }
            {
                let (keyboard_active, current_index) =
                    (screen.keyboard_active.clone(), screen.current_index.clone());
                button
                    .focused
                    .bind(move || keyboard_active.get() && current_index.get() == slot);
            }
            {
                let (weak, id) = (Rc::downgrade(screen), action.id);
                button
                    .activated
                    .connect(move |_| {
                        if let Some(screen) = weak.upgrade() {
                            screen.current_index.set(slot);
                            screen.activate(id);
                        }
                    })
                    .detach();
            }
            {
                let weak = Rc::downgrade(screen);
                button
                    .hover_entered
                    .connect(move |_| {
                        if let Some(screen) = weak.upgrade() {
                            screen.keyboard_active.set(false);
                            screen.current_index.set(slot);
                        }
                    })
                    .detach();
            }
            buttons.push(button);
        }
        let count = buttons.len() as i32;
        let cell_width = buttons[0].item.implicit_width.clone();
        let cell_height = buttons[0].item.implicit_height.clone();
        for (slot, button) in buttons.iter().enumerate() {
            let slot = slot as i32;
            let place = {
                let (grid, gap, cell_width, cell_height) = (
                    screen.grid.clone(),
                    gap.clone(),
                    cell_width.clone(),
                    cell_height.clone(),
                );
                Memo::new(move || {
                    let grid = grid.get();
                    button_place(
                        &grid,
                        count,
                        slot,
                        f64::from(cell_width.get()),
                        f64::from(cell_height.get()),
                        gap.get(),
                    )
                })
            };
            {
                let place = place.clone();
                button
                    .item
                    .x
                    .bind(move || place.get().map_or(0.0, |p| p.0) as f32);
            }
            {
                let place = place.clone();
                button
                    .item
                    .y
                    .bind(move || place.get().map_or(0.0, |p| p.1) as f32);
            }
            button.item.visible.bind(move || place.get().is_some());
        }
        {
            let (grid, gap, cell_width) = (screen.grid.clone(), gap.clone(), cell_width.clone());
            grid_item.implicit_width.bind(move || {
                grid_size(
                    &grid.get(),
                    count,
                    f64::from(cell_width.get()),
                    0.0,
                    gap.get(),
                )
                .0 as f32
            });
        }
        {
            let (grid, gap, cell_height) = (screen.grid.clone(), gap.clone(), cell_height.clone());
            grid_item.implicit_height.bind(move || {
                grid_size(
                    &grid.get(),
                    count,
                    0.0,
                    f64::from(cell_height.get()),
                    gap.get(),
                )
                .1 as f32
            });
        }

        // The card, in the middle of what the frame and the dock leave.
        let effect = MultiEffect::new();
        content.add_child(&effect.item);
        effect.shadow_enabled.set(true);
        {
            let theme = theme.clone();
            effect
                .shadow_color
                .bind(move || Theme::with_alpha(theme.shadow.get(), 0.35));
        }
        effect.shadow_blur.set(0.9);
        {
            let profile = profile.clone();
            effect
                .shadow_vertical_offset
                .bind(move || profile.dp(4.0) as f32);
        }
        let padding = {
            let profile = profile.clone();
            Memo::new(move || profile.dp(24.0))
        };
        {
            let (width, padding) = (grid_item.implicit_width.clone(), padding.clone());
            effect
                .item
                .width
                .bind(move || width.get() + 2.0 * padding.get() as f32);
        }
        {
            let (height, padding) = (grid_item.implicit_height.clone(), padding.clone());
            effect
                .item
                .height
                .bind(move || height.get() + 2.0 * padding.get() as f32);
        }
        {
            let (profile, width) = (profile.clone(), effect.item.width.clone());
            effect.item.x.bind(move || {
                let area = profile.work_area.get();
                (area.x + (area.width - f64::from(width.get())) / 2.0) as f32
            });
        }
        {
            let (profile, height) = (profile.clone(), effect.item.height.clone());
            effect.item.y.bind(move || {
                let area = profile.work_area.get();
                (area.y + (area.height - f64::from(height.get())) / 2.0) as f32
            });
        }
        {
            let appear = screen.appear.clone();
            effect.item.opacity.bind(move || appear.get() as f32);
        }
        {
            let appear = screen.appear.clone();
            effect
                .item
                .scale
                .bind(move || (0.94 + 0.06 * appear.get()) as f32);
        }
        let card = Rectangle::new();
        effect.item.add_child(&card);
        card.anchors().fill(Some(&effect.item));
        {
            let profile = profile.clone();
            card.radius
                .bind(move || profile.surface_radius(28.0) as f32);
        }
        {
            let theme = theme.clone();
            card.color.bind(move || theme.surface_container_low.get());
        }
        // Taps on the card are the card's: they do not fall through to the scrim.
        let swallow = Item::new();
        card.add_child(&swallow);
        swallow.anchors().fill(Some(&card));
        let card_points = PointHandler::new(&swallow);
        card_points.exclusive.set(true);
        card.add_child(&grid_item);
        {
            let padding = padding.clone();
            grid_item.x.bind(move || padding.get() as f32);
        }
        {
            let padding = padding.clone();
            grid_item.y.bind(move || padding.get() as f32);
        }

        Rc::new(MenuContent {
            content,
            scrim,
            scrim_tap,
            effect,
            card,
            card_points,
            grid_item,
            buttons,
        })
    }
}

/// The size of the button grid: `columns` cells wide (or fewer when there are fewer actions), `rows` high, `gap`
/// between cells.
fn grid_size(grid: &Grid, count: i32, cell_width: f64, cell_height: f64, gap: f64) -> (f64, f64) {
    let columns = f64::from(grid.columns.min(count).max(0));
    let rows = f64::from(grid.rows.max(0));
    (
        (columns * cell_width + (columns - 1.0).max(0.0) * gap).max(0.0),
        (rows * cell_height + (rows - 1.0).max(0.0) * gap).max(0.0),
    )
}

/// Where the button of `slot` stands in the grid (`None` past the grid's rows): in row `slot / columns`, the row
/// centred under the widest one (`x: (buttonGrid.implicitWidth - width) / 2`).
fn button_place(
    grid: &Grid,
    count: i32,
    slot: i32,
    cell_width: f64,
    cell_height: f64,
    gap: f64,
) -> Option<(f64, f64)> {
    let columns = grid.columns.max(1);
    let row = slot / columns;
    if row >= grid.rows {
        return None;
    }
    let first = row * columns;
    let last = (first + columns).min(count);
    let in_row = f64::from(last - first);
    let row_width = in_row * cell_width + (in_row - 1.0).max(0.0) * gap;
    let (grid_width, _) = grid_size(grid, count, cell_width, cell_height, gap);
    let x = (grid_width - row_width) / 2.0 + f64::from(slot - first) * (cell_width + gap);
    let y = f64::from(row) * (cell_height + gap);
    Some((x, y))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hypertk::core::geom::Size as WindowSize;
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::services::power::PowerAction;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    fn shell() -> Shell {
        ShellContext::headless(HeadlessOptions {
            input: Some(r#"{"pointer": true, "keyboard": true}"#.into()),
            ..HeadlessOptions::default()
        })
    }

    #[test]
    fn labels_of_the_actions() {
        let ids: Vec<&str> = power_menu_model::actions()
            .iter()
            .map(|action| action.id)
            .collect();
        assert_eq!(ids, ["poweroff", "reboot", "suspend", "lock", "logout"]);
        assert_eq!(label_of("poweroff"), "Power off");
        assert_eq!(label_of("reboot"), "Restart");
        assert_eq!(label_of("suspend"), "Suspend");
        assert_eq!(label_of("lock"), "Lock");
        assert_eq!(label_of("logout"), "Log out");
        assert_eq!(armed_label_of("poweroff"), "Tap again to power off");
        assert_eq!(armed_label_of("reboot"), "Tap again to restart");
        assert_eq!(armed_label_of("logout"), "Tap again to log out");
        assert_eq!(armed_label_of("lock"), "");
    }

    #[test]
    fn the_grid_places_rows_centred() {
        // 2 columns, 3 rows (a portrait phone, 5 actions): the last row's one button is centred.
        let grid = power_menu_model::grid(400.0, 800.0, 400.0, 5);
        assert_eq!((grid.columns, grid.rows), (2, 3));
        assert_eq!(grid_size(&grid, 5, 120.0, 150.0, 24.0), (264.0, 498.0));
        assert_eq!(
            button_place(&grid, 5, 0, 120.0, 150.0, 24.0),
            Some((0.0, 0.0))
        );
        assert_eq!(
            button_place(&grid, 5, 1, 120.0, 150.0, 24.0),
            Some((144.0, 0.0))
        );
        assert_eq!(
            button_place(&grid, 5, 3, 120.0, 150.0, 24.0),
            Some((144.0, 174.0))
        );
        assert_eq!(
            button_place(&grid, 5, 4, 120.0, 150.0, 24.0),
            Some((72.0, 348.0))
        );
        // 4 columns, 2 rows (landscape): the second row's one button centred under four.
        let grid = power_menu_model::grid(1280.0, 720.0, 720.0, 5);
        assert_eq!((grid.columns, grid.rows), (3, 2));
        assert_eq!(
            button_place(&grid, 5, 3, 120.0, 150.0, 24.0),
            Some((72.0, 174.0))
        );
        let grid = power_menu_model::grid(900.0, 500.0, 500.0, 5);
        assert_eq!((grid.columns, grid.rows), (4, 2));
        assert_eq!(grid_size(&grid, 5, 120.0, 150.0, 24.0), (552.0, 324.0));
        assert_eq!(
            button_place(&grid, 5, 4, 120.0, 150.0, 24.0),
            Some((216.0, 174.0))
        );
    }

    struct Fixture {
        shell: Shell,
        menu: Rc<PowerMenu>,
        screen: Rc<PowerMenuScreen>,
    }

    fn fixture(width: f64, height: f64) -> Fixture {
        let shell = shell();
        let menu = PowerMenu::new(&shell).unwrap();
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", width, height, 1.0));
        let screen = PowerMenuScreen::with_profile(&shell, profile, &menu);
        Fixture {
            shell,
            menu,
            screen,
        }
    }

    #[test]
    fn grid_and_sizes_from_the_screen() {
        let f = fixture(1280.0, 720.0);
        let metrics = f.screen.profile.metrics.get();
        let grid = f.screen.grid.get();
        assert_eq!(
            grid,
            power_menu_model::grid(metrics.width_dp, metrics.height_dp, metrics.smallest_dp, 5)
        );
        assert_eq!(
            f.screen.sizes.get(),
            power_menu_model::button_size(grid.landscape, metrics.smallest_dp)
        );
        let _ = (&f.shell, &f.menu);
    }

    #[test]
    fn two_taps_within_3_s_confirm() {
        let f = fixture(1280.0, 720.0);
        f.shell
            .shell_state
            .power_menu_screen
            .set("HEADLESS-1".into());
        assert!(f.screen.wanted.get());
        // Power off arms on the first tap, runs on the second within 3 s.
        f.screen.activate_at("poweroff", 10_000.0);
        assert_eq!(f.screen.tap_state.get().armed, "poweroff");
        assert!(f.shell.services.power.recorded().is_empty());
        f.screen.activate_at("poweroff", 12_500.0);
        assert_eq!(f.screen.tap_state.get().armed, "");
        assert_eq!(f.shell.services.power.recorded(), ["poweroff"]);
        // The menu closed (closeAll).
        assert_eq!(f.shell.shell_state.power_menu_screen.get(), "");
        // A late second tap only arms again; another button arms that one.
        f.screen.activate_at("reboot", 20_000.0);
        f.screen.activate_at("reboot", 23_001.0);
        assert_eq!(f.screen.tap_state.get().armed, "reboot");
        f.screen.activate_at("logout", 23_100.0);
        assert_eq!(f.screen.tap_state.get().armed, "logout");
        assert!(f.shell.services.power.recorded().is_empty());
        let _ = PowerAction::PowerOff;
    }

    #[test]
    fn keys_around_the_grid() {
        let f = fixture(1280.0, 720.0);
        let window = HeadlessWindow::new(WindowSize::new(1280.0, 720.0));
        f.shell
            .shell_state
            .power_menu_screen
            .set("HEADLESS-1".into());
        let content = MenuContent::build(&f.screen, &window.content_item());
        window.keyboard_focus(true);
        window.frame(ms(1000));
        let columns = f.screen.grid.get().columns;
        assert_eq!(f.screen.current_index.get(), -1);
        // Enter with no button: the first one; again: activates it (power off arms).
        window.press_key(Keysym::RETURN, 0, None, ms(1010));
        assert_eq!(f.screen.current_index.get(), 0);
        assert!(f.screen.keyboard_active.get());
        assert!(content.buttons[0].focused.get());
        window.press_key(Keysym::RIGHT, 0, None, ms(1020));
        assert_eq!(f.screen.current_index.get(), 1);
        window.press_key(Keysym::DOWN, 0, None, ms(1030));
        assert_eq!(
            f.screen.current_index.get(),
            power_menu_model::move_key(1, Key::Down, columns, 5)
        );
        window.press_key(Keysym::HOME, 0, None, ms(1040));
        assert_eq!(
            f.screen.current_index.get(),
            power_menu_model::move_key(1, Key::Home, columns, 5).min(5)
        );
        window.press_key(Keysym::END, 0, None, ms(1050));
        let end = f.screen.current_index.get();
        window.press_key(Keysym::TAB, 0, None, ms(1060));
        assert_eq!(
            f.screen.current_index.get(),
            power_menu_model::move_key(end, Key::Tab, columns, 5)
        );
        window.press_key(Keysym::ISO_LEFT_TAB, 1, None, ms(1070));
        assert_eq!(f.screen.current_index.get(), end);
        // Lock (no confirmation) runs at once: the lock is requested.
        let locks = Rc::new(std::cell::Cell::new(0));
        {
            let locks = locks.clone();
            f.shell
                .shell_state
                .lock_requested
                .connect(move |_| locks.set(locks.get() + 1))
                .detach();
        }
        f.screen.current_index.set(3);
        window.press_key(Keysym::SPACE, 0, Some(" "), ms(1080));
        assert_eq!(locks.get(), 1);
        assert_eq!(f.shell.shell_state.power_menu_screen.get(), "");
        // Escape closes.
        f.shell
            .shell_state
            .power_menu_screen
            .set("HEADLESS-1".into());
        window.keyboard_focus(true);
        window.press_key(Keysym::ESCAPE, 0, None, ms(1090));
        assert_eq!(f.shell.shell_state.power_menu_screen.get(), "");
        let _ = &f.menu;
    }

    #[test]
    fn the_card_in_the_work_area() {
        let f = fixture(1280.0, 720.0);
        let window = HeadlessWindow::new(WindowSize::new(1280.0, 720.0));
        let content = MenuContent::build(&f.screen, &window.content_item());
        window.frame(ms(1000));
        let area = f.screen.profile.work_area.get();
        let dp = |value: f64| f.screen.profile.dp(value);
        let grid = f.screen.grid.get();
        let cell = &content.buttons[0].item;
        let (grid_w, grid_h) = grid_size(
            &grid,
            5,
            f64::from(cell.width.get()),
            f64::from(cell.height.get()),
            dp(24.0),
        );
        let card = &content.effect.item;
        let near = |a: f32, b: f64| assert!((f64::from(a) - b).abs() < 0.01, "{a} against {b}");
        near(card.width.get(), grid_w + 2.0 * dp(24.0));
        near(card.height.get(), grid_h + 2.0 * dp(24.0));
        near(
            card.x.get(),
            area.x + (area.width - (grid_w + 2.0 * dp(24.0))) / 2.0,
        );
        near(
            card.y.get(),
            area.y + (area.height - (grid_h + 2.0 * dp(24.0))) / 2.0,
        );
        near(content.card.radius.get(), dp(28.0));
        assert_eq!(content.buttons[2].label.get(), "Suspend");
        assert_eq!(content.buttons[2].icon.get(), "bedtime");
        // Every button is in the grid.
        assert!(
            content
                .buttons
                .iter()
                .all(|button| button.item.visible.get())
        );
    }
}
