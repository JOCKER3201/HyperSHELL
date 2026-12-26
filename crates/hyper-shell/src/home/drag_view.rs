// Ported from hyper-shell (Apache-2.0):
//   Modules/Home/DragView.qml
// See LICENSES/Apache-2.0.txt.
//
// The dragged icon is Launcher3's DragView (dragndrop/DragView.java, DragLayer.animateViewIntoPosition,
// ButtonDropTarget.onDrop, FolderIcon.onDrop; AOSP android17-qpr2-release) as the QML file describes it.
//
// PORT: `from` is a `DropAnimation` whose easing is unused (the QML's `from` has none). The icon's `layer.effect:
// MultiEffect` is a `MultiEffect` item around the icon. The `Connections` to DragController are subscriptions in the
// item's scope. The view's own props belong to no item, so its animations run on its window's frame clock (set when
// they start). The `Behavior on followScale` is a `PropertyAnimation` started on each change of `liftScale`, from the
// current value, enabled while the view is visible or the lift scale is not 1: the lift changes in the same step that
// makes the view visible, and its 150 ms zoom must run (QML leaves the order of the two bindings open); back at 1
// while hidden it jumps.
//
// Owner: p3-home.

use std::rc::{Rc, Weak};

use hyper_shell_logic::core::drag_motion;
use hyper_shell_logic::core::drag_targets::Target;
use hyper_shell_logic::geometry::Point;
use hyper_shell_logic::home::home_desktop::{self, DropAnimation, DropResult, IconState};
use hypertk::anim::Easing;
use hypertk::{Anim, Animation, Item, Memo, MultiEffect, Prop, PropertyAnimation};

use crate::context::Shell;
use crate::core::drag_controller::{DragController, DragPhase, DropOutcome};
use crate::core::screen_profile::ScreenProfile;
use crate::widgets::app_icon::AppIcon;
use crate::widgets::folder_icon::PreviewItem;

/// The item as drawn, kept from the drag's start until the icon is gone (`shownItem`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShownItem {
    pub name: String,
    pub icon_name: String,
    /// A folder's apps; `None` for an app.
    pub folder_items: Option<Vec<PreviewItem>>,
}

/// The dragged icon (`DragView.qml`): the item's icon without its label under the finger, where it was picked up;
/// `pre_drag_view_scale` (6 dp) larger while the popup is up, lifted over 150 ms (OutCubic) with a shadow; 0.65 opaque
/// over a drop button. Let go, it lands as the drop says and then calls `DragController::animation_done`; a pre-drag
/// let go in place fades out over 150 ms. Fill the home overlay with `item`.
#[allow(
    dead_code,
    reason = "the QML component's members (docs/SHELL-P3.md) and the elements it keeps; not every member has a reader yet"
)]
pub struct DragView {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `screenName`.
    pub screen_name: String,
    /// `following`: a drag here that is not dropping.
    pub following: Memo<bool>,
    /// `shownItem`.
    pub shown_item: Prop<Option<ShownItem>>,
    /// `size`.
    pub size: Prop<f64>,
    /// `landing`, `from`, `to`, `progress`: the landing animation (`from`'s easing is unused).
    pub landing: Prop<bool>,
    pub from: Prop<DropAnimation>,
    pub to: Prop<DropAnimation>,
    pub progress: Prop<f64>,
    /// `settling`, `frozen`: a pre-drag let go in place fades where it is.
    pub settling: Prop<bool>,
    pub frozen: Prop<Point>,
    /// `eased`: `progress` through `to.easing`.
    pub eased: Memo<f64>,
    /// `overButton`.
    pub over_button: Memo<bool>,
    /// `visible`: following, landing or settling.
    pub visible: Memo<bool>,
    shell: Shell,
    drag: Rc<DragController>,
    /// `lift`, its `fade` and `followScale`.
    lift: Item,
    fade: Prop<f64>,
    /// `followScale` with its `Behavior` (`scale_animation`) and the `liftScale` it follows.
    follow_scale: Prop<f64>,
    lift_scale: Memo<f64>,
    scale_animation: PropertyAnimation<f64>,
    effect: MultiEffect,
    icon: Rc<AppIcon>,
    /// `landAnimation`, `settleAnimation`.
    land_animation: PropertyAnimation<f64>,
    settle_animation: PropertyAnimation<f64>,
}

/// `lerp(a, b, t)`.
fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

