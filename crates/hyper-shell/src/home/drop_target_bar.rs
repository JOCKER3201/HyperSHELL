// Ported from hyper-shell (Apache-2.0):
//   Modules/Home/DropTargetBar.qml
// See LICENSES/Apache-2.0.txt.
//
// The bar is Launcher3's DropTargetBar (AOSP android17-qpr2-release, src/com/android/launcher3/DropTargetBar.java) as
// the QML file describes it.
//
// PORT: the `FontMetrics` is one hidden `Text` per label in the buttons' font (its implicit width is
// `advanceWidth(label)`, its implicit height the font's `height`); the labels are the four `labelOf` gives. The
// `Repeater` over `buttons` is a HyperTK `Repeater` over a model following `buttons` by name.
//
// Owner: p3-home.

use std::rc::{Rc, Weak};

use hyper_shell_logic::core::drag_motion;
use hyper_shell_logic::core::drag_targets::{DropBarButton, DropBarZone, Target};
use hyper_shell_logic::geometry::Rect;
use hyper_shell_logic::home::home_desktop::{self, BarButton, ButtonSize};
use hypertk::anim::Easing;
use hypertk::model::model_from_prop;
use hypertk::{Anim, Delegate, Item, Memo, Prop, Repeater, Text};

use crate::context::Shell;
use crate::core::drag_controller::{DragController, DragPhase, Zone};
use crate::core::screen_profile::ScreenProfile;
use crate::home::drop_target_button::DropTargetButton;
use crate::widgets::icon;

/// The names `labelOf` tells apart, in the order the metric texts are made.
const NAMES: [&str; 4] = ["cancel", "remove", "desktop", "uninstall"];

/// The drop target bar (`DropTargetBar.qml`): while an icon is dragged on this screen, the drag's buttons
/// (`DragController.dropButtons`) in a row at the top of `area`, fading in and out over 175 ms (InQuad); their text
/// hides when they do not fit across; the one under the finger is selected. It publishes the zone `dropBar` (each
/// button's hit rect) while shown. Fill the home overlay with `item`.
#[allow(
    dead_code,
    reason = "the QML component's members (docs/SHELL-P3.md) and the elements it keeps; not every member has a reader yet"
)]
pub struct DropTargetBar {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `area`: the region the bar stands at the top of, in the item's coordinates (default the work area).
    pub area: Prop<Rect>,
    /// `screenName`.
    pub screen_name: String,
    /// `shown`: dragging on this screen.
    pub shown: Memo<bool>,
    /// `names`: the drag's buttons while shown, else the last ones (while the bar fades out).
    pub names: Memo<Vec<String>>,
    /// `lastNames`.
    pub last_names: Prop<Vec<String>>,
    /// `buttonHeight`: `2 * dp(8) + max(dp(20), ceil(font height))`.
    pub button_height: Memo<f64>,
    /// `labelledSizes`: each button with its text (`2 * dp(16) + dp(20) + dp(8) + ceil(advance)`).
    pub labelled_sizes: Memo<Vec<ButtonSize>>,
    /// `textShown`: `Desktop.dropBarFits(labelledSizes, area, dp)`.
    pub text_shown: Memo<bool>,
    /// `buttons`: `Desktop.dropBarButtons(...)`.
    pub buttons: Memo<Vec<BarButton>>,
    /// `selected`: the button under the finger, "" for none.
    pub selected: Memo<String>,
    shell: Shell,
    drag: Rc<DragController>,
    /// The `FontMetrics`: a hidden text per label.
    metrics: Vec<Text>,
    repeater: Repeater<BarButton>,
    _rows: Prop<Vec<BarButton>>,
}

