// hyper-shell, no QML counterpart: the window (docs/SETTINGS.md sections 8.1 to 8.3): a HyperTK ToplevelWindow with
// the navigation pane (search bar, grouped navigation list or search results), the page pane (top app bar, the page),
// the overlay; compact and expanded layouts; keyboard navigation; the layout report.
//
// Owner: settings-core.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::{Rc, Weak};

use hypertk::a11y::{Role, States};
use hypertk::core::geom::{Color, Rect, Size};
use hypertk::focus::is_press;
use hypertk::input::Keysym;
use hypertk::text::Elide;
use hypertk::{
    App, BoundsBehavior, Flickable, FlickableDirection, Item, Memo, Rectangle, TextInput,
    ToplevelOptions, ToplevelWindow, VAlign,
};
use serde_json::{Value, json};

use crate::advanced::{self, AdvancedView};
use crate::controls::kit::{Interaction, Kit, clickable};
use crate::metrics;
use crate::nav::{Location, Navigation, is_expanded};
use crate::overlay::{DialogButton, DialogSpec};
use crate::page::{PageContext, PageGroup, PageSpec};
use crate::page_view::{PageView, RowGeometry};
use crate::schema::KeyRef;
use crate::search::{MAX_RESULTS, SearchIndex, SearchResult, Target};
use crate::style;
use crate::theme::{Theme, roles};

/// The navigation pane's margin (dp).
const NAV_MARGIN: f32 = 12.0;
/// The navigation items' height (dp, section 8.1: icon, label and the summary's line).
const NAV_ITEM: f32 = 72.0;

/// A navigation or result item on screen.
struct ListEntry {
    item: Item,
    /// Page id for navigation items; the result for results.
    page: String,
    result: Option<SearchResult>,
}

/// What the view's handlers share.
struct Inner {
    context: Rc<PageContext>,
    pages: Rc<Vec<PageSpec>>,
    index: Rc<SearchIndex>,
    nav: Rc<Navigation>,
    kit: Kit,
    expanded: Memo<bool>,
    /// The page in the page pane (`None`: compact start or search).
    shown: Memo<Option<String>>,
    search_input: TextInput,
    search_bar: Item,
    nav_list: Item,
    nav_entries: RefCell<Vec<ListEntry>>,
    results_list: Item,
    results: RefCell<Vec<ListEntry>>,
    page_host: Item,
    page_views: RefCell<HashMap<String, Rc<PageView>>>,
    advanced: RefCell<Option<Rc<AdvancedView>>>,
    back_button: Item,
    menu_button: Item,
    this: RefCell<Weak<Inner>>,
}

/// The content of the window: everything under the toplevel's content item (also built on a headless window by the
/// tests).
pub struct SettingsView {
    root: Item,
    inner: Rc<Inner>,
}

impl Inner {
    /// A page's spec by id.
    fn page(&self, id: &str) -> Option<&PageSpec> {
        self.pages.iter().find(|page| page.id == id)
    }

    /// The view of a page, created on first use.
    fn ensure_view(&self, id: &str) {
        if id == advanced::PAGE_ID {
            if self.advanced.borrow().is_none() {
                let view = AdvancedView::new(&self.context);
                self.page_host.add_child(view.item());
                view.item().anchors().fill(Some(&self.page_host));
                {
                    let shown = self.shown.clone();
                    view.item()
                        .visible
                        .bind(move || shown.get().as_deref() == Some(advanced::PAGE_ID));
                }
                {
                    let expanded = self.expanded.clone();
                    view.compact().bind(move || !expanded.get());
                }
                *self.advanced.borrow_mut() = Some(view);
            }
            return;
        }
        if self.page_views.borrow().contains_key(id) {
            return;
        }
        let Some(spec) = self.page(id).cloned() else {
            return;
        };
        let view = PageView::new(&self.context, &spec);
        self.page_host.add_child(view.item());
        view.item().anchors().fill(Some(&self.page_host));
        {
            let (shown, id) = (self.shown.clone(), id.to_owned());
            view.item()
                .visible
                .bind(move || shown.get().as_deref() == Some(id.as_str()));
        }
        {
            let expanded = self.expanded.clone();
            view.compact().bind(move || !expanded.get());
        }
        self.page_views.borrow_mut().insert(id.to_owned(), view);
    }

    /// Goes to a place and reveals its row or key.
    fn go(&self, location: Location) {
        self.nav.open(location.clone());
        if let Location::Page { id, reveal } = &location {
            self.ensure_view(id);
            hypertk::settle();
            if let Some(reveal) = reveal {
                if id == advanced::PAGE_ID {
                    if let Some(view) = self.advanced.borrow().clone() {
                        view.reveal(&KeyRef::owned(reveal.clone()));
                    }
                } else if let Some(view) = self.page_views.borrow().get(id).cloned() {
                    view.reveal(reveal);
                }
            }
        }
    }

    /// Opens a search result.
    fn open_result(&self, result: &SearchResult) {
        let location = match &result.target {
            Target::Page { page } => Location::Page {
                id: (*page).to_owned(),
                reveal: None,
            },
            Target::Row { page, row } => Location::Page {
                id: (*page).to_owned(),
                reveal: Some(row.clone()),
            },
            Target::Key(key) => Location::Page {
                id: advanced::PAGE_ID.to_owned(),
                reveal: Some(key.path().to_owned()),
            },
        };
        self.go(location);
    }

    /// The search field shows the text of a search location.
    fn sync_search_text(&self) {
        if let Location::Search(text) = self.nav.current.get_untracked()
            && self.search_input.text.get_untracked() != text
        {
            self.search_input.text.set(text);
        }
    }

    /// Escape / back (section 8.1's order).
    fn back(&self) -> bool {
        if self.context.overlay.dismiss() {
            return true;
        }
        if matches!(self.nav.current.get_untracked(), Location::Search(_)) {
            // Clearing the text ends the search (the text's handler goes back).
            self.search_input.text.set(String::new());
            if matches!(self.nav.current.get_untracked(), Location::Search(_)) {
                self.nav.back();
            }
            return true;
        }
        let went = self.nav.back();
        self.sync_search_text();
        went
    }

