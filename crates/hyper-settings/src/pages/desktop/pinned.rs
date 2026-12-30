// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/Widgets/SettingsReorderList.qml and SettingsReorderRow.qml (the ordered list in a
//   settings group with a row per entry)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: the list is the shell's dock, the `dock` of its `home-items` model (hyper-shell-logic's `core::home_items`
// edits it as the shell does): the shell takes the legacy `pinned-apps` into that model at once and empties them, so
// the dock is the only list that stays. Apps are named from the installed desktop entries and "Add an app" lists the
// entries that are not in the dock yet. As in DMS's SettingsReorderRow, a row has a drag handle in front (a drag
// moves the row; Ctrl+Up and Ctrl+Down on the focused handle move it one place); a button at its end takes an app out
// of the dock, or a folder with the apps in it after a confirmation.
//
// Owner: settings-desktop.

use std::cell::RefCell;
use std::ffi::OsString;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use hyper_shell_logic::core::home_items::{self as items, Kind, Model};
use hypertk::dconf::Variant;
use hypertk::focus::is_press;
use hypertk::handlers::{DragAxisConfig, Handler, PointerEvent, Response};
use hypertk::input::{CursorShape, DeviceSet, Keysym, MotionAction};
use hypertk::{DragHandler, HoverHandler, Item, Memo, Prop};
use hypertk_svc_desktop::{AppCatalog, Locale};

use super::common::{enabled_of, inert, part_name};
use crate::controls::{ButtonStyle, Control, Kit, ListRowSpec, Placement};
use crate::data::{KeyRef, KeyValue};
use crate::page::{PageContext, RowSpec};
use crate::style;

/// The key of the dock's legacy pins: apps the shell has not taken into its dock yet.
pub(super) const PINNED: &str = shell_key!("pinned-apps");
/// The key of the shell's layout of the home screen, the dock and all apps.
pub(super) const HOME_ITEMS: &str = shell_key!("home-items");

/// The row of the dock's apps.
pub(super) fn row() -> RowSpec {
    RowSpec::custom(PINNED, "Pinned apps", &[PINNED], build)
        .summary("The apps and folders in the dock, in order. Drag the handle of a row to move it.")
        .keywords(&[
            "pin",
            "favourite",
            "favorite",
            "taskbar",
            "launcher",
            "dock",
        ])
}

/// The desktop entries a launcher shows: applications that are neither hidden nor without display, with `Name`
/// translated for the session's locale; the entries of the user's and the system's data directories.
pub(super) fn installed_apps(context: &PageContext) -> Arc<AppCatalog> {
    let config = context.services.config();
    let dirs: Vec<PathBuf> = config
        .data_home
        .iter()
        .chain(config.data_dirs.iter())
        .map(|dir| dir.join("applications"))
        .collect();
    let locale = Locale::from_lookup(|name| config.locale.get(name).map(OsString::from));
    Arc::new(AppCatalog::scan(&dirs, locale.as_ref()))
}

/// The id the shell's items name an app by: the desktop entry's id without `.desktop`.
pub(super) fn app_id_of(entry_id: &str) -> &str {
    entry_id.strip_suffix(".desktop").unwrap_or(entry_id)
}

/// The apps that can be pinned as (id as the shell's items write it, name), sorted by name (case-insensitively),
/// then id.
pub(super) fn pinnable(catalog: &AppCatalog) -> Vec<(String, String)> {
    let desktops: Vec<String> = hypertk_svc_desktop::applications::current_desktops(
        std::env::var("XDG_CURRENT_DESKTOP").ok().as_deref(),
    );
    let mut apps: Vec<(String, String)> = catalog
        .visible(&desktops, None)
        .iter()
        .map(|entry| (app_id_of(&entry.id).to_owned(), entry.name.clone()))
        .collect();
    apps.sort_by(|a, b| {
        a.1.to_lowercase()
            .cmp(&b.1.to_lowercase())
            .then_with(|| a.0.cmp(&b.0))
    });
    apps
}

