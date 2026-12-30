// hyper-shell, no QML counterpart: the window's keyboard, pointer, scrolling and animation tests (docs/SETTINGS.md
// sections 6.1 to 6.5 and 13.2): DMS's pane navigation and content keys, focus following into view, focus rings,
// scrollbars, page settling and transitions, the sidebar's look and avatar, toggle and collapsible cards, the time
// picker, closing. Expected values come from DMS's QML (sizes, durations, key bindings).
//
// Owner: settings-core.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use hypertk::core::geom::{Point, Rect};
use hypertk::dconf::Variant;
use hypertk::input::{Button, DeviceClass, Keysym, MotionAction};
use hypertk::testing::HeadlessWindow;
use hypertk::{Item, Prop};

use crate::controls::ControlKind;
use crate::data::KeyRef;
use crate::frame::view::{Pane, PaneMove, SettingsView, pane_move};
use crate::page::{Navigator, PageContext, PageSpec, RowSpec, SectionSpec};
use crate::search::SearchIndex;
use crate::style::Style;
use crate::testing;

/// xkb's modifier bits (`HeadlessWindow::key_event`).
const SHIFT: u32 = 1;
const CONTROL: u32 = 1 << 2;
const ALT: u32 = 1 << 3;

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

/// A page of the appearance category with a row for every key that was GNOME's (now keys of `hyper-shell.lua`; the
/// proxy password aside), taller than the window.
fn long_page() -> PageSpec {
    let model = testing::model_with_gnome();
    let rows: Vec<RowSpec> = model
        .keys()
        .map(|info| info.key.clone())
        .filter(|key| key.path().starts_with("/org/gnome/") || key.path().starts_with("/system/"))
        .filter(|key| !key.path().ends_with("authentication-password"))
        .map(|key| {
            let path: &'static str = Box::leak(key.path().to_owned().into_boxed_str());
            let name: &'static str = Box::leak(key.name().to_owned().into_boxed_str());
            RowSpec::key(path, name)
        })
        .collect();
    assert!(
        rows.len() > 20,
        "GNOME's desktop keys are in the shell's catalogue"
    );
    PageSpec::new("appearance/long", "appearance", "Long", "tune")
        .section(SectionSpec::new("Everything", rows))
}

/// The last category's single page: its sidebar entry sits at the end of the list.
fn about_page() -> PageSpec {
    PageSpec::new("about", "about", "About", "info")
}

/// Notifications with a toggle card and a collapsible card.
fn cards_page() -> PageSpec {
    PageSpec::new(
        "notifications",
        "notifications",
        "Notifications",
        "notifications",
    )
    .section(
        SectionSpec::new(
            "Do not disturb",
            vec![
                RowSpec::key("/org/hyperde/shell/do-not-disturb", "Do not disturb")
                    .icon("do_not_disturb_on")
                    .control(ControlKind::TOGGLE),
                RowSpec::key("/org/gnome/desktop/interface/locate-pointer", "Seconds")
                    .control(ControlKind::TOGGLE),
                RowSpec::key("/org/gnome/desktop/interface/overlay-scrolling", "Date")
                    .control(ControlKind::TOGGLE),
            ],
        )
        .toggle_card(),
    )
    .section(
        SectionSpec::new(
            "More",
            vec![RowSpec::key(
                "/org/gnome/desktop/interface/show-battery-percentage",
                "Weekday",
            )],
        )
        .collapsible(),
    )
}

/// A view of `pages` on a `width` × `height` headless window (dp 1), with or without animations, its navigator
/// recording the targets it was asked to open.
fn view_of(
    pages: Vec<PageSpec>,
    width: f32,
    height: f32,
    animations: bool,
) -> (
    HeadlessWindow,
    Rc<PageContext>,
    SettingsView,
    Rc<RefCell<Vec<String>>>,
) {
    let (window, base) = testing::context(width, height);
    let opened: Rc<RefCell<Vec<String>>> = Rc::default();
    let navigator = {
        let opened = opened.clone();
        Navigator::new(Rc::new(move |target: &str| {
            opened.borrow_mut().push(target.to_owned())
        }))
    };
    let context = Rc::new(PageContext {
        store: base.store.clone(),
        compositor: base.compositor.clone(),
        services: base.services.clone(),
        theme: base.theme.clone(),
        style: Style::new(
            Prop::new(1.0).read_only(),
            testing::fonts(),
            Prop::new(animations).read_only(),
        ),
        overlay: base.overlay.clone(),
        navigator,
        app: None,
        clock: base.clock.clone(),
    });
    let index = SearchIndex::build(&pages, context.store.model());
    let view = SettingsView::new(&window.content_item(), context.clone(), pages, index);
    window.frame(ms(16));
    (window, context, view, opened)
}

/// Every designed page shown with GNOME's and the shell's schemas (the real sidebar).
fn real_pages() -> Vec<PageSpec> {
    crate::registry::shown_pages(
        crate::registry::designed_pages(),
        &testing::model_with_gnome(),
    )
}

fn tap_at(window: &HeadlessWindow, at: Point, time: u64) {
    window.motion(MotionAction::Down, DeviceClass::Mouse, at, ms(time));
    window.motion(MotionAction::Up, DeviceClass::Mouse, at, ms(time + 40));
    window.frame(ms(time + 60));
}

fn tap(window: &HeadlessWindow, item: &Item, time: u64) {
    tap_at(window, item.window_bounds().center(), time);
}

fn key(window: &HeadlessWindow, keysym: Keysym, mods: u32, time: u64) {
    window.press_key(keysym, mods, None, ms(time));
    window.frame(ms(time + 10));
}