impl DragView {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>) -> Rc<DragView> {
        let drag = shell.drag_controller.clone();
        let screen_name = profile.screen.name.clone();
        let rest = DropAnimation {
            x: 0.0,
            y: 0.0,
            scale: 1.0,
            opacity: 1.0,
            easing: "linear",
        };
        let item = Item::new();
        item.set_debug_name("DragView");
        let following = {
            let (drag, screen_name) = (drag.clone(), screen_name.clone());
            Memo::new(move || {
                drag.active.get()
                    && drag.screen.with(|on| *on == screen_name)
                    && drag.phase.get() != DragPhase::Dropping
            })
        };
        let shown_item: Prop<Option<ShownItem>> = Prop::new(None);
        let size = Prop::new(48.0);
        let landing = Prop::new(false);
        let from = Prop::new(rest);
        let to = Prop::new(rest);
        let progress = Prop::new(0.0);
        let settling = Prop::new(false);
        let frozen = Prop::new(Point::default());
        let eased = {
            let (to, progress) = (to.clone(), progress.clone());
            Memo::new(move || eased(to.with(|to| to.easing), progress.get()))
        };
        let over_button = {
            let (following, drag) = (following.clone(), drag.clone());
            Memo::new(move || {
                following.get()
                    && drag.phase.get() == DragPhase::Dragging
                    && drag
                        .target
                        .with(|target| matches!(target, Target::DropButton { .. }))
            })
        };
        let visible = {
            let (following, landing, settling) =
                (following.clone(), landing.clone(), settling.clone());
            Memo::new(move || following.get() || landing.get() || settling.get())
        };
        {
            let visible = visible.clone();
            item.visible.bind(move || visible.get());
        }

        let lift = Item::new();
        lift.set_debug_name("DragView.lift");
        item.add_child(&lift);
        let fade = Prop::new(1.0);
        // pre_drag_view_scale: 6 dp larger while the popup is up, about the icon's centre.
        let lift_scale = {
            let (drag, following, size, profile) = (
                drag.clone(),
                following.clone(),
                size.clone(),
                profile.clone(),
            );
            Memo::new(move || {
                if drag.phase.get() == DragPhase::PreDrag && following.get() {
                    let size = size.get();
                    (size + profile.dp(drag_motion::PRE_DRAG_GROW_DP)) / size
                } else {
                    1.0
                }
            })
        };
        let follow_scale = Prop::new(1.0);
        let scale_animation = PropertyAnimation::new(
            &follow_scale,
            Anim::duration_ms(drag_motion::LIFT_MS as u64).easing(Easing::OutCubic),
        );
        {
            let (landing, from, to, eased, settling, frozen, drag) = (
                landing.clone(),
                from.clone(),
                to.clone(),
                eased.clone(),
                settling.clone(),
                frozen.clone(),
                drag.clone(),
            );
            lift.x.bind(move || {
                (if landing.get() {
                    lerp(from.with(|from| from.x), to.with(|to| to.x), eased.get())
                } else if settling.get() {
                    frozen.with(|frozen| frozen.x)
                } else {
                    drag.x.get() + drag.grab_x.get()
                }) as f32
            });
        }
        {
            let (landing, from, to, eased, settling, frozen, drag) = (
                landing.clone(),
                from.clone(),
                to.clone(),
                eased.clone(),
                settling.clone(),
                frozen.clone(),
                drag.clone(),
            );
            lift.y.bind(move || {
                (if landing.get() {
                    lerp(from.with(|from| from.y), to.with(|to| to.y), eased.get())
                } else if settling.get() {
                    frozen.with(|frozen| frozen.y)
                } else {
                    drag.y.get() + drag.grab_y.get()
                }) as f32
            });
        }
        {
            let size = size.clone();
            lift.width.bind(move || size.get() as f32);
        }
        {
            let size = size.clone();
            lift.height.bind(move || size.get() as f32);
        }
        {
            let (landing, from, to, eased, follow_scale) = (
                landing.clone(),
                from.clone(),
                to.clone(),
                eased.clone(),
                follow_scale.clone(),
            );
            lift.scale.bind(move || {
                (if landing.get() {
                    lerp(
                        from.with(|from| from.scale),
                        to.with(|to| to.scale),
                        eased.get(),
                    )
                } else {
                    follow_scale.get()
                }) as f32
            });
        }
        {
            let (landing, from, to, eased, fade) = (
                landing.clone(),
                from.clone(),
                to.clone(),
                eased.clone(),
                fade.clone(),
            );
            lift.opacity.bind(move || {
                let base = if landing.get() {
                    lerp(
                        from.with(|from| from.opacity),
                        to.with(|to| to.opacity),
                        eased.get(),
                    )
                } else {
                    1.0
                };
                (base * fade.get()) as f32
            });
        }

