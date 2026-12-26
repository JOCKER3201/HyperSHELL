// Ported from hyper-shell (Apache-2.0):
//   Modules/Navigation/NavigationWindow.qml
// See LICENSES/Apache-2.0.txt.
//
// The handle follows SystemUI's NavigationHandle (navigation_home_handle_width, navigation_handle_radius; its pulse is
// left out) and Launcher3's stashed taskbar handle, AOSP android17-qpr2-release, as the QML file describes them.
//
// Gesture navigation on one screen, above everything and never taking input: Android's gesture handle at the bottom
// edge while the screen is touch first (SystemUI NavigationHandle: 108dp by 4dp on a phone; on a large screen the
// 220dp of Launcher3's stashed taskbar handle), standing still, and while a swipe goes on here, the overview's desk is
// not following the finger and the overview is not held back (a swipe that may still be a quick one going home shows
// nothing), a card above the finger showing what lifting it will do. The card rises with the finger, follows it
// along the edge and leaves the way the swipe went.
//
// PORT: the content of the `PanelWindow` is a `NavigationView` on the window's content item; `win.width` and
// `win.height` are the view's (it fills the window). The card's `transform: Translate` is added to its x and y: the
// translation is non-zero only for the targets "previous", "next" and "none", whose scale is 1, so the item's scale
// about its centre does not change it.
//
// Owner: p3-drawer-navigation.

use std::rc::Rc;

use hyper_shell_logic::navigation::gesture::Outcome;
use hypertk::anim::Easing;
use hypertk::core::geom::{Color, Size};
use hypertk::{
    Anchors, Anim, Item, KeyboardInteractivity, Layer, LayerWindow, LayerWindowOptions, Memo,
    Rectangle, Row, Screen, Text,
};

use crate::context::Shell;
use crate::core::screen_profile::{ScreenInfo, ScreenProfile};
use crate::core::theme::Theme;
use crate::navigation::navigation::{Navigation, icon_for, label_for};
use crate::widgets::icon::{self, Icon};

/// `cloned!(a, b => expr)`: `expr` evaluated with clones of the named handles in scope (for closures that keep them).
macro_rules! cloned {
    ($($name:ident),+ => $body:expr) => {{
        $(let $name = $name.clone();)+
        $body
    }};
}

/// The namespace of the windows.
pub const NAMESPACE: &str = "hyper-shell:navigation";

/// The card's scale while active, ms.
const SCALE_MS: u64 = 160;

/// Gesture navigation's window on one screen: overlay layer, anchored left, right and bottom, height
/// `ceil(showsCard ? min(screen height, cardRoom + band) : band)`, exclusive zone -1, keyboard none, an empty input
/// region (it never takes input), namespace `hyper-shell:navigation`, transparent; mapped while it shows the handle (a
/// touch-first screen) or the card.
pub struct NavigationWindow {
    pub window: LayerWindow,
    pub profile: Rc<ScreenProfile>,
    /// What the window shows.
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P3.md): read by the tests and by later code, not by this binary"
    )]
    pub view: Rc<NavigationView>,
}

impl NavigationWindow {
    /// The window of a screen, with its own profile.
    pub fn new(
        shell: &Shell,
        navigation: &Rc<Navigation>,
        screen: &Screen,
    ) -> Result<Rc<NavigationWindow>, hypertk::Error> {
        let profile = ScreenProfile::new(shell, ScreenInfo::from_screen(screen));
        // The first commit already needs a height: anchored to one horizontal edge only, a layer surface of height 0
        // is a protocol error (the handle's band; the view's height binds it from then on).
        let band = profile
            .bottom_band
            .get_untracked()
            .max(profile.dp(8.0))
            .ceil();
        let window = LayerWindow::new(
            shell.app(),
            LayerWindowOptions {
                layer: Layer::Overlay,
                anchors: Anchors::LEFT | Anchors::RIGHT | Anchors::BOTTOM,
                size: Size::new(0.0, band as f32),
                exclusive_zone: -1,
                keyboard: KeyboardInteractivity::None,
                namespace: NAMESPACE.to_owned(),
                output: Some(profile.screen.name.clone()),
                ..LayerWindowOptions::default()
            },
        )?;
        window.color().set(Color::TRANSPARENT);
        window.input_region().set(Some(Vec::new()));
        let view = NavigationView::new(shell, navigation, profile.clone(), &window.content_item());
        let height = view.implicit_height.clone();
        window
            .props()
            .size
            .bind(move || Size::new(0.0, height.get() as f32));
        let (handle, card) = (view.shows_handle.clone(), view.shows_card.clone());
        window.visible().bind(move || handle.get() || card.get());
        Ok(Rc::new(NavigationWindow {
            window,
            profile,
            view,
        }))
    }