fn focused(window: &HeadlessWindow) -> Option<Item> {
    window.window().active_focus_item()
}

fn inside(outer: Rect, inner: Rect) -> bool {
    inner.y >= outer.y - 0.5 && inner.bottom() <= outer.bottom() + 0.5
}

fn is_within(ancestor: &Item, item: &Item) -> bool {
    let mut node = Some(item.clone());
    while let Some(current) = node {
        if current == *ancestor {
            return true;
        }
        node = current.parent();
    }
    false
}

/// The focus ring of a clickable item (its own child).
fn ring_of(item: &Item) -> Option<Item> {
    item.children()
        .into_iter()
        .find(|child| child.debug_name() == "focus-ring")
}

/// The first item under `root` with this debug name.
fn find(root: &Item, name: &str) -> Option<Item> {
    let mut stack = vec![root.clone()];
    while let Some(item) = stack.pop() {
        if item.debug_name() == name {
            return Some(item);
        }
        stack.extend(item.children());
    }
    None
}

#[test]
fn keyboard_focus_scrolls_into_view_on_the_page() {
    let (window, _context, view, _) =
        view_of(vec![long_page(), about_page()], 1100.0, 500.0, false);
    assert!(view.open_target("appearance/long").is_ok());
    window.frame(ms(32));
    let page = view.page_view("appearance/long").unwrap();
    let list = page.flickable().clone();
    assert!(list.content_height.get_untracked() > list.height.get_untracked() * 2.0);
    // Alt+Right from the sidebar: the page's first control.
    view.search_input().force_active_focus();
    hypertk::settle();
    key(&window, Keysym::RIGHT, ALT, 100);
    assert_eq!(view.pane(), Pane::Content);
    let mut time = 200;
    let mut seen = 0;
    // Tab through the page: every control the keyboard reaches is inside the page's viewport (DMS's `_reveal`). The
    // page has more controls than tabs, so the focus ends inside it, below its first control.
    for _ in 0..45 {
        key(&window, Keysym::TAB, 0, time);
        time += 20;
        let Some(item) = focused(&window) else {
            continue;
        };
        if !is_within(page.item(), &item) {
            continue;
        }
        seen += 1;
        assert!(
            inside(list.window_bounds(), item.window_bounds()),
            "Tab to {} at {:?} outside {:?}",
            item.debug_name(),
            item.window_bounds(),
            list.window_bounds()
        );
    }
    assert!(seen > 20, "Tab went through the page ({seen})");
    assert!(list.content_y.get_untracked() > 0.0, "the page scrolled");
    // Up and Down move between the page's controls (DMS `SettingsContent._moveFocus`), revealed too.
    let first = focused(&window).unwrap();
    key(&window, Keysym::HOME, CONTROL, time);
    for _ in 0..8 {
        time += 20;
        key(&window, Keysym::UP, 0, time);
        let item = focused(&window).unwrap();
        assert!(is_within(page.item(), &item));
        assert!(inside(list.window_bounds(), item.window_bounds()));
    }
    assert_ne!(focused(&window).unwrap(), first);
}

#[test]
fn search_selection_and_the_sidebar_focus_scroll_into_view() {
    let (window, _context, view, _) = view_of(real_pages(), 1100.0, 420.0, false);
    // The search's selection beyond the visible results (up to 50).
    view.search("e");
    window.frame(ms(32));
    let results = view.result_items();
    assert!(results.len() > 20, "{} results", results.len());
    let list = view.sidebar_list().clone();
    for step in 0..30u64 {
        key(&window, Keysym::DOWN, 0, 100 + step * 20);
    }
    assert_eq!(view.result_selected(), 30);
    let row = &view.result_items()[30];
    assert!(
        inside(list.window_bounds(), row.window_bounds()),
        "{:?} in {:?}",
        row.window_bounds(),
        list.window_bounds()
    );
    // Ctrl+Tab from the page to the sidebar: the active category (at the end of the list) comes into view.
    view.search("");
    assert!(view.open_target("about").is_ok());
    window.frame(ms(800));
    // Keyboard focus on the category (at the list's end) scrolls the list to it.
    let entry = view.category_item("about").unwrap();
    entry.force_active_focus();
    hypertk::settle();
    assert!(list.content_y.get_untracked() > 0.0, "revealed");
    list.content_y.set(0.0);
    view.focus_anchor().force_active_focus();
    hypertk::settle();
    window.frame(ms(850));
    key(&window, Keysym::TAB, CONTROL, 900);
    assert_eq!(view.pane(), Pane::Sidebar);
    let entry = view.category_item("about").unwrap();
    assert!(entry.active_focus().get_untracked());
    assert!(list.content_y.get_untracked() > 0.0);
    assert!(inside(list.window_bounds(), entry.window_bounds()));
    // Up and Down move between the sidebar's controls (DMS `moveRowFocus`), revealed.
    for step in 0..6u64 {
        key(&window, Keysym::UP, 0, 1000 + step * 20);
        let item = focused(&window).unwrap();
        assert!(
            inside(list.window_bounds(), item.window_bounds()) || item == view.search_input().item
        );
    }
}