        // Material's level 4 elevation for the lifted icon, as the overview's carried window.
        let effect = MultiEffect::new();
        effect.set_debug_name("DragView.shadow");
        lift.add_child(&effect);
        effect.anchors().fill(Some(&lift));
        {
            let visible = visible.clone();
            effect.shadow_enabled.bind(move || visible.get());
        }
        effect.shadow_blur.set(0.7);
        effect.shadow_opacity.set(0.45);
        {
            let profile = profile.clone();
            effect
                .shadow_vertical_offset
                .bind(move || profile.dp(4.0) as f32);
        }
        {
            let theme = shell.theme.clone();
            effect.shadow_color.bind(move || theme.shadow.get());
        }
        effect.auto_padding_enabled.set(true);
        {
            let over_button = over_button.clone();
            effect.opacity.bind(move || {
                if over_button.get() {
                    drag_motion::BUTTON_HOVER_ALPHA as f32
                } else {
                    1.0
                }
            });
        }

        let icon = AppIcon::new(shell, profile.clone());
        effect.add_child(&icon.item);
        icon.item.anchors().fill(Some(&effect));
        {
            let shown = shown_item.clone();
            icon.icon_name.bind(move || {
                shown.with(|item| {
                    item.as_ref()
                        .map(|item| item.icon_name.clone())
                        .unwrap_or_default()
                })
            });
        }
        {
            let shown = shown_item.clone();
            icon.label.bind(move || {
                shown.with(|item| {
                    item.as_ref()
                        .map(|item| item.name.clone())
                        .unwrap_or_default()
                })
            });
        }
        {
            let shown = shown_item.clone();
            icon.folder_items.bind(move || {
                shown.with(|item| item.as_ref().and_then(|item| item.folder_items.clone()))
            });
        }
        {
            let size = size.clone();
            icon.icon_size.bind(move || size.get());
        }
        icon.show_label.set(false);

        let land_animation = PropertyAnimation::new(
            &progress,
            Anim::duration_ms(drag_motion::DROP_MIN_MS as u64),
        );
        land_animation.set_from(Some(0.0));
        land_animation.set_to(1.0);
        let settle_animation =
            PropertyAnimation::new(&fade, Anim::duration_ms(drag_motion::LIFT_MS as u64));
        settle_animation.set_from(Some(1.0));
        settle_animation.set_to(0.0);