    pub fn close(&self) {
        self.window.close();
    }
}

/// The content of the window (everything inside the QML `PanelWindow`), on its content item: the handle and the card
/// above the finger. It keeps clones of the module's props, never an `Rc` of the module.
pub struct NavigationView {
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P3.md): read by the tests and by later code, not by this binary"
    )]
    pub item: Item,
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P3.md): read by the tests and by later code, not by this binary"
    )]
    pub profile: Rc<ScreenProfile>,
    /// `here`: the swipe is on this screen.
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P3.md): read by the tests and by later code, not by this binary"
    )]
    pub here: Memo<bool>,
    /// `showsCard`.
    pub shows_card: Memo<bool>,
    /// `showsHandle`: `profile.touchFirst`.
    pub shows_handle: Memo<bool>,
    /// `band`: `max(profile.bottomBand, dp(8))`.
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P3.md): read by the tests and by later code, not by this binary"
    )]
    pub band: Memo<f64>,
    /// `up`: `max(0, -navigation.dy)`.
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P3.md): read by the tests and by later code, not by this binary"
    )]
    pub up: Memo<f64>,
    /// `cardRoom`: `overviewDistance * 0.6 + dp(120)`.
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P3.md): read by the tests and by later code, not by this binary"
    )]
    pub card_room: Memo<f64>,
    /// `implicitHeight` (the window's height).
    pub implicit_height: Memo<f64>,
    /// `cardHolder.reach`: grows in over the first 48 dp of travel.
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P3.md): read by the tests and by later code, not by this binary"
    )]
    pub reach: Memo<f64>,
    /// `handle`.
    #[allow(dead_code, reason = "kept with the view; read by the tests")]
    handle: Rectangle,
    /// `cardHolder`.
    #[allow(dead_code, reason = "kept with the view; read by the tests")]
    card_holder: Item,
    /// `card`.
    #[allow(dead_code, reason = "kept with the view; read by the tests")]
    card: Rectangle,
    /// The card's icon and label.
    _glyph: Rc<Icon>,
    _label: Text,
}

