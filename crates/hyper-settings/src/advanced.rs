// hyper-shell, no QML counterpart: the Advanced page (docs/SETTINGS.md section 8.5): every key of both schemas,
// generated at run time from the schema model, grouped by schema, filtered by its own search field, a control per
// type, the details (type, range, choices, default, summary, description, path) and reset to default.
//
// Owner: settings-core.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};

use hypertk::a11y::Role;
use hypertk::core::geom::Rect;
use hypertk::{Delegate, Item, ListView, Memo, PositionMode, Prop, VecModel};

use crate::controls::kit::Kit;
use crate::page::{PageContext, PageGroup, PageSpec};
use crate::page_view::{RowGeometry, RowView};
use crate::schema::{KeyInfo, KeyRef, SchemaModel};
use crate::search::normalize;
use crate::style;
use crate::theme::roles;

/// The page's id.
pub const PAGE_ID: &str = "advanced";
/// Its title, navigation summary and icon.
pub const TITLE: &str = "Advanced";
pub const SUMMARY: &str = "Every key of the shell and the compositor";
pub const ICON: &str = "tune";

/// The navigation entry of the Advanced page (no sections: its rows are generated).
pub fn page_spec() -> PageSpec {
    PageSpec {
        id: PAGE_ID,
        group: PageGroup::Advanced,
        title: TITLE,
        summary: SUMMARY,
        icon: ICON,
        keywords: &["dconf", "gsettings", "keys", "all settings", "expert"],
        sections: Vec::new(),
    }
}

/// The details a row expands to (section 8.5), as lines of (label, text).
pub fn details(key: &KeyInfo) -> Vec<(&'static str, String)> {
    let mut lines = vec![("Type", key.value_type.as_str().to_owned())];
    if let Some((min, max)) = &key.range {
        lines.push(("Range", format!("{} … {}", key.print(min), key.print(max))));
    }
    if !key.choices.is_empty() {
        lines.push(("Choices", key.choices.join(", ")));
    }
    lines.push(("Default", key.print(&key.default)));
    lines.push(("Path", key.key.path().to_owned()));
    if !key.description.is_empty() {
        lines.push(("Description", key.description.clone()));
    }
    lines
}

/// The keys the filter keeps, in model order: every word of the normalised filter is found in the key's path, name,
/// summary or description (`search::normalize`); an empty filter keeps all.
pub fn filter(model: &SchemaModel, filter: &str) -> Vec<KeyRef> {
    let words: Vec<String> = normalize(filter)
        .split(' ')
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect();
    model
        .keys()
        .filter(|key| {
            if words.is_empty() {
                return true;
            }
            let text = normalize(&format!(
                "{} {} {} {}",
                key.key.path(),
                key.name,
                key.summary,
                key.description
            ));
            words.iter().all(|word| text.contains(word.as_str()))
        })
        .map(|key| key.key.clone())
        .collect()
}

/// A line of the Advanced page's list.
#[derive(Clone, Debug, PartialEq)]
enum Line {
    /// A schema's header: its id and path.
    Header { id: String, path: String },
    /// A key's row.
    Key(KeyRef),
}

impl Line {
    /// The model key of the line (stable across filters).
    fn key(&self) -> String {
        match self {
            Line::Header { id, .. } => format!("schema:{id}"),
            Line::Key(key) => key.path().to_owned(),
        }
    }
}

/// The lines for the kept keys: each schema's header before its first kept key.
fn lines_of(model: &SchemaModel, kept: &[KeyRef]) -> Vec<Line> {
    let kept: HashSet<&str> = kept.iter().map(KeyRef::path).collect();
    let mut lines = Vec::new();
    for schema in model.schemas() {
        let keys: Vec<&KeyInfo> = schema
            .keys
            .iter()
            .filter(|key| kept.contains(key.key.path()))
            .collect();
        if keys.is_empty() {
            continue;
        }
        lines.push(Line::Header {
            id: schema.id.clone(),
            path: schema.path.clone(),
        });
        lines.extend(keys.iter().map(|key| Line::Key(key.key.clone())));
    }
    lines
}

