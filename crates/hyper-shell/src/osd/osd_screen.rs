// Ported from hyper-shell (Apache-2.0):
//   Modules/Osd/OsdScreen.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the window is a `LayerWindow` (overlay layer, anchored top and the end edge with `osdModel.placement`'s margins,
// size `pillSize`, exclusive zone -1, keyboard none, namespace `hyper-shell:osd`, transparent), made while wanted or
// fading (LazyLoader). `rtl` (`Qt.application.layoutDirection === Qt.RightToLeft`: Qt takes the application's layout
// direction from its language) is the messages locale's language (`LC_ALL`, `LC_MESSAGES`, `LANG`, the first one set)
// being one written right to left (Unicode CLDR's `characterOrder` right-to-left languages), read once: the pill then
// stands at the left edge and scales from its left. `Behavior on appear` with a duration that depends on `wanted` is a
// Behavior whose motion is set before each new target.
//
// Owner: p2-osd-power-tray-dialogs.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::OnceLock;

use hyper_shell_logic::geometry::Size as LogicSize;
use hyper_shell_logic::osd::osd_model::{self, EndEdge, PillSize, Placement};
use hypertk::anim::Easing;
use hypertk::core::geom::{Color, Insets, Size};
use hypertk::{
    Anchors, Anim, Behavior, KeyboardInteractivity, Layer, LayerWindow, LayerWindowOptions, Memo,
    Prop, Screen, Subscription, TransformOrigin,
};
use hypertk_svc_desktop::Locale;

use crate::context::Shell;
use crate::core::screen_profile::{ScreenInfo, ScreenProfile};
use crate::osd::osd::{Osd, OsdKind};
use crate::osd::osd_pill::OsdPill;

/// The namespace of the OSD's windows.
pub const NAMESPACE: &str = "hyper-shell:osd";

/// The pill on one screen (made by `Osd` for every screen).
pub struct OsdScreen {
    pub profile: Rc<ScreenProfile>,
    /// `wanted`.
    pub wanted: Memo<bool>,
    /// `rtl`: the layout direction is right to left.
    pub rtl: bool,
    /// `appear`: 0 to 1, animated.
    pub appear: Prop<f64>,
    /// `size`: `osdModel.pillSize(...)`.
    pub size: Memo<PillSize>,
    /// `place`: `osdModel.placement(...)`.
    pub place: Memo<Placement>,
    shell: Shell,
    osd: Weak<Osd>,
    appear_behavior: Behavior,
    /// `wanted || appear > 0`: the LazyLoader's `active` (kept: its change makes or closes the window).
    active: RefCell<Option<Memo<bool>>>,
    window: RefCell<Option<OsdWindow>>,
    subscriptions: RefCell<Vec<Subscription>>,
}

/// The window and its pill (the LazyLoader's item).
#[allow(
    dead_code,
    reason = "the QML file's properties (docs/SHELL.md section 22), read by its tests; the children live as long as it"
)]
struct OsdWindow {
    window: LayerWindow,
    pill: Rc<OsdPill>,
    _subscriptions: Vec<Subscription>,
}

/// `size`: the pill's width, slider height and height on a screen (`osdModel.pillSize(dp(60), dp(254), dp(96),
/// 3 * dp(4) + dp(48), workArea.height - 2 * dp(12))`).
pub fn pill_size(profile: &ScreenProfile) -> PillSize {
    osd_model::pill_size(
        profile.dp(60.0),
        profile.dp(254.0),
        profile.dp(96.0),
        3.0 * profile.dp(4.0) + profile.dp(48.0),
        profile.work_area.get().height - 2.0 * profile.dp(12.0),
    )
}

/// `place`: where the pill goes (`osdModel.placement(workArea, screen.width, size, dp(12), rtl)`).
pub fn placement(profile: &ScreenProfile, size: &PillSize, rtl: bool) -> Placement {
    osd_model::placement(
        &profile.work_area.get(),
        profile.screen.width.get(),
        &LogicSize::new(size.width, size.height),
        profile.dp(12.0),
        rtl,
    )
}