/// The legacy pins of a value (anything but a list of strings is no pins).
pub(super) fn pins_of(value: &Variant) -> Vec<String> {
    value
        .as_strv()
        .map(|pins| pins.into_iter().map(str::to_owned).collect())
        .unwrap_or_default()
}

/// The pins without `id`.
pub(super) fn without(mut pins: Vec<String>, id: &str) -> Vec<String> {
    pins.retain(|pin| pin != id);
    pins
}

/// The model the shell reads from a `home-items` value (anything it cannot read is the empty model, as the shell's).
pub(super) fn model_of(value: &Variant) -> Model {
    let json = value
        .as_str()
        .and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or(serde_json::Value::Null);
    items::normalize(&json)
}

/// The text the shell writes for a model: normalised, without unplaced items.
pub(super) fn text_of(model: &Model) -> String {
    let json = serde_json::to_value(model).unwrap_or(serde_json::Value::Null);
    let model = items::prune(&items::normalize(&json), &[]);
    serde_json::to_string(&model).unwrap_or_default()
}

/// One item of the dock: an app, or a folder of apps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DockEntry {
    /// The item's id in the model.
    pub id: String,
    /// The app's id (an app), or `None` for a folder.
    pub app: Option<String>,
    /// The folder's name (a folder).
    pub folder: String,
}

/// The dock's items in order.
pub(super) fn dock_entries(model: &Model) -> Vec<DockEntry> {
    items::dock(model)
        .into_iter()
        .filter_map(|entry| match entry.kind {
            Kind::App => Some(DockEntry {
                id: entry.id,
                app: Some(entry.app),
                folder: String::new(),
            }),
            Kind::Folder => Some(DockEntry {
                id: entry.id,
                app: None,
                folder: entry.name,
            }),
            Kind::Unknown => None,
        })
        .collect()
}

/// Whether an app is among the dock's own apps; `key_of` is the key the shell knows apps by.
pub(super) fn in_dock(model: &Model, app_id: &str, key_of: &dyn Fn(&str) -> String) -> bool {
    items::is_app_in_dock(model, app_id, Some(key_of))
}

/// The model with the app at the end of the dock (as it is when the app is there already).
pub(super) fn with_added(model: &Model, app_id: &str, key_of: &dyn Fn(&str) -> String) -> Model {
    if in_dock(model, app_id, key_of) {
        model.clone()
    } else {
        items::toggle_dock_app(model, app_id, Some(key_of))
    }
}

/// The model without a dock item that is an app (a folder, with the apps in it, stays; the shell's dock takes it away).
pub(super) fn without_app_item(model: &Model, id: &str) -> Model {
    match items::item(model, id) {
        Some(items::Item::App { .. }) => items::remove(model, id),
        _ => model.clone(),
    }
}

/// The model without a dock item, a folder with its apps included.
pub(super) fn without_item(model: &Model, id: &str) -> Model {
    items::remove(model, id)
}

/// The model with the dock item `id` moved by `delta` places (clamped to the ends; unchanged when it is not in the
/// dock).
pub(super) fn moved(model: &Model, id: &str, delta: isize) -> Model {
    let Some(at) = model.dock.iter().position(|item| item == id) else {
        return model.clone();
    };
    let to = at
        .saturating_add_signed(delta)
        .min(model.dock.len().saturating_sub(1));
    if to == at {
        return model.clone();
    }
    items::insert_in_dock(model, id, to as i64)
}

/// What the row's buttons do: the dock, the legacy pins, the installed apps and the page's overlay.
pub(super) struct PinnedModel {
    home: KeyValue,
    pins: KeyValue,
    catalog: Arc<AppCatalog>,
    context: Rc<PageContext>,
}

impl PinnedModel {
    /// The key the shell knows an app by: its desktop entry's id in lower case, else the id in lower case.
    fn key_of(&self, app_id: &str) -> String {
        match self.catalog.get(app_id) {
            Some(entry) => app_id_of(&entry.id).to_lowercase(),
            None => app_id.to_lowercase(),
        }
    }

