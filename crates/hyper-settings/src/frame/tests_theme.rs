// hyper-shell, no QML counterpart: the open window follows the host's theme (docs/SETTINGS.md sections 6.3 and 13.2):
// a dark-mode flip and a scheme change of the host's `ThemeSource` recolour the surfaces, the text, the sidebar's
// badges and the focus ring at once, with no colour of the previous scheme left in the scene. Expected values come
// from the role table the test hands the window, DMS's surface mapping (Common/Theme.qml) and its accents
// (Accents.derive, `theme::derive_accent`).
//
// Owner: settings-core.

use std::collections::BTreeSet;
use std::rc::Rc;
use std::time::Duration;

use hypertk::core::geom::{Color, Size};
use hypertk::input::{DeviceClass, Keysym, MotionAction};
use hypertk::scene::{Fill, NodeId, NodeKind, Scene};
use hypertk::testing::HeadlessWindow;
use hypertk::{Item, Prop};

use crate::compositor::CompositorSync;
use crate::controls::ControlKind;
use crate::frame::overlay::Overlay;
use crate::frame::view::SettingsView;
use crate::host::{LocalDateTime, RoleTable, ThemeSource};
use crate::page::{Navigator, PageContext, PageSpec, RowSpec, SectionSpec};
use crate::search::SearchIndex;
use crate::services::{ServiceConfig, Services};
use crate::style::Style;
use crate::testing;
use crate::theme::{GROUP_ACCENTS, Surface, Theme, argb_of_color, derive_accent, roles};

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

/// Two categories (two sidebar badges of different groups), a page with a toggle row and a hub row's worth of text.
fn pages() -> Vec<PageSpec> {
    vec![
        PageSpec::new("appearance", "appearance", "Appearance", "palette").section(
            SectionSpec::new(
                "Clock",
                vec![
                    RowSpec::key("/org/gnome/desktop/interface/locate-pointer", "Seconds")
                        .control(ControlKind::TOGGLE),
                    RowSpec::key("/org/gnome/desktop/interface/overlay-scrolling", "Date")
                        .control(ControlKind::TOGGLE),
                ],
            ),
        ),
        PageSpec::new(
            "notifications",
            "notifications",
            "Notifications",
            "notifications",
        )
        .section(SectionSpec::untitled(vec![
            RowSpec::key("/org/hyperde/shell/do-not-disturb", "Do not disturb")
                .control(ControlKind::TOGGLE),
        ])),
    ]
}

/// The window on a theme whose mode and roles the test changes while it is open (the host's `ThemeSource` as the
/// shell hands it: memos over its theme's props). Animations are off: a recolour lands in the next frame.
fn themed_view(
    dark: &Prop<bool>,
    scheme: &Prop<Rc<RoleTable>>,
) -> (HeadlessWindow, Rc<PageContext>, SettingsView) {
    let source = ThemeSource {
        scheme: scheme.read_only(),
        dark: dark.read_only(),
    };
    let theme = Theme::new(&source);
    let style = Style::new(
        Prop::new(1.0).read_only(),
        testing::fonts(),
        Prop::new(false).read_only(),
    );
    let dir = testing::tmp_dir("settings-theme");
    let services = Services::new(ServiceConfig::headless(&dir), None);
    let store = testing::gnome_store();
    let compositor =
        CompositorSync::start(&services, Some(store.clone()), Vec::new(), Vec::new(), None);
    let window = HeadlessWindow::new(Size::new(1100.0, 800.0));
    let overlay = Overlay::styled(Item::new(), theme.clone(), style.clone());
    window.content_item().add_child(overlay.item());
    overlay.item().anchors().fill(Some(&window.content_item()));
    let context = Rc::new(PageContext {
        store,
        compositor,
        services,
        theme,
        style,
        overlay,
        navigator: Navigator::inert(),
        app: None,
        clock: Prop::new(LocalDateTime::default()).read_only(),
    });
    let pages = pages();
    let index = SearchIndex::build(&pages, context.store.model());
    let view = SettingsView::new(&window.content_item(), context.clone(), pages, index);
    window.frame(ms(16));
    (window, context, view)
}