/// The languages written right to left: Unicode CLDR's locales whose `characterOrder` is right-to-left (Arabic,
/// Aramaic, Central Kurdish, Divehi, Persian, Hebrew, Kashmiri, Northern Luri, Mazanderani, N'Ko, Pashto, Sindhi,
/// Syriac, Uyghur, Urdu, Yiddish), with the withdrawn ISO 639 codes `iw` and `ji` that locale names still use.
const RIGHT_TO_LEFT_LANGUAGES: &[&str] = &[
    "ar", "arc", "ckb", "dv", "fa", "he", "iw", "ji", "ks", "lrc", "mzn", "nqo", "ps", "sd", "syr",
    "ug", "ur", "yi",
];

/// Whether a messages locale's language is written right to left (`false` without one: `C`, `POSIX`).
pub fn locale_is_right_to_left(locale: Option<&Locale>) -> bool {
    locale.is_some_and(|locale| {
        RIGHT_TO_LEFT_LANGUAGES
            .iter()
            .any(|language| locale.lang.eq_ignore_ascii_case(language))
    })
}

/// `Qt.application.layoutDirection === Qt.RightToLeft`: the environment's messages locale is right to left (read
/// once, as the application's layout direction).
pub fn layout_is_right_to_left() -> bool {
    static RIGHT_TO_LEFT: OnceLock<bool> = OnceLock::new();
    *RIGHT_TO_LEFT.get_or_init(|| locale_is_right_to_left(Locale::from_env().as_ref()))
}

/// `transformOrigin: rtl ? Item.Left : Item.Right`.
pub fn transform_origin(rtl: bool) -> TransformOrigin {
    if rtl {
        TransformOrigin::Left
    } else {
        TransformOrigin::Right
    }
}

impl OsdScreen {
    pub fn new(
        shell: &Shell,
        screen: &Screen,
        osd: &Rc<Osd>,
    ) -> Result<Rc<OsdScreen>, hypertk::Error> {
        let profile = ScreenProfile::new(shell, ScreenInfo::from_screen(screen));
        Ok(OsdScreen::with_profile(
            shell,
            profile,
            osd,
            layout_is_right_to_left(),
        ))
    }

