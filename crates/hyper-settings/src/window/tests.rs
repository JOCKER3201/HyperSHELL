// hyper-shell, no QML counterpart: the window's headless tests (docs/SETTINGS.md section 12.1): layouts, navigation,
// revealing a row, conditions, the back order, the layout report; on fixture pages over both schemas.
//
// Owner: settings-core.

use std::time::Duration;

use hypertk::core::geom::Point;
use hypertk::dconf::Variant;
use hypertk::input::{DeviceClass, MotionAction};
use hypertk::testing::HeadlessWindow;

use super::*;
use crate::page::{Condition, RowSpec, SectionSpec};
use crate::registry;
use crate::testing;

const BLUR: &str = "/org/hyperde/hyperwm/decoration/blur/enabled";
const PASSES: &str = "/org/hyperde/hyperwm/decoration/blur/passes";
const SIZE: &str = "/org/hyperde/hyperwm/decoration/blur/size";
const BORDER: &str = "/org/hyperde/hyperwm/general/border-size";

/// Two fixture pages: decoration (blur and its conditional rows) and a long page whose last row is far down.
fn pages() -> Vec<PageSpec> {
    let long_rows: Vec<RowSpec> = testing::model()
        .schema("org.hyperde.hyperwm.input")
        .unwrap()
        .keys
        .iter()
        .filter(|key| matches!(key.kind, crate::schema::KeyKind::Bool))
        .map(|key| {
            let path: &'static str = Box::leak(key.key.path().to_owned().into_boxed_str());
            let title: &'static str = Box::leak(key.name.clone().into_boxed_str());
            RowSpec::new(path, title)
        })
        .collect();
    vec![
        PageSpec {
            id: "compositor/decoration",
            group: PageGroup::Compositor,
            title: "Decoration",
            summary: "Blur",
            icon: "blur_on",
            keywords: &[],
            sections: vec![SectionSpec::new(
                "Blur",
                vec![
                    RowSpec::new(BLUR, "Blur"),
                    RowSpec::new(PASSES, "Passes").visible_when(Condition::True(KeyRef::new(BLUR))),
                    RowSpec::new(SIZE, "Size").enabled_when(Condition::True(KeyRef::new(BLUR))),
                ],
            )],
        },
        PageSpec {
            id: "compositor/gaps",
            group: PageGroup::Compositor,
            title: "Gaps and borders",
            summary: "Gaps, borders",
            icon: "border_style",
            keywords: &[],
            sections: vec![
                SectionSpec::new("Input", long_rows),
                SectionSpec::new("Borders", vec![RowSpec::new(BORDER, "Border size")]),
            ],
        },
    ]
}

/// A settings view in a headless window of `width` × 700 px at dp 1.
struct Fixture {
    window: HeadlessWindow,
    context: Rc<PageContext>,
    view: Rc<SettingsView>,
    time: std::cell::Cell<u64>,
}

impl Fixture {
    fn new(width: f32) -> Fixture {
        let context = testing::context_with(testing::store());
        let window = HeadlessWindow::new(Size::new(width, 700.0));
        let model = context.store.model().clone();
        let pages = Rc::new(registry::shown_of(pages(), &model));
        let index = Rc::new(SearchIndex::build(&pages, &model));
        let view = SettingsView::new(&window.content_item(), context.clone(), pages, index);
        let fixture = Fixture {
            window,
            context,
            view,
            time: std::cell::Cell::new(1000),
        };
        fixture.frame();
        fixture
    }

    fn tick(&self, ms: u64) -> Duration {
        self.time.set(self.time.get() + ms);
        Duration::from_millis(self.time.get())
    }

    fn frame(&self) {
        let time = self.tick(16);
        self.window.frame(time);
    }

    fn click_at(&self, at: Point) {
        let time = self.tick(50);
        self.window
            .motion(MotionAction::Down, DeviceClass::Mouse, at, time);
        let time = self.tick(50);
        self.window
            .motion(MotionAction::Up, DeviceClass::Mouse, at, time);
        self.frame();
    }

    fn nav_item(&self, id: &str) -> Rect {
        self.view
            .nav_items()
            .into_iter()
            .find(|(page, _)| page == id)
            .unwrap_or_else(|| panic!("the navigation shows {id}"))
            .1
    }