    /// Rebuilds the result items for the search text.
    fn rebuild_results(self: &Rc<Self>, text: &str) {
        for entry in self.results.borrow_mut().drain(..) {
            entry.item.destroy();
        }
        for child in self.results_list.children() {
            child.destroy();
        }
        if text.trim().is_empty() {
            return;
        }
        let results = self.index.search(text, MAX_RESULTS);
        let kit = &self.kit;
        if results.is_empty() {
            let none = kit.wrapped(
                style::BODY_MEDIUM,
                roles::ON_SURFACE_VARIANT,
                &format!("No results for “{}”", text.trim()),
            );
            self.results_list.add_child(&none);
            let pad = kit.px(16.0);
            {
                let pad = pad.clone();
                none.x.bind(move || pad.get());
                let pad = kit.px(16.0);
                none.y.bind(move || pad.get());
                let (width, pad) = (self.results_list.width.clone(), kit.px(16.0));
                none.width
                    .bind(move || (width.get() - 2.0 * pad.get()).max(0.0));
            }
            let (y, height) = (none.y.clone(), none.height.clone());
            self.results_list
                .implicit_height
                .bind(move || y.get() + height.get());
            return;
        }
        let height = kit.px(NAV_ITEM);
        for (index, result) in results.into_iter().enumerate() {
            let icon = match &result.target {
                Target::Page { page } | Target::Row { page, .. } => {
                    self.page(page).map_or("settings", |p| p.icon)
                }
                Target::Key(_) => advanced::ICON,
            };
            let (item, interaction) = self.list_item(
                icon,
                &result.title,
                &result.context,
                None,
                &self.results_list,
            );
            {
                let height = height.clone();
                item.y.bind(move || index as f32 * height.get());
            }
            {
                let (weak, result) = (self.this.borrow().clone(), result.clone());
                interaction
                    .clicked
                    .connect(move |()| {
                        if let Some(inner) = weak.upgrade() {
                            inner.open_result(&result);
                        }
                    })
                    .detach();
            }
            self.results.borrow_mut().push(ListEntry {
                item,
                page: String::new(),
                result: Some(result),
            });
        }
        let count = self.results.borrow().len();
        self.results_list
            .implicit_height
            .bind(move || count as f32 * height.get());
    }

    /// A two-line list item (navigation item, search result): icon, title, second line; radius full; `selected`
    /// draws it in `secondaryContainer`.
    fn list_item(
        &self,
        icon: &str,
        title: &str,
        second: &str,
        selected: Option<Memo<bool>>,
        parent: &Item,
    ) -> (Item, Interaction) {
        let kit = &self.kit;
        let item = Rectangle::new();
        parent.add_child(&item);
        kit.bind_px(&item.height, NAV_ITEM);
        {
            let width = parent.width.clone();
            item.width.bind(move || width.get());
        }
        {
            let height = item.height.clone();
            item.radius.bind(move || height.get() / 2.0);
        }
        let selected = selected.unwrap_or_else(|| Memo::new(|| false));
        {
            let (selected, color) = (
                selected.clone(),
                kit.theme.color(roles::SECONDARY_CONTAINER),
            );
            item.color.bind(move || {
                if selected.get() {
                    color.get()
                } else {
                    Color::TRANSPARENT
                }
            });
        }
        let interaction = clickable(&item, None);
        let content_role = {
            let selected = selected.clone();
            let (on, off) = (
                kit.theme.color(roles::ON_SECONDARY_CONTAINER),
                kit.theme.color(roles::ON_SURFACE),
            );
            Memo::new(move || if selected.get() { on.get() } else { off.get() })
        };
        {
            let layer = Rectangle::new();
            item.add_child(&layer);
            layer.anchors().fill(Some(&item));
            let (radius, color, opacity) = (
                item.radius.clone(),
                content_role.clone(),
                interaction.layer_opacity(),
            );
            layer.radius.bind(move || radius.get());
            layer
                .color
                .bind(move || Theme::with_alpha(color.get(), opacity.get()));
        }
        let glyph = kit.style.icon(icon, style::ICON_SIZE);
        item.add_child(&glyph);
        {
            let pad = kit.px(16.0);
            glyph.x.bind(move || pad.get());
        }
        glyph
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        {
            let color = content_role.clone();
            glyph.color.bind(move || color.get());
        }
        let label = kit.text(style::LABEL_LARGE, roles::ON_SURFACE, title);
        item.add_child(&label);
        label.elide.set(Elide::End);
        {
            let color = content_role.clone();
            label.color.bind(move || color.get());
        }
        let line = kit.text(style::BODY_MEDIUM, roles::ON_SURFACE_VARIANT, second);
        item.add_child(&line);
        line.elide.set(Elide::End);
        line.maximum_line_count.set(Some(1));
        let left = kit.px(16.0 + style::ICON_SIZE + 16.0);
        for text in [&label.item, &line.item] {
            let left = left.clone();
            text.x.bind(move || left.get());
        }
        {
            let (width, start, pad) = (item.width.clone(), left.clone(), kit.px(16.0));
            label
                .width
                .bind(move || (width.get() - start.get() - pad.get()).max(0.0));
            let (width, start, pad) = (item.width.clone(), left.clone(), kit.px(16.0));
            line.width
                .bind(move || (width.get() - start.get() - pad.get()).max(0.0));
        }
        {
            let (height, label_height, line_height) = (
                item.height.clone(),
                label.height.clone(),
                line.height.clone(),
            );
            label.y.bind(move || {
                ((height.get() - label_height.get() - line_height.get()) / 2.0).round()
            });
            let (y, label_height) = (label.y.clone(), label.height.clone());
            line.y.bind(move || y.get() + label_height.get());
        }
        let accessible = item.accessible();
        accessible.role.set(Role::ListItem);
        accessible.name.set(title.to_owned());
        accessible.description.set(second.to_owned());
        {
            let selected = selected.clone();
            accessible.states.bind(move || {
                if selected.get() {
                    States(States::SELECTABLE.0 | States::SELECTED.0)
                } else {
                    States::SELECTABLE
                }
            });
        }
        (item.item.clone(), interaction)
    }

