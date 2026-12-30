// hyper-shell, no QML counterpart: the window's item tests (docs/SETTINGS.md section 13.2): compact and expanded
// layouts, the sidebar, hubs, the back order, transitions without animations, search, the layout report.
//
// Owner: settings-core.

use std::rc::Rc;
use std::time::Duration;

use hypertk::core::geom::Point;
use hypertk::dconf::Variant;
use hypertk::input::{DeviceClass, MotionAction};
use hypertk::testing::HeadlessWindow;
use hypertk::{Item, Memo, Prop};
use serde_json::Value;

use crate::controls::ControlKind;
use crate::data::KeyRef;
use crate::frame::view::SettingsView;
use crate::page::{Availability, HubGroup, PageContext, PageSpec, RowSpec, SectionSpec};
use crate::search::SearchIndex;
use crate::style::Style;
use crate::testing;

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

/// Pages of three categories: Appearance with a hub of two pages, and About (single).
fn pages() -> Vec<PageSpec> {
    vec![
        PageSpec::new("appearance/fonts", "appearance", "Fonts", "text_fields")
            .hint("Interface, rendering")
            .section(SectionSpec::new(
                "Rendering",
                vec![
                    RowSpec::key(
                        "/org/gnome/desktop/interface/font-antialiasing",
                        "Antialiasing",
                    ),
                    RowSpec::key("/org/gnome/desktop/interface/font-hinting", "Hinting"),
                ],
            )),
        PageSpec::new(
            "appearance/themes",
            "appearance",
            "Icons and cursor",
            "interests",
        )
        .hub_group(HubGroup::More)
        .section(SectionSpec::untitled(vec![
            RowSpec::key(
                "/org/gnome/desktop/interface/cursor-blink",
                "Cursor blinking",
            ),
            RowSpec::note(
                "appearance/themes/note",
                "Themes come from the data directories.",
            ),
        ])),
        PageSpec::new(
            "notifications",
            "notifications",
            "Notifications",
            "notifications",
        )
        .section(SectionSpec::untitled(vec![
            RowSpec::key("/org/hyperde/shell/do-not-disturb", "Do not disturb")
                .control(ControlKind::TOGGLE),
            RowSpec::key(
                "/org/gnome/desktop/notifications/show-banners",
                "Show banners",
            )
            .read_only("The shell does not read GNOME's notification settings yet."),
        ])),
        PageSpec::new("about", "about", "About", "info"),
    ]
}

/// A view on a headless window of `width` × 800 dp (dp 1).
fn view(width: f32, animations: bool) -> (HeadlessWindow, Rc<PageContext>, SettingsView) {
    view_of(pages(), width, animations)
}

/// A view of `pages` on a headless window of `width` × 800 dp (dp 1).
fn view_of(
    pages: Vec<PageSpec>,
    width: f32,
    animations: bool,
) -> (HeadlessWindow, Rc<PageContext>, SettingsView) {
    let (window, context) = testing::context(width, 800.0);
    let context = if animations {
        context
    } else {
        let style = Style::new(
            Prop::new(1.0).read_only(),
            testing::fonts(),
            Prop::new(false).read_only(),
        );
        Rc::new(PageContext {
            store: context.store.clone(),
            compositor: context.compositor.clone(),
            services: context.services.clone(),
            theme: context.theme.clone(),
            style,
            overlay: context.overlay.clone(),
            navigator: context.navigator.clone(),
            app: None,
            clock: context.clock.clone(),
        })
    };
    let index = SearchIndex::build(&pages, context.store.model());
    let view = SettingsView::new(&window.content_item(), context.clone(), pages, index);
    window.frame(ms(16));
    (window, context, view)
}

/// The texts drawn under `root` (its visible text elements' strings, in tree order).
fn texts(root: &Item) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(item) = stack.pop() {
        if !item.effective_visible() {
            continue;
        }
        if let Some(content) = item.content() {
            let mut semantics = hypertk::semantics::Semantics::default();
            content.semantics(&item, &mut semantics);
            if !semantics.name.is_empty() {
                out.push(semantics.name);
            }
        }
        stack.extend(item.children().into_iter().rev());
    }
    out
}