/// The Advanced page on screen.
pub struct AdvancedView {
    root: Item,
    model: Rc<SchemaModel>,
    filter: Prop<String>,
    field_item: Item,
    lines: VecModel<Line>,
    list: ListView<Line>,
    /// The realised rows by key path.
    rows: Rc<RefCell<HashMap<String, Weak<RowView>>>>,
    /// The keys whose details are open.
    expanded: Rc<RefCell<HashSet<String>>>,
    /// A key to expand and highlight when its row is created.
    pending: Rc<RefCell<Option<String>>>,
    /// The line to scroll to once the list has laid out (`reveal` inside an input batch).
    scroll_to: Prop<Option<usize>>,
    /// Whether the window is compact (the rows' colour, section 7.1).
    compact: Prop<bool>,
}

impl AdvancedView {
    /// Builds the page: its search field, then a `ListView` of schema headers and key rows (rows are created as they
    /// scroll in).
    pub fn new(context: &Rc<PageContext>) -> Rc<AdvancedView> {
        let kit = Kit::new(context.theme.clone(), context.style.clone());
        let model = context.store.model().clone();
        let root = Item::new();
        root.set_debug_name(PAGE_ID);
        let margin = kit.px(16.0);
        let column_width = {
            let (width, max, margin) = (
                root.width.clone(),
                kit.px(style::PAGE_MAX_WIDTH),
                margin.clone(),
            );
            Memo::new(move || (width.get() - 2.0 * margin.get()).min(max.get()).max(0.0))
        };
        let column_x = {
            let (width, column) = (root.width.clone(), column_width.clone());
            Memo::new(move || ((width.get() - column.get()) / 2.0).round())
        };
        let field = kit.field(false, None);
        root.add_child(&field.item);
        field.input.placeholder_text.set("Filter keys".to_owned());
        field.input.accessible().name.set("Filter keys".to_owned());
        {
            let x = column_x.clone();
            field.item.x.bind(move || x.get());
            let width = column_width.clone();
            field.item.width.bind(move || width.get());
        }
        let filter_text = field.input.text.clone();
        let lines = VecModel::from_vec(lines_of(&model, &filter(&model, "")));
        let rows: Rc<RefCell<HashMap<String, Weak<RowView>>>> = Rc::default();
        let expanded: Rc<RefCell<HashSet<String>>> = Rc::default();
        let pending: Rc<RefCell<Option<String>>> = Rc::default();
        let compact = Prop::new(false);
        let list = {
            let (context, rows, expanded, pending, kit, width, compact) = (
                context.clone(),
                rows.clone(),
                expanded.clone(),
                pending.clone(),
                kit.clone(),
                column_width.clone(),
                compact.clone(),
            );
            ListView::new(move |delegate: &Delegate<Line>| {
                let line = delegate.data.get_untracked();
                let holder = Item::new();
                {
                    let width = width.clone();
                    holder.width.bind(move || width.get());
                }
                match line {
                    Line::Header { id, path } => {
                        let title = kit.text(style::TITLE_SMALL, roles::PRIMARY, &id);
                        holder.add_child(&title);
                        let note = kit.text(style::BODY_SMALL, roles::ON_SURFACE_VARIANT, &path);
                        holder.add_child(&note);
                        let pad = kit.px(16.0);
                        {
                            let pad = pad.clone();
                            title.x.bind(move || pad.get());
                            let top = kit.px(16.0);
                            title.y.bind(move || top.get());
                        }
                        {
                            let pad = pad.clone();
                            note.x.bind(move || pad.get());
                            let (y, height) = (title.y.clone(), title.height.clone());
                            note.y.bind(move || y.get() + height.get());
                        }
                        {
                            let (y, height, gap) =
                                (note.y.clone(), note.height.clone(), kit.px(8.0));
                            holder
                                .height
                                .bind(move || y.get() + height.get() + gap.get());
                        }
                        title.accessible().role.set(Role::Heading);
                        title.accessible().name.set(id);
                    }
                    Line::Key(key) => {
                        if let Some(row) = RowView::advanced(&context, &key) {
                            holder.add_child(row.item());
                            {
                                let width = holder.width.clone();
                                row.item().width.bind(move || width.get());
                            }
                            {
                                let height = row.item().height.clone();
                                holder.height.bind(move || height.get() + 2.0);
                            }
                            let background = row.background();
                            // surfaceContainer on the expanded page pane, surfaceContainerLow on the compact window,
                            // as the designed pages' groups (section 7.1).
                            {
                                let (compact, color, low) = (
                                    compact.clone(),
                                    kit.theme.color(roles::SURFACE_CONTAINER),
                                    kit.theme.color(roles::SURFACE_CONTAINER_LOW),
                                );
                                background.color.bind(move || {
                                    if compact.get() {
                                        low.get()
                                    } else {
                                        color.get()
                                    }
                                });
                            }
                            kit.bind_px(&background.radius, style::GROUP_INNER_RADIUS);
                            let open = row.expanded();
                            open.set(expanded.borrow().contains(key.path()));
                            {
                                let (expanded, path) = (expanded.clone(), key.path().to_owned());
                                holder.scope().add(open.on_change(move |on| {
                                    if *on {
                                        expanded.borrow_mut().insert(path.clone());
                                    } else {
                                        expanded.borrow_mut().remove(&path);
                                    }
                                }));
                            }
                            if pending.borrow().as_deref() == Some(key.path()) {
                                pending.borrow_mut().take();
                                open.set(true);
                                row.highlight();
                            }
                            rows.borrow_mut()
                                .insert(key.path().to_owned(), Rc::downgrade(&row));
                            {
                                let (rows, path, row) =
                                    (rows.clone(), key.path().to_owned(), row.clone());
                                holder.scope().on_drop(move || {
                                    let mut rows = rows.borrow_mut();
                                    if rows
                                        .get(&path)
                                        .is_some_and(|weak| weak.as_ptr() == Rc::as_ptr(&row))
                                    {
                                        rows.remove(&path);
                                    }
                                });
                            }
                        }
                    }
                }
                holder
            })
        };
        root.add_child(&list.item);
        list.model.set(Some(lines.model()));
        list.pool_size.set(0);
        list.flickable.clip.set(true);
        list.flickable
            .bounds_behavior
            .set(hypertk::BoundsBehavior::DragAndOvershootBounds);
        {
            let px = kit.px(24.0);
            list.flickable.bottom_margin.bind(move || px.get());
        }
        {
            let x = column_x.clone();
            list.item.x.bind(move || x.get());
            let width = column_width.clone();
            list.item.width.bind(move || width.get());
            let (y, height, gap) = (field.item.y.clone(), field.item.height.clone(), kit.px(8.0));
            list.item.y.bind(move || y.get() + height.get() + gap.get());
            let (root_height, y) = (root.height.clone(), list.item.y.clone());
            list.item
                .height
                .bind(move || (root_height.get() - y.get()).max(0.0));
        }
        // No match.
        let empty = kit.wrapped(style::BODY_MEDIUM, roles::ON_SURFACE_VARIANT, "");
        root.add_child(&empty);
        {
            let (count, text) = (list.count.clone(), filter_text.clone());
            empty
                .visible
                .bind(move || count.get() == 0 && !text.get().trim().is_empty());
            let text = filter_text.clone();
            empty
                .text
                .bind(move || format!("No keys match “{}”", text.get().trim()));
            let (y, x) = (list.item.y.clone(), column_x.clone());
            empty.y.bind(move || y.get());
            let pad = kit.px(16.0);
            empty.x.bind(move || x.get() + pad.get());
        }
        // Scrolling to a revealed line runs after the list's layout (its effect was created first).
        let scroll_to: Prop<Option<usize>> = Prop::new(None);
        {
            let (scroll_to, list, count, dp) = (
                scroll_to.clone(),
                list.clone(),
                list.count.clone(),
                context.style.dp.clone(),
            );
            root.scope().effect(move || {
                let _ = count.get();
                let Some(index) = scroll_to.get() else {
                    return;
                };
                hypertk::untracked(|| {
                    list.position_view_at_index(index, PositionMode::Beginning);
                    // 24 dp of room above the row when the list can scroll that far.
                    let flickable = &list.flickable;
                    let y = flickable.content_y.get();
                    flickable.content_y.set((y - 24.0 * dp.get()).max(0.0));
                    scroll_to.set(None);
                });
            });
        }
        // The filter follows the field.
        {
            let (model, lines) = (model.clone(), lines.clone());
            root.scope().add(filter_text.on_change(move |text| {
                let kept = filter(&model, text);
                lines.replace_by_key(lines_of(&model, &kept), Line::key);
            }));
        }
        Rc::new(AdvancedView {
            root,
            model,
            filter: filter_text,
            field_item: field.item.clone(),
            lines,
            list,
            rows,
            expanded,
            pending,
            scroll_to,
            compact,
        })
    }