    fn write_dock(&self, next: &Model) {
        if *next == model_of(&self.home.get()) {
            return;
        }
        if let Err(error) = self.home.set(Variant::String(text_of(next))) {
            self.context
                .overlay
                .snackbar(&format!("Could not change the dock: {error}"));
        }
    }

    /// Puts an app at the end of the dock.
    pub(super) fn add(&self, app_id: &str) {
        let key_of = |app: &str| self.key_of(app);
        self.write_dock(&with_added(&model_of(&self.home.get()), app_id, &key_of));
    }

    /// Takes an app item out of the dock.
    pub(super) fn remove(&self, id: &str) {
        self.write_dock(&without_app_item(&model_of(&self.home.get()), id));
    }

    /// Moves a dock item by `delta` places (negative: towards the start).
    pub(super) fn move_by(&self, id: &str, delta: isize) {
        self.write_dock(&moved(&model_of(&self.home.get()), id, delta));
    }

    /// Takes a folder out of the dock, with the apps in it, after asking.
    pub(super) fn remove_folder(self: &Rc<Self>, id: &str, name: &str) {
        let (model, id) = (self.clone(), id.to_owned());
        let name = if name.is_empty() { "The folder" } else { name };
        self.context.overlay.confirm(
            "Remove the folder?",
            &format!("{name} and the apps in it leave the dock."),
            "Remove",
            true,
            Box::new(move || {
                model.write_dock(&without_item(&model_of(&model.home.get()), &id));
            }),
        );
    }

    /// Drops a legacy pin the shell has not taken yet.
    pub(super) fn remove_pin(&self, app_id: &str) {
        let pins = without(pins_of(&self.pins.get()), app_id);
        if let Err(error) = self.pins.set(Variant::string_array(&pins)) {
            self.context
                .overlay
                .snackbar(&format!("Could not change the pinned apps: {error}"));
        }
    }

    /// The ids and names the "Add an app" menu offers, in its order.
    pub(super) fn addable(&self) -> Vec<(String, String)> {
        let model = model_of(&self.home.get());
        let pending = pins_of(&self.pins.get());
        let key_of = |app: &str| self.key_of(app);
        pinnable(&self.catalog)
            .into_iter()
            .filter(|(id, _)| !in_dock(&model, id, &key_of) && !pending.iter().any(|pin| pin == id))
            .collect()
    }
}