impl NavigationView {
    /// The view on a window's content item (`root`).
    pub fn new(
        shell: &Shell,
        navigation: &Rc<Navigation>,
        profile: Rc<ScreenProfile>,
        root: &Item,
    ) -> Rc<NavigationView> {
        let theme = shell.theme.clone();
        let state = shell.shell_state.clone();
        let screen_name = profile.screen.name.clone();
        let nav_screen = navigation.screen_name.clone();
        let active = navigation.active.clone();
        let leaving = navigation.leaving.clone();
        let tile_shown = navigation.tile_shown.clone();
        let held_back = navigation.overview_held_back.clone();
        let dx = navigation.dx.clone();
        let dy = navigation.dy.clone();
        let origin_x = navigation.origin_x.clone();
        let target = navigation.target.clone();
        let exit = navigation.exit.clone();
        let overview_distance = navigation.overview_distance.clone();

        let item = Item::new();
        item.set_debug_name("NavigationWindow");
        root.add_child(&item);
        item.anchors().fill(Some(root));

        let here =
            cloned!(nav_screen, screen_name => Memo::new(move || nav_screen.get() == screen_name));
        // The overview, open or following the finger with the desk, shows what the swipe does itself; a swipe up whose
        // overview is held back (it may be a quick one that goes home) shows nothing.
        let shows_card = cloned!(here, active, leaving, state, screen_name, tile_shown, held_back => Memo::new(move || {
            here.get()
                && (active.get() || leaving.get())
                && state.recents_screen.get() != screen_name
                && !tile_shown.get()
                && !held_back.get()
        }));
        let shows_handle = cloned!(profile => Memo::new(move || profile.touch_first.get()));
        // The handle sits in the middle of the frame's bottom band, which a screen with no frame has for the handle alone
        // (ScreenProfile::bottom_band), and never closer to the edge than in a band 8 dp tall.
        let band =
            cloned!(profile => Memo::new(move || profile.bottom_band.get().max(profile.dp(8.0))));
        let up = cloned!(dy => Memo::new(move || 0.0_f64.max(-dy.get())));
        let card_room = cloned!(overview_distance, profile => Memo::new(move || {
            overview_distance.get() * 0.6 + profile.dp(120.0)
        }));
        let implicit_height = cloned!(shows_card, profile, card_room, band => Memo::new(move || {
            if shows_card.get() {
                profile.screen.height.get().min(card_room.get() + band.get()).ceil()
            } else {
                band.get().ceil()
            }
        }));

        // The handle (navigation_home_handle_width, navigation_handle_radius in SystemUI's dimens.xml) stands still: no
        // animation at all, it neither grows nor moves during a swipe (NavigationHandle's pulse is left out).
        let handle = Rectangle::new();
        item.add_child(&handle);
        handle
            .visible
            .bind(cloned!(shows_handle => move || shows_handle.get()));
        handle.width.bind(cloned!(profile => move || {
            let dp = |value: f64| profile.dp(value);
            handle_size(profile.large_screen.get(), &dp).0 as f32
        }));
        handle.height.bind(cloned!(profile => move || {
            let dp = |value: f64| profile.dp(value);
            handle_size(profile.large_screen.get(), &dp).1 as f32
        }));
        {
            let height = handle.height.clone();
            handle.radius.bind(move || height.get() / 2.0);
        }
        handle
            .anchors()
            .horizontal_center(Some(item.horizontal_center()));
        handle.y.bind(cloned!(item, band => {
            let height = handle.height.clone();
            move || item.height.get() - band.get() as f32 / 2.0 - height.get() / 2.0
        }));
        handle
            .color
            .bind(cloned!(theme => move || Theme::with_alpha(theme.surface_text.get(), 0.75)));

        // The card above the finger.
        let card_holder = Item::new();
        card_holder.set_debug_name("NavigationWindow.cardHolder");
        item.add_child(&card_holder);
        let reach = cloned!(dx, up, profile => Memo::new(move || {
            1.0_f64.min(dx.get().abs().max(up.get()) / profile.dp(48.0))
        }));
        let exit_x = cloned!(target => Memo::new(move || match target.get() {
            Outcome::Previous => 1.0,
            Outcome::Next => -1.0,
            _ => 0.0,
        }));
        let exit_y = cloned!(target => Memo::new(move || if target.get() == Outcome::None { 1.0 } else { 0.0 }));
        card_holder
            .visible
            .bind(cloned!(shows_card => move || shows_card.get()));

        // Material's level 2 shadow, softly under the card.
        let shadow = Rectangle::new();
        card_holder.add_child(&shadow);
        let card = Rectangle::new();
        card_holder.add_child(&card);
        card.height
            .bind(cloned!(profile => move || profile.dp(56.0) as f32));
        {
            let height = card.height.clone();
            card.radius.bind(move || height.get() / 2.0);
        }
        card.color
            .bind(cloned!(theme => move || theme.surface_container_high.get()));
        card.border_width
            .bind(cloned!(profile => move || 1.0_f64.max(profile.dp(1.0)) as f32));
        card.border_color
            .bind(cloned!(theme => move || Theme::with_alpha(theme.primary.get(), 0.25)));

        let row = Row::new();
        card.add_child(&row);
        row.anchors().center_in(Some(&card));
        row.spacing
            .bind(cloned!(profile => move || profile.dp(8.0) as f32));
        let glyph = Icon::new(shell);
        row.add_child(&glyph.item);
        glyph
            .name
            .bind(cloned!(target => move || icon_for(target.get()).to_owned()));
        glyph
            .size
            .bind(cloned!(profile => move || profile.dp(24.0)));
        glyph.color.bind(cloned!(target, theme => move || {
            if target.get() == Outcome::None {
                Theme::with_alpha(theme.surface_text.get(), 0.6)
            } else {
                theme.primary.get()
            }
        }));
        let label = icon::text(shell);
        row.add_child(&label);
        label
            .text
            .bind(cloned!(target => move || label_for(target.get()).to_owned()));
        {
            let text = label.text.clone();
            label.visible.bind(move || !text.get().is_empty());
        }
        label
            .color
            .bind(cloned!(theme => move || theme.surface_text.get()));
        label
            .font_size
            .bind(cloned!(profile => move || icon::pixel_size(profile.dp(16.0))));
        label.font_weight.set(icon::MEDIUM);
        // The icon and the label are centred in the row (`anchors.verticalCenter: parent.verticalCenter`).
        {
            let height = row.height.clone();
            let glyph_height = glyph.item.height.clone();
            glyph
                .item
                .y
                .bind(move || (height.get() - glyph_height.get()) / 2.0);
            let height = row.height.clone();
            let label_height = label.height.clone();
            label
                .y
                .bind(move || (height.get() - label_height.get()) / 2.0);
        }
        {
            let (profile, row_width) = (profile.clone(), row.implicit_width.clone());
            card.width.bind(move || {
                (profile.dp(72.0) as f32).max(row_width.get() + profile.dp(40.0) as f32)
            });
        }

        shadow.x.set(0.0);
        shadow
            .width
            .bind(cloned!(card => { let width = card.width.clone(); move || width.get() }));
        shadow
            .y
            .bind(cloned!(profile => move || profile.dp(2.0) as f32));
        {
            let (profile, height) = (profile.clone(), card.height.clone());
            shadow
                .height
                .bind(move || height.get() - profile.dp(2.0) as f32 + profile.dp(3.0) as f32);
        }
        {
            let radius = card.radius.clone();
            shadow.radius.bind(move || radius.get());
        }
        shadow
            .color
            .bind(cloned!(theme => move || Theme::with_alpha(theme.shadow.get(), 0.25)));

        {
            let width = card.width.clone();
            card_holder.width.bind(move || width.get());
            let height = card.height.clone();
            card_holder.height.bind(move || height.get());
        }
        card_holder.x.bind(cloned!(item, profile, origin_x, dx, exit, exit_x => {
            let width = card_holder.width.clone();
            move || {
                let margin = profile.dp(16.0);
                let w = f64::from(width.get());
                let x = card_x(f64::from(item.width.get()), w, origin_x.get() + dx.get(), margin);
                (x + exit_x.get() * exit.get() * profile.dp(96.0)) as f32
            }
        }));
        // Rises with the finger and stops at the overview point.
        card_holder.y.bind(
            cloned!(item, profile, band, up, overview_distance, exit, exit_y => {
                let height = card_holder.height.clone();
                move || {
                    let y = card_y(
                        f64::from(item.height.get()),
                        band.get(),
                        f64::from(height.get()),
                        profile.dp(24.0),
                        up.get(),
                        overview_distance.get(),
                    );
                    (y + exit_y.get() * exit.get() * profile.dp(64.0)) as f32
                }
            }),
        );
        card_holder
            .opacity
            .bind(cloned!(reach, exit => move || (reach.get() * (1.0 - exit.get())) as f32));
        card_holder.scale.bind(cloned!(target, exit => move || {
            if target.get() == Outcome::Recents {
                (1.08 + exit.get() * 0.15) as f32
            } else {
                1.0
            }
        }));
        let scale_behavior = card_holder
            .scale
            .behavior(Anim::duration_ms(SCALE_MS).easing(Easing::OUT_BACK));
        scale_behavior
            .enabled
            .bind(cloned!(active => move || active.get()));

        Rc::new(NavigationView {
            item,
            profile,
            here,
            shows_card,
            shows_handle,
            band,
            up,
            card_room,
            implicit_height,
            reach,
            handle,
            card_holder,
            card,
            _glyph: glyph,
            _label: label,
        })
    }
}