    fn report(&self) -> Value {
        serde_json::from_str(&self.view.layout_report()).expect("the report is JSON")
    }
}

#[test]
fn compact_below_840_dp_and_expanded_from_it() {
    let compact = Fixture::new(600.0);
    let report = compact.report();
    assert_eq!(report["expanded"], json!(false));
    assert_eq!(report["location"], json!("start"));
    assert_eq!(compact.view.current_page(), "");
    let ids: Vec<String> = compact
        .view
        .nav_items()
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    assert_eq!(
        ids,
        ["compositor/decoration", "compositor/gaps", "advanced"]
    );
    // Compact: the navigation is the whole window, 16 dp from the sides.
    let item = compact.nav_item("compositor/decoration");
    assert_eq!(item.x, 16.0);
    assert_eq!(item.width, 600.0 - 32.0);
    assert_eq!(item.height, 72.0);

    let expanded = Fixture::new(1000.0);
    let report = expanded.report();
    assert_eq!(report["expanded"], json!(true));
    // Expanded: the first page shows beside the navigation (360 dp wide, 12 dp margin).
    assert_eq!(expanded.view.current_page(), "compositor/decoration");
    let item = expanded.nav_item("compositor/decoration");
    assert_eq!(item.x, 12.0);
    assert_eq!(item.width, 360.0);
    assert!(!report["rows"].as_array().unwrap().is_empty());
}

#[test]
fn a_navigation_click_opens_the_page() {
    let fixture = Fixture::new(600.0);
    let gaps = fixture.nav_item("compositor/gaps");
    fixture.click_at(gaps.center());
    assert_eq!(fixture.view.current_page(), "compositor/gaps");
    assert_eq!(fixture.report()["location"], json!("page"));
    // Compact: the page replaces the navigation, with a back button.
    assert!(fixture.view.nav_items().is_empty());
    let (back, _) = fixture.view.top_bar_buttons();
    assert!(back.effective_visible());
    fixture.click_at(back.window_bounds().center());
    assert_eq!(fixture.view.current_page(), "");
    assert_eq!(fixture.view.nav_items().len(), 3);
}

#[test]
fn revealing_a_row_scrolls_to_it_and_highlights_it() {
    let fixture = Fixture::new(1000.0);
    fixture.view.open_target(BORDER).unwrap();
    fixture.frame();
    assert_eq!(fixture.view.current_page(), "compositor/gaps");
    let view = fixture.view.page_view("compositor/gaps").unwrap();
    let row = view
        .rows()
        .into_iter()
        .find(|row| row.geometry().id == BORDER)
        .unwrap();
    assert!(view.flickable().content_y.get() > 0.0, "scrolled");
    // Its top is 24 dp under the viewport's top (unless the end of the content limits the scroll).
    let viewport = view.flickable().window_bounds();
    let top = row.geometry().rect.y - viewport.y;
    let max = view.flickable().content_height.get() - view.flickable().height.get();
    assert!(
        (top - 24.0).abs() < 0.5 || (view.flickable().content_y.get() - max).abs() < 0.5,
        "top {top}"
    );
    assert_eq!(row.highlight_opacity(), 1.0);
    // Held for 1 s, faded over 0.5 s.
    for _ in 0..120 {
        fixture.frame();
    }
    assert_eq!(row.highlight_opacity(), 0.0);
    // Unknown targets.
    assert_eq!(
        fixture.view.open_target("bogus"),
        Err("no page or key bogus".to_owned())
    );
}

#[test]
fn conditions_hide_and_disable_rows() {
    let fixture = Fixture::new(1000.0);
    let ids = |fixture: &Fixture| -> Vec<(String, bool)> {
        fixture
            .view
            .visible_rows()
            .into_iter()
            .map(|row| (row.id, row.enabled))
            .collect()
    };
    assert_eq!(
        ids(&fixture),
        [
            (BLUR.to_owned(), true),
            (PASSES.to_owned(), true),
            (SIZE.to_owned(), true)
        ]
    );
    fixture
        .context
        .store
        .value(&KeyRef::new(BLUR))
        .unwrap()
        .set(Variant::Boolean(false))
        .unwrap();
    fixture.frame();
    assert_eq!(
        ids(&fixture),
        [(BLUR.to_owned(), true), (SIZE.to_owned(), false)]
    );
}