#[test]
fn the_focus_ring_shows_for_keyboard_focus_only() {
    let (window, _context, view, _) = view_of(vec![cards_page()], 1100.0, 800.0, false);
    assert!(view.open_target("notifications").is_ok());
    window.frame(ms(32));
    let page = view.page_view("notifications").unwrap();
    let row = page.row("/org/hyperde/shell/do-not-disturb").unwrap();
    // A click gives the row the focus without a ring (DMS: controls take focus on press, `visualFocus` false).
    tap(&window, row.item(), 100);
    let ring = ring_of(row.item()).expect("the row's ring");
    assert!(row.item().active_focus().get_untracked());
    assert!(!ring.effective_visible(), "no ring after a click");
    // Tab: the next control's ring shows (DMS `FocusRing`, 2 dp `primary`).
    key(&window, Keysym::TAB, 0, 200);
    let item = focused(&window).unwrap();
    let ring = ring_of(&item).expect("a ring on the focused control");
    assert!(
        ring.effective_visible(),
        "{} has its ring",
        item.debug_name()
    );
    // Shift+Tab back: the row's ring.
    key(&window, Keysym::ISO_LEFT_TAB, SHIFT, 300);
    let ring = ring_of(row.item()).unwrap();
    assert!(ring.effective_visible());
    // A press anywhere hides it again.
    tap_at(&window, Point::new(700.0, 790.0), 400);
    assert!(!ring.effective_visible());
}

#[test]
fn scrollbars_show_while_a_view_scrolls() {
    let (window, _context, view, _) =
        view_of(vec![long_page(), about_page()], 1100.0, 500.0, false);
    assert!(view.open_target("appearance/long").is_ok());
    window.frame(ms(32));
    let page = view.page_view("appearance/long").unwrap();
    let list = page.flickable().clone();
    let thumb = view
        .scrollbar_thumb("appearance/long")
        .expect("the page's scrollbar");
    // Scrollable: drawn, but transparent until the view moves (DScrollbar's `shouldShow`).
    assert!(thumb.visible.get_untracked());
    assert_eq!(thumb.opacity.get_untracked(), 0.0);
    let (view_height, content) = (
        list.height.get_untracked(),
        list.content_height.get_untracked(),
    );
    let track = view_height - 4.0;
    let bounds = thumb.window_bounds();
    // 6 dp wide, 4 dp from the view's right edge, its share of the track (at least 8 %).
    assert_eq!(bounds.width, 6.0);
    assert_eq!(bounds.right(), list.window_bounds().right() - 4.0);
    assert_eq!(
        bounds.height,
        (track * (view_height / content).max(0.08)).round()
    );
    list.content_y.set(content - view_height);
    window.frame(ms(100));
    assert_eq!(thumb.opacity.get_untracked(), 1.0);
    assert_eq!(
        thumb.window_bounds().bottom(),
        list.window_bounds().bottom() - 2.0,
        "at the end of the track"
    );
    // Hidden again 1.2 s after the last movement.
    window.frames(ms(116), ms(1500), ms(50));
    assert_eq!(thumb.opacity.get_untracked(), 0.0);
    // A view whose content fits has none drawn; the sidebar has one too.
    assert!(view.scrollbar_thumb("sidebar").is_some());
    view.open_target("about").unwrap();
    window.frame(ms(1600));
    assert!(view.scrollbar_thumb("about").is_some());
}

#[test]
fn content_keys_back_and_the_mouse_back_button() {
    let (window, _context, view, _) = view_of(
        vec![long_page(), cards_page(), about_page()],
        1100.0,
        800.0,
        false,
    );
    assert!(view.open_target("notifications").is_ok());
    assert!(view.open_target("appearance/long").is_ok());
    window.frame(ms(32));
    // Backspace in the content goes back (DMS `goBack(true)`).
    view.focus_anchor().force_active_focus();
    hypertk::settle();
    key(&window, Keysym::BACKSPACE, 0, 100);
    assert_eq!(view.current_page(), "notifications");
    // Alt+Left in the content goes back while there is history; Alt+Right in the content is not the pane's.
    assert!(view.open_target("appearance/long").is_ok());
    view.focus_anchor().force_active_focus();
    hypertk::settle();
    key(&window, Keysym::LEFT, ALT, 200);
    assert_eq!(view.current_page(), "notifications");
    // Without history Alt+Left moves to the sidebar.
    let (window, _context, view, _) = view_of(vec![cards_page()], 1100.0, 800.0, false);
    view.focus_anchor().force_active_focus();
    hypertk::settle();
    key(&window, Keysym::LEFT, ALT, 100);
    assert_eq!(view.pane(), Pane::Sidebar);
    // In the sidebar Alt+Left does nothing and Alt+Right goes to the page.
    let before = focused(&window);
    key(&window, Keysym::LEFT, ALT, 200);
    assert_eq!(focused(&window), before);
    key(&window, Keysym::RIGHT, ALT, 300);
    assert_eq!(view.pane(), Pane::Content);
    // Escape in a text field leaves the field for the page, not the window's back.
    let (window, _context, view, _) =
        view_of(vec![long_page(), cards_page()], 1100.0, 800.0, false);
    assert!(view.open_target("notifications").is_ok());
    assert!(view.open_target("appearance/long").is_ok());
    window.frame(ms(32));
    let page = view.page_view("appearance/long").unwrap();
    let field_row = page
        .rows()
        .into_iter()
        .find(|row| row.report()["control"] == "text")
        .expect("a text row");
    let field = field_row.control().unwrap().parts()[0].1.clone();
    let input = field
        .children()
        .into_iter()
        .find(|child| child.debug_name() == crate::controls::parts::TEXT_INPUT);
    let input = input.expect("the field's input");
    input.force_active_focus();
    hypertk::settle();
    key(&window, Keysym::ESCAPE, 0, 100);
    assert_eq!(
        view.current_page(),
        "appearance/long",
        "no back from a field"
    );
    assert!(page.item().active_focus().get_untracked());
    // The mouse's Back button goes back (DMS's `Qt.BackButton` handler).
    let at = Point::new(700.0, 400.0);
    window.mouse(MotionAction::Down, Button::Back, at, ms(300));
    window.mouse(MotionAction::Up, Button::Back, at, ms(340));
    window.frame(ms(360));
    assert_eq!(view.current_page(), "notifications");
    // The pane move rule, also mirrored.
    assert_eq!(pane_move(true, Pane::Sidebar, false), PaneMove::ToContent);
    assert_eq!(pane_move(false, Pane::Content, false), PaneMove::ToSidebar);
    assert_eq!(pane_move(true, Pane::Content, false), PaneMove::None);
    assert_eq!(pane_move(false, Pane::Sidebar, true), PaneMove::ToContent);
    assert_eq!(pane_move(true, Pane::Content, true), PaneMove::ToSidebar);
}