    /// The navigation list: the shell's pages under "Shell", the compositor's under "Compositor", a divider, then
    /// Advanced.
    fn build_navigation(self: &Rc<Self>) {
        let kit = self.kit.clone();
        let list = self.nav_list.clone();
        let mut y_parts: Vec<Memo<f32>> = Vec::new();
        let mut place = |item: &Item, height: Memo<f32>| {
            let offsets = y_parts.clone();
            item.y
                .bind(move || offsets.iter().map(Memo::get).sum::<f32>());
            y_parts.push(height);
        };
        let groups = [
            (PageGroup::Shell, Some("Shell")),
            (PageGroup::Compositor, Some("Compositor")),
            (PageGroup::Advanced, None),
        ];
        let mut previous_item: Option<Item> = None;
        for (group, header) in groups {
            let pages: Vec<&PageSpec> = self.pages.iter().filter(|p| p.group == group).collect();
            if pages.is_empty() {
                continue;
            }
            match header {
                Some(title) => {
                    let text = kit.text(style::TITLE_SMALL, roles::PRIMARY, title);
                    list.add_child(&text);
                    text.vertical_alignment.set(VAlign::Center);
                    kit.bind_px(&text.height, style::NAV_HEADER_HEIGHT);
                    {
                        let pad = kit.px(16.0);
                        text.x.bind(move || pad.get());
                    }
                    text.accessible().role.set(Role::Heading);
                    text.accessible().name.set(title.to_owned());
                    let height = text.height.clone();
                    place(&text, Memo::new(move || height.get()));
                }
                None => {
                    let holder = Item::new();
                    list.add_child(&holder);
                    kit.bind_px(&holder.height, 17.0);
                    {
                        let width = list.width.clone();
                        holder.width.bind(move || width.get());
                    }
                    let divider = kit.divider();
                    holder.add_child(&divider);
                    {
                        let (width, pad) = (holder.width.clone(), kit.px(16.0));
                        divider
                            .width
                            .bind(move || (width.get() - 2.0 * pad.get()).max(0.0));
                        let pad = kit.px(16.0);
                        divider.x.bind(move || pad.get());
                        let pad = kit.px(8.0);
                        divider.y.bind(move || pad.get());
                    }
                    let height = holder.height.clone();
                    place(&holder, Memo::new(move || height.get()));
                }
            }
            for page in pages {
                let selected = {
                    let (shown, expanded, id) = (
                        self.shown.clone(),
                        self.expanded.clone(),
                        page.id.to_owned(),
                    );
                    Memo::new(move || expanded.get() && shown.get().as_deref() == Some(id.as_str()))
                };
                let (item, interaction) =
                    self.list_item(page.icon, page.title, page.summary, Some(selected), &list);
                let height = item.height.clone();
                place(&item, Memo::new(move || height.get()));
                {
                    let (weak, id) = (self.this.borrow().clone(), page.id.to_owned());
                    interaction
                        .clicked
                        .connect(move |()| {
                            if let Some(inner) = weak.upgrade() {
                                inner.go(Location::Page {
                                    id: id.clone(),
                                    reveal: None,
                                });
                            }
                        })
                        .detach();
                }
                // Up and Down walk the list.
                if let Some(previous) = &previous_item {
                    item.key_navigation().up.set(Some(previous.downgrade()));
                    previous.key_navigation().down.set(Some(item.downgrade()));
                }
                previous_item = Some(item.clone());
                self.nav_entries.borrow_mut().push(ListEntry {
                    item,
                    page: page.id.to_owned(),
                    result: None,
                });
            }
        }
        list.implicit_height
            .bind(move || y_parts.iter().map(Memo::get).sum::<f32>());
    }

    /// The "Reset to defaults" menu of a designed page and its dialog (section 8.3).
    fn page_menu(&self) {
        let Some(id) = self.shown.get_untracked() else {
            return;
        };
        let Some(page) = self.page(&id).cloned() else {
            return;
        };
        let weak = self.this.borrow().clone();
        self.context.overlay.menu(
            &self.menu_button,
            vec!["Reset to defaults".to_owned()],
            None,
            move |_| {
                if let Some(inner) = weak.upgrade() {
                    inner.confirm_reset(&page);
                }
            },
        );
    }

    /// "Reset this page?" with the number of its settings that are set.
    fn confirm_reset(&self, page: &PageSpec) {
        let store = self.context.store.clone();
        let set: Vec<KeyRef> = page
            .keys()
            .into_iter()
            .filter(|key| store.value(key).is_some_and(|v| v.is_set().get_untracked()))
            .collect();
        let count = set.len();
        let text = if count == 1 {
            "The 1 setting on this page goes back to its default.".to_owned()
        } else {
            format!("The {count} settings on this page go back to their defaults.")
        };
        self.context.overlay.dialog(DialogSpec {
            title: "Reset this page?".to_owned(),
            text,
            content: None,
            buttons: vec![
                DialogButton {
                    label: "Cancel".to_owned(),
                    action: Rc::new(|| {}),
                },
                DialogButton {
                    label: "Reset".to_owned(),
                    action: Rc::new(move || {
                        let _ = store.reset_all(&set);
                    }),
                },
            ],
        });
    }
}

/// A rectangle as the layout report writes it.
fn rect_json(rect: Rect) -> Value {
    let round = |value: f32| (f64::from(value) * 1000.0).round() / 1000.0;
    json!({
        "x": round(rect.x),
        "y": round(rect.y),
        "width": round(rect.width),
        "height": round(rect.height),
    })
}