/// What a drawn node paints with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Paint {
    Fill(u32),
    Border(u32),
    Text(u32),
}

impl Paint {
    /// The colour without its alpha (a state layer is its role at a low alpha).
    fn rgb(self) -> u32 {
        match self {
            Paint::Fill(argb) | Paint::Border(argb) | Paint::Text(argb) => argb & 0x00ff_ffff,
        }
    }
}

/// Every colour the visible part of the window's scene paints with (transparent paints left out).
fn paints(window: &HeadlessWindow) -> BTreeSet<Paint> {
    fn walk(scene: &Scene, id: NodeId, out: &mut BTreeSet<Paint>) {
        if !scene.is_visible(id) {
            return;
        }
        let opaque = |color: Color| color.a > 0.0;
        match scene.kind(id) {
            NodeKind::Rect(rect) => {
                if let Fill::Solid(color) = rect.fill
                    && opaque(color)
                {
                    out.insert(Paint::Fill(argb_of_color(color)));
                }
                if let Some(border) = rect.border
                    && border.width > 0.0
                    && opaque(border.color)
                {
                    out.insert(Paint::Border(argb_of_color(border.color)));
                }
            }
            NodeKind::Text(text) if opaque(text.color) => {
                out.insert(Paint::Text(argb_of_color(text.color)));
            }
            _ => {}
        }
        for child in scene.children(id) {
            walk(scene, *child, out);
        }
    }
    let scene = window.window().scene();
    let mut out = BTreeSet::new();
    walk(&scene, scene.root(), &mut out);
    out
}

/// A role's colour in a table, `[dark, light]` picked by `dark`, as `0xAARRGGBB`.
fn role(table: &RoleTable, name: &str, dark: bool) -> u32 {
    let [dark_color, light_color] = table[name];
    argb_of_color(if dark { dark_color } else { light_color })
}

/// The RGB values only one side of a table has: `dark` true gives the colours of dark mode that light mode lacks.
fn only_in(table: &RoleTable, dark: bool) -> BTreeSet<u32> {
    let side = |dark: bool| -> BTreeSet<u32> {
        table
            .keys()
            .map(|name| role(table, name, dark) & 0x00ff_ffff)
            .collect()
    };
    side(dark).difference(&side(!dark)).copied().collect()
}

/// The table with its dark and light colours swapped: another scheme, every role a different colour.
fn swapped(table: &RoleTable) -> RoleTable {
    table
        .iter()
        .map(|(name, [dark, light])| (name.clone(), [*light, *dark]))
        .collect()
}

/// Checks that the window paints with `table`'s colours of `dark` mode and with none of the other mode's.
fn assert_painted_with(
    window: &HeadlessWindow,
    view: &SettingsView,
    table: &RoleTable,
    dark: bool,
) {
    let drawn = paints(window);
    let stale: Vec<String> = drawn
        .iter()
        .filter(|paint| only_in(table, !dark).contains(&paint.rgb()))
        .map(|paint| format!("{paint:08x?}"))
        .collect();
    assert!(
        stale.is_empty(),
        "colours of the other mode still drawn (dark {dark}): {stale:?}"
    );
    // DMS's surfaces: the window, the content pane, the rows.
    for surface in [Surface::Window, Surface::Pane, Surface::Row] {
        let expected = Paint::Fill(role(table, surface.role(), dark));
        assert!(
            drawn.contains(&expected),
            "{surface:?} is not drawn in {expected:08x?} (dark {dark}): {drawn:08x?}"
        );
    }
    // The text: titles in onSurface, hints and section labels in their roles.
    let text = Paint::Text(role(table, roles::ON_SURFACE, dark));
    assert!(
        drawn.contains(&text),
        "no text in {text:08x?}: {drawn:08x?}"
    );
    // The focus ring: 2 dp of `primary`.
    let ring = Paint::Border(role(table, roles::PRIMARY, dark));
    assert!(
        drawn.contains(&ring),
        "no focus ring in {ring:08x?}: {drawn:08x?}"
    );
    // The sidebar's badges: the group accents derived from this mode's `primary`.
    let primary = role(table, roles::PRIMARY, dark);
    for (category, slot) in [
        ("appearance", GROUP_ACCENTS[0]),
        ("notifications", GROUP_ACCENTS[1]),
    ] {
        let (fill, glyph, _) = view.category_badge(category).expect("a badge");
        let (expected_fill, expected_glyph) = derive_accent(primary, !dark, slot);
        assert_eq!(
            argb_of_color(fill),
            expected_fill | 0xff00_0000,
            "{category}'s badge (dark {dark})"
        );
        assert_eq!(
            argb_of_color(glyph),
            expected_glyph | 0xff00_0000,
            "{category}'s glyph (dark {dark})"
        );
        assert!(drawn.contains(&Paint::Fill(expected_fill | 0xff00_0000)));
    }
}