        let view = Rc::new(DragView {
            item,
            profile,
            screen_name,
            following,
            shown_item,
            size,
            landing,
            from,
            to,
            progress,
            settling,
            frozen,
            eased,
            over_button,
            visible,
            shell: shell.clone(),
            drag,
            lift,
            fade,
            follow_scale,
            lift_scale,
            scale_animation,
            effect,
            icon,
            land_animation,
            settle_animation,
        });
        view.connect();
        view
    }

    /// The window's frame clock for the view's animations (their props belong to no item).
    fn on_window_clock(&self, animation: &impl Animation) {
        if let Some(window) = self.item.window() {
            animation.set_clock(window.clock());
        }
    }

    /// `followScale: liftScale` with its `Behavior` (enabled while visible or lifted: see the PORT note).
    fn lift_scale_changed(&self, scale: f64) {
        if self.visible.get_untracked() || scale != 1.0 {
            self.scale_animation.stop();
            self.on_window_clock(&self.scale_animation);
            self.scale_animation.set_from(None);
            self.scale_animation.set_to(scale);
            self.scale_animation.start();
        } else {
            self.scale_animation.stop();
            self.follow_scale.set(scale);
        }
    }

    /// The `Connections` to DragController and the animations' `onFinished`.
    fn connect(self: &Rc<Self>) {
        let scope = self.item.scope();
        let weak = Rc::downgrade(self);
        let with = |weak: &Weak<DragView>| weak.clone();
        {
            let weak = with(&weak);
            scope.add(self.lift_scale.on_change(move |&scale| {
                if let Some(view) = weak.upgrade() {
                    view.lift_scale_changed(scale);
                }
            }));
        }
        {
            let weak = with(&weak);
            scope.add(self.drag.pre_drag_started.connect(move |screen| {
                if let Some(view) = weak.upgrade()
                    && *screen == view.screen_name
                {
                    view.capture();
                }
            }));
        }
        {
            let weak = with(&weak);
            scope.add(self.drag.drag_started.connect(move |screen| {
                if let Some(view) = weak.upgrade()
                    && *screen == view.screen_name
                    && view.shown_item.with(Option::is_none)
                {
                    view.capture();
                }
            }));
        }
        {
            let weak = with(&weak);
            scope.add(self.drag.pre_drag_ended.connect(move |screen| {
                let Some(view) = weak.upgrade() else {
                    return;
                };
                if *screen != view.screen_name {
                    return;
                }
                view.frozen.set(Point {
                    x: f64::from(view.lift.x.get_untracked()),
                    y: f64::from(view.lift.y.get_untracked()),
                });
                view.settling.set(true);
                view.settle_animation.stop();
                view.on_window_clock(&view.settle_animation);
                view.settle_animation.start();
            }));
        }
        {
            let weak = with(&weak);
            scope.add(self.drag.dropped.connect(move |(screen, _, result)| {
                if let Some(view) = weak.upgrade()
                    && *screen == view.screen_name
                {
                    view.dropped(result);
                }
            }));
        }
        {
            let weak = with(&weak);
            scope.add(self.drag.ended.connect(move |screen| {
                if let Some(view) = weak.upgrade()
                    && *screen == view.screen_name
                    && !view.settling.get_untracked()
                    && !view.landing.get_untracked()
                {
                    view.shown_item.set(None);
                }
            }));
        }
        {
            let weak = with(&weak);
            scope.add(self.land_animation.finished().connect(move |()| {
                if let Some(view) = weak.upgrade() {
                    view.landing.set(false);
                    view.shown_item.set(None);
                    view.drag.animation_done();
                }
            }));
        }
        {
            let weak = with(&weak);
            scope.add(self.settle_animation.finished().connect(move |()| {
                if let Some(view) = weak.upgrade() {
                    view.settling.set(false);
                    view.shown_item.set(None);
                    view.fade.set(1.0);
                }
            }));
        }
    }

    /// `onDropped(screen, target, result)`: the landing from where the icon is now.
    fn dropped(&self, result: &DropOutcome) {
        let from = DropAnimation {
            x: f64::from(self.lift.x.get_untracked()),
            y: f64::from(self.lift.y.get_untracked()),
            scale: f64::from(self.lift.scale.get_untracked()),
            opacity: 1.0,
            easing: "linear",
        };
        self.from.set(from);
        self.to.set(home_desktop::drop_animation(
            Some(&DropResult {
                animation: result.animation,
                to: Some(result.to),
            }),
            self.size.get_untracked(),
            IconState {
                x: from.x,
                y: from.y,
                scale: from.scale,
            },
        ));
        self.progress.set(0.0);
        self.landing.set(true);
        let duration = if result.duration.is_finite() {
            result.duration
        } else {
            drag_motion::DROP_MIN_MS
        };
        self.land_animation
            .set_anim(Anim::duration_ms(duration.max(1.0) as u64));
        self.land_animation.stop();
        self.on_window_clock(&self.land_animation);
        self.land_animation.start();
    }

    /// `capture()`: takes what the dragged item looks like (its size `DragController.iconSize`, else `dp(48)`).
    pub fn capture(&self) {
        let Some(item) = self.drag.item.get_untracked() else {
            return;
        };
        let icon_size = self.drag.icon_size.get_untracked();
        self.size.set(if icon_size > 0.0 {
            icon_size
        } else {
            hypertk::untracked(|| self.profile.dp(48.0))
        });
        let home_items = &self.shell.home_items;
        let shown = hypertk::untracked(|| {
            if item.kind == hyper_shell_logic::core::home_items::Kind::Folder {
                let resolved = home_items.resolve(&item.id);
                ShownItem {
                    name: resolved
                        .as_ref()
                        .map_or_else(|| item.name.clone(), |resolved| resolved.name.clone()),
                    icon_name: String::new(),
                    folder_items: Some(
                        resolved
                            .map(|resolved| resolved.entries)
                            .unwrap_or_default()
                            .iter()
                            .map(|member| {
                                let entry = home_items.entry_of(&member.app);
                                PreviewItem {
                                    id: member.id.clone(),
                                    kind: "app".to_owned(),
                                    app: member.app.clone(),
                                    icon_name: entry
                                        .as_ref()
                                        .map(|entry| entry.icon().to_owned())
                                        .unwrap_or_default(),
                                    name: entry
                                        .as_ref()
                                        .map(|entry| entry.name().to_owned())
                                        .filter(|name| !name.is_empty())
                                        .unwrap_or_else(|| member.app.clone()),
                                }
                            })
                            .collect(),
                    ),
                }
            } else {
                let entry = home_items.entry_of(&item.app);
                let entry_name = entry
                    .as_ref()
                    .map(|entry| entry.name().to_owned())
                    .unwrap_or_default();
                ShownItem {
                    name: [entry_name, item.name.clone(), item.app.clone()]
                        .into_iter()
                        .find(|name| !name.is_empty())
                        .unwrap_or_default(),
                    icon_name: entry
                        .map(|entry| entry.icon().to_owned())
                        .unwrap_or_default(),
                    folder_items: None,
                }
            }
        });
        self.shown_item.set(Some(shown));
        self.landing.set(false);
        self.settling.set(false);
        self.settle_animation.stop();
        self.land_animation.stop();
        self.fade.set(1.0);
    }
}