impl SettingsView {
    /// Builds the view under `parent` (filling it) for the shown pages and the index; at the start (section 8.1).
    pub fn new(
        parent: &Item,
        context: Rc<PageContext>,
        pages: Rc<Vec<PageSpec>>,
        index: Rc<SearchIndex>,
    ) -> Rc<SettingsView> {
        let kit = Kit::new(context.theme.clone(), context.style.clone());
        let root = Item::new();
        parent.add_child(&root);
        root.anchors().fill(Some(parent));
        root.set_focus_scope(true);
        // The view takes the window's keyboard focus (its key handlers see the keys nothing inside accepts).
        root.focus().set(true);
        let background = Rectangle::new();
        root.add_child(&background);
        background.anchors().fill(Some(&root));
        kit.bind_color(&background.color, roles::SURFACE, None);
        let nav = Navigation::new();
        let expanded = {
            let (width, dp) = (root.width.clone(), context.style.dp.clone());
            Memo::new(move || is_expanded(width.get() / dp.get().max(0.01)))
        };
        let wide = expanded.clone();
        let has_schemas = !context.store.model().schemas().is_empty();
        let first_page = if has_schemas {
            pages.first().map_or("", |page| page.id).to_owned()
        } else {
            String::new()
        };
        let shown = {
            let (expanded, pane, current) = (
                wide.clone(),
                nav.shown_page(&first_page),
                nav.current.clone(),
            );
            Memo::new(move || {
                if expanded.get() {
                    pane.get().filter(|id| !id.is_empty())
                } else {
                    match current.get() {
                        Location::Page { id, .. } => Some(id),
                        _ => None,
                    }
                }
            })
        };
        let compact_page = {
            let (expanded, current) = (wide.clone(), nav.current.clone());
            Memo::new(move || !expanded.get() && matches!(current.get(), Location::Page { .. }))
        };

        // The navigation pane.
        let nav_pane = Item::new();
        root.add_child(&nav_pane);
        {
            let (expanded, margin) = (wide.clone(), kit.px(NAV_MARGIN));
            nav_pane
                .x
                .bind(move || if expanded.get() { margin.get() } else { 0.0 });
            let (expanded, width, pane) = (
                wide.clone(),
                root.width.clone(),
                kit.px(style::NAV_PANE_WIDTH),
            );
            nav_pane.width.bind(move || {
                if expanded.get() {
                    pane.get()
                } else {
                    width.get()
                }
            });
            let height = root.height.clone();
            nav_pane.height.bind(move || height.get());
            let compact_page = compact_page.clone();
            nav_pane.visible.bind(move || !compact_page.get());
        }
        let title = kit.text(style::HEADLINE_MEDIUM, roles::ON_SURFACE, "Settings");
        nav_pane.add_child(&title);
        {
            let expanded = wide.clone();
            title.visible.bind(move || !expanded.get());
            let pad = kit.px(style::MARGIN_COMPACT);
            title.x.bind(move || pad.get());
            let pad = kit.px(24.0);
            title.y.bind(move || pad.get());
        }
        title.accessible().role.set(Role::Heading);
        title.accessible().name.set("Settings".to_owned());
        // The search bar.
        let bar = Rectangle::new();
        nav_pane.add_child(&bar);
        kit.bind_color(&bar.color, roles::SURFACE_CONTAINER_HIGH, None);
        kit.bind_px(&bar.height, style::SEARCH_BAR_HEIGHT);
        {
            let height = bar.height.clone();
            bar.radius.bind(move || height.get() / 2.0);
            let (expanded, pad) = (wide.clone(), kit.px(style::MARGIN_COMPACT));
            bar.x
                .bind(move || if expanded.get() { 0.0 } else { pad.get() });
            let (expanded, width, pad) = (
                wide.clone(),
                nav_pane.width.clone(),
                kit.px(style::MARGIN_COMPACT),
            );
            bar.width.bind(move || {
                if expanded.get() {
                    width.get()
                } else {
                    (width.get() - 2.0 * pad.get()).max(0.0)
                }
            });
            let (expanded, title_y, title_height, gap, top) = (
                wide.clone(),
                title.y.clone(),
                title.height.clone(),
                kit.px(16.0),
                kit.px(NAV_MARGIN),
            );
            bar.y.bind(move || {
                if expanded.get() {
                    top.get()
                } else {
                    title_y.get() + title_height.get() + gap.get()
                }
            });
        }
        let leading = kit.style.icon("search", style::ICON_SIZE);
        bar.add_child(&leading);
        kit.bind_color(&leading.color, roles::ON_SURFACE_VARIANT, None);
        {
            let pad = kit.px(16.0);
            leading.x.bind(move || pad.get());
        }
        leading
            .anchors()
            .vertical_center(Some(bar.vertical_center()));
        let search_input = TextInput::new();
        bar.add_child(&search_input);
        {
            let families = kit.style.families();
            search_input.font_families.bind(move || families.get());
            let size = kit.style.font_px(style::BODY_LARGE.0);
            search_input.font_size.bind(move || size.get());
        }
        kit.bind_color(&search_input.color, roles::ON_SURFACE, None);
        kit.bind_color(
            &search_input.placeholder_color,
            roles::ON_SURFACE_VARIANT,
            None,
        );
        search_input
            .placeholder_text
            .set("Search settings".to_owned());
        search_input.vertical_alignment.set(VAlign::Center);
        search_input.active_focus_on_tab().set(true);
        {
            let left = kit.px(56.0);
            search_input.x.bind(move || left.get());
            let (width, sides) = (bar.width.clone(), kit.px(56.0 + 48.0 + 4.0));
            search_input
                .width
                .bind(move || (width.get() - sides.get()).max(0.0));
        }
        search_input
            .anchors()
            .vertical_center(Some(bar.vertical_center()));
        search_input
            .accessible()
            .name
            .set("Search settings".to_owned());
        let (clear, _, clear_click) =
            kit.icon_button("close", "Clear the search", roles::ON_SURFACE_VARIANT, None);
        bar.add_child(&clear);
        {
            let (width, own, pad) = (bar.width.clone(), clear.width.clone(), kit.px(4.0));
            clear.x.bind(move || width.get() - own.get() - pad.get());
            let text = search_input.text.clone();
            clear.visible.bind(move || !text.get().is_empty());
        }
        clear.anchors().vertical_center(Some(bar.vertical_center()));
        // The list under the bar: the navigation or the results.
        let flick = Flickable::new();
        nav_pane.add_child(&flick);
        flick.clip.set(true);
        flick.flickable_direction.set(FlickableDirection::Vertical);
        flick
            .bounds_behavior
            .set(BoundsBehavior::DragAndOvershootBounds);
        {
            let (y, height, gap) = (bar.y.clone(), bar.height.clone(), kit.px(8.0));
            flick.y.bind(move || y.get() + height.get() + gap.get());
            let (pane_height, y) = (nav_pane.height.clone(), flick.y.clone());
            flick
                .height
                .bind(move || (pane_height.get() - y.get()).max(0.0));
            let (expanded, width, pad) = (
                wide.clone(),
                nav_pane.width.clone(),
                kit.px(style::MARGIN_COMPACT),
            );
            flick.width.bind(move || {
                if expanded.get() {
                    width.get()
                } else {
                    (width.get() - 2.0 * pad.get()).max(0.0)
                }
            });
            let (expanded, pad) = (wide.clone(), kit.px(style::MARGIN_COMPACT));
            flick
                .x
                .bind(move || if expanded.get() { 0.0 } else { pad.get() });
        }
        let searching = {
            let text = search_input.text.clone();
            Memo::new(move || !text.get().trim().is_empty())
        };
        let nav_list = Item::new();
        flick.add_content(&nav_list);
        {
            let width = flick.width.clone();
            nav_list.width.bind(move || width.get());
            let searching = searching.clone();
            nav_list.visible.bind(move || !searching.get());
            let height = nav_list.implicit_height.clone();
            nav_list.height.bind(move || height.get());
        }
        nav_list.accessible().role.set(Role::List);
        nav_list.accessible().name.set("Settings pages".to_owned());
        let results_list = Item::new();
        flick.add_content(&results_list);
        {
            let width = flick.width.clone();
            results_list.width.bind(move || width.get());
            let searching = searching.clone();
            results_list.visible.bind(move || searching.get());
            let height = results_list.implicit_height.clone();
            results_list.height.bind(move || height.get());
        }
        results_list.accessible().role.set(Role::List);
        results_list
            .accessible()
            .name
            .set("Search results".to_owned());
        {
            let (searching, nav_height, results_height, bottom) = (
                searching.clone(),
                nav_list.height.clone(),
                results_list.height.clone(),
                kit.px(16.0),
            );
            flick.content_height.bind(move || {
                let list = if searching.get() {
                    results_height.get()
                } else {
                    nav_height.get()
                };
                list + bottom.get()
            });
        }

        // The page pane.
        let pane = Rectangle::new();
        root.add_child(&pane);
        {
            let (expanded, x) = (
                wide.clone(),
                kit.px(NAV_MARGIN + style::NAV_PANE_WIDTH + NAV_MARGIN),
            );
            pane.x
                .bind(move || if expanded.get() { x.get() } else { 0.0 });
            let (width, x) = (root.width.clone(), pane.x.clone());
            pane.width.bind(move || (width.get() - x.get()).max(0.0));
            let height = root.height.clone();
            pane.height.bind(move || height.get());
            let (expanded, compact_page) = (wide.clone(), compact_page.clone());
            pane.visible
                .bind(move || expanded.get() || compact_page.get());
            let (expanded, low) = (
                wide.clone(),
                context.theme.color(roles::SURFACE_CONTAINER_LOW),
            );
            let surface = context.theme.color(roles::SURFACE);
            pane.color.bind(move || {
                if expanded.get() {
                    low.get()
                } else {
                    surface.get()
                }
            });
            let (expanded, radius) = (wide.clone(), kit.px(24.0));
            pane.top_left_radius
                .bind(move || if expanded.get() { radius.get() } else { 0.0 });
            let (expanded, radius) = (wide.clone(), kit.px(24.0));
            pane.bottom_left_radius
                .bind(move || if expanded.get() { radius.get() } else { 0.0 });
            pane.top_right_radius.set(0.0);
            pane.bottom_right_radius.set(0.0);
        }
        // The top app bar.
        let top_bar = Item::new();
        pane.add_child(&top_bar);
        kit.bind_px(&top_bar.height, style::TOP_BAR_HEIGHT);
        {
            let width = pane.width.clone();
            top_bar.width.bind(move || width.get());
        }
        let can_go_back = nav.can_go_back();
        let (back_button, _, back_click) =
            kit.icon_button("arrow_back", "Back", roles::ON_SURFACE, None);
        top_bar.add_child(&back_button);
        {
            let (expanded, compact_page, can_go_back) =
                (wide.clone(), compact_page.clone(), can_go_back.clone());
            back_button
                .visible
                .bind(move || compact_page.get() || (expanded.get() && can_go_back.get()));
            let pad = kit.px(4.0);
            back_button.x.bind(move || pad.get());
        }
        back_button
            .anchors()
            .vertical_center(Some(top_bar.vertical_center()));
        let bar_title = kit.text(style::TITLE_LARGE, roles::ON_SURFACE, "");
        top_bar.add_child(&bar_title);
        bar_title.elide.set(Elide::End);
        bar_title.vertical_alignment.set(VAlign::Center);
        {
            let (shown, pages) = (shown.clone(), pages.clone());
            bar_title.text.bind(move || {
                shown
                    .get()
                    .and_then(|id| {
                        pages
                            .iter()
                            .find(|p| p.id == id)
                            .map(|p| p.title.to_owned())
                    })
                    .unwrap_or_default()
            });
            let (visible, back_width, pad, start) = (
                back_button.visible.clone(),
                back_button.width.clone(),
                kit.px(4.0),
                kit.px(24.0),
            );
            bar_title.x.bind(move || {
                if visible.get() {
                    pad.get() + back_width.get() + pad.get()
                } else {
                    start.get()
                }
            });
            let height = top_bar.height.clone();
            bar_title.height.bind(move || height.get());
        }
        bar_title.accessible().role.set(Role::Heading);
        let (menu_button, _, menu_click) =
            kit.icon_button("more_vert", "More options", roles::ON_SURFACE_VARIANT, None);
        top_bar.add_child(&menu_button);
        {
            let (width, own, pad) = (
                top_bar.width.clone(),
                menu_button.width.clone(),
                kit.px(4.0),
            );
            menu_button
                .x
                .bind(move || width.get() - own.get() - pad.get());
            let (shown, pages) = (shown.clone(), pages.clone());
            menu_button.visible.bind(move || {
                shown.get().is_some_and(|id| {
                    pages
                        .iter()
                        .any(|page| page.id == id && page.group != PageGroup::Advanced)
                })
            });
        }
        menu_button
            .anchors()
            .vertical_center(Some(top_bar.vertical_center()));
        {
            let (x, width, menu_x, menu_visible, pad) = (
                bar_title.x.clone(),
                top_bar.width.clone(),
                menu_button.x.clone(),
                menu_button.visible.clone(),
                kit.px(16.0),
            );
            bar_title.width.bind(move || {
                let end = if menu_visible.get() {
                    menu_x.get()
                } else {
                    width.get() - pad.get()
                };
                (end - x.get()).max(0.0)
            });
        }
        // The banner without dconf (section 6.4).
        let banner = Rectangle::new();
        pane.add_child(&banner);
        let in_memory_app = context.store.is_in_memory() && context.app.is_some();
        banner.visible.set(in_memory_app);
        kit.bind_color(&banner.color, roles::ERROR, None);
        {
            let (y, height) = (top_bar.y.clone(), top_bar.height.clone());
            banner.y.bind(move || y.get() + height.get());
            let (width, pad) = (pane.width.clone(), kit.px(16.0));
            banner
                .width
                .bind(move || (width.get() - 2.0 * pad.get()).max(0.0));
            let pad = kit.px(16.0);
            banner.x.bind(move || pad.get());
            kit.bind_px(&banner.radius, 12.0);
            let visible = banner.visible.clone();
            let height = kit.px(48.0);
            banner
                .height
                .bind(move || if visible.get() { height.get() } else { 0.0 });
        }
        let banner_text = kit.text(
            style::BODY_MEDIUM,
            roles::ERROR,
            "Changes are not saved: dconf is not available",
        );
        banner.add_child(&banner_text);
        kit.bind_color(&banner_text.color, "onError", None);
        banner_text.vertical_alignment.set(VAlign::Center);
        {
            let pad = kit.px(16.0);
            banner_text.x.bind(move || pad.get());
            let height = banner.height.clone();
            banner_text.height.bind(move || height.get());
        }
        banner.accessible().role.set(Role::Alert);
        banner
            .accessible()
            .name
            .set("Changes are not saved: dconf is not available".to_owned());
        // The page host.
        let page_host = Item::new();
        pane.add_child(&page_host);
        {
            let (y, height, gap, visible) = (
                banner.y.clone(),
                banner.height.clone(),
                kit.px(8.0),
                banner.visible.clone(),
            );
            page_host
                .y
                .bind(move || y.get() + height.get() + if visible.get() { gap.get() } else { 0.0 });
            let width = pane.width.clone();
            page_host.width.bind(move || width.get());
            let (height, y) = (pane.height.clone(), page_host.y.clone());
            page_host
                .height
                .bind(move || (height.get() - y.get()).max(0.0));
        }
        // The empty state.
        if !has_schemas {
            let heading = kit.text(
                style::HEADLINE_SMALL,
                roles::ON_SURFACE,
                "No settings found",
            );
            page_host.add_child(&heading);
            let text = kit.wrapped(
                style::BODY_MEDIUM,
                roles::ON_SURFACE_VARIANT,
                "HyperDE's schemas org.hyperde.shell and org.hyperde.hyperwm are not installed.",
            );
            page_host.add_child(&text);
            for item in [&heading.item, &text.item] {
                let shown = shown.clone();
                item.visible
                    .bind(move || shown.get().as_deref() != Some(advanced::PAGE_ID));
                let pad = kit.px(24.0);
                item.x.bind(move || pad.get());
            }
            {
                let pad = kit.px(24.0);
                heading.y.bind(move || pad.get());
                let (y, height, gap) = (heading.y.clone(), heading.height.clone(), kit.px(8.0));
                text.y.bind(move || y.get() + height.get() + gap.get());
                let (width, pad) = (page_host.width.clone(), kit.px(24.0));
                text.width
                    .bind(move || (width.get() - 2.0 * pad.get()).max(0.0));
            }
        }
        // The overlay over everything.
        let overlay = context.overlay.item().clone();
        root.add_child(&overlay);
        overlay.anchors().fill(Some(&root));

        let inner = Rc::new(Inner {
            context: context.clone(),
            pages: pages.clone(),
            index,
            nav: nav.clone(),
            kit: kit.clone(),
            expanded: wide.clone(),
            shown: shown.clone(),
            search_input: search_input.clone(),
            search_bar: bar.item.clone(),
            nav_list: nav_list.clone(),
            nav_entries: RefCell::new(Vec::new()),
            results_list: results_list.clone(),
            results: RefCell::new(Vec::new()),
            page_host,
            page_views: RefCell::new(HashMap::new()),
            advanced: RefCell::new(None),
            back_button: back_button.clone(),
            menu_button: menu_button.clone(),
            this: RefCell::new(Weak::new()),
        });
        *inner.this.borrow_mut() = Rc::downgrade(&inner);
        inner.build_navigation();

        // The shown page's view exists.
        {
            let (weak, shown) = (Rc::downgrade(&inner), shown.clone());
            root.scope().effect(move || {
                let id = shown.get();
                if let (Some(inner), Some(id)) = (weak.upgrade(), id) {
                    hypertk::untracked(|| inner.ensure_view(&id));
                }
            });
        }
        // The search text drives the search location and the results.
        {
            let weak = Rc::downgrade(&inner);
            root.scope().add(search_input.text.on_change(move |text| {
                let Some(inner) = weak.upgrade() else {
                    return;
                };
                inner.rebuild_results(text);
                if text.trim().is_empty() {
                    if matches!(inner.nav.current.get_untracked(), Location::Search(_)) {
                        inner.nav.back();
                        inner.sync_search_text();
                    }
                } else {
                    inner.nav.open(Location::Search(text.clone()));
                }
            }));
        }
        {
            let weak = Rc::downgrade(&inner);
            search_input
                .accepted
                .connect(move |()| {
                    let Some(inner) = weak.upgrade() else {
                        return;
                    };
                    let first = inner
                        .results
                        .borrow()
                        .first()
                        .and_then(|entry| entry.result.clone());
                    if let Some(result) = first {
                        inner.open_result(&result);
                    }
                })
                .detach();
        }
        {
            let input = search_input.clone();
            clear_click
                .clicked
                .connect(move |()| {
                    input.text.set(String::new());
                    input.force_active_focus();
                })
                .detach();
        }
        {
            let weak = Rc::downgrade(&inner);
            back_click
                .clicked
                .connect(move |()| {
                    if let Some(inner) = weak.upgrade() {
                        inner.back();
                    }
                })
                .detach();
        }
        {
            let weak = Rc::downgrade(&inner);
            menu_click
                .clicked
                .connect(move |()| {
                    if let Some(inner) = weak.upgrade() {
                        inner.page_menu();
                    }
                })
                .detach();
        }
        // Keys: Escape and Alt+Left go back, Ctrl+F focuses the search.
        {
            let weak = Rc::downgrade(&inner);
            root.on_key(move |event| {
                let Some(inner) = weak.upgrade() else {
                    return false;
                };
                let mods = event.modifiers;
                let back =
                    event.keysym == Keysym::ESCAPE || (event.keysym == Keysym::LEFT && mods.alt());
                let find = mods.ctrl()
                    && event
                        .keysym
                        .name()
                        .is_some_and(|name| name.eq_ignore_ascii_case("f"));
                if !back && !find {
                    return false;
                }
                if is_press(event) {
                    if back {
                        inner.back();
                    } else {
                        inner.search_input.force_active_focus();
                    }
                }
                true
            })
            .detach();
        }
        // The store's failures in the snackbar.
        {
            let overlay = context.overlay.clone();
            let subscription = context
                .store
                .errors()
                .connect(move |error| overlay.snackbar(&format!("Not saved: {error}")));
            root.scope().add(subscription);
        }
        Rc::new(SettingsView { root, inner })
    }