impl DropTargetBar {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>) -> Rc<DropTargetBar> {
        let drag = shell.drag_controller.clone();
        let screen_name = profile.screen.name.clone();
        let item = Item::new();
        item.set_debug_name("DropTargetBar");
        let area = {
            let work_area = profile.work_area.clone();
            Prop::bound(move || work_area.get())
        };
        let shown = {
            let (drag, screen_name) = (drag.clone(), screen_name.clone());
            Memo::new(move || {
                drag.phase.get() == DragPhase::Dragging && drag.screen.with(|on| *on == screen_name)
            })
        };
        let last_names: Prop<Vec<String>> = Prop::new(Vec::new());
        let names = {
            let (shown, drag, last_names) = (shown.clone(), drag.clone(), last_names.clone());
            Memo::new(move || {
                if shown.get() {
                    drag.drop_buttons.get()
                } else {
                    last_names.get()
                }
            })
        };
        let metrics: Vec<Text> = NAMES
            .iter()
            .map(|name| {
                let text = icon::text(shell);
                item.add_child(&text);
                text.visible.set(false);
                text.text.set(label_of(name).to_owned());
                let profile = profile.clone();
                text.font_size
                    .bind(move || icon::pixel_size(profile.dp(16.0)));
                text.font_weight.set(icon::MEDIUM);
                text
            })
            .collect();
        let button_height = {
            let (profile, height) = (profile.clone(), metrics[0].implicit_height.clone());
            Memo::new(move || {
                2.0 * profile.dp(8.0) + profile.dp(20.0).max(f64::from(height.get()).ceil())
            })
        };
        let advances: Vec<Prop<f32>> = metrics
            .iter()
            .map(|text| text.implicit_width.clone())
            .collect();
        let labelled_sizes = {
            let (names, profile, button_height) =
                (names.clone(), profile.clone(), button_height.clone());
            Memo::new(move || {
                let height = button_height.get();
                names
                    .get()
                    .into_iter()
                    .map(|name| {
                        let index = NAMES.iter().position(|known| *known == name).unwrap_or(0);
                        let advance = f64::from(advances[index].get()).ceil();
                        ButtonSize {
                            width: 2.0 * profile.dp(16.0)
                                + profile.dp(20.0)
                                + profile.dp(8.0)
                                + advance,
                            height,
                            name,
                        }
                    })
                    .collect::<Vec<_>>()
            })
        };
        let text_shown = {
            let (sizes, area, profile) = (labelled_sizes.clone(), area.clone(), profile.clone());
            Memo::new(move || {
                let dp = |value: f64| profile.dp(value);
                home_desktop::drop_bar_fits(&sizes.get(), &area.get(), &dp)
            })
        };
        let buttons = {
            let (text_shown, sizes, names, area, profile, button_height) = (
                text_shown.clone(),
                labelled_sizes.clone(),
                names.clone(),
                area.clone(),
                profile.clone(),
                button_height.clone(),
            );
            Memo::new(move || {
                let sizes = if text_shown.get() {
                    sizes.get()
                } else {
                    let height = button_height.get();
                    names
                        .get()
                        .into_iter()
                        .map(|name| ButtonSize {
                            name,
                            width: 2.0 * profile.dp(16.0) + profile.dp(20.0),
                            height,
                        })
                        .collect()
                };
                let dp = |value: f64| profile.dp(value);
                home_desktop::drop_bar_buttons(&sizes, &area.get(), &dp)
            })
        };
        let selected = {
            let (shown, drag) = (shown.clone(), drag.clone());
            Memo::new(move || {
                if !shown.get() {
                    return String::new();
                }
                drag.target.with(|target| match target {
                    Target::DropButton { name } => name.clone(),
                    _ => String::new(),
                })
            })
        };

        {
            let shown = shown.clone();
            item.opacity
                .bind(move || if shown.get() { 1.0 } else { 0.0 });
        }
        item.opacity
            .behavior(Anim::duration_ms(drag_motion::BAR_FADE_MS as u64).easing(Easing::InQuad));
        {
            let opacity = item.opacity.clone();
            item.visible.bind(move || opacity.get() > 0.0);
        }

        let repeater = {
            let (shell, profile, text_shown, selected) = (
                shell.clone(),
                profile.clone(),
                text_shown.clone(),
                selected.clone(),
            );
            Repeater::new(move |delegate: &Delegate<BarButton>| {
                let button = DropTargetButton::new(&shell, profile.clone());
                let data = delegate.data.clone();
                {
                    let data = data.clone();
                    button
                        .item
                        .x
                        .bind(move || data.with(|button| button.rect.x as f32));
                }
                {
                    let data = data.clone();
                    button
                        .item
                        .y
                        .bind(move || data.with(|button| button.rect.y as f32));
                }
                {
                    let data = data.clone();
                    button
                        .item
                        .width
                        .bind(move || data.with(|button| button.rect.width as f32));
                }
                {
                    let data = data.clone();
                    button
                        .item
                        .height
                        .bind(move || data.with(|button| button.rect.height as f32));
                }
                {
                    let data = data.clone();
                    button
                        .name
                        .bind(move || data.with(|button| button.name.clone()));
                }
                {
                    let text_shown = text_shown.clone();
                    button.text_shown.bind(move || text_shown.get());
                }
                {
                    let selected = selected.clone();
                    button
                        .selected
                        .bind(move || data.with(|button| selected.with(|on| *on == button.name)));
                }
                let item = button.item.clone();
                item.scope().on_drop(move || drop(button));
                item
            })
        };
        item.add_child(&repeater);
        let rows = Prop::new(Vec::new());
        {
            let buttons = buttons.clone();
            rows.bind(move || buttons.get());
        }
        repeater
            .model
            .set(Some(model_from_prop(&rows, |button: &BarButton| {
                button.name.clone()
            })));