fn tap(window: &HeadlessWindow, item: &Item, time: u64) {
    let rect = item.window_bounds();
    let at = Point::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
    window.motion(MotionAction::Down, DeviceClass::Mouse, at, ms(time));
    window.motion(MotionAction::Up, DeviceClass::Mouse, at, ms(time + 40));
    window.frame(ms(time + 60));
}

#[test]
fn the_layout_report_counts_the_presses_the_window_received() {
    let (window, _context, view) = view(1100.0, false);
    assert_eq!(view.report()["presses"]["count"], 0);
    assert_eq!(view.report()["presses"]["last"], Value::Null);
    let at = Point::new(700.0, 400.0);
    window.motion(MotionAction::Down, DeviceClass::Mouse, at, ms(100));
    window.motion(MotionAction::Up, DeviceClass::Mouse, at, ms(140));
    window.frame(ms(160));
    let report = view.report();
    assert_eq!(report["presses"]["count"], 1);
    assert_eq!(report["presses"]["last"], serde_json::json!([700.0, 400.0]));
    let events: Vec<String> = report["presses"]["events"]
        .as_array()
        .expect("the events")
        .iter()
        .filter_map(|event| event.as_str().map(str::to_owned))
        .collect();
    assert!(
        events
            .first()
            .is_some_and(|event| event.starts_with("Down "))
            && events.last().is_some_and(|event| event.starts_with("Up ")),
        "{events:?}"
    );
}

#[test]
fn the_window_is_compact_below_700_dp_and_expanded_at_1100() {
    let (window, _context, wide) = view(1100.0, false);
    assert!(!wide.compact());
    let report = wide.report();
    // Expanded: the sidebar 336 dp wide at the left, the pane from 336 to 12 dp before the right edge.
    assert_eq!(report["compact"], Value::Bool(false));
    assert_eq!(report["pane"]["x"].as_f64(), Some(336.0));
    assert_eq!(
        report["pane"]["width"].as_f64(),
        Some(1100.0 - 336.0 - 12.0)
    );
    assert_eq!(report["sidebar_visible"], Value::Bool(true));
    assert_eq!(report["header"]["menu"], Value::Null);
    drop(window);
    let (window, _context, narrow) = view(600.0, false);
    assert!(narrow.compact());
    let report = narrow.report();
    assert_eq!(report["pane"]["x"].as_f64(), Some(12.0));
    assert_eq!(report["sidebar_visible"], Value::Bool(false));
    assert!(report["header"]["menu"].is_object());
    // The menu shows the sidebar over the page; back hides it.
    narrow.menu_visible().set(true);
    window.frame(ms(32));
    assert_eq!(narrow.report()["sidebar_visible"], Value::Bool(true));
    assert!(narrow.back());
    assert!(!narrow.menu_visible().get_untracked());
}