#[test]
fn a_click_moves_the_keyboard_region_and_the_page_remembers_its_focus() {
    let (window, _context, view, _) = view_of(vec![cards_page()], 1100.0, 800.0, false);
    window.frame(ms(32));
    // A click on the page's empty part: the content is the region, the focus parked (nothing highlighted).
    tap_at(&window, Point::new(700.0, 760.0), 100);
    assert_eq!(view.pane(), Pane::Content);
    assert!(view.focus_anchor().active_focus().get_untracked());
    // A click on the sidebar's empty part: the sidebar.
    let sidebar = view.sidebar_item().window_bounds();
    tap_at(
        &window,
        Point::new(sidebar.center().x, sidebar.bottom() - 10.0),
        200,
    );
    assert_eq!(view.pane(), Pane::Sidebar);
    assert!(view.sidebar_item().active_focus().get_untracked());
    // Ctrl+Tab to the page, Down to its second control, Ctrl+Tab away and back: the same control.
    key(&window, Keysym::TAB, CONTROL, 300);
    assert_eq!(view.pane(), Pane::Content);
    key(&window, Keysym::DOWN, 0, 400);
    let remembered = focused(&window).unwrap();
    key(&window, Keysym::TAB, CONTROL, 500);
    assert_eq!(view.pane(), Pane::Sidebar);
    key(&window, Keysym::TAB, CONTROL, 600);
    assert_eq!(focused(&window).unwrap(), remembered);
    // Up and Down from parked focus resume at the remembered control.
    view.focus_anchor().force_active_focus();
    hypertk::settle();
    key(&window, Keysym::DOWN, 0, 700);
    assert_eq!(focused(&window).unwrap(), remembered);
}

#[test]
fn pages_settle_and_transitions_exit_then_enter() {
    let (window, _context, view, _) = view_of(vec![long_page(), cards_page()], 1100.0, 800.0, true);
    window.frames(ms(16), ms(600), ms(16));
    assert!(view.open_target("notifications").is_ok());
    // DMS's settle watch: not presented until two frames with the same content height, at the latest after 250 ms.
    assert!(!view.presented());
    window.frames(ms(616), ms(900), ms(16));
    assert!(view.presented());
    assert!(!view.spinner_visible());
    window.frames(ms(680), ms(1400), ms(16));
    let leaving = view.page_view("notifications").unwrap();
    assert!(view.open_target("appearance/long").is_ok());
    let entering = view.page_view("appearance/long").unwrap();
    // The push: the leaving page slides left and fades out in 150 ms, the new one waits, then comes from the right.
    assert!(leaving.item().visible.get_untracked());
    assert_eq!(entering.item().x.get_untracked(), 24.0);
    assert_eq!(entering.item().opacity.get_untracked(), 0.0);
    window.frames(ms(1416), ms(1500), ms(16));
    let x = leaving.item().x.get_untracked();
    assert!(x < 0.0 && x > -24.0, "leaving mid-way: {x}");
    assert!(leaving.item().opacity.get_untracked() < 1.0);
    window.frames(ms(1516), ms(1620), ms(16));
    assert!(
        !leaving.item().visible.get_untracked(),
        "gone after its exit"
    );
    window.frames(ms(1636), ms(2400), ms(16));
    assert_eq!(entering.item().opacity.get_untracked(), 1.0);
    assert!(entering.item().x.get_untracked().abs() < 0.01);
    // Back is a pop: the new page comes from the left.
    assert!(view.back());
    assert_eq!(leaving.item().x.get_untracked(), -24.0);
}

#[test]
fn the_search_field_highlights_categories_and_opens_them() {
    let (window, _context, view, _) = view_of(real_pages(), 1100.0, 900.0, false);
    view.search_input().force_active_focus();
    hypertk::settle();
    window.frame(ms(32));
    // Empty field: Down highlights the category after the active one (DMS's `moveHighlight`), Up goes back.
    key(&window, Keysym::DOWN, 0, 100);
    assert_eq!(view.highlight(), Some("desktop"));
    key(&window, Keysym::DOWN, 0, 120);
    key(&window, Keysym::UP, 0, 140);
    assert_eq!(view.highlight(), Some("desktop"));
    // Return opens it; the highlight clears.
    key(&window, Keysym::RETURN, 0, 160);
    assert_eq!(view.current_page(), "desktop");
    assert_eq!(view.highlight(), None);
    // Escape clears a highlight.
    view.search_input().force_active_focus();
    hypertk::settle();
    key(&window, Keysym::UP, 0, 200);
    assert!(view.highlight().is_some());
    key(&window, Keysym::ESCAPE, 0, 220);
    assert_eq!(view.highlight(), None);
    // While searching Down and Up move the selection and Return opens it.
    view.search("proxy mode");
    window.frame(ms(300));
    key(&window, Keysym::DOWN, 0, 320);
    key(&window, Keysym::UP, 0, 340);
    assert_eq!(view.result_selected(), 0);
    key(&window, Keysym::RETURN, 0, 360);
    assert_eq!(view.current_page(), "network/proxy");
}