    /// The pill on the screen of a profile, in a layout direction.
    fn with_profile(
        shell: &Shell,
        profile: Rc<ScreenProfile>,
        osd: &Rc<Osd>,
        rtl: bool,
    ) -> Rc<OsdScreen> {
        let wanted = {
            let (open, shown_screen, name) = (
                osd.open.clone(),
                osd.shown_screen.clone(),
                profile.screen.name.clone(),
            );
            Memo::new(move || open.get() && shown_screen.with(|shown| *shown == name))
        };
        let appear = Prop::new(if wanted.get_untracked() { 1.0 } else { 0.0 });
        let appear_behavior = appear.behavior(Anim::duration_ms(180).easing(Easing::OutCubic));
        let size = {
            let profile = profile.clone();
            Memo::new(move || pill_size(&profile))
        };
        let place = {
            let (profile, size) = (profile.clone(), size.clone());
            Memo::new(move || placement(&profile, &size.get(), rtl))
        };
        let screen = Rc::new(OsdScreen {
            profile,
            wanted,
            rtl,
            appear,
            size,
            place,
            shell: shell.clone(),
            osd: Rc::downgrade(osd),
            appear_behavior,
            active: RefCell::new(None),
            window: RefCell::new(None),
            subscriptions: RefCell::new(Vec::new()),
        });
        let mut subscriptions = Vec::new();
        {
            let weak = Rc::downgrade(&screen);
            subscriptions.push(screen.wanted.on_change(move |&wanted| {
                if let Some(screen) = weak.upgrade() {
                    screen.appear_behavior.set_anim(
                        Anim::duration_ms(if wanted { 180 } else { 140 }).easing(Easing::OutCubic),
                    );
                    screen.appear.set(if wanted { 1.0 } else { 0.0 });
                }
            }));
        }
        // The window exists only while the pill is up (or fading).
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

    /// Makes or closes the window.
    fn set_window(&self, active: bool) {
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
        let Some(osd) = self.osd.upgrade() else {
            return;
        };
        match self.make_window(&osd) {
            Ok(window) => *self.window.borrow_mut() = Some(window),
            Err(error) => log::warn!("{}: {error}", self.profile.screen.name),
        }
    }

    fn make_window(&self, osd: &Rc<Osd>) -> Result<OsdWindow, hypertk::Error> {
        let size = self.size.get_untracked();
        let place = self.place.get_untracked();
        let window = LayerWindow::new(
            self.shell.app(),
            LayerWindowOptions {
                layer: Layer::Overlay,
                anchors: anchors_of(place.end_edge),
                size: Size::new(size.width as f32, place.height as f32),
                exclusive_zone: -1,
                margins: margins_of(&place),
                keyboard: KeyboardInteractivity::None,
                namespace: NAMESPACE.to_owned(),
                output: Some(self.profile.screen.name.clone()),
                ..LayerWindowOptions::default()
            },
        )?;
        window.window().color().set(Color::TRANSPARENT);
        {
            let place = self.place.clone();
            window
                .props()
                .anchors
                .bind(move || anchors_of(place.get().end_edge));
        }
        {
            let place = self.place.clone();
            window
                .props()
                .margins
                .bind(move || margins_of(&place.get()));
        }
        {
            let (size, place) = (self.size.clone(), self.place.clone());
            window
                .props()
                .size
                .bind(move || Size::new(size.get().width as f32, place.get().height as f32));
        }
        let root = window.window().content_item();
        let pill = self.make_pill(osd, &root);
        let mut subscriptions = Vec::new();
        {
            let (weak, wanted) = (Rc::downgrade(osd), self.wanted.clone());
            subscriptions.push(pill.held.on_change(move |&held| {
                if wanted.get_untracked()
                    && let Some(osd) = weak.upgrade()
                {
                    osd.hold(held);
                }
            }));
        }
        Ok(OsdWindow {
            window,
            pill,
            _subscriptions: subscriptions,
        })
    }

    /// The pill, bound to the OSD, in `parent` (filled).
    fn make_pill(&self, osd: &Rc<Osd>, parent: &hypertk::Item) -> Rc<OsdPill> {
        let pill = OsdPill::new(&self.shell, self.profile.clone());
        parent.add_child(&pill.item);
        pill.item.anchors().fill(Some(parent));
        {
            let size = self.size.clone();
            pill.slider_height.bind(move || size.get().slider_height);
        }
        {
            let appear = self.appear.clone();
            pill.item.opacity.bind(move || appear.get() as f32);
        }
        {
            let appear = self.appear.clone();
            pill.item
                .scale
                .bind(move || (0.92 + 0.08 * appear.get()) as f32);
        }
        pill.item.transform_origin.set(transform_origin(self.rtl));
        {
            let level = osd.level.clone();
            pill.level.bind(move || level.get());
        }
        {
            let muted = osd.muted.clone();
            pill.muted.bind(move || muted.get());
        }
        {
            let label = osd.label.clone();
            pill.label.bind(move || label.get());
        }
        {
            let icon = osd.button_icon.clone();
            pill.button_icon.bind(move || icon.get());
        }
        {
            let kind = osd.kind.clone();
            pill.button_active
                .bind(move || kind.get() == OsdKind::Volume);
        }
        {
            let minimum = osd.minimum.clone();
            pill.minimum.bind(move || minimum.get());
        }
        let weak = Rc::downgrade(osd);
        {
            let weak = weak.clone();
            pill.level_requested
                .connect(move |&level| {
                    if let Some(osd) = weak.upgrade() {
                        osd.set_level(level);
                    }
                })
                .detach();
        }
        {
            let weak = weak.clone();
            pill.step_requested
                .connect(move |&direction| {
                    if let Some(osd) = weak.upgrade() {
                        osd.step_level(direction);
                    }
                })
                .detach();
        }
        {
            let weak = weak.clone();
            pill.button_clicked
                .connect(move |_| {
                    if let Some(osd) = weak.upgrade() {
                        osd.toggle_mute();
                    }
                })
                .detach();
        }
        pill.touched
            .connect(move |_| {
                if let Some(osd) = weak.upgrade() {
                    osd.keep_open();
                }
            })
            .detach();
        pill
    }

    /// The pill while the window is there.
    #[cfg(test)]
    pub fn pill(&self) -> Option<Rc<OsdPill>> {
        self.window
            .borrow()
            .as_ref()
            .map(|window| window.pill.clone())
    }

    pub fn close(&self) {
        self.subscriptions.borrow_mut().clear();
        if let Some(window) = self.window.borrow_mut().take() {
            window.window.close();
        }
    }
}

fn anchors_of(edge: EndEdge) -> Anchors {
    Anchors::TOP
        | match edge {
            EndEdge::Right => Anchors::RIGHT,
            EndEdge::Left => Anchors::LEFT,
        }
}

fn margins_of(place: &Placement) -> Insets {
    Insets {
        left: place.inset as f32,
        top: place.top as f32,
        right: place.inset as f32,
        bottom: 0.0,
    }
}

#[cfg(test)]
mod tests {
    use hyper_shell_logic::geometry::Rect;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};