#[test]
fn a_sidebar_click_opens_a_category_and_its_hub_lists_the_pages() {
    let (window, _context, view) = view(1100.0, false);
    // The first category's hub (Appearance has two pages).
    assert_eq!(view.current_page(), "appearance");
    let report = view.report();
    let hub = report["hub"].as_array().unwrap();
    let ids: Vec<&str> = hub
        .iter()
        .map(|entry| entry["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["appearance/fonts", "appearance/themes"]);
    assert_eq!(hub[0]["group"], "Main");
    assert_eq!(hub[1]["group"], "More");
    let sidebar = report["sidebar"].as_array().unwrap();
    let titles: Vec<&str> = sidebar
        .iter()
        .map(|entry| entry["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["Appearance", "Notifications", "About"]);
    assert_eq!(sidebar[0]["active"], Value::Bool(true));
    // A click on Notifications opens its single page.
    let item = view.category_item("notifications").unwrap();
    tap(&window, &item, 100);
    assert_eq!(view.current_page(), "notifications");
    assert_eq!(view.history(), ["appearance"]);
    let report = view.report();
    assert_eq!(report["header"]["title"], "Notifications");
    let rows = report["rows"].as_array().unwrap();
    assert_eq!(rows[0]["id"], "/org/hyperde/shell/do-not-disturb");
    assert_eq!(rows[0]["control"], "toggle");
    assert_eq!(rows[0]["value"], "false");
    assert_eq!(rows[1]["read_only"], Value::Bool(true));
    assert_eq!(rows[1]["enabled"], Value::Bool(false));
    assert_eq!(
        rows[1]["reason"],
        "The shell does not read GNOME's notification settings yet."
    );
    // A hub row opens its page; back goes to the hub.
    let item = view.category_item("appearance").unwrap();
    tap(&window, &item, 200);
    let row = view
        .hub_view("appearance")
        .unwrap()
        .row("appearance/fonts")
        .unwrap();
    tap(&window, &row, 300);
    assert_eq!(view.current_page(), "appearance/fonts");
    assert!(view.back());
    assert_eq!(view.current_page(), "appearance");
}

#[test]
fn back_closes_the_overlay_then_the_search_then_the_history_then_the_hub() {
    let (window, context, view) = view(1100.0, false);
    assert!(view.open_target("appearance/themes").is_ok());
    assert!(view.open_target("notifications").is_ok());
    view.search("blink");
    window.frame(ms(32));
    context.overlay.snackbar("x");
    context
        .overlay
        .confirm("T", "", "OK", false, Box::new(|| {}));
    assert!(view.back(), "the overlay");
    assert_eq!(
        context.overlay.kind(),
        crate::frame::overlay::OverlayKind::None
    );
    assert_eq!(view.search_input().text.get_untracked(), "blink");
    assert!(view.back(), "the search");
    assert_eq!(view.search_input().text.get_untracked(), "");
    assert_eq!(view.current_page(), "notifications");
    assert!(view.back(), "the history");
    assert_eq!(view.current_page(), "appearance/themes");
    assert!(view.back(), "the history again");
    assert_eq!(view.current_page(), "appearance");
    assert!(!view.back(), "nothing left");
    // A hub's page goes back to its hub.
    let (_window, _context, fresh) = self::view(1100.0, false);
    let _ = fresh.open_target("appearance/fonts");
    assert!(fresh.back());
    assert_eq!(fresh.current_page(), "appearance");
    assert!(!fresh.back());
}

#[test]
fn targets_open_categories_pages_rows_and_keys_and_junk_is_refused() {
    let (window, context, view) = view(1100.0, false);
    assert!(view.open_target("notifications").is_ok());
    assert_eq!(view.current_page(), "notifications");
    // A row by its key path: its page, highlighted.
    assert!(
        view.open_target("/org/gnome/desktop/interface/font-hinting")
            .is_ok()
    );
    window.frame(ms(48));
    assert_eq!(view.current_page(), "appearance/fonts");
    let page = view.page_view("appearance/fonts").unwrap();
    assert!(
        page.row("/org/gnome/desktop/interface/font-hinting")
            .unwrap()
            .highlighted()
    );
    // A key no row places is not a target: the page's keys are the only ones the app shows.
    let before = view.current_page();
    assert_eq!(
        view.open_target("/org/gnome/desktop/interface/clock-format"),
        Err("no page or key /org/gnome/desktop/interface/clock-format".to_owned())
    );
    assert_eq!(view.current_page(), before);
    assert_eq!(
        view.open_target("nope"),
        Err("no page or key nope".to_owned())
    );
    // docs/SETTINGS.md section 12.1: the open window keeps its page and the snackbar says so.
    assert_eq!(view.current_page(), before);
    assert_eq!(
        context.overlay.snackbar_text().as_deref(),
        Some("No page or key nope")
    );
}

#[test]
fn without_animations_a_page_shows_at_once() {
    let (window, _context, view) = view(1100.0, false);
    assert!(view.open_target("notifications").is_ok());
    let page = view.page_view("notifications").unwrap();
    assert_eq!(page.item().opacity.get_untracked(), 1.0);
    assert_eq!(page.item().x.get_untracked(), 0.0);
    drop(window);
    // With animations the page starts transparent, 24 dp to the right (DMS's `pushEnter` from `pageOffset`), and
    // arrives after the exit, fade and slide.
    let (window, _context, view) = self::view(1100.0, true);
    assert!(view.open_target("notifications").is_ok());
    let page = view.page_view("notifications").unwrap();
    assert_eq!(page.item().opacity.get_untracked(), 0.0);
    assert_eq!(page.item().x.get_untracked(), 24.0);
    window.frames(ms(32), ms(1200), ms(16));
    assert_eq!(page.item().opacity.get_untracked(), 1.0);
    assert!(page.item().x.get_untracked().abs() < 0.01);
}

#[test]
fn a_toggle_row_writes_its_key_and_follows_external_changes() {
    let (window, context, view) = view(1100.0, false);
    assert!(view.open_target("notifications").is_ok());
    window.frame(ms(32));
    let page = view.page_view("notifications").unwrap();
    let row = page.row("/org/hyperde/shell/do-not-disturb").unwrap();
    tap(&window, row.item(), 100);
    let key = KeyRef::new("/org/hyperde/shell/do-not-disturb");
    assert_eq!(
        context.store.value(&key).unwrap().get(),
        Variant::Boolean(true)
    );
    context
        .store
        .value(&key)
        .unwrap()
        .set(Variant::Boolean(false))
        .unwrap();
    window.frame(ms(200));
    assert_eq!(row.control().unwrap().value_text().get_untracked(), "Off");
    // The read-only row does not write.
    let banners = page
        .row("/org/gnome/desktop/notifications/show-banners")
        .unwrap();
    tap(&window, banners.item(), 300);
    assert!(
        !context
            .store
            .value(&KeyRef::new(
                "/org/gnome/desktop/notifications/show-banners"
            ))
            .unwrap()
            .is_set()
            .get_untracked()
    );
}

#[test]
fn the_search_lists_results_and_opens_them() {
    let (window, context, view) = view(1100.0, false);
    view.search("hinting");
    window.frame(ms(32));
    let report = view.report();
    let results = report["sidebar"].as_array().unwrap();
    assert!(!results.is_empty());
    assert_eq!(results[0]["target"], "row");
    assert_eq!(
        results[0]["id"],
        "/org/gnome/desktop/interface/font-hinting"
    );
    // An absent GNOME panel answers with its reason.
    view.search("wacom");
    window.frame(ms(48));
    let report = view.report();
    assert_eq!(report["sidebar"][0]["target"], "absent");
    let rect = &report["sidebar"][0]["rect"];
    let at = Point::new(
        (rect["x"].as_f64().unwrap() + 20.0) as f32,
        (rect["y"].as_f64().unwrap() + 20.0) as f32,
    );
    window.motion(MotionAction::Down, DeviceClass::Mouse, at, ms(100));
    window.motion(MotionAction::Up, DeviceClass::Mouse, at, ms(140));
    window.frame(ms(160));
    assert_eq!(
        context.overlay.snackbar_text().as_deref(),
        Some("Tablets are set in the compositor's Lua files.")
    );
    view.search("no-such-thing-anywhere");
    window.frame(ms(200));
    assert_eq!(view.report()["sidebar"].as_array().unwrap().len(), 0);
}

#[test]
fn the_layout_report_parses_with_every_field() {
    let (_window, _context, view) = view(1100.0, false);
    let report: Value = serde_json::from_str(&view.layout_report()).expect("JSON");
    for field in [
        "width",
        "height",
        "dp",
        "compact",
        "menu_visible",
        "page",
        "history",
        "search",
        "search_field",
        "sidebar",
        "header",
        "hub",
        "rows",
        "overlay",
        "menu",
        "dialog_buttons",
        "snackbar",
        "banner",
    ] {
        assert!(report.get(field).is_some(), "{field} in {report}");
    }
    assert_eq!(report["overlay"], "none");
    assert_eq!(report["dp"].as_f64(), Some(1.0));
    // The tests' in-memory store has no banner (the banners are the Lua store's: failing files, safe mode).
    assert_eq!(report["banner"], serde_json::Value::Null);
}

#[test]
fn pane_navigation_moves_the_focus_between_the_sidebar_and_the_page() {
    use hypertk::input::Keysym;
    let (window, _context, view) = view(1100.0, false);
    assert!(view.open_target("notifications").is_ok());
    window.frame(ms(32));
    view.search_input().force_active_focus();
    window.frame(ms(48));
    // xkb's Control bit; Ctrl+Tab from the sidebar to the page's first focusable item, and back to the sidebar's
    // last focused item (DMS's `sidebarFocus`: the search field).
    const CONTROL: u32 = 1 << 2;
    window.press_key(Keysym::TAB, CONTROL, None, ms(100));
    window.frame(ms(120));
    assert!(!view.search_input().active_focus().get_untracked());
    window.press_key(Keysym::TAB, CONTROL, None, ms(200));
    window.frame(ms(220));
    assert!(
        view.search_input().active_focus().get_untracked(),
        "the remembered field"
    );
    // Without a remembered sidebar item the active category takes it (DMS's `focusNavigation`).
    let (window, _context, view) = self::view(1100.0, false);
    assert!(view.open_target("notifications").is_ok());
    window.frame(ms(32));
    view.focus_anchor().force_active_focus();
    window.frame(ms(100));
    window.press_key(Keysym::TAB, CONTROL, None, ms(200));
    window.frame(ms(220));
    let entry = view.category_item("notifications").unwrap();
    assert!(entry.active_focus().get_untracked(), "the active category");
    // Ctrl+F: the search field.
    window.press_key(Keysym::from_char('f'), CONTROL, Some("f"), ms(300));
    window.frame(ms(320));
    assert!(view.search_input().active_focus().get_untracked());
}

#[test]
fn a_hub_lists_main_pages_then_named_cards_then_more() {
    // docs/SETTINGS.md section 4.2: Main rows, one card per named group (Desktop's "Session"), then "More".
    let pages = vec![
        PageSpec::new("desktop/home", "desktop", "Home and dock", "home").section(
            SectionSpec::untitled(vec![RowSpec::key(
                "/org/hyperde/shell/dark-mode",
                "Dark theme",
            )]),
        ),
        PageSpec::new("desktop/session", "desktop", "Gaps", "space_bar")
            .hub_group(HubGroup::Named("Session"))
            .section(SectionSpec::untitled(vec![RowSpec::key(
                "/org/gnome/desktop/interface/cursor-blink",
                "Blink",
            )])),
        PageSpec::new("desktop/extra", "desktop", "Extra", "more")
            .hub_group(HubGroup::More)
            .section(SectionSpec::untitled(vec![RowSpec::key(
                "/org/gnome/desktop/interface/clock-format",
                "Clock",
            )])),
        PageSpec::new(
            "desktop/background-apps",
            "desktop",
            "Decoration",
            "rounded_corner",
        )
        .hub_group(HubGroup::Named("Session"))
        .section(SectionSpec::untitled(vec![RowSpec::key(
            "/org/gnome/desktop/interface/overlay-scrolling",
            "Date",
        )])),
    ];
    let (window, context) = testing::context(1100.0, 800.0);
    let index = SearchIndex::build(&pages, context.store.model());
    let view = SettingsView::new(&window.content_item(), context, pages, index);
    window.frame(ms(16));
    assert_eq!(view.current_page(), "desktop");
    let report = view.report();
    let hub: Vec<(&str, &str)> = report["hub"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            (
                entry["id"].as_str().unwrap(),
                entry["group"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        hub,
        [
            ("desktop/home", "Main"),
            ("desktop/session", "Session"),
            ("desktop/background-apps", "Session"),
            ("desktop/extra", "More"),
        ]
    );
    // Cards in order down the page.
    let y = |index: usize| report["hub"][index]["rect"]["y"].as_f64().unwrap();
    assert!(y(0) < y(1) && y(1) < y(2) && y(2) < y(3));
    // A named card's page goes back to the hub.
    let row = view
        .hub_view("desktop")
        .unwrap()
        .row("desktop/session")
        .unwrap();
    tap(&window, &row, 100);
    assert_eq!(view.current_page(), "desktop/session");
    assert!(view.back());
    assert_eq!(view.current_page(), "desktop");
}

#[test]
fn conditions_hold_over_the_store_and_follow_it() {
    use crate::page::{Condition, holds};
    let store = testing::gnome_store();
    let dark = KeyRef::new("/org/hyperde/shell/dark-mode");
    let format = KeyRef::new("/org/gnome/desktop/interface/clock-format");
    let set = |key: &KeyRef, value: Variant| store.value(key).unwrap().set(value).unwrap();
    set(&dark, Variant::Boolean(false));
    assert!(!holds(&Condition::True(dark.clone()), &store));
    assert!(holds(&Condition::False(dark.clone()), &store));
    // An enum's nick and any value's GVariant text.
    assert!(holds(&Condition::Equals(format.clone(), "24h"), &store));
    assert!(!holds(&Condition::NotEquals(format.clone(), "24h"), &store));
    assert!(holds(&Condition::Equals(dark.clone(), "false"), &store));
    let all = Condition::All(vec![
        Condition::True(dark.clone()),
        Condition::Equals(format.clone(), "12h"),
    ]);
    let any = Condition::Any(vec![
        Condition::True(dark.clone()),
        Condition::Equals(format.clone(), "12h"),
    ]);
    assert!(!holds(&all, &store));
    assert!(!holds(&any, &store));
    set(&format, Variant::String("12h".into()));
    assert!(!holds(&all, &store));
    assert!(holds(&any, &store));
    set(&dark, Variant::Boolean(true));
    assert!(holds(&all, &store));
    // A key the model does not have holds for none but NotEquals.
    let missing = KeyRef::new("/org/hyperde/shell/no-such-key");
    assert!(!holds(&Condition::True(missing.clone()), &store));
    assert!(!holds(&Condition::False(missing.clone()), &store));
    assert!(holds(&Condition::NotEquals(missing, "x"), &store));
    // Tracked: a memo over a condition follows the key.
    let memo = {
        let (store, condition) = (store.clone(), Condition::False(dark.clone()));
        hypertk::Memo::new(move || holds(&condition, &store))
    };
    assert!(!memo.get_untracked());
    set(&dark, Variant::Boolean(false));
    assert!(memo.get_untracked());
}

thread_local! {
    /// Whether the test's display service is there (the unavailable page's availability follows it).
    static DISPLAYS_PRESENT: Prop<bool> = Prop::new(false);
}

/// The reason the test's page gives while its service is away.
const NO_DISPLAYS: &str = "No display service is running";

fn displays_available(_: &Rc<PageContext>) -> Memo<Availability> {
    let present = DISPLAYS_PRESENT.with(Prop::clone);
    Memo::new(move || {
        if present.get() {
            Availability::Available
        } else {
            Availability::Unavailable(NO_DISPLAYS.to_owned())
        }
    })
}

#[test]
fn an_unavailable_page_shows_its_reason_on_the_hub_and_as_dms_empty_state() {
    // docs/SETTINGS.md 4.2 (a hub row of an unavailable page shows the reason as its hint) and 4.5 (the page shows
    // DMS's empty state: its icon and the reason, no rows); a service appearing makes it available.
    DISPLAYS_PRESENT.with(|present| present.set(false));
    let mut pages = pages();
    pages.insert(
        1,
        PageSpec::new("appearance/screens", "appearance", "Screens", "monitor")
            .hint("Outputs and scale")
            .available(displays_available)
            .section(SectionSpec::new(
                "Scale",
                vec![RowSpec::key(
                    "/org/gnome/desktop/interface/text-scaling-factor",
                    "Text scale",
                )],
            )),
    );
    let (window, _context, view) = view_of(pages, 1100.0, false);
    assert_eq!(view.current_page(), "appearance");
    let hub = view.hub_view("appearance").expect("the hub");
    let row_texts = |id: &str| texts(&hub.row(id).expect("the hub row"));
    // The unavailable page's row: its title and the reason in place of its hint; the other keeps its hint.
    assert!(row_texts("appearance/screens").contains(&"Screens".to_owned()));
    assert!(row_texts("appearance/screens").contains(&NO_DISPLAYS.to_owned()));
    assert!(!row_texts("appearance/screens").contains(&"Outputs and scale".to_owned()));
    assert!(row_texts("appearance/fonts").contains(&"Interface, rendering".to_owned()));

    // The page: DMS's empty state with the page's icon and the reason; no rows.
    assert!(view.open_target("appearance/screens").is_ok());
    window.frame(ms(32));
    let page = view.page_view("appearance/screens").expect("the page");
    assert!(!page.available());
    assert_eq!(page.unavailable_reason().as_deref(), Some(NO_DISPLAYS));
    let empty = page.empty_state();
    assert!(empty.effective_visible(), "the empty state shows");
    assert!(empty.height.get_untracked() > 0.0);
    assert_eq!(empty.accessible().name.get_untracked(), NO_DISPLAYS);
    assert!(
        texts(empty).contains(&NO_DISPLAYS.to_owned()),
        "{:?}",
        texts(empty)
    );
    let glyph = empty
        .children()
        .into_iter()
        .find(|child| child.debug_name() == "empty-state-icon:monitor")
        .expect("the page's icon in the empty state");
    assert!(glyph.effective_visible());
    assert!(!page.flickable().item.effective_visible(), "no rows show");
    let row = page
        .row("/org/gnome/desktop/interface/text-scaling-factor")
        .expect("the row is built");
    assert!(!row.item().effective_visible());
    let report = view.report();
    assert_eq!(
        report["rows"],
        Value::Array(Vec::new()),
        "the layout report lists no row"
    );
    assert_eq!(report["unavailable"], NO_DISPLAYS);

    // The service appears: the rows replace the empty state, the hub row gets its hint back.
    DISPLAYS_PRESENT.with(|present| present.set(true));
    window.frame(ms(64));
    assert!(page.available());
    assert_eq!(page.unavailable_reason(), None);
    assert!(!page.empty_state().effective_visible());
    assert!(page.flickable().item.effective_visible());
    assert!(row.item().effective_visible());
    assert!(view.back());
    window.frame(ms(96));
    assert_eq!(view.current_page(), "appearance");
    assert!(row_texts("appearance/screens").contains(&"Outputs and scale".to_owned()));
    assert!(!row_texts("appearance/screens").contains(&NO_DISPLAYS.to_owned()));
}

#[test]
fn a_button_group_row_puts_its_buttons_at_the_end_or_under_the_title_as_dms() {
    // DMS `SettingsButtonGroupRow`: compact when `width - naturalWidth - rowPaddingH * 2 - rowContentSpacing` is
    // under `buttonGroupCompactThreshold` (200); not compact, the group is the row's trailing item at its natural
    // width, vertically centred; compact, it is the row's body under the title, as wide as the row's inner width,
    // centred in it.
    let page = PageSpec::new("appearance/groups", "appearance", "Groups", "palette").section(
        SectionSpec::untitled(vec![
            RowSpec::key(
                "/org/gnome/desktop/interface/font-antialiasing",
                "Antialiasing",
            )
            .control(ControlKind::button_group(&[
                ("none", "Off"),
                ("grayscale", "Grey"),
                ("rgba", "RGB"),
            ])),
            RowSpec::key("/org/gnome/desktop/interface/font-hinting", "Hinting").control(
                ControlKind::button_group(&[
                    ("none", "No hinting of the outlines"),
                    ("slight", "Slight hinting only"),
                    ("medium", "Medium hinting"),
                    ("full", "Full hinting everywhere"),
                ]),
            ),
        ]),
    );
    let (window, _context, view) = view_of(vec![page], 1100.0, false);
    assert!(view.open_target("appearance/groups").is_ok());
    window.frame(ms(32));
    let page = view.page_view("appearance/groups").expect("the page");
    let rows = page.rows();
    let row_of = |key: &str| {
        rows.iter()
            .find(|row| row.report()["key"] == key)
            .unwrap_or_else(|| panic!("the row of {key}"))
            .clone()
    };
    let compact = |row: &crate::frame::page_view::RowView| {
        let natural = row.control().unwrap().item().implicit_width.get_untracked();
        row.item().width.get_untracked() - natural - 2.0 * 20.0 - 16.0 < 200.0
    };
    // Short labels: at the row's end.
    let short = row_of("/org/gnome/desktop/interface/font-antialiasing");
    assert!(!compact(&short), "the short group fits beside the title");
    let row = short.item().window_bounds();
    let control = short.control().unwrap().item();
    let group = control.window_bounds();
    assert!(
        (group.right() - (row.right() - 20.0)).abs() < 0.5,
        "trailing: {group:?} in {row:?}"
    );
    assert!((group.width - control.implicit_width.get_untracked()).abs() < 0.5);
    // One line of title (20 dp) beside a 40 dp group: 16 + 40 + 16 high, the group centred in it.
    assert!((row.height - 72.0).abs() < 0.5, "{row:?}");
    assert!((group.y - (row.y + 16.0)).abs() < 0.5, "{group:?}");
    // Long labels: under the title, as wide as the row's inner width, the buttons centred.
    let long = row_of("/org/gnome/desktop/interface/font-hinting");
    assert!(compact(&long), "the long group goes under the title");
    let row = long.item().window_bounds();
    let control = long.control().unwrap();
    let group = control.item().window_bounds();
    assert!(
        (group.x - (row.x + 20.0)).abs() < 0.5,
        "{group:?} in {row:?}"
    );
    assert!((group.width - (row.width - 40.0)).abs() < 0.5);
    // Under the 20 dp title line with the 12 dp gap.
    assert!(
        group.y >= row.y + 16.0 + 20.0 + 12.0 - 0.5,
        "{group:?} in {row:?}"
    );
    assert!((row.bottom() - (group.bottom() + 16.0)).abs() < 0.5);
    let parts = control.parts();
    let first = parts.first().unwrap().1.window_bounds();
    let last = parts.last().unwrap().1.window_bounds();
    assert!(
        ((first.x - group.x) - (group.right() - last.right())).abs() <= 1.0,
        "centred: {first:?} .. {last:?} in {group:?}"
    );
    assert!(first.x >= group.x - 0.5 && last.right() <= group.right() + 0.5);
}

#[test]
fn a_key_set_by_code_draws_its_row_disabled_with_the_file_and_line() {
    // The settings specification's section 6.2: a computed winner locks the row with "Set by code in <file>:<line>".
    let desk = testing::LuaDesk::new("settings-locked-row", false);
    desk.write(
        "hyper-shell.lua.d/20-theme.lua",
        "local dark = true\nhypershell.config{ dark_mode = dark }\n",
    );
    let store = desk.store();
    let dir = testing::tmp_dir("settings-locked-row-services");
    let services =
        crate::services::Services::new(crate::services::ServiceConfig::headless(&dir), None);
    let context = testing::context_on(store, services);
    let spec = PageSpec::new("appearance", "appearance", "Appearance", "palette").section(
        SectionSpec::untitled(vec![
            RowSpec::key("/org/hyperde/shell/dark-mode", "Dark theme"),
            RowSpec::key("/org/hyperde/shell/draw-wallpaper", "Draw the wallpaper"),
        ]),
    );
    let page = crate::frame::page_view::PageView::new(&context, &spec);
    let locked = page
        .row("/org/hyperde/shell/dark-mode")
        .expect("the locked row");
    assert!(!locked.enabled(), "a locked key's row is disabled");
    assert_eq!(
        locked.reason().as_deref(),
        Some("Set by code in hyper-shell.lua.d/20-theme.lua:2")
    );
    // The value the code sets shows.
    assert_eq!(
        locked.value().map(|value| value.value().get_untracked()),
        Some(Variant::Boolean(true))
    );
    let free = page
        .row("/org/hyperde/shell/draw-wallpaper")
        .expect("the other row");
    assert!(free.enabled());
    assert_eq!(free.reason(), None);
}