#[test]
fn the_appearance_page_holds_the_wallpaper_image_and_its_themes_link_opens_the_subpage() {
    use crate::pages::system::appearance::{THEMES_ID, THEMES_LINK_ID, WALLPAPER_KEY};
    let (window, _context, view, opened) = view_of(real_pages(), 1100.0, 900.0, false);
    assert!(view.open_target("appearance").is_ok());
    window.frame(ms(32));
    // The wallpaper image is a row of the page itself, not a shortcut to another page.
    let appearance = view.page_view("appearance").expect("the Appearance page");
    assert!(appearance.row(WALLPAPER_KEY).is_some(), "the image row");
    let link = appearance.row(THEMES_LINK_ID).expect("the Themes link");
    assert!(appearance.reveal(THEMES_LINK_ID, false));
    window.frame(ms(64));
    // A tap on the link asks the window for the subpage, and the window opens it.
    tap(&window, link.item(), 100);
    assert_eq!(*opened.borrow(), [THEMES_ID]);
    assert!(view.open_target(THEMES_ID).is_ok());
    window.frame(ms(200));
    assert_eq!(view.current_page(), THEMES_ID);
    // The key as an IPC target leads to the image row of the page.
    assert!(view.open_target(WALLPAPER_KEY).is_ok());
    window.frame(ms(300));
    assert_eq!(view.current_page(), "appearance");
}

#[test]
fn the_sidebar_looks_as_dms_draws_it() {
    use crate::theme::{argb_of_color, derive_accent};
    let (window, context, view, opened) = view_of(real_pages(), 1100.0, 900.0, false);
    window.frame(ms(32));
    let badge = |id: &str| view.category_badge(id).expect("a badge");
    let primary = argb_of_color(context.theme.pick("primary"));
    // Group accents (SettingsTabs' groupAccents, DMS's Accents.derive): Appearance is group 1 (purple), Desktop
    // group 2 (blue); Notifications and Sound share group 3 (green).
    assert_eq!(
        argb_of_color(badge("appearance").0),
        derive_accent(primary, false, "purple").0 | 0xff00_0000
    );
    assert_eq!(
        argb_of_color(badge("appearance").1),
        derive_accent(primary, false, "purple").1 | 0xff00_0000
    );
    assert_eq!(
        argb_of_color(badge("desktop").0),
        derive_accent(primary, false, "blue").0 | 0xff00_0000
    );
    assert_eq!(badge("notifications").0, badge("sound").0);
    assert_ne!(badge("notifications").0, badge("appearance").0);
    // The active category's glyph is filled.
    assert!(badge("appearance").2);
    assert!(!badge("desktop").2);
    // Rows are max(56, text + 16) high: a one-line hint keeps 56, Desktop's hint wraps and grows its row.
    assert_eq!(
        view.category_item("notifications")
            .unwrap()
            .height
            .get_untracked(),
        56.0
    );
    let wide = view
        .category_item("desktop")
        .unwrap()
        .height
        .get_untracked();
    assert!(wide > 56.0, "{wide}");
    drop((window, view));
    let (window, _context, narrow, _) = view_of(real_pages(), 300.0, 900.0, false);
    narrow.menu_visible().set(true);
    window.frame(ms(32));
    assert!(
        narrow
            .category_item("desktop")
            .unwrap()
            .height
            .get_untracked()
            >= wide
    );
    drop((window, narrow));
    // The avatar: inside the search field, hidden while searching, opening Users.
    let (window, _context, view, _) = view_of(real_pages(), 1100.0, 900.0, false);
    let avatar = find(view.item(), "avatar").expect("the avatar");
    assert!(
        view.avatar_picture().is_none(),
        "no AccountsService in the test"
    );
    let field = view.search_input().item.parent().unwrap();
    assert!(
        field
            .window_bounds()
            .contains(avatar.window_bounds().center())
    );
    assert_eq!(avatar.window_bounds().width, 36.0);
    // Typing in the search field only filters: it opens no page (DMS opens one on Enter or a click).
    let opened_before = opened.borrow().clone();
    view.search("dark");
    window.frame(ms(64));
    assert!(!avatar.effective_visible());
    view.search("");
    window.frame(ms(80));
    assert!(avatar.effective_visible());
    assert_eq!(*opened.borrow(), opened_before, "searching opened a page");
    drop(view);
    let (window, _context, view, opened) = view_of(real_pages(), 1100.0, 900.0, false);
    let avatar = find(view.item(), "avatar").unwrap();
    tap(&window, &avatar, 100);
    assert_eq!(*opened.borrow(), ["users"]);
    // The search field's inset: 12 dp, 8 dp while searching.
    let field = view.search_input().item.parent().unwrap();
    assert_eq!(field.x.get_untracked(), 12.0);
    view.search("x");
    window.frame(ms(200));
    assert_eq!(field.x.get_untracked(), 8.0);
}