    /// Its item.
    #[allow(
        dead_code,
        reason = "contract API of docs/SETTINGS.md (the page modules may use it)"
    )]
    pub fn item(&self) -> &Item {
        &self.root
    }

    /// The navigation state.
    #[allow(
        dead_code,
        reason = "contract API of docs/SETTINGS.md (the page modules may use it)"
    )]
    pub fn navigation(&self) -> Rc<Navigation> {
        self.inner.nav.clone()
    }

    /// Opens a command-line or IPC target (`registry::resolve_target`); `Err` with the sentence of section 3 for an
    /// unknown one.
    pub fn open_target(&self, target: &str) -> Result<(), String> {
        let model = self.inner.context.store.model();
        match crate::registry::resolve_target(&self.inner.pages, model, target) {
            Some((page, key)) => {
                self.inner.go(Location::Page {
                    id: page,
                    reveal: key.map(|key| key.path().to_owned()),
                });
                Ok(())
            }
            None => Err(format!("no page or key {target}")),
        }
    }

    /// Puts `text` into the search field and shows the results (an empty text ends the search).
    pub fn search(&self, text: &str) {
        self.inner.search_input.text.set(text.to_owned());
    }

    /// The id of the page shown in the page pane ('' when none: compact start, search).
    pub fn current_page(&self) -> String {
        self.inner.shown.get_untracked().unwrap_or_default()
    }

    /// Escape / the back button: closes the overlay, else ends the search, else goes back; whether anything changed.
    pub fn back(&self) -> bool {
        self.inner.back()
    }

    /// The layout report (section 10.2) as JSON text.
    pub fn layout_report(&self) -> String {
        hypertk::settle();
        let inner = &self.inner;
        let root = &self.root;
        let location = match inner.nav.current.get_untracked() {
            Location::Start => "start",
            Location::Page { .. } => "page",
            Location::Search(_) => "search",
        };
        let visible = |item: &Item| item.effective_visible();
        let advanced_filter = inner
            .advanced
            .borrow()
            .as_ref()
            .filter(|view| view.item().effective_visible())
            .map(|view| rect_json(view.filter_rect()));
        let nav: Vec<Value> = self
            .nav_items()
            .into_iter()
            .map(|(id, rect)| json!({"id": id, "rect": rect_json(rect)}))
            .collect();
        let window = Rect::new(
            0.0,
            0.0,
            root.width.get_untracked(),
            root.height.get_untracked(),
        );
        let results: Vec<Value> = inner
            .results
            .borrow()
            .iter()
            .filter(|entry| visible(&entry.item))
            .filter_map(|entry| {
                let rect = entry.item.window_bounds();
                if !rect.intersects(window) {
                    return None;
                }
                let result = entry.result.as_ref()?;
                let (target, page, id) = match &result.target {
                    Target::Page { page } => ("page", (*page).to_owned(), (*page).to_owned()),
                    Target::Row { page, row } => ("row", (*page).to_owned(), row.clone()),
                    Target::Key(key) => {
                        ("key", advanced::PAGE_ID.to_owned(), key.path().to_owned())
                    }
                };
                Some(json!({
                    "target": target,
                    "page": page,
                    "id": id,
                    "title": result.title,
                    "rect": rect_json(rect),
                }))
            })
            .collect();
        let rows: Vec<Value> = self
            .visible_rows()
            .into_iter()
            .map(|row| {
                let parts: BTreeMap<String, Value> = row
                    .parts
                    .iter()
                    .map(|(name, rect)| (name.clone(), rect_json(*rect)))
                    .collect();
                json!({
                    "id": row.id,
                    "key": row.key.as_ref().map(|key| key.path().to_owned()),
                    "title": row.title,
                    "rect": rect_json(row.rect),
                    "control": rect_json(row.control),
                    "value": row.value,
                    "text": row.text,
                    "enabled": row.enabled,
                    "parts": parts,
                })
            })
            .collect();
        let overlay = &inner.context.overlay;
        let kind = overlay.kind();
        let entries: Vec<Value> = overlay
            .entries()
            .into_iter()
            .map(|(label, rect)| json!({"label": label, "rect": rect_json(rect)}))
            .collect();
        let (menu, dialog_buttons) = match kind {
            crate::overlay::OverlayKind::Menu => (entries, Vec::new()),
            crate::overlay::OverlayKind::Dialog => (Vec::new(), entries),
            crate::overlay::OverlayKind::None => (Vec::new(), Vec::new()),
        };
        let top_back =
            visible(&inner.back_button).then(|| rect_json(inner.back_button.window_bounds()));
        let top_menu =
            visible(&inner.menu_button).then(|| rect_json(inner.menu_button.window_bounds()));
        let report = json!({
            "width": root.width.get_untracked(),
            "height": root.height.get_untracked(),
            "dp": inner.context.style.dp.get_untracked(),
            "expanded": inner.expanded.get_untracked(),
            "location": location,
            "page": self.current_page(),
            "search": inner.search_input.text.get_untracked(),
            "search_field": rect_json(inner.search_bar.window_bounds()),
            "advanced_filter": advanced_filter,
            "top_bar": {"back": top_back, "menu": top_menu},
            "nav": nav,
            "results": results,
            "rows": rows,
            "overlay": kind.name(),
            "menu": menu,
            "dialog_buttons": dialog_buttons,
            "snackbar": overlay.snackbar_text(),
        });
        report.to_string()
    }

    /// The navigation items on screen (page id, window rectangle), for the layout report and tests.
    pub fn nav_items(&self) -> Vec<(String, hypertk::core::geom::Rect)> {
        hypertk::settle();
        let window = Rect::new(
            0.0,
            0.0,
            self.root.width.get_untracked(),
            self.root.height.get_untracked(),
        );
        self.inner
            .nav_entries
            .borrow()
            .iter()
            .filter(|entry| entry.item.effective_visible())
            .map(|entry| (entry.page.clone(), entry.item.window_bounds()))
            .filter(|(_, rect)| rect.intersects(window))
            .collect()
    }

    /// The search results on screen, for the layout report and tests.
    #[allow(
        dead_code,
        reason = "contract API of docs/SETTINGS.md (the page modules may use it)"
    )]
    pub fn result_items(&self) -> Vec<RowGeometry> {
        hypertk::settle();
        self.inner
            .results
            .borrow()
            .iter()
            .filter(|entry| entry.item.effective_visible())
            .filter_map(|entry| {
                let result = entry.result.as_ref()?;
                let (id, key) = match &result.target {
                    Target::Page { page } => ((*page).to_owned(), None),
                    Target::Row { row, .. } => (
                        row.clone(),
                        row.starts_with('/').then(|| KeyRef::owned(row.clone())),
                    ),
                    Target::Key(key) => (key.path().to_owned(), Some(key.clone())),
                };
                let rect = entry.item.window_bounds();
                Some(RowGeometry {
                    id,
                    key,
                    title: result.title.clone(),
                    rect,
                    control: rect,
                    value: None,
                    text: result.context.clone(),
                    enabled: true,
                    parts: Vec::new(),
                })
            })
            .collect()
    }

    /// The rows of the shown page on screen (designed or Advanced).
    pub fn visible_rows(&self) -> Vec<RowGeometry> {
        let Some(id) = self.inner.shown.get_untracked() else {
            return Vec::new();
        };
        if id == advanced::PAGE_ID {
            return self
                .inner
                .advanced
                .borrow()
                .as_ref()
                .map(|view| view.visible_rows())
                .unwrap_or_default();
        }
        self.inner
            .page_views
            .borrow()
            .get(&id)
            .map(|view| view.visible_rows())
            .unwrap_or_default()
    }

    /// The view of a designed page, when it was built (tests).
    #[cfg(test)]
    pub(crate) fn page_view(&self, id: &str) -> Option<Rc<PageView>> {
        self.inner.page_views.borrow().get(id).cloned()
    }

    /// The Advanced page's view, when it was built (tests).
    #[cfg(test)]
    pub(crate) fn advanced_view(&self) -> Option<Rc<AdvancedView>> {
        self.inner.advanced.borrow().clone()
    }

    /// The search field (tests, keyboard focus).
    #[cfg(test)]
    pub(crate) fn search_input(&self) -> &TextInput {
        &self.inner.search_input
    }

    /// The top bar's back and menu buttons (tests).
    #[cfg(test)]
    pub(crate) fn top_bar_buttons(&self) -> (Item, Item) {
        (
            self.inner.back_button.clone(),
            self.inner.menu_button.clone(),
        )
    }
}