/// `eased`: "decelerate1.5" `DragMotion.decelerate(progress, 1.5)`, "decelerate2" with 2, else `progress`.
pub fn eased(easing: &str, progress: f64) -> f64 {
    match easing {
        "decelerate1.5" => drag_motion::decelerate(progress, 1.5),
        "decelerate2" => drag_motion::decelerate(progress, 2.0),
        _ => progress,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hyper_shell_logic::core::drag_targets::{DropBarButton, DropBarZone, Source};
    use hyper_shell_logic::core::home_items::{Container, Kind};
    use hyper_shell_logic::geometry::Rect;
    use hypertk::core::geom::Size;
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::Shell;
    use crate::core::drag_controller::testing::{SCREEN, on_desktop, shell};
    use crate::core::drag_controller::{DragItem, Zone};
    use crate::core::screen_profile::ScreenInfo;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    struct Fixture {
        shell: Shell,
        window: HeadlessWindow,
        view: Rc<DragView>,
    }

    fn fixture() -> Fixture {
        let shell = shell();
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed(SCREEN, 1280.0, 720.0, 1.0));
        let window = HeadlessWindow::new(Size::new(1280.0, 720.0));
        let view = DragView::new(&shell, profile);
        window.content_item().add_child(&view.item);
        view.item.anchors().fill(Some(&window.content_item()));
        window.frame(ms(1000));
        Fixture {
            shell,
            window,
            view,
        }
    }

    fn lift(f: &Fixture, item: DragItem, with_popup: bool) {
        let rect = Rect::new(100.0, 200.0, 56.0, 56.0);
        assert!(f.shell.drag_controller.begin(
            SCREEN,
            item,
            Source {
                output: SCREEN.to_owned(),
                rect: Some(rect),
                ..Source::new(Container::Desktop, Container::Desktop)
            },
            120.0,
            230.0,
            -20.0,
            -30.0,
            56.0,
            true,
            with_popup
        ));
    }

    #[test]
    fn eased_is_the_drag_motions_decelerate() {
        assert_eq!(eased("decelerate1.5", 0.5), 1.0 - 0.5_f64.powf(3.0));
        assert_eq!(eased("decelerate2", 0.5), 1.0 - 0.5_f64.powf(4.0));
        assert_eq!(eased("linear", 0.3), 0.3);
    }

    #[test]
    fn it_captures_an_app_and_a_folder() {
        let f = fixture();
        let a = f
            .shell
            .home_items
            .place_app("org.example.Terminal", &on_desktop(0, 0));
        let b = f
            .shell
            .home_items
            .place_app("org.example.Notes", &on_desktop(1, 0));
        let folder = f.shell.home_items.create_folder(&a, &b);
        lift(
            &f,
            DragItem {
                id: folder.clone(),
                kind: Kind::Folder,
                app: String::new(),
                name: String::new(),
                items: Vec::new(),
            },
            true,
        );
        let shown = f.view.shown_item.get().expect("captured");
        assert_eq!(shown.icon_name, "");
        let names: Vec<_> = shown
            .folder_items
            .unwrap()
            .iter()
            .map(|member| member.name.clone())
            .collect();
        assert_eq!(names, ["Notes", "Terminal"]);
        assert_eq!(f.view.size.get(), 56.0, "DragController.iconSize");
        f.shell.drag_controller.release(120.0, 230.0, 0.0);
        f.window.frames(ms(1016), ms(1400), ms(16));
        assert!(f.view.shown_item.get().is_none());
        lift(
            &f,
            DragItem {
                id: String::new(),
                kind: Kind::App,
                app: "org.example.Browser".to_owned(),
                name: String::new(),
                items: Vec::new(),
            },
            false,
        );
        let shown = f.view.shown_item.get().expect("captured");
        assert_eq!(shown.name, "Browser");
        assert!(shown.folder_items.is_none());
    }

    #[test]
    fn the_pre_drag_lifts_the_icon_6_dp_larger_over_150_ms() {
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
            true,
        );
        assert!(f.view.visible.get());
        // At the finger plus the grab offset.
        assert_eq!((f.view.lift.x.get(), f.view.lift.y.get()), (100.0, 200.0));
        let target = (56.0 + 6.0) / 56.0;
        // The first frame starts it.
        f.window.frame(ms(2000));
        f.window.frame(ms(2075));
        // VIEW_ZOOM_DURATION 150 ms, OutCubic: at 75 ms 1 − 0.5³ = 0.875 of the way.
        let scale = f64::from(f.view.lift.scale.get());
        let expected = 1.0 + (target - 1.0) * 0.875;
        assert!((scale - expected).abs() < 1e-3, "{scale} vs {expected}");
        f.window.frames(ms(2091), ms(2300), ms(16));
        assert!((f64::from(f.view.lift.scale.get()) - target).abs() < 1e-6);
        // Let go in place: it fades where it is over 150 ms, then the item is gone.
        f.shell.drag_controller.release(120.0, 230.0, 0.0);
        assert!(f.view.settling.get());
        assert!(f.view.visible.get());
        f.window.frame(ms(3000));
        f.window.frame(ms(3075));
        // LIFT_MS 150 linear: half faded at 75 ms.
        let opacity = f.view.lift.opacity.get();
        assert!((opacity - 0.5).abs() < 0.01, "{opacity}");
        f.window.frames(ms(3091), ms(3300), ms(16));
        assert!(!f.view.settling.get());
        assert!(f.view.shown_item.get().is_none());
        assert_eq!(f.view.lift.opacity.get(), 1.0, "fade back at 1");
    }

    #[test]
    fn a_drop_lands_as_the_result_says_then_ends_the_drag() {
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
            false,
        );
        f.shell.drag_controller.move_to(400.0, 430.0, 0.0);
        f.shell.drag_controller.release(400.0, 430.0, 16.0);
        let result = f.shell.drag_controller.last_result.get().expect("a result");
        // Nothing there: back to its rect.
        assert!(f.view.landing.get());
        let from = IconState {
            x: 380.0,
            y: 400.0,
            scale: 1.0,
        };
        let to = home_desktop::drop_animation(
            Some(&DropResult {
                animation: result.animation,
                to: Some(result.to),
            }),
            56.0,
            from,
        );
        assert_eq!(f.view.to.get(), to);
        assert_eq!(to.easing, "decelerate1.5");
        f.window.frame(ms(2000));
        f.window.frame(ms(2016));
        let half = result.duration / 2.0;
        f.window.frame(ms(2016 + half as u64));
        let t = eased(to.easing, f.view.progress.get());
        let x = f64::from(f.view.lift.x.get());
        assert!((x - (380.0 + (to.x - 380.0) * t)).abs() < 0.01, "{x}");
        f.window.frames(ms(2032 + half as u64), ms(2600), ms(16));
        assert!(!f.view.landing.get());
        assert!(!f.shell.drag_controller.active.get(), "animationDone");
    }

    #[test]
    fn over_a_drop_button_it_is_0_65_opaque() {
        let f = fixture();
        let id = f
            .shell
            .home_items
            .place_app("org.example.Browser", &on_desktop(0, 0));
        f.shell.drag_controller.publish_zone(
            SCREEN,
            Zone::DropBar(Some(DropBarZone {
                buttons: vec![DropBarButton {
                    name: "remove".to_owned(),
                    rect: Rect::new(500.0, 0.0, 200.0, 80.0),
                }],
            })),
        );
        lift(
            &f,
            DragItem {
                id,
                kind: Kind::App,
                app: "org.example.Browser".to_owned(),
                ..DragItem::default()
            },
            false,
        );
        assert!(!f.view.over_button.get());
        assert_eq!(f.view.effect.opacity.get(), 1.0);
        f.shell.drag_controller.move_to(600.0, 40.0, 0.0);
        assert!(f.view.over_button.get());
        assert_eq!(
            f64::from(f.view.effect.opacity.get()),
            drag_motion::BUTTON_HOVER_ALPHA as f32 as f64
        );
        f.shell.drag_controller.cancel();
    }
}