#[test]
fn the_avatar_shows_the_users_picture_from_accountsservice() {
    use crate::pages::system::users::fake_accounts::{USER_NAME, serve, shared};
    use crate::services::{BusAddress, ServiceConfig, Services};
    use hypertk_dbus::testing::PrivateBus;
    let Some(bus) = PrivateBus::start("avatar") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let dir = testing::tmp_dir("settings-avatar");
    let picture = testing::write_file(&dir, "me.png", "not decoded in the test");
    let data = shared();
    data.lock().unwrap().icon_file = picture.display().to_string();
    let connection = bus.blocking_connection().expect("the fake's connection");
    serve(&connection, &data);
    let event_loop = hypertk::core::EventLoop::new().expect("a loop");
    let mut config = ServiceConfig::headless(&dir);
    config.system_bus = BusAddress::Address(bus.address().to_owned());
    config.user = Some(USER_NAME.to_owned());
    let services = Services::new(config, Some(event_loop.clone()));
    let context = testing::context_on(testing::gnome_store(), services);
    let window = HeadlessWindow::new(hypertk::core::geom::Size::new(1100.0, 800.0));
    let pages = vec![cards_page()];
    let index = SearchIndex::build(&pages, context.store.model());
    let view = SettingsView::new(&window.content_item(), context, pages, index);
    assert!(testing::dispatch_until(
        &event_loop,
        Duration::from_secs(10),
        || { view.avatar_picture().is_some() }
    ));
    assert_eq!(view.avatar_picture(), Some(picture));
    drop(view);
    drop(connection);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_toggle_card_shows_its_content_while_on() {
    let (window, context, view, _) = view_of(vec![cards_page()], 1100.0, 800.0, false);
    window.frame(ms(32));
    let page = view.page_view("notifications").unwrap();
    let header = page.row("/org/hyperde/shell/do-not-disturb").unwrap();
    let seconds = page
        .row("/org/gnome/desktop/interface/locate-pointer")
        .unwrap();
    // Off: the content rows do not show and take no room.
    assert!(!seconds.item().effective_visible());
    let content = find(page.item(), "toggle-card-content").expect("the card's content");
    assert_eq!(content.height.get_untracked(), 0.0);
    // Indented by the header's icon (DMS: iconSize + spacingL).
    assert_eq!(
        content.window_bounds().x - header.item().window_bounds().x,
        24.0 + 16.0
    );
    tap(&window, header.item(), 100);
    window.frame(ms(200));
    assert_eq!(
        context
            .store
            .value(&KeyRef::new("/org/hyperde/shell/do-not-disturb"))
            .unwrap()
            .get(),
        Variant::Boolean(true)
    );
    assert!(seconds.item().effective_visible());
    assert!(seconds.enabled());
    assert!(content.height.get_untracked() >= 2.0 * 56.0);
    // The content works: a tap writes its key.
    tap(&window, seconds.item(), 300);
    assert_eq!(
        context
            .store
            .value(&KeyRef::new("/org/gnome/desktop/interface/locate-pointer"))
            .unwrap()
            .get(),
        Variant::Boolean(true)
    );
    // With animations the card grows over 350 ms (DMS `expressiveDefaultSpatial`, 500 × 0.7).
    let (window, _context, view, _) = view_of(vec![cards_page()], 1100.0, 800.0, true);
    window.frames(ms(16), ms(800), ms(16));
    let page = view.page_view("notifications").unwrap();
    let header = page.row("/org/hyperde/shell/do-not-disturb").unwrap();
    let content = find(page.item(), "toggle-card-content").unwrap();
    tap(&window, header.item(), 900);
    window.frames(ms(976), ms(1100), ms(16));
    let mid = content.height.get_untracked();
    assert!(mid > 0.0, "growing: {mid}");
    window.frames(ms(1116), ms(1800), ms(16));
    assert!(content.height.get_untracked() >= 2.0 * 56.0);
}

#[test]
fn a_collapsible_card_folds_from_its_whole_label_line() {
    let (window, _context, view, _) = view_of(vec![cards_page()], 1100.0, 800.0, true);
    window.frames(ms(16), ms(800), ms(16));
    let page = view.page_view("notifications").unwrap();
    let weekday = page
        .row("/org/gnome/desktop/interface/show-battery-percentage")
        .unwrap();
    let header = find(page.item(), "collapse").expect("the label line");
    assert!(weekday.item().effective_visible());
    let full = weekday.item().height.get_untracked();
    // A tap at the line's far right (no text there) folds it, over 350 ms.
    let rect = header.window_bounds();
    tap_at(
        &window,
        Point::new(rect.right() - 60.0, rect.center().y),
        900,
    );
    window.frames(ms(976), ms(1060), ms(16));
    // The row's slot, the group, the card's body, the clip that folds.
    let clip = weekday
        .item()
        .parent()
        .and_then(|slot| slot.parent())
        .and_then(|group| group.parent())
        .and_then(|body| body.parent())
        .unwrap();
    let mid = clip.height.get_untracked();
    assert!(mid > 0.0 && mid < full, "folding: {mid} of {full}");
    window.frames(ms(1076), ms(1700), ms(16));
    assert!(!weekday.item().effective_visible());
    // Return on the focused line unfolds it.
    header.force_active_focus();
    hypertk::settle();
    key(&window, Keysym::RETURN, 0, 1800);
    window.frames(ms(1816), ms(2500), ms(16));
    assert!(weekday.item().effective_visible());
}

#[test]
fn the_time_control_opens_the_clock_dial() {
    use crate::controls::time::{dial_pick, format_time, nudge, open_picker};
    // SettingsTimeRow's format and DTimePicker's dial arithmetic.
    assert_eq!(format_time(7, 5, true), "07:05");
    assert_eq!(format_time(0, 30, false), "12:30 AM");
    assert_eq!(format_time(13, 0, false), "01:00 PM");
    assert_eq!(dial_pick((9, 0), false, false, 101.0, 0.0), (3, 0));
    assert_eq!(dial_pick((21, 0), false, false, 101.0, 0.0), (15, 0));
    assert_eq!(dial_pick((9, 0), false, true, 0.0, -101.0), (12, 0));
    assert_eq!(dial_pick((9, 0), false, true, 0.0, -69.0), (0, 0));
    assert_eq!(dial_pick((9, 0), false, true, -69.0, 0.0), (21, 0));
    assert_eq!(dial_pick((9, 0), true, true, 0.0, 101.0), (9, 30));
    assert_eq!(nudge((23, 55), false, true), (0, 55));
    assert_eq!(nudge((23, 55), true, true), (23, 0));
    // A row on the shell's night-light start in 12-hour mode.
    let page_spec = PageSpec::new(
        "displays/night-light",
        "displays",
        "Night Light",
        "nightlight",
    )
    .section(SectionSpec::untitled(vec![
        RowSpec::key("/org/hyperde/shell/night-light-start", "From").control(ControlKind::Time),
    ]));
    let (window, context, view, _) = view_of(vec![page_spec], 1100.0, 800.0, false);
    assert!(view.open_target("displays/night-light").is_ok());
    context
        .store
        .value(&KeyRef::new("/org/gnome/desktop/interface/clock-format"))
        .unwrap()
        .set(Variant::String("12h".into()))
        .unwrap();
    let start = context
        .store
        .value(&KeyRef::new("/org/hyperde/shell/night-light-start"))
        .unwrap();
    start.set(Variant::String("07:30".into())).unwrap();
    window.frame(ms(32));
    let page = view.page_view("displays/night-light").unwrap();
    let row = page.row("/org/hyperde/shell/night-light-start").unwrap();
    assert_eq!(
        row.control().unwrap().value_text().get_untracked(),
        "07:30 AM"
    );
    // A click opens DTimePicker on the hour.
    tap(&window, row.item(), 100);
    let picker = open_picker().expect("the picker");
    assert_eq!(picker.time.get_untracked(), (7, 30));
    assert!(!picker.minute_mode.get_untracked());
    assert!(picker.hour_digit.active_focus().get_untracked());
    assert!(
        picker.am.is_some() && picker.pm.is_some(),
        "AM and PM in 12-hour mode"
    );
    // The dial: 256 dp; a press at three o'clock picks 3 AM, the release turns to the minutes after 100 ms.
    let face = picker.face.window_bounds();
    assert_eq!(face.width, 256.0);
    let centre = face.center();
    let at = Point::new(centre.x + 101.0, centre.y);
    window.motion(MotionAction::Down, DeviceClass::Mouse, at, ms(200));
    window.motion(MotionAction::Up, DeviceClass::Mouse, at, ms(240));
    assert_eq!(picker.time.get_untracked(), (3, 30));
    window.frames(ms(250), ms(400), ms(16));
    assert!(picker.minute_mode.get_untracked());
    // Six o'clock in minute mode: 30; Up nudges five minutes; P makes it afternoon.
    let at = Point::new(centre.x, centre.y + 101.0);
    window.motion(MotionAction::Down, DeviceClass::Mouse, at, ms(500));
    window.motion(MotionAction::Up, DeviceClass::Mouse, at, ms(540));
    assert_eq!(picker.time.get_untracked(), (3, 30));
    picker.minute_digit.force_active_focus();
    hypertk::settle();
    key(&window, Keysym::UP, 0, 600);
    assert_eq!(picker.time.get_untracked(), (3, 35));
    window.press_key(Keysym::from_char('p'), 0, Some("p"), ms(620));
    assert_eq!(picker.time.get_untracked(), (15, 35));
    // Return is OK: written as HH:MM.
    key(&window, Keysym::RETURN, 0, 700);
    assert_eq!(start.get(), Variant::String("15:35".into()));
    assert_eq!(
        row.control().unwrap().value_text().get_untracked(),
        "03:35 PM"
    );
}

#[test]
fn closing_the_window_drops_the_pages_and_their_connections() {
    use crate::controls::{Control, Kit};
    thread_local! {
        static CONNECTION: RefCell<std::rc::Weak<String>> = const { RefCell::new(std::rc::Weak::new()) };
    }
    /// A custom row whose kit slider holds a "connection" (a page builder's service adapter).
    fn connected(page: &Rc<PageContext>, _row: &RowSpec) -> Rc<dyn Control> {
        let connection = Rc::new("a service connection".to_owned());
        CONNECTION.with(|cell| *cell.borrow_mut() = Rc::downgrade(&connection));
        let item = Kit::new(page).slider(
            Prop::new(0.5).read_only(),
            crate::controls::NumberParams {
                min: 0.0,
                max: 1.0,
                step: 0.1,
                decimals: 1,
                integer: false,
                unit: crate::controls::Unit::None,
            },
            Prop::new(true).read_only(),
            Rc::new(move |_| {
                let _ = &connection;
            }),
        );
        struct Plain(Item);
        impl Control for Plain {
            fn item(&self) -> &Item {
                &self.0
            }
            fn placement(&self) -> crate::controls::Placement {
                crate::controls::Placement::Below
            }
            fn value_text(&self) -> hypertk::Memo<String> {
                Prop::new(String::new()).read_only()
            }
        }
        Rc::new(Plain(item))
    }
    let page = PageSpec::new(
        "notifications",
        "notifications",
        "Notifications",
        "notifications",
    )
    .section(SectionSpec::untitled(vec![RowSpec::custom(
        "notifications/connected",
        "Connected",
        &[],
        connected,
    )]));
    let (window, context, view, _) = view_of(vec![page], 1100.0, 800.0, true);
    window.frames(ms(16), ms(100), ms(16));
    let connection = CONNECTION.with(|cell| cell.borrow().clone());
    assert!(
        connection.upgrade().is_some(),
        "the page holds its connection"
    );
    let page_context = Rc::downgrade(&context);
    drop(context);
    drop(view);
    assert!(
        connection.upgrade().is_none(),
        "closing drops the page's controls and their connections"
    );
    // Nothing else keeps the page context (no kit list, no page transition in a thread-local).
    assert!(
        page_context.upgrade().is_none(),
        "the page context is dropped"
    );
    drop(window);
}

#[test]
fn escape_on_the_start_page_moves_to_the_sidebar_and_neither_closes_nor_drops_the_focus() {
    // docs/SETTINGS.md section 1: Escape on the start page is not a close. DMS `SettingsContent`: Escape with no
    // history moves the focus to the sidebar; in the sidebar it does nothing more.
    let (window, _context, view, _) =
        view_of(vec![cards_page(), long_page()], 1100.0, 800.0, false);
    window.frame(ms(32));
    let start = view.current_page();
    assert_eq!(start, "notifications", "the first category");
    assert!(view.history().is_empty(), "no history on the start page");
    view.focus_anchor().force_active_focus();
    hypertk::settle();
    assert_eq!(view.pane(), Pane::Content);
    key(&window, Keysym::ESCAPE, 0, 100);
    assert_eq!(view.current_page(), start, "Escape does not leave the page");
    assert_eq!(view.pane(), Pane::Sidebar, "Escape moves to the sidebar");
    let focus = focused(&window).expect("the focus stays in the window");
    assert!(
        is_within(&window.content_item(), &focus),
        "the focus is on the window's items"
    );
    // A second Escape, in the sidebar: nothing changes, the view stays in the window.
    key(&window, Keysym::ESCAPE, 0, 200);
    assert_eq!(view.current_page(), start);
    assert_eq!(view.pane(), Pane::Sidebar);
    assert_eq!(focused(&window), Some(focus));
    assert!(view.page_view(&start).is_some(), "the page is still built");
    assert!(
        !window.content_item().children().is_empty(),
        "the view is still in the window"
    );
}

#[test]
fn a_tap_on_the_search_field_keeps_its_focus_while_the_window_has_no_keyboard_yet() {
    // docs/SETTINGS.md section 6.4: the release of the press that focused a text field must not move the focus to
    // the pane while the window has no keyboard focus (the compositor gives it the keyboard after the click).
    let (window, _context, view, _) = view_of(real_pages(), 1100.0, 900.0, false);
    window.frame(ms(32));
    window.keyboard_focus(false);
    window.frame(ms(40));
    assert!(!window.window().active());
    tap(&window, view.search_input().as_ref(), 100);
    assert_eq!(
        view.pane(),
        Pane::Sidebar,
        "the region still follows the click"
    );
    window.keyboard_focus(true);
    window.frame(ms(200));
    assert_eq!(
        focused(&window).as_ref(),
        Some(view.search_input().as_ref()),
        "the search field has the focus once the window has the keyboard"
    );
    // With the keyboard, a click on the pane's empty part (below the short page of Notifications) still parks the
    // focus there.
    assert!(view.open_target("notifications").is_ok());
    window.frame(ms(260));
    tap_at(&window, Point::new(700.0, 860.0), 300);
    assert_eq!(view.pane(), Pane::Content);
    assert!(view.focus_anchor().active_focus().get_untracked());
}

#[test]
fn the_sidebar_rows_take_the_corners_of_their_place_in_their_group_active_or_not() {
    use crate::style::GROUP_OUTER_RADIUS as OUTER;
    // The rounding is unknown here: the inner corners are 4 dp.
    const INNER: f32 = 4.0;
    let (window, _context, view, _) = view_of(real_pages(), 1100.0, 900.0, false);
    window.frame(ms(32));
    // Displays opens the group of the devices (the first), Input is in its middle, Bluetooth is its last, and
    // Appearance is alone in its group.
    let cases = [
        ("displays", [OUTER, OUTER, INNER, INNER]),
        ("input", [INNER, INNER, INNER, INNER]),
        ("bluetooth", [INNER, INNER, OUTER, OUTER]),
        ("appearance", [OUTER, OUTER, OUTER, OUTER]),
    ];
    // Top left, top right, bottom right, bottom left. The highlight of the active row has the same corners.
    for active in [
        None,
        Some("displays"),
        Some("input"),
        Some("bluetooth"),
        Some("appearance"),
    ] {
        if let Some(id) = active {
            assert!(view.open_target(id).is_ok());
            window.frame(ms(64));
        }
        for (id, corners) in cases {
            assert_eq!(
                view.category_corners(id),
                Some(corners),
                "{id} with {active:?} active"
            );
        }
    }
}

#[test]
fn the_sidebar_rows_follow_the_windows_rounding_live() {
    let (window, context, view, _) = view_of(real_pages(), 1100.0, 900.0, false);
    window.frame(ms(32));
    // The rounding 24: outer corners 24, inner corners a quarter of it, 6.
    context.theme.shape().set_rounding(24.0);
    window.frame(ms(32));
    assert_eq!(
        view.category_corners("displays"),
        Some([24.0, 24.0, 6.0, 6.0])
    );
    assert_eq!(view.category_corners("input"), Some([6.0, 6.0, 6.0, 6.0]));
    assert_eq!(view.category_corners("appearance"), Some([24.0; 4]));
    // 0 is square, and a huge value stops at half the row's height.
    context.theme.shape().set_rounding(0.0);
    window.frame(ms(32));
    assert_eq!(view.category_corners("displays"), Some([0.0; 4]));
    context.theme.shape().set_rounding(1000.0);
    window.frame(ms(32));
    let corners = view.category_corners("appearance").unwrap();
    assert!(corners[0] > 24.0 && corners[0] <= 40.0, "{corners:?}");
    // Unknown again: the designed corners.
    context.theme.shape().set(None);
    window.frame(ms(32));
    assert_eq!(
        view.category_corners("displays"),
        Some([16.0, 16.0, 4.0, 4.0])
    );
}