/// The card's x: `max(dp(16), min(win.width - width - dp(16), originX + dx - width / 2))`.
fn card_x(window_width: f64, width: f64, finger_x: f64, margin: f64) -> f64 {
    margin.max((window_width - width - margin).min(finger_x - width / 2.0))
}

/// The card's y: `win.height - band - height - dp(24) - min(up, overviewDistance) * 0.6`.
fn card_y(
    window_height: f64,
    band: f64,
    height: f64,
    gap: f64,
    up: f64,
    overview_distance: f64,
) -> f64 {
    window_height - band - height - gap - up.min(overview_distance) * 0.6
}

/// The handle's size: `dp(largeScreen ? 220 : 108)` by `dp(4)` (`dp`: the profile's), at all times.
pub fn handle_size(large_screen: bool, dp: &dyn Fn(f64) -> f64) -> (f64, f64) {
    (dp(if large_screen { 220.0 } else { 108.0 }), dp(4.0))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};

    const SCREEN: &str = "HEADLESS-1";
    const TOUCH: &str =
        r#"{"touch": true, "pointer": false, "keyboard": false, "tabletMode": false}"#;
    const POINTER: &str =
        r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    struct Fixture {
        shell: Shell,
        navigation: Rc<Navigation>,
        profile: Rc<ScreenProfile>,
        window: HeadlessWindow,
        view: Rc<NavigationView>,
    }

    fn fixture(input: &str, width: f64, height: f64) -> Fixture {
        let shell = ShellContext::headless(HeadlessOptions {
            input: Some(input.to_owned()),
            screen_names: vec![SCREEN.to_owned()],
            ..HeadlessOptions::default()
        });
        let overview = shell.overview_gesture.clone();
        let navigation = Navigation::new(&shell, &overview).expect("the module");
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed(SCREEN, width, height, 1.0));
        navigation.add_profile(profile.clone());
        let window = HeadlessWindow::new(Size::new(width as f32, 200.0));
        let view =
            NavigationView::new(&shell, &navigation, profile.clone(), &window.content_item());
        window.frame(ms(1000));
        Fixture {
            shell,
            navigation,
            profile,
            window,
            view,
        }
    }

    #[test]
    fn the_handle_is_108_or_220_dp_by_4_dp() {
        let dp = |value: f64| value * 2.0;
        assert_eq!(handle_size(false, &dp), (216.0, 8.0));
        assert_eq!(handle_size(true, &dp), (440.0, 8.0));
    }

    #[test]
    fn the_handle_shows_on_a_touch_first_screen_centred_in_the_band() {
        let f = fixture(TOUCH, 720.0, 1280.0);
        assert!(f.view.shows_handle.get());
        assert!(!f.view.shows_card.get());
        let band = f.profile.bottom_band.get().max(f.profile.dp(8.0));
        assert_eq!(f.view.band.get(), band);
        assert_eq!(f.view.implicit_height.get(), band.ceil());
        let dp = |value: f64| f.profile.dp(value);
        let (w, h) = handle_size(f.profile.large_screen.get(), &dp);
        assert_eq!(f64::from(f.view.handle.width.get()), w);
        assert_eq!(f64::from(f.view.handle.height.get()), h);
        assert_eq!(f.view.handle.x.get(), ((720.0 - w as f32) / 2.0).round());
        assert_eq!(
            f.view.handle.y.get(),
            200.0 - band as f32 / 2.0 - h as f32 / 2.0
        );
        let pointer = fixture(POINTER, 1280.0, 720.0);
        assert!(!pointer.view.shows_handle.get());
    }

    #[test]
    fn the_handle_never_changes_during_a_swipe() {
        let f = fixture(TOUCH, 720.0, 1280.0);
        let geometry = |f: &Fixture| {
            (
                f.view.handle.x.get(),
                f.view.handle.y.get(),
                f.view.handle.width.get(),
                f.view.handle.height.get(),
            )
        };
        let rest = geometry(&f);
        // A small swipe up, held: no pulse, no move, frame after frame.
        f.navigation.handle("begin,HEADLESS-1,0,360,1275");
        let px = f.profile.px_per_dp.get();
        f.navigation.handle(&format!("move,16,0,{}", -20.0 * px));
        for t in [1016, 1091, 1166, 1200, 1400] {
            f.window.frame(ms(t));
            assert_eq!(geometry(&f), rest, "{t} ms");
        }
        // Along the edge, and after it.
        f.navigation
            .handle(&format!("move,32,{},{}", 80.0 * px, 0.0));
        f.window.frame(ms(1500));
        assert_eq!(geometry(&f), rest);
        f.navigation.handle("cancel");
        f.window.frame(ms(1600));
        f.window.frame(ms(2000));
        assert_eq!(geometry(&f), rest);
        let _ = &f.shell;
    }

    #[test]
    fn the_card_is_hidden_while_the_overview_is_held_back() {
        let f = fixture(TOUCH, 720.0, 1280.0);
        let px = f.profile.px_per_dp.get();
        // A quick swipe up: held back, no card.
        f.navigation.handle("begin,HEADLESS-1,0,360,1275");
        f.navigation.handle(&format!("move,16,0,{}", -40.0 * px));
        f.navigation.handle(&format!("move,32,0,{}", -80.0 * px));
        assert!(f.navigation.overview_held_back.get());
        assert!(!f.view.shows_card.get());
        // It went home: it leaves without a card, as it came.
        f.navigation.handle(&format!("end,48,0,{}", -120.0 * px));
        assert_eq!(f.navigation.target.get(), Outcome::Home);
        assert!(f.navigation.leaving.get());
        assert!(!f.view.shows_card.get());
        // A swipe along the edge is not held back: the card shows.
        f.navigation.handle("begin,HEADLESS-1,0,360,1275");
        f.navigation
            .handle(&format!("move,16,{},{}", 40.0 * px, 0.0));
        assert!(!f.navigation.overview_held_back.get());
        assert!(f.view.shows_card.get());
    }

    #[test]
    fn the_card_follows_the_finger_clamped_and_rises_to_the_overview_point() {
        let f = fixture(TOUCH, 720.0, 1280.0);
        // Along the edge: the card shows (the desk does not follow).
        f.navigation.handle("begin,HEADLESS-1,0,700,1275");
        f.navigation.handle("move,16,60,-10");
        f.window.frame(ms(1016));
        assert!(f.view.shows_card.get());
        let room = f.navigation.overview_distance.get() * 0.6 + f.profile.dp(120.0);
        assert_eq!(f.view.card_room.get(), room);
        assert_eq!(
            f.view.implicit_height.get(),
            1280.0_f64.min(room + f.view.band.get()).ceil()
        );
        let width = f64::from(f.view.card.width.get());
        let margin = f.profile.dp(16.0);
        // Clamped at the right: the finger is at 760.
        assert_eq!(
            f64::from(f.view.card_holder.x.get()),
            margin.max((720.0 - width - margin).min(760.0 - width / 2.0))
        );
        let height = f64::from(f.view.card.height.get());
        assert_eq!(height, f.profile.dp(56.0));
        let rise = 10.0_f64.min(f.navigation.overview_distance.get()) * 0.6;
        assert_eq!(
            f64::from(f.view.card_holder.y.get()),
            (200.0 - f.view.band.get() - height - f.profile.dp(24.0) - rise) as f32 as f64
        );
        assert_eq!(f.view.reach.get(), 1.0_f64.min(60.0 / f.profile.dp(48.0)));
        assert_eq!(card_x(720.0, 100.0, -50.0, 16.0), 16.0);
        assert_eq!(
            card_y(200.0, 10.0, 56.0, 24.0, 900.0, 300.0),
            200.0 - 10.0 - 56.0 - 24.0 - 180.0
        );
    }

    #[test]
    fn the_card_leaves_sideways_or_down() {
        let f = fixture(TOUCH, 720.0, 1280.0);
        f.navigation.handle("begin,HEADLESS-1,0,360,1275");
        f.navigation.handle("move,16,60,0");
        f.window.frame(ms(1016));
        let x0 = f64::from(f.view.card_holder.x.get());
        f.navigation.handle("end,300,60,0");
        assert_eq!(f.navigation.target.get(), Outcome::Previous);
        f.navigation.exit.set(1.0);
        assert_eq!(
            f64::from(f.view.card_holder.x.get()),
            (x0 + f.profile.dp(96.0)) as f32 as f64
        );
        assert_eq!(f.view.card_holder.opacity.get(), 0.0);
        f.navigation.target.set(Outcome::None);
        let y = f64::from(f.view.card_holder.y.get());
        f.navigation.exit.set(0.0);
        assert_eq!(
            y,
            (f64::from(f.view.card_holder.y.get()) + f.profile.dp(64.0)) as f32 as f64
        );
    }
}