    #[test]
    fn placement_on_a_screen() {
        let shell = ShellContext::headless(HeadlessOptions {
            input: Some(r#"{"pointer": true}"#.into()),
            ..HeadlessOptions::default()
        });
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
        let size = pill_size(&profile);
        let work = profile.work_area.get();
        let dp = |value: f64| profile.dp(value);
        // pillSize: the preferred slider unless the work area is smaller (never below 96 dp).
        let fixed = 3.0 * dp(4.0) + dp(48.0);
        let slider = (work.height - 2.0 * dp(12.0) - fixed).clamp(dp(96.0), dp(254.0));
        assert_eq!(size.width, dp(60.0));
        assert!((size.slider_height - slider).abs() < 1e-9);
        assert!((size.height - (slider + fixed)).abs() < 1e-9);
        // placement: at the right edge of the work area, 12 dp in, in the middle of its height.
        let place = placement(&profile, &size, false);
        assert_eq!(place.end_edge, EndEdge::Right);
        let height = size.height.min(work.height - 2.0 * dp(12.0));
        assert!((place.height - height).abs() < 1e-9);
        assert!((place.inset - (1280.0 - (work.x + work.width) + dp(12.0))).abs() < 1e-9);
        assert!((place.top - (work.y + (work.height - height) / 2.0)).abs() < 1e-9);
        // The window's anchors and margins.
        assert_eq!(anchors_of(place.end_edge), Anchors::TOP | Anchors::RIGHT);
        let margins = margins_of(&place);
        assert_eq!(margins.top, place.top as f32);
        assert_eq!(margins.right, place.inset as f32);
        // A short work area: the slider shrinks to its minimum, and the pill to the room.
        let low = osd_model::placement(
            &Rect::new(0.0, 100.0, 800.0, 150.0),
            800.0,
            &LogicSize::new(dp(60.0), dp(96.0) + fixed),
            dp(12.0),
            false,
        );
        assert!((low.height - (150.0 - 2.0 * dp(12.0))).abs() < 1e-9);
    }

    #[test]
    fn wanted_on_the_shown_screen_only() {
        let shell = ShellContext::headless(HeadlessOptions {
            screen_names: vec!["HEADLESS-1".into(), "HEADLESS-2".into()],
            ..HeadlessOptions::default()
        });
        let osd = Osd::new(&shell).unwrap();
        let first = OsdScreen::with_profile(
            &shell,
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0)),
            &osd,
            false,
        );
        let second = OsdScreen::with_profile(
            &shell,
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-2", 1920.0, 1080.0, 1.5)),
            &osd,
            false,
        );
        assert!(!first.wanted.get());
        assert!(first.pill().is_none());
        osd.shown_screen.set("HEADLESS-2".into());
        osd.open.set(true);
        assert!(!first.wanted.get());
        assert!(second.wanted.get());
        osd.open.set(false);
        assert!(!second.wanted.get());
        first.close();
        second.close();
    }

    #[test]
    fn right_to_left_languages() {
        let rtl = |name: &str| locale_is_right_to_left(Locale::parse(name).as_ref());
        // Unicode CLDR: Arabic, Hebrew (and its withdrawn code), Persian, Urdu are written right to left.
        assert!(rtl("ar_EG.UTF-8"));
        assert!(rtl("he_IL.UTF-8"));
        assert!(rtl("iw_IL"));
        assert!(rtl("fa_IR"));
        assert!(rtl("ur_PK.UTF-8"));
        assert!(rtl("ckb_IQ"));
        // Left to right: other languages, and no locale (C, POSIX, unset).
        assert!(!rtl("en_US.UTF-8"));
        assert!(!rtl("pl_PL.UTF-8"));
        assert!(!rtl("C"));
        assert!(!rtl("POSIX"));
        assert!(!locale_is_right_to_left(None));
        // The messages locale decides: `LC_ALL` before `LC_MESSAGES` before `LANG`.
        let lookup = |vars: &'static [(&'static str, &'static str)]| {
            Locale::from_lookup(move |name| {
                vars.iter()
                    .find(|(var, _)| *var == name)
                    .map(|(_, value)| (*value).into())
            })
        };
        assert!(locale_is_right_to_left(
            lookup(&[("LC_MESSAGES", "he_IL.UTF-8"), ("LANG", "en_US.UTF-8")]).as_ref()
        ));
        assert!(!locale_is_right_to_left(
            lookup(&[("LC_ALL", "en_US.UTF-8"), ("LC_MESSAGES", "ar_EG.UTF-8")]).as_ref()
        ));
    }

    #[test]
    fn right_to_left_the_pill_stands_at_the_left_edge() {
        let shell = ShellContext::headless(HeadlessOptions {
            screen_names: vec!["HEADLESS-1".into()],
            ..HeadlessOptions::default()
        });
        let osd = Osd::new(&shell).unwrap();
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
        let screen = OsdScreen::with_profile(&shell, profile.clone(), &osd, true);
        assert!(screen.rtl);
        let work = profile.work_area.get();
        let dp = |value: f64| profile.dp(value);
        // osdModel.placement with rtl: the left end edge, inset from the work area's x.
        let place = screen.place.get();
        assert_eq!(place.end_edge, EndEdge::Left);
        assert!((place.inset - (work.x + dp(12.0))).abs() < 1e-9);
        assert!((place.top - (work.y + (work.height - place.height) / 2.0)).abs() < 1e-9);
        // The window: anchored top and left, the inset as its left margin.
        assert_eq!(anchors_of(place.end_edge), Anchors::TOP | Anchors::LEFT);
        assert_eq!(margins_of(&place).left, place.inset as f32);
        // The pill grows from its left edge (the right one left to right).
        let parent = hypertk::Item::new();
        let pill = screen.make_pill(&osd, &parent);
        assert_eq!(pill.item.transform_origin.get(), TransformOrigin::Left);
        let ltr = OsdScreen::with_profile(&shell, profile, &osd, false);
        assert_eq!(ltr.place.get().end_edge, EndEdge::Right);
        let pill = ltr.make_pill(&osd, &parent);
        assert_eq!(pill.item.transform_origin.get(), TransformOrigin::Right);
        screen.close();
        ltr.close();
    }
}