        let bar = Rc::new(DropTargetBar {
            item,
            profile,
            area,
            screen_name,
            shown,
            names,
            last_names,
            button_height,
            labelled_sizes,
            text_shown,
            buttons,
            selected,
            shell: shell.clone(),
            drag,
            metrics,
            repeater,
            _rows: rows,
        });
        bar.connect();
        bar
    }

    /// `onShownChanged`, `onButtonsChanged`, `Component.onDestruction`.
    fn connect(self: &Rc<Self>) {
        let scope = self.item.scope();
        let weak: Weak<DropTargetBar> = Rc::downgrade(self);
        {
            let weak = weak.clone();
            scope.add(self.shown.on_change(move |&shown| {
                if let Some(bar) = weak.upgrade() {
                    if shown {
                        bar.last_names.set(bar.drag.drop_buttons.get_untracked());
                    }
                    bar.publish();
                }
            }));
        }
        {
            let weak = weak.clone();
            scope.add(self.buttons.on_change(move |_| {
                if let Some(bar) = weak.upgrade() {
                    bar.publish();
                }
            }));
        }
        let (drag, screen) = (self.drag.clone(), self.screen_name.clone());
        scope.on_drop(move || drag.publish_zone(&screen, Zone::DropBar(None)));
    }

    /// `publish()`.
    pub fn publish(&self) {
        if !self.shown.get_untracked() {
            self.drag
                .publish_zone(&self.screen_name, Zone::DropBar(None));
            return;
        }
        let buttons = self
            .buttons
            .get_untracked()
            .into_iter()
            .map(|button| DropBarButton {
                name: button.name,
                rect: button.hit_rect,
            })
            .collect();
        self.drag.publish_zone(
            &self.screen_name,
            Zone::DropBar(Some(DropBarZone { buttons })),
        );
    }
}