/// The application window.
pub struct SettingsWindow {
    window: ToplevelWindow,
    view: Rc<SettingsView>,
    context: Rc<PageContext>,
    _frames: hypertk::Subscription,
}

/// What the window's density is computed from: the screen's name, the `displays` diagonals and `display-size`.
#[derive(Clone, PartialEq, Debug)]
struct DensityInputs {
    screen: Option<String>,
    /// The screen's logical width, height and scale as the compositor announces them: when they change (a new
    /// mode, scale or transform, for example a monitor rule written on the Monitors page), Hyprland's monitor data
    /// read earlier is stale.
    geometry: Option<(f32, f32, f64)>,
    diagonals: BTreeMap<String, f64>,
    display_size: f64,
}

/// Whether Hyprland's monitors must be read again for new density inputs: the window moved to a screen they do not
/// list, or its screen's geometry changed.
fn monitors_stale(
    last: &DensityInputs,
    inputs: &DensityInputs,
    monitors: Option<&[hypertk_svc_hyprland::Monitor]>,
) -> bool {
    if inputs.geometry != last.geometry {
        return true;
    }
    if inputs.screen == last.screen {
        return false;
    }
    let known = monitors.is_some_and(|list| {
        inputs
            .screen
            .as_ref()
            .is_some_and(|name| list.iter().any(|monitor| monitor.name == *name))
    });
    !known
}