#[test]
fn a_theme_change_recolours_the_open_window_at_once() {
    let baseline = ThemeSource::baseline(true).scheme.get_untracked();
    let dark = Prop::new(true);
    let scheme = Prop::new(baseline.clone());
    let (window, _context, view, ..) = themed_view(&dark, &scheme);
    assert!(view.open_target("appearance").is_ok());
    window.frame(ms(32));
    // Keyboard focus on the first row draws its ring.
    let row = view
        .page_view("appearance")
        .and_then(|page| page.row("/org/gnome/desktop/interface/locate-pointer"))
        .expect("the row");
    let at = row.item().window_bounds().center();
    window.motion(MotionAction::Down, DeviceClass::Mouse, at, ms(40));
    window.motion(MotionAction::Up, DeviceClass::Mouse, at, ms(50));
    window.press_key(Keysym::TAB, 0, None, ms(60));
    window.press_key(Keysym::ISO_LEFT_TAB, 1, None, ms(70));
    window.frame(ms(80));
    assert!(row.item().active_focus().get_untracked());
    // The check knows both sides: the baseline's dark and light modes differ in every surface.
    assert!(!only_in(&baseline, true).is_empty());
    assert_painted_with(&window, &view, &baseline, true);

    // Dark mode off: the next frame is light.
    dark.set(false);
    window.frame(ms(96));
    assert_painted_with(&window, &view, &baseline, false);

    // A new scheme (the wallpaper changed): every role takes its new colour.
    let other = Rc::new(swapped(&baseline));
    scheme.set(other.clone());
    window.frame(ms(112));
    assert_painted_with(&window, &view, &other, false);

    // And back to dark on the new scheme.
    dark.set(true);
    window.frame(ms(128));
    assert_painted_with(&window, &view, &other, true);
}

/// The layout report's `theme` is what the window wears: the host's mode and its roles in that mode, as `#rrggbb`; it
/// follows a scheme change and a mode flip (the rig tests read it to check that a tap reached the window's colours).
#[test]
fn the_layout_report_names_the_colours_the_window_wears() {
    let baseline = ThemeSource::baseline(true).scheme.get_untracked();
    let dark = Prop::new(true);
    let scheme = Prop::new(baseline.clone());
    let (window, _context, view) = themed_view(&dark, &scheme);
    let hex = |table: &RoleTable, name: &str, dark: bool| {
        format!("#{:06x}", role(table, name, dark) & 0x00ff_ffff)
    };
    let check = |table: &RoleTable, is_dark: bool| {
        let theme = &view.report()["theme"];
        assert_eq!(theme["dark"], is_dark, "{theme}");
        for (field, name) in [
            ("primary", roles::PRIMARY),
            ("surface", roles::SURFACE),
            ("secondary_container", roles::SECONDARY_CONTAINER),
            ("tertiary", roles::TERTIARY),
        ] {
            assert_eq!(theme[field], hex(table, name, is_dark), "{field}: {theme}");
        }
    };
    check(&baseline, true);
    dark.set(false);
    window.frame(ms(32));
    check(&baseline, false);
    let other = Rc::new(swapped(&baseline));
    scheme.set(other.clone());
    window.frame(ms(48));
    check(&other, false);
    assert_ne!(
        hex(&other, roles::PRIMARY, false),
        hex(&baseline, roles::PRIMARY, false),
        "the check tells the schemes apart"
    );
}