#[test]
fn back_closes_the_overlay_then_ends_the_search_then_goes_back() {
    let fixture = Fixture::new(1000.0);
    fixture.view.open_target("compositor/gaps").unwrap();
    fixture.view.search("border");
    fixture.frame();
    assert_eq!(fixture.report()["location"], json!("search"));
    let results = fixture.view.result_items();
    assert_eq!(results[0].id, BORDER);
    fixture.context.overlay.snackbar("x");
    fixture
        .context
        .overlay
        .menu(&fixture.view.item().clone(), vec!["A".into()], None, |_| {});
    assert!(fixture.view.back());
    assert_eq!(
        fixture.context.overlay.kind(),
        crate::overlay::OverlayKind::None
    );
    assert_eq!(fixture.report()["location"], json!("search"));
    assert!(fixture.view.back());
    assert_eq!(fixture.view.search_input().text.get(), "");
    assert_eq!(fixture.view.current_page(), "compositor/gaps");
    assert!(fixture.view.back());
    assert_eq!(fixture.report()["location"], json!("start"));
    assert!(!fixture.view.back());
}

#[test]
fn a_search_result_opens_its_row_and_back_returns_to_the_results() {
    let fixture = Fixture::new(600.0);
    fixture.view.search("border size");
    fixture.frame();
    let report = fixture.report();
    assert_eq!(report["results"][0]["target"], json!("row"));
    assert_eq!(report["results"][0]["id"], json!(BORDER));
    let rect = fixture.view.result_items()[0].rect;
    fixture.click_at(rect.center());
    assert_eq!(fixture.view.current_page(), "compositor/gaps");
    assert!(fixture.view.back());
    assert_eq!(fixture.report()["location"], json!("search"));
    assert_eq!(fixture.view.search_input().text.get(), "border size");
    // A key no page places opens the Advanced page at it.
    fixture.view.search("scroll-event-delay");
    fixture.frame();
    let results = fixture.view.result_items();
    assert_eq!(
        results[0].id,
        "/org/hyperde/hyperwm/binds/scroll-event-delay"
    );
    fixture.click_at(results[0].rect.center());
    assert_eq!(fixture.view.current_page(), "advanced");
    let advanced = fixture.view.advanced_view().unwrap();
    let row = advanced
        .row(&KeyRef::new(
            "/org/hyperde/hyperwm/binds/scroll-event-delay",
        ))
        .expect("the key's row is realised");
    assert!(row.expanded().get(), "its details are open");
    // No results.
    fixture.view.search("zzzqqq");
    fixture.frame();
    assert!(fixture.view.result_items().is_empty());
}

#[test]
fn the_layout_report_lists_the_shown_rows() {
    let fixture = Fixture::new(1000.0);
    let report = fixture.report();
    for field in [
        "width",
        "height",
        "dp",
        "expanded",
        "location",
        "page",
        "search",
        "search_field",
        "advanced_filter",
        "top_bar",
        "nav",
        "results",
        "rows",
        "overlay",
        "menu",
        "dialog_buttons",
        "snackbar",
    ] {
        assert!(report.get(field).is_some(), "{field}");
    }
    let rows = report["rows"].as_array().unwrap();
    assert_eq!(rows[0]["id"], json!(BLUR));
    assert_eq!(rows[0]["key"], json!(BLUR));
    assert_eq!(rows[0]["value"], json!("true"));
    assert_eq!(rows[0]["text"], json!("On"));
    assert!(rows[1]["parts"]["track"]["width"].is_number());
    assert_eq!(report["overlay"], json!("none"));
    assert_eq!(report["top_bar"]["back"], Value::Null);
    assert!(report["top_bar"]["menu"].is_object());
    // A click on the switch row writes and the report follows.
    let rect = &rows[0]["rect"];
    let at = Point::new(
        rect["x"].as_f64().unwrap() as f32 + 20.0,
        rect["y"].as_f64().unwrap() as f32 + 10.0,
    );
    fixture.click_at(at);
    assert_eq!(fixture.report()["rows"][0]["value"], json!("false"));
}