/// `labelOf(name)`: "Remove", "Add to desktop", "Uninstall", anything else "Cancel".
pub fn label_of(name: &str) -> &'static str {
    match name {
        "remove" => "Remove",
        "desktop" => "Add to desktop",
        "uninstall" => "Uninstall",
        _ => "Cancel",
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hyper_shell_logic::core::drag_targets::Source;
    use hyper_shell_logic::core::home_items::{Container, Kind};
    use hypertk::core::geom::Size;
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::core::drag_controller::DragItem;
    use crate::core::drag_controller::testing::{SCREEN, on_desktop, shell};
    use crate::core::screen_profile::ScreenInfo;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    struct Fixture {
        shell: Shell,
        window: HeadlessWindow,
        bar: Rc<DropTargetBar>,
    }

    fn fixture() -> Fixture {
        let shell = shell();
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed(SCREEN, 1280.0, 720.0, 1.0));
        let window = HeadlessWindow::new(Size::new(1280.0, 720.0));
        let bar = DropTargetBar::new(&shell, profile);
        window.content_item().add_child(&bar.item);
        bar.item.anchors().fill(Some(&window.content_item()));
        window.frame(ms(1000));
        Fixture { shell, window, bar }
    }

    fn lift(f: &Fixture, item: DragItem, container: Container) {
        assert!(f.shell.drag_controller.begin(
            SCREEN,
            item,
            Source {
                output: SCREEN.to_owned(),
                rect: Some(Rect::new(600.0, 500.0, 48.0, 48.0)),
                ..Source::new(container, container)
            },
            624.0,
            524.0,
            -24.0,
            -24.0,
            48.0,
            false,
            false
        ));
    }

    #[test]
    fn labels_and_symbols() {
        assert_eq!(label_of("remove"), "Remove");
        assert_eq!(label_of("desktop"), "Add to desktop");
        assert_eq!(label_of("uninstall"), "Uninstall");
        assert_eq!(label_of("cancel"), "Cancel");
        assert_eq!(label_of("other"), "Cancel");
        use crate::home::drop_target_button::symbol_of;
        assert_eq!(symbol_of("uninstall"), "delete");
        assert_eq!(symbol_of("desktop"), "add_to_home_screen");
        assert_eq!(symbol_of("remove"), "close");
        assert_eq!(symbol_of("cancel"), "close");
    }

    #[test]
    fn the_buttons_are_the_drags_laid_out_by_the_desktop_logic() {
        let f = fixture();
        assert!(!f.bar.shown.get());
        assert!(
            f.shell
                .drag_controller
                .zones
                .get()
                .get(SCREEN)
                .is_none_or(|zones| zones.drop_bar.is_none())
        );
        lift(
            &f,
            DragItem {
                id: String::new(),
                kind: Kind::App,
                app: "org.example.Files".to_owned(),
                ..DragItem::default()
            },
            Container::AllApps,
        );
        assert!(f.bar.shown.get());
        assert_eq!(f.bar.names.get(), ["cancel", "desktop", "uninstall"]);
        let profile = &f.bar.profile;
        let dp = |value: f64| profile.dp(value);
        let sizes = f.bar.labelled_sizes.get();
        assert_eq!(sizes.len(), 3);
        for size in &sizes {
            let advance = f64::from(
                f.bar.metrics[NAMES.iter().position(|name| *name == size.name).unwrap()]
                    .implicit_width
                    .get(),
            )
            .ceil();
            assert_eq!(size.width, 2.0 * dp(16.0) + dp(20.0) + dp(8.0) + advance);
            assert_eq!(size.height, f.bar.button_height.get());
        }
        let area = f.bar.area.get();
        assert_eq!(
            area,
            f.bar.profile.work_area.get(),
            "the work area by default"
        );
        assert_eq!(
            f.bar.text_shown.get(),
            home_desktop::drop_bar_fits(&sizes, &area, &dp)
        );
        assert_eq!(
            f.bar.buttons.get(),
            home_desktop::drop_bar_buttons(&sizes, &area, &dp)
        );
        // Published: each button's hit rect.
        let zone = f.shell.drag_controller.zones.get()[SCREEN]
            .drop_bar
            .clone()
            .expect("published");
        let expected: Vec<_> = f
            .bar
            .buttons
            .get()
            .into_iter()
            .map(|button| (button.name, button.hit_rect))
            .collect();
        let published: Vec<_> = zone
            .buttons
            .into_iter()
            .map(|button| (button.name, button.rect))
            .collect();
        assert_eq!(published, expected);
        // The one under the finger is selected.
        let uninstall = f
            .bar
            .buttons
            .get()
            .into_iter()
            .find(|button| button.name == "uninstall")
            .unwrap();
        f.shell
            .drag_controller
            .move_to(uninstall.rect.x + 4.0, uninstall.rect.y + 4.0, 0.0);
        assert_eq!(f.bar.selected.get(), "uninstall");
        assert_eq!(f.bar.repeater.count(), 3);
        // A narrow area: no text, icons alone.
        f.bar.area.set(Rect::new(0.0, 0.0, 200.0, 400.0));
        assert!(!f.bar.text_shown.get());
        assert!(
            f.bar
                .buttons
                .get()
                .iter()
                .all(|button| button.rect.width == 2.0 * dp(16.0) + dp(20.0))
        );
        f.shell.drag_controller.cancel();
    }

    #[test]
    fn a_desktop_item_gets_remove_and_the_bar_fades_over_175_ms() {
        let f = fixture();
        let id = f
            .shell
            .home_items
            .place_app("org.example.Browser", &on_desktop(0, 0));
        lift(
            &f,
            DragItem {
                id,
                kind: Kind::App,
                app: "org.example.Browser".to_owned(),
                ..DragItem::default()
            },
            Container::Desktop,
        );
        assert_eq!(f.bar.names.get(), ["remove"]);
        // DEFAULT_DRAG_FADE_DURATION 175 ms on the accelerate curve (InQuad): (100 / 175)² at 100 ms (the first frame
        // starts it).
        f.window.frame(ms(2000));
        f.window.frame(ms(2100));
        let opacity = f64::from(f.bar.item.opacity.get());
        let expected = (100.0_f64 / 175.0).powi(2);
        assert!((opacity - expected).abs() < 0.01, "{opacity} vs {expected}");
        f.window.frames(ms(2116), ms(2300), ms(16));
        assert_eq!(f.bar.item.opacity.get(), 1.0);
        f.shell.drag_controller.cancel();
        assert!(!f.bar.shown.get());
        assert_eq!(
            f.bar.names.get(),
            ["remove"],
            "the last names while fading out"
        );
        assert!(
            f.shell.drag_controller.zones.get()[SCREEN]
                .drop_bar
                .is_none(),
            "unpublished"
        );
        f.window.frames(ms(3000), ms(3300), ms(16));
        assert!(!f.bar.item.visible.get());
    }
}