    /// Whether the window is compact (the window binds it, as `PageView::compact`).
    pub(crate) fn compact(&self) -> Prop<bool> {
        self.compact.clone()
    }

    /// Its item.
    pub fn item(&self) -> &Item {
        &self.root
    }

    /// The page's filter text (its search field's text).
    #[allow(
        dead_code,
        reason = "contract API of docs/SETTINGS.md (the page modules may use it)"
    )]
    pub fn filter_text(&self) -> Prop<String> {
        self.filter.clone()
    }

    /// Clears the filter, scrolls to the key's row, expands its details and highlights it; whether the key is shown.
    pub fn reveal(&self, key: &KeyRef) -> bool {
        if self.model.key(key).is_none() {
            return false;
        }
        if !self.filter.get_untracked().is_empty() {
            self.filter.set(String::new());
        }
        hypertk::settle();
        let Some(index) = self
            .lines
            .rows()
            .iter()
            .position(|line| *line == Line::Key(key.clone()))
        else {
            return false;
        };
        self.expanded.borrow_mut().insert(key.path().to_owned());
        let existing = self.rows.borrow().get(key.path()).and_then(Weak::upgrade);
        match existing {
            Some(row) => {
                row.expanded().set(true);
                row.highlight();
            }
            None => *self.pending.borrow_mut() = Some(key.path().to_owned()),
        }
        self.scroll_to.set(Some(index));
        hypertk::settle();
        true
    }

    /// The shown rows that intersect the viewport, for the layout report.
    pub fn visible_rows(&self) -> Vec<RowGeometry> {
        hypertk::settle();
        if !self.root.effective_visible() {
            return Vec::new();
        }
        let viewport = self.list.item.window_bounds();
        let rows: Vec<Rc<RowView>> = self
            .rows
            .borrow()
            .values()
            .filter_map(Weak::upgrade)
            .collect();
        let mut geometries: Vec<RowGeometry> = rows
            .iter()
            .filter(|row| row.item().effective_visible())
            .map(|row| row.geometry())
            .filter(|geometry| geometry.rect.intersects(viewport))
            .collect();
        geometries.sort_by(|a, b| a.rect.y.total_cmp(&b.rect.y));
        geometries
    }

    /// The filter field's window rectangle (the layout report's `advanced_filter`).
    pub(crate) fn filter_rect(&self) -> Rect {
        self.field_item.window_bounds()
    }

    /// The realised row of a key (tests).
    #[cfg(test)]
    pub(crate) fn row(&self, key: &KeyRef) -> Option<Rc<RowView>> {
        self.rows.borrow().get(key.path()).and_then(Weak::upgrade)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hypertk::core::geom::Size;

    use super::*;
    use crate::testing;

    #[test]
    fn the_filter_keeps_keys_whose_texts_have_every_word() {
        let model = testing::model();
        let kept = filter(&model, "blur passes");
        assert!(kept.contains(&KeyRef::new("/org/hyperde/hyperwm/decoration/blur/passes")));
        assert!(kept.iter().all(|key| {
            let info = model.key(key).unwrap();
            let text = normalize(&format!(
                "{} {} {} {}",
                info.key.path(),
                info.name,
                info.summary,
                info.description
            ));
            text.contains("blur") && text.contains("passes")
        }));
        assert_eq!(filter(&model, "").len(), model.keys().count());
        assert_eq!(filter(&model, "   ").len(), model.keys().count());
        assert!(filter(&model, "zzqqxx").is_empty());
    }

    #[test]
    fn details_name_type_range_default_path_and_description() {
        let model = testing::model();
        let border = model
            .key(&KeyRef::new("/org/hyperde/hyperwm/general/border-size"))
            .unwrap();
        let lines = details(border);
        assert_eq!(lines[0], ("Type", "x".to_owned()));
        assert_eq!(lines[1], ("Range", "0 … 20".to_owned()));
        assert_eq!(lines[2], ("Default", "1".to_owned()));
        assert_eq!(
            lines[3],
            (
                "Path",
                "/org/hyperde/hyperwm/general/border-size".to_owned()
            )
        );
        assert_eq!(lines[4].0, "Description");
        let cursors = model
            .key(&KeyRef::new(
                "/org/hyperde/hyperwm/cursor/no-hardware-cursors",
            ))
            .unwrap();
        let lines = details(cursors);
        assert!(lines.contains(&("Choices", "Disabled, Enabled, Auto".to_owned())));
        assert!(lines.contains(&("Default", "'Auto'".to_owned())));
    }

    #[test]
    fn the_page_filters_and_reveals_keys() {
        let (window, context) = testing::context(800.0, 600.0);
        let view = AdvancedView::new(&context);
        window.content_item().add_child(view.item());
        view.item().anchors().fill(Some(&window.content_item()));
        window.frame(Duration::from_millis(16));
        let rows = view.visible_rows();
        assert!(!rows.is_empty());
        // The first schema with keys is the shell's: its first key's row comes first.
        assert_eq!(rows[0].id, "/org/hyperde/shell/wallpaper");
        view.filter_text().set("scroll-event-delay".to_owned());
        window.frame(Duration::from_millis(32));
        let rows = view.visible_rows();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, "/org/hyperde/hyperwm/binds/scroll-event-delay");
        assert!(rows[0].parts.iter().any(|(name, _)| name == "increment"));
        assert!(rows[0].parts.iter().any(|(name, _)| name == "expand"));
        assert!(!rows[0].parts.iter().any(|(name, _)| name == "reset"));
        view.filter_text().set("zzqqxx".to_owned());
        window.frame(Duration::from_millis(48));
        assert!(view.visible_rows().is_empty());
        // Reveal clears the filter and opens the key's details.
        let passes = KeyRef::new("/org/hyperde/hyperwm/decoration/blur/passes");
        assert!(view.reveal(&passes));
        window.frame(Duration::from_millis(64));
        assert_eq!(view.filter_text().get(), "");
        let row = view.row(&passes).expect("the revealed row is realised");
        assert!(row.expanded().get());
        assert!(
            view.visible_rows()
                .iter()
                .any(|row| row.id == passes.path())
        );
        assert!(!view.reveal(&KeyRef::new("/org/hyperde/nope")));
        let _ = Size::ZERO;
    }
}