/// The named parts of the rows (`handle0`, `remove0`, `pending0`, `add`), rebuilt with the rows.
type PartList = Rc<RefCell<Vec<(&'static str, Item)>>>;

/// The control of the row.
pub(super) struct PinnedControl {
    root: Item,
    text: Memo<String>,
    /// The handles and buttons of the rows, and the "Add an app" button, once the group has built its last row.
    parts: PartList,
}

impl Control for PinnedControl {
    fn item(&self) -> &Item {
        &self.root
    }

    fn placement(&self) -> Placement {
        Placement::Below
    }

    fn value_text(&self) -> Memo<String> {
        self.text.clone()
    }

    fn parts(&self) -> Vec<(&'static str, Item)> {
        self.parts.borrow().clone()
    }
}

/// The builder of the row (`RowSpec::custom`).
pub(super) fn build(context: &Rc<PageContext>, row: &RowSpec) -> Rc<dyn Control> {
    build_typed(context, row).map_or_else(inert, |(control, _)| control as Rc<dyn Control>)
}

/// The control of the row with the model its buttons call; `None` when its keys are not in the model.
pub(super) fn build_typed(
    context: &Rc<PageContext>,
    row: &RowSpec,
) -> Option<(Rc<PinnedControl>, Rc<PinnedModel>)> {
    let pins_value = context.store.value(&KeyRef::new(PINNED))?;
    let home_value = context.store.value(&KeyRef::new(HOME_ITEMS))?;
    let kit = Rc::new(Kit::new(context));
    let enabled = enabled_of(context, row, &home_value);
    let model = Rc::new(PinnedModel {
        home: home_value.clone(),
        pins: pins_value.clone(),
        catalog: installed_apps(context),
        context: context.clone(),
    });
    let dock: Memo<Vec<DockEntry>> = {
        let value = home_value.value();
        Memo::new(move || dock_entries(&model_of(&value.get())))
    };
    let pending: Memo<Vec<String>> = {
        let value = pins_value.value();
        Memo::new(move || pins_of(&value.get()))
    };
    let parts: PartList = Rc::default();
    let rows = {
        let (kit, dock, pending, enabled, model, parts) = (
            kit.clone(),
            dock.clone(),
            pending.clone(),
            enabled.clone(),
            model.clone(),
            parts.clone(),
        );
        Memo::new(move || {
            let (dock, pending) = (dock.get(), pending.get());
            hypertk::untracked(|| {
                parts.borrow_mut().clear();
                let mut items: Vec<Item> = dock
                    .iter()
                    .enumerate()
                    .map(|(index, entry)| dock_row(&kit, &model, &enabled, entry, index, &parts))
                    .collect();
                items.extend(pending.iter().enumerate().map(|(index, app_id)| {
                    pending_row(&kit, &model, &enabled, app_id, index, &parts)
                }));
                items.push(add_row(&kit, &model, &enabled, &parts));
                items
            })
        })
    };
    let group = kit.group(rows);
    group.accessible().name.set(row.title.to_owned());
    let text = Memo::new(move || match dock.get().len() + pending.get().len() {
        0 => "No apps".to_owned(),
        1 => "1 app".to_owned(),
        count => format!("{count} apps"),
    });
    Some((
        Rc::new(PinnedControl {
            root: group,
            text,
            parts,
        }),
        model,
    ))
}

/// The name and hint a row shows for an app: the desktop entry's name and the app's id, or the id and "Not installed".
fn app_labels(model: &PinnedModel, app_id: &str) -> (String, String) {
    match model.catalog.get(app_id) {
        Some(entry) => (entry.name.clone(), app_id.to_owned()),
        None => (app_id.to_owned(), "Not installed".to_owned()),
    }
}

/// A small button of a row.
fn row_button(
    kit: &Kit,
    icon: &'static str,
    name: &str,
    enabled: Memo<bool>,
    action: Rc<dyn Fn()>,
) -> Item {
    kit.icon_button(Memo::new(move || icon.to_owned()), name, enabled, action)
}

/// The debug name of the drag handle of the dock item `id` (the layout report names the focused item by it).
pub(super) fn handle_name(id: &str) -> String {
    format!("pinned-handle:{id}")
}

/// The handle's drag, which keeps the gesture from the pane's flickable. A `DragHandler` answers `Exclusive` only once
/// it has passed its threshold, and the flickable, an ancestor asked first, passes the same threshold on the same move
/// and takes the gesture: a drag along the pane would scroll the page and never move the row. As Android's drag handles
/// do with `requestDisallowInterceptTouchEvent`, the press on the handle is answered `Exclusive` at once, so no ancestor
/// intercepts; the drag itself is a `DragHandler` on an item outside the tree, which this handler forwards every event
/// to (the handle is only the place the gesture starts).
struct Grip {
    drag: DragHandler,
    _host: Item,
}

impl Grip {
    fn new(handle: &Item) -> Rc<Grip> {
        let host = Item::new();
        let drag = DragHandler::new(&host);
        let grip = Rc::new(Grip { drag, _host: host });
        handle.handlers().add(grip.clone());
        grip
    }
}

impl Handler for Grip {
    fn devices(&self) -> DeviceSet {
        self.drag.devices()
    }

    fn is_enabled(&self) -> bool {
        self.drag.is_enabled()
    }

    fn handle(&self, event: &PointerEvent<'_>) -> Response {
        match (self.drag.handle(event), event.motion.action) {
            (Response::Take, MotionAction::Down) => Response::Exclusive,
            (response, _) => response,
        }
    }

    fn intercept(&self, event: &PointerEvent<'_>) -> bool {
        self.drag.intercept(event)
    }

    fn cancel(&self) {
        Handler::cancel(&*self.drag);
    }

    fn is_passive(&self) -> bool {
        self.drag.is_passive()
    }

    fn deadline(&self) -> Option<std::time::Duration> {
        self.drag.deadline()
    }

    fn on_time(&self, now: std::time::Duration) {
        self.drag.on_time(now);
    }

    fn cursor_shape(&self) -> Option<CursorShape> {
        Handler::cursor_shape(&*self.drag)
    }
}

/// The row's drag handle: a drag along the row moves it by as many places as it passes rows, Ctrl+Up and Ctrl+Down
/// on the focused handle by one (DMS's `DDragHandle`). It covers the row's leading icon.
fn drag_handle(
    kit: &Kit,
    model: &Rc<PinnedModel>,
    enabled: &Memo<bool>,
    id: &str,
    title: &str,
    row: &Item,
    dragging: &Prop<bool>,
) -> Item {
    let parts = kit.parts();
    let handle = Item::new();
    row.add_child(&handle);
    handle.x.set(0.0);
    {
        let width = parts.px(2.0 * style::ROW_PADDING_H + style::ICON_SIZE);
        handle.width.bind(move || width.get());
        let height = row.height.clone();
        handle.height.bind(move || height.get());
    }
    handle.z.set(10.0);
    // The layout report names the focused item: the rig finds the handle by it.
    handle.set_debug_name(&handle_name(id));
    handle.enabled.bind({
        let enabled = enabled.clone();
        move || enabled.get()
    });
    let hover = HoverHandler::new(&handle);
    hover.cursor_shape.set(Some(CursorShape::Grab));
    let grip = Grip::new(&handle);
    let drag = grip.drag.clone();
    drag.target.set(None);
    drag.x_axis.set(DragAxisConfig {
        enabled: false,
        ..DragAxisConfig::default()
    });
    {
        let dragging = dragging.clone();
        drag.active
            .on_change(move |active| dragging.set(*active))
            .detach();
    }
    {
        // On the drop: the rows the pointer passed, from the distance and the pitch of the rows.
        let (model, id, pitch, translation, row) = (
            model.clone(),
            id.to_owned(),
            parts.px(style::GROUP_GAP),
            drag.translation.clone(),
            row.downgrade(),
        );
        drag.active
            .on_change(move |active| {
                if *active {
                    return;
                }
                let Some(row) = row.upgrade() else {
                    return;
                };
                let pitch = row.height.get_untracked() + pitch.get_untracked();
                let places = (translation.get_untracked().y / pitch.max(1.0)).round();
                if places != 0.0 {
                    model.move_by(&id, places as isize);
                }
            })
            .detach();
    }
    handle.active_focus_on_tab().set(true);
    {
        let (model, id, enabled) = (model.clone(), id.to_owned(), enabled.clone());
        handle
            .on_key(move |event| {
                let delta = match event.keysym {
                    Keysym::UP => -1,
                    Keysym::DOWN => 1,
                    _ => return false,
                };
                if !event.modifiers.ctrl() {
                    return false;
                }
                if is_press(event) && enabled.get_untracked() {
                    model.move_by(&id, delta);
                }
                true
            })
            .detach();
    }
    let accessible = handle.accessible();
    accessible.role.set(hypertk::a11y::Role::Button);
    accessible
        .name
        .set(format!("Move {title}: drag, or press Ctrl+Up or Ctrl+Down"));
    handle
}

/// One item of the dock: a drag handle, its name and id, and a button that takes an app (or, after asking, a folder
/// with its apps) out of the dock.
fn dock_row(
    kit: &Kit,
    model: &Rc<PinnedModel>,
    enabled: &Memo<bool>,
    entry: &DockEntry,
    index: usize,
    parts: &PartList,
) -> Item {
    let (title, hint) = match &entry.app {
        Some(app_id) => app_labels(model, app_id),
        None => (entry.folder.clone(), "Folder".to_owned()),
    };
    let remove = {
        let (model, id, name) = (model.clone(), entry.id.clone(), entry.folder.clone());
        let is_app = entry.app.is_some();
        row_button(
            kit,
            "close",
            if is_app { "Unpin" } else { "Remove folder" },
            enabled.clone(),
            Rc::new(move || {
                if is_app {
                    model.remove(&id);
                } else {
                    model.remove_folder(&id, &name);
                }
            }),
        )
    };
    let dragging = Prop::new(false);
    let accessible_title = title.clone();
    let row = kit.list_row(ListRowSpec {
        icon: Some(Memo::new(|| "drag_indicator".to_owned())),
        title: Memo::new(move || title.clone()),
        hint: Memo::new(move || hint.clone()),
        trailing: vec![remove.clone()],
        on_click: None,
        selected: dragging.read_only(),
        enabled: enabled.clone(),
    });
    let handle = drag_handle(
        kit,
        model,
        enabled,
        &entry.id,
        &accessible_title,
        &row,
        &dragging,
    );
    let mut parts = parts.borrow_mut();
    parts.push((part_name("handle", index), handle));
    parts.push((part_name("remove", index), remove));
    row
}

/// A legacy pin the shell has not taken into its dock yet (it does so while it runs): its name, and a button that
/// drops it.
fn pending_row(
    kit: &Kit,
    model: &Rc<PinnedModel>,
    enabled: &Memo<bool>,
    app_id: &str,
    index: usize,
    parts: &PartList,
) -> Item {
    let (title, _) = app_labels(model, app_id);
    let drop = {
        let (model, app_id) = (model.clone(), app_id.to_owned());
        row_button(
            kit,
            "close",
            "Unpin",
            enabled.clone(),
            Rc::new(move || model.remove_pin(&app_id)),
        )
    };
    parts
        .borrow_mut()
        .push((part_name("pending", index), drop.clone()));
    kit.list_row(ListRowSpec {
        icon: Some(Memo::new(|| "apps".to_owned())),
        title: Memo::new(move || title.clone()),
        hint: Memo::new(|| "Goes into the dock when the shell runs".to_owned()),
        trailing: vec![drop],
        on_click: None,
        selected: Memo::new(|| false),
        enabled: enabled.clone(),
    })
}

/// The last row: "Add an app", with a button that opens a menu of the apps not in the dock yet.
fn add_row(kit: &Kit, model: &Rc<PinnedModel>, enabled: &Memo<bool>, parts: &PartList) -> Item {
    let anchor: Rc<RefCell<Option<Item>>> = Rc::default();
    let open: Rc<dyn Fn()> = {
        let (model, anchor) = (model.clone(), anchor.clone());
        Rc::new(move || {
            let Some(anchor) = anchor.borrow().clone() else {
                return;
            };
            let apps = model.addable();
            if apps.is_empty() {
                model
                    .context
                    .overlay
                    .snackbar("Every installed app is in the dock");
                return;
            }
            let labels = apps.iter().map(|(_, name)| name.clone()).collect();
            let pick = model.clone();
            model.context.overlay.menu(
                &anchor,
                labels,
                None,
                Box::new(move |index| {
                    if let Some((id, _)) = apps.get(index) {
                        pick.add(id);
                    }
                }),
            );
        })
    };
    let button = kit.button(
        Memo::new(|| "Add an app".to_owned()),
        Some("add"),
        ButtonStyle::Tonal,
        enabled.clone(),
        open,
    );
    *anchor.borrow_mut() = Some(button.clone());
    parts.borrow_mut().push(("add", button.clone()));
    kit.list_row(ListRowSpec {
        icon: None,
        title: Memo::new(|| "Add an app to the dock".to_owned()),
        hint: Memo::new(String::new),
        trailing: vec![button],
        on_click: None,
        selected: Memo::new(|| false),
        enabled: enabled.clone(),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A model as the shell writes it (hyper-shell-logic's `core::home_items` documents the format): a dock of
    /// the given apps, ids 1.. in order.
    fn dock_of(apps: &[&str]) -> Model {
        let items: serde_json::Map<String, serde_json::Value> = apps
            .iter()
            .enumerate()
            .map(|(at, app)| ((at + 1).to_string(), json!({ "kind": "app", "app": app })))
            .collect();
        let dock: Vec<String> = (1..=apps.len()).map(|id| id.to_string()).collect();
        items::normalize(&json!({
            "version": 1,
            "next": apps.len() + 1,
            "items": items,
            "dock": dock,
        }))
    }

    fn apps_of(model: &Model) -> Vec<String> {
        dock_entries(model)
            .into_iter()
            .filter_map(|entry| entry.app)
            .collect()
    }

    fn lower(app: &str) -> String {
        app.to_lowercase()
    }

    #[test]
    fn adding_appends_once() {
        let model = dock_of(&["a"]);
        let added = with_added(&model, "b", &lower);
        assert_eq!(apps_of(&added), ["a", "b"]);
        assert_eq!(with_added(&added, "b", &lower), added);
        // An app the shell knows by another spelling is in the dock already.
        assert_eq!(with_added(&added, "B", &lower), added);
        assert_eq!(apps_of(&with_added(&items::empty(), "x", &lower)), ["x"]);
    }

    #[test]
    fn removing_takes_an_app_item_and_leaves_folders() {
        let model = dock_of(&["a", "b", "c"]);
        assert_eq!(apps_of(&without_app_item(&model, "2")), ["a", "c"]);
        assert_eq!(without_app_item(&model, "9"), model);
        let folder = items::normalize(&json!({
            "version": 1,
            "next": 5,
            "items": {
                "1": { "kind": "app", "app": "a" },
                "2": { "kind": "app", "app": "b" },
                "3": { "kind": "folder", "name": "Work", "items": ["1", "2"] }
            },
            "dock": ["3"],
        }));
        assert_eq!(without_app_item(&folder, "3"), folder);
        let entries = dock_entries(&folder);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].app, None);
        assert_eq!(entries[0].folder, "Work");
    }

    #[test]
    fn moving_clamps_to_the_ends_and_ignores_unknown_ids() {
        let model = dock_of(&["a", "b", "c"]);
        assert_eq!(apps_of(&moved(&model, "2", -1)), ["b", "a", "c"]);
        assert_eq!(apps_of(&moved(&model, "2", 1)), ["a", "c", "b"]);
        assert_eq!(moved(&model, "1", -1), model);
        assert_eq!(moved(&model, "3", 1), model);
        assert_eq!(apps_of(&moved(&model, "1", 5)), ["b", "c", "a"]);
        assert_eq!(moved(&model, "9", 1), model);
    }

    #[test]
    fn entry_ids_lose_their_desktop_suffix_as_the_shells_items_write_them() {
        assert_eq!(
            app_id_of("org.mozilla.firefox.desktop"),
            "org.mozilla.firefox"
        );
        assert_eq!(app_id_of("firefox"), "firefox");
    }

    #[test]
    fn a_value_that_is_no_model_is_the_empty_model() {
        assert_eq!(model_of(&Variant::String("{}".to_owned())), items::empty());
        assert_eq!(
            model_of(&Variant::String("not json".to_owned())),
            items::empty()
        );
        assert_eq!(model_of(&Variant::Boolean(true)), items::empty());
    }

    #[test]
    fn pins_come_from_a_list_of_strings_only() {
        assert_eq!(
            pins_of(&Variant::string_array(&["a", "b"])),
            ["a".to_owned(), "b".to_owned()]
        );
        assert!(pins_of(&Variant::Boolean(true)).is_empty());
        assert_eq!(
            without(vec!["a".into(), "b".into(), "a".into()], "a"),
            ["b"]
        );
    }
}