/// The density inputs from the store and the window's screen.
fn density_inputs(context: &PageContext, screen: Option<&hypertk::Screen>) -> DensityInputs {
    let store = &context.store;
    let diagonals = store
        .value(&KeyRef::new("/org/hyperde/shell/displays"))
        .map(|value| metrics::diagonals_of(&value.value().get_untracked()))
        .unwrap_or_default();
    let display_size = store
        .value(&KeyRef::new("/org/hyperde/shell/display-size"))
        .and_then(|value| value.value().get_untracked().as_f64())
        .filter(|size| size.is_finite() && *size > 0.0)
        .unwrap_or(1.0);
    DensityInputs {
        screen: screen.map(hypertk::Screen::name),
        geometry: screen.map(|screen| (screen.width(), screen.height(), screen.scale())),
        diagonals,
        display_size,
    }
}

/// Hyprland's monitors (`j/monitors`) before the loop runs (the window's first size); `None` without Hyprland.
fn hyprland_monitors(app: &App) -> Option<Vec<hypertk_svc_hyprland::Monitor>> {
    match app.event_loop().block_on(fetch_monitors()) {
        Ok(monitors) => monitors,
        Err(error) => {
            log::warn!("settings: Hyprland's monitors: {error}");
            None
        }
    }
}

/// Hyprland's monitors (`j/monitors`), read on the loop's executor; `None` without Hyprland.
async fn fetch_monitors() -> Option<Vec<hypertk_svc_hyprland::Monitor>> {
    let paths = hypertk_svc_hyprland::SocketPaths::from_env()?;
    let ipc = hypertk_svc_hyprland::Ipc::new(paths);
    match ipc.monitors(false).await {
        Ok(monitors) => Some(monitors),
        Err(error) => {
            log::warn!("settings: Hyprland's monitors: {error}");
            None
        }
    }
}