#[test]
fn the_page_menu_resets_the_page() {
    let fixture = Fixture::new(1000.0);
    let store = fixture.context.store.clone();
    store
        .value(&KeyRef::new(PASSES))
        .unwrap()
        .set(Variant::Int64(3))
        .unwrap();
    let (_, menu) = fixture.view.top_bar_buttons();
    fixture.click_at(menu.window_bounds().center());
    let entries = fixture.context.overlay.entries();
    assert_eq!(entries[0].0, "Reset to defaults");
    fixture.click_at(entries[0].1.center());
    assert_eq!(fixture.report()["overlay"], json!("dialog"));
    let buttons = fixture.context.overlay.entries();
    let labels: Vec<&str> = buttons.iter().map(|(label, _)| label.as_str()).collect();
    assert_eq!(labels, ["Cancel", "Reset"]);
    fixture.click_at(buttons[1].1.center());
    assert!(!store.value(&KeyRef::new(PASSES)).unwrap().is_set().get());
}

#[test]
fn escape_goes_back_and_ctrl_f_focuses_the_search() {
    let fixture = Fixture::new(600.0);
    fixture.view.open_target("compositor/gaps").unwrap();
    fixture.frame();
    let time = fixture.tick(20);
    fixture
        .window
        .press_key(hypertk::input::Keysym::ESCAPE, 0, None, time);
    fixture.frame();
    assert_eq!(fixture.view.current_page(), "");
    let time = fixture.tick(20);
    fixture
        .window
        .press_key(hypertk::input::Keysym(u32::from(b'f')), 1 << 2, None, time);
    fixture.frame();
    assert!(fixture.view.search_input().active_focus().get());
}

#[test]
fn the_empty_state_shows_without_schemas() {
    let context = testing::context_with(Rc::new(crate::store::Store::in_memory(Rc::new(
        crate::schema::SchemaModel::empty(),
    ))));
    let window = HeadlessWindow::new(Size::new(1000.0, 700.0));
    let model = context.store.model().clone();
    let pages = Rc::new(registry::shown_of(pages(), &model));
    let index = Rc::new(SearchIndex::build(&pages, &model));
    let view = SettingsView::new(&window.content_item(), context, pages, index);
    window.frame(Duration::from_millis(16));
    let ids: Vec<String> = view.nav_items().into_iter().map(|(id, _)| id).collect();
    assert_eq!(ids, ["advanced"]);
    assert_eq!(view.current_page(), "");
}

#[test]
fn advanced_rows_take_the_compact_colour_as_the_designed_groups() {
    // Review regression: the Advanced page's rows kept surfaceContainer on the compact window, where section 7.1
    // gives rows surfaceContainerLow (the designed pages' groups follow the layout).
    for (width, role) in [
        (1000.0, roles::SURFACE_CONTAINER),
        (600.0, roles::SURFACE_CONTAINER_LOW),
    ] {
        let fixture = Fixture::new(width);
        fixture
            .view
            .open_target(BORDER)
            .expect("the gaps page places border-size");
        fixture.view.open_target("advanced").unwrap();
        fixture.frame();
        let advanced = fixture.view.advanced_view().expect("the Advanced page");
        let key = KeyRef::new(BORDER);
        assert!(advanced.reveal(&key));
        fixture.frame();
        let row = advanced.row(&key).expect("the revealed row is realised");
        assert_eq!(
            row.background().color.get(),
            fixture.context.theme.pick(role),
            "at {width} px"
        );
    }
}

#[test]
fn hyprland_monitors_are_read_again_when_the_screen_changes_its_scale() {
    // Review regression: Hyprland's monitors were read again only when the window moved to an unknown screen, so a
    // new scale of the window's own screen (a monitor rule edited on the Monitors page) kept the old density.
    let inputs = |screen: &str, scale: f64| DensityInputs {
        screen: Some(screen.to_owned()),
        geometry: Some((2560.0, 1440.0, scale)),
        diagonals: BTreeMap::new(),
        display_size: 1.0,
    };
    let none: Option<&[hypertk_svc_hyprland::Monitor]> = None;
    assert!(!monitors_stale(
        &inputs("DP-1", 1.5),
        &inputs("DP-1", 1.5),
        none
    ));
    assert!(monitors_stale(
        &inputs("DP-1", 1.5),
        &inputs("DP-1", 1.25),
        none
    ));
    assert!(monitors_stale(
        &inputs("DP-1", 1.5),
        &inputs("HDMI-A-1", 1.5),
        none
    ));
    assert!(monitors_stale(
        &inputs("DP-1", 1.5),
        &inputs("HDMI-A-1", 1.5),
        Some(&[])
    ));
}