/// Sets the style's dp when it changed.
fn apply_dp(context: &PageContext, dp: f32) {
    if (context.style.dp.get_untracked() - dp).abs() > f32::EPSILON {
        context.style.dp.set(dp);
    }
}

/// The density and the logical size of the screen: Hyprland's monitor of the screen (else the focused one), else
/// the first screen the compositor announced.
fn measure(
    app: &App,
    monitors: Option<&[hypertk_svc_hyprland::Monitor]>,
    inputs: &DensityInputs,
) -> (f32, Size) {
    if let Some(monitors) = monitors
        && let Some(monitor) = metrics::monitor_for(monitors, inputs.screen.as_deref())
    {
        let input = metrics::input_for_monitor(monitor, &inputs.diagonals, inputs.display_size);
        return (
            metrics::px_per_dp(&input) as f32,
            Size::new(input.logical_width as f32, input.logical_height as f32),
        );
    }
    let screens = app.screens().list();
    let screen = inputs
        .screen
        .as_ref()
        .and_then(|name| screens.iter().find(|screen| screen.name() == *name))
        .or_else(|| screens.first());
    match screen {
        Some(screen) => {
            let input = metrics::input_for_screen(
                &screen.name(),
                f64::from(screen.width()),
                f64::from(screen.height()),
                screen.scale(),
                &inputs.diagonals,
                inputs.display_size,
            );
            (
                metrics::px_per_dp(&input) as f32,
                Size::new(screen.width(), screen.height()),
            )
        }
        None => (1.0, Size::ZERO),
    }
}

impl SettingsWindow {
    /// The toplevel (`app::APP_ID`, title "Settings", `style::INITIAL_*` × dp, min `style::MIN_*` × dp), its view,
    /// dp following the screen it is on (section 7.3); the compositor's close request quits the application.
    pub fn new(
        app: &hypertk::App,
        context: Rc<PageContext>,
        pages: Rc<Vec<PageSpec>>,
        index: Rc<SearchIndex>,
    ) -> Result<Rc<SettingsWindow>, hypertk::Error> {
        let monitors = hyprland_monitors(app);
        let inputs = density_inputs(&context, None);
        let (dp, screen) = measure(app, monitors.as_deref(), &inputs);
        let mut size = Size::new(
            (style::INITIAL_WIDTH * dp).round(),
            (style::INITIAL_HEIGHT * dp).round(),
        );
        if screen.width > 0.0 && screen.height > 0.0 {
            size = Size::new(
                size.width.min((screen.width * 0.9).floor()),
                size.height.min((screen.height * 0.9).floor()),
            );
        }
        let min_size = Size::new(
            (style::MIN_WIDTH * dp).round().min(size.width),
            (style::MIN_HEIGHT * dp).round().min(size.height),
        );
        let window = ToplevelWindow::new(
            app,
            ToplevelOptions {
                title: "Settings".to_owned(),
                app_id: crate::app::APP_ID.to_owned(),
                size,
                min_size,
                max_size: Size::ZERO,
            },
        )?;
        context.style.dp.set(dp);
        {
            let dp = context.style.dp.clone();
            window.dp().bind(move || dp.get());
        }
        {
            let surface = context.theme.color(roles::SURFACE);
            window.color().bind(move || surface.get());
        }
        let view = SettingsView::new(&window.content_item(), context.clone(), pages, index);
        {
            let app = app.clone();
            window
                .close_requested()
                .connect(move |()| app.quit(0))
                .detach();
        }
        // The density follows the window's screen, `displays` and `display-size` (checked on frames).
        let frames = {
            let (app, context) = (app.clone(), context.clone());
            let last = Rc::new(RefCell::new(inputs));
            let monitors = Rc::new(RefCell::new(monitors));
            // The latest read of Hyprland's monitors (an older one that answers later is dropped).
            let generation = Rc::new(std::cell::Cell::new(0u64));
            window.window().on_frame(move |window, _| {
                let inputs = density_inputs(&context, window.screen().as_ref());
                if *last.borrow() == inputs {
                    return;
                }
                let stale = monitors_stale(&last.borrow(), &inputs, monitors.borrow().as_deref());
                *last.borrow_mut() = inputs.clone();
                if !stale {
                    let (dp, _) = measure(&app, monitors.borrow().as_deref(), &inputs);
                    apply_dp(&context, dp);
                    return;
                }
                // Reading Hyprland's socket waits for its answer: a task on the loop (a frame callback runs inside
                // the loop, where `block_on` cannot), which measures once the monitors are in.
                let id = generation.get() + 1;
                generation.set(id);
                let (app, context, last, monitors, generation) = (
                    app.clone(),
                    context.clone(),
                    last.clone(),
                    monitors.clone(),
                    generation.clone(),
                );
                app.event_loop()
                    .clone()
                    .spawn_local(async move {
                        let fresh = fetch_monitors().await;
                        if generation.get() != id {
                            return;
                        }
                        *monitors.borrow_mut() = fresh;
                        let inputs = last.borrow().clone();
                        let (dp, _) = measure(&app, monitors.borrow().as_deref(), &inputs);
                        apply_dp(&context, dp);
                    })
                    .detach();
            })
        };
        Ok(Rc::new(SettingsWindow {
            window,
            view,
            context,
            _frames: frames,
        }))
    }

    /// The toplevel.
    pub fn toplevel(&self) -> &ToplevelWindow {
        &self.window
    }

    /// The view.
    pub fn view(&self) -> Rc<SettingsView> {
        self.view.clone()
    }

    /// The page context (store, theme, style, overlay, App).
    pub(crate) fn context(&self) -> &Rc<PageContext> {
        &self.context
    }
}

#[cfg(test)]
mod tests;
