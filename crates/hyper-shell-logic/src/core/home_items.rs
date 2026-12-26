// Ported from hyper-shell (Apache-2.0):
//   Core/js/homeItems.js
// See LICENSES/Apache-2.0.txt.
//
// PORT: the model is a typed `Model` (serde: the JSON of `Settings.homeItems`); `items` is a `BTreeMap<u64, Item>`
// because a JS object lists its integer-like keys in ascending numeric order, which every loop over the items relies
// on; `desktop` keeps its outputs in insertion order (`Desktop`); every function takes `&Model` and returns a new
// `Model` (the model unchanged is a clone of it); `normalize` takes a `serde_json::Value`, as the settings hold it.
// An item id that is not a decimal u64, and a cell beyond i32, do not occur in a model that `normalize` made.

use std::collections::BTreeMap;

use serde::de::{MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use super::home_grid::{self, Placement};
use crate::js::{as_integer, string_of, to_number};

// The items placed on the desktop, in the dock and in all apps: apps and folders, as Launcher3's WorkspaceItemInfo and
// FolderInfo (AOSP android17-qpr2-release, src/com/android/launcher3/model/data/), kept in the settings
// (Settings.homeItems) and changed only through these functions, each of which returns a new model and never changes
// its argument (the settings write an object only when it is assigned anew).
//
// The model:
//   {
//     "version": 1,
//     "next": 6,                                   the next item id
//     "items": {                                   every item by id (a decimal string)
//       "1": { "kind": "app", "app": "firefox" },  app: a desktop entry id
//       "2": { "kind": "folder", "name": "Internet", "items": ["3", "4"] }   items: ids of app items, in order
//     },
//     "dock": ["1", "2"],                          the dock's items in order (the hotseat)
//     "allApps": [],                               folders shown in all apps (an app item never lives there: all apps'
//                                                  apps are the desktop entries themselves)
//     "desktop": { "eDP-1": [ { "item": "5", "col": 0, "row": 0 } ] }   per output, the items on its grid
//   }
// Each item lives in one container at most: the dock, all apps, one output's desktop or a folder. An item in none is
// unplaced (made by createApp or takeOutOfFolder, waiting for place); it is kept until placed or removed. An app may be
// placed several times (an item on the desktop, another in the dock), as Launcher3 allows several shortcuts of one app.
// Folders hold app items only (Launcher3 has no folders in folders).
//
// keyOf(appId), where taken, gives the key an app is known by, so that ids written in another case or form meet (the
// dock's spelling, Modules/Dock/Dock.qml); identity in lower case by default.

pub const VERSION: u32 = 1;

/// What an item or an entry is. `Unknown` is anything else a hand-made value may say (it never occurs in a model
/// that `normalize` made).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    App,
    Folder,
    #[serde(other)]
    Unknown,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::Folder => "folder",
            Self::Unknown => "",
        }
    }
}

/// An item of the model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Item {
    /// `app`: a desktop entry id.
    App { app: String },
    /// `items`: ids of app items, in order.
    Folder { name: String, items: Vec<String> },
}

impl Item {
    pub fn kind(&self) -> Kind {
        match self {
            Self::App { .. } => Kind::App,
            Self::Folder { .. } => Kind::Folder,
        }
    }
}

/// The desktops per output, outputs in insertion order (compared as maps).
#[derive(Debug, Clone, Default)]
pub struct Desktop(Vec<(String, Vec<Placement>)>);

impl Desktop {
    pub fn get(&self, output: &str) -> Option<&Vec<Placement>> {
        self.0
            .iter()
            .find(|(name, _)| name == output)
            .map(|(_, list)| list)
    }

    /// Sets an output's list: in its place when the output is there, else last.
    pub fn insert(&mut self, output: &str, list: Vec<Placement>) {
        match self.0.iter_mut().find(|(name, _)| name == output) {
            Some(entry) => entry.1 = list,
            None => self.0.push((output.to_string(), list)),
        }
    }

    pub fn remove(&mut self, output: &str) {
        self.0.retain(|(name, _)| name != output);
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &Vec<Placement>)> {
        self.0.iter().map(|(name, list)| (name.as_str(), list))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }
}

impl PartialEq for Desktop {
    fn eq(&self, other: &Self) -> bool {
        self.0.len() == other.0.len()
            && self
                .0
                .iter()
                .all(|(name, list)| other.get(name) == Some(list))
    }
}

impl Serialize for Desktop {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (name, list) in &self.0 {
            map.serialize_entry(name, list)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for Desktop {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct DesktopVisitor;
        impl<'de> Visitor<'de> for DesktopVisitor {
            type Value = Desktop;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("a map of outputs to placements")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<Desktop, A::Error> {
                let mut desktop = Desktop::default();
                while let Some((name, list)) = access.next_entry::<String, Vec<Placement>>()? {
                    desktop.insert(&name, list);
                }
                Ok(desktop)
            }
        }
        deserializer.deserialize_map(DesktopVisitor)
    }
}

/// The model of `Settings.homeItems`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Model {
    pub version: u32,
    /// The next item id.
    pub next: u64,
    /// Every item by id.
    pub items: BTreeMap<u64, Item>,
    /// The dock's items in order (the hotseat).
    pub dock: Vec<String>,
    /// Folders shown in all apps.
    #[serde(rename = "allApps")]
    pub all_apps: Vec<String>,
    /// Per output, the items on its grid.
    pub desktop: Desktop,
}

/// The key an app is known by (`keyOf`).
pub type KeyOf<'a> = &'a dyn Fn(&str) -> String;

fn default_key(id: &str) -> String {
    id.to_lowercase()
}

pub fn empty() -> Model {
    Model {
        version: VERSION,
        next: 1,
        items: BTreeMap::new(),
        dock: Vec::new(),
        all_apps: Vec::new(),
        desktop: Desktop::default(),
    }
}

/// The key an item id has in the items' map: a canonical decimal number.
fn id_key(id: &str) -> Option<u64> {
    id.parse::<u64>()
        .ok()
        .filter(|number| number.to_string() == id)
}

fn valid_item(raw: &Value) -> Option<Item> {
    let object = raw.as_object()?;
    match object.get("kind").and_then(Value::as_str) {
        Some("app") => match object.get("app").and_then(Value::as_str) {
            Some(app) if !app.is_empty() => Some(Item::App {
                app: app.to_string(),
            }),
            _ => None,
        },
        Some("folder") => Some(Item::Folder {
            name: object
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            items: object
                .get("items")
                .and_then(Value::as_array)
                .map_or_else(Vec::new, |items| items.iter().map(string_of).collect()),
        }),
        _ => None,
    }
}

/// `^[1-9][0-9]*$`
fn is_item_id(id: &str) -> bool {
    id.starts_with(|c: char| ('1'..='9').contains(&c)) && id.chars().all(|c| c.is_ascii_digit())
}

// A model from whatever the settings hold: missing fields filled, unknown or broken items dropped, ids that name no
// item or appear a second time dropped (the first place wins: the dock, all apps, the desktops, then folders), app
// items out of all apps, folders out of folders. A model of an unknown version, or anything not a model, is empty().
pub fn normalize(given: &Value) -> Model {
    let Some(raw) = given.as_object() else {
        return empty();
    };
    if raw.get("version").and_then(Value::as_f64) != Some(f64::from(VERSION)) {
        return empty();
    }
    let mut model = empty();
    let mut highest = 0u64;
    if let Some(items) = raw.get("items").and_then(Value::as_object) {
        for (id, value) in items {
            let item = valid_item(value);
            let (Some(item), true, Some(key)) = (item, is_item_id(id), id_key(id)) else {
                continue;
            };
            model.items.insert(key, item);
            highest = highest.max(key);
        }
    }
    let mut placed: std::collections::HashSet<String> = std::collections::HashSet::new();
    fn take(
        model: &Model,
        placed: &mut std::collections::HashSet<String>,
        id: &str,
        allowed: impl Fn(&Item) -> bool,
    ) -> bool {
        let Some(item) = id_key(id).and_then(|key| model.items.get(&key)) else {
            return false;
        };
        if placed.contains(id) || !allowed(item) {
            return false;
        }
        placed.insert(id.to_string());
        true
    }
    let strings = |value: Option<&Value>| -> Vec<String> {
        value
            .and_then(Value::as_array)
            .map_or_else(Vec::new, |list| list.iter().map(string_of).collect())
    };
    let dock: Vec<String> = strings(raw.get("dock"))
        .into_iter()
        .filter(|id| take(&model, &mut placed, id, |_| true))
        .collect();
    model.dock = dock;
    let all_apps: Vec<String> = strings(raw.get("allApps"))
        .into_iter()
        .filter(|id| take(&model, &mut placed, id, |item| item.kind() == Kind::Folder))
        .collect();
    model.all_apps = all_apps;
    if let Some(desktop) = raw.get("desktop").and_then(Value::as_object) {
        for (output, list) in desktop {
            let mut placements = Vec::new();
            for placement in list.as_array().map_or(&[][..], Vec::as_slice) {
                let Some(placement) = placement.as_object() else {
                    continue;
                };
                let col = placement.get("col").and_then(as_integer);
                let row = placement.get("row").and_then(as_integer);
                let (Some(col), Some(row)) = (col, row) else {
                    continue;
                };
                let (Ok(col), Ok(row)) = (i32::try_from(col), i32::try_from(row)) else {
                    continue;
                };
                if col < 0 || row < 0 {
                    continue;
                }
                let item = placement
                    .get("item")
                    .map_or_else(|| "undefined".to_string(), string_of);
                if take(&model, &mut placed, &item, |_| true) {
                    placements.push(Placement::new(&item, col, row));
                }
            }
            if !placements.is_empty() {
                model.desktop.insert(output, placements);
            }
        }
    }
    let folder_keys: Vec<u64> = model
        .items
        .iter()
        .filter(|(_, item)| item.kind() == Kind::Folder)
        .map(|(key, _)| *key)
        .collect();
    for key in folder_keys {
        let Some(Item::Folder { items, .. }) = model.items.get(&key).cloned() else {
            continue;
        };
        let members: Vec<String> = items
            .into_iter()
            .filter(|member| {
                take(&model, &mut placed, member, |inner| {
                    inner.kind() == Kind::App
                })
            })
            .collect();
        if let Some(Item::Folder { items, .. }) = model.items.get_mut(&key) {
            *items = members;
        }
    }
    // A folder left with one item or none (a file edited by hand) is replaced by its item, as Launcher3 never keeps
    // one.
    let keys: Vec<u64> = model.items.keys().copied().collect();
    for key in keys {
        if matches!(model.items.get(&key), Some(Item::Folder { items, .. }) if items.len() <= 1) {
            collapse_in_place(&mut model, &key.to_string());
        }
    }
    let next = raw.get("next").map_or(f64::NAN, to_number);
    model.next = if next.is_finite() && next == next.trunc() && next > highest as f64 {
        next as u64
    } else {
        highest + 1
    };
    model
}

/// A model with its next id taken: `{ model, id }`.
#[derive(Debug, Clone, PartialEq)]
pub struct Made {
    pub model: Model,
    pub id: String,
}

pub fn new_id(model: &Model) -> Made {
    let mut result = model.clone();
    let id = result.next.to_string();
    result.next += 1;
    Made { model: result, id }
}

pub fn item<'a>(model: &'a Model, id: &str) -> Option<&'a Item> {
    id_key(id).and_then(|key| model.items.get(&key))
}

fn item_mut<'a>(model: &'a mut Model, id: &str) -> Option<&'a mut Item> {
    id_key(id).and_then(|key| model.items.get_mut(&key))
}

/// What holds an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Container {
    /// An unplaced or unknown item (the empty string).
    #[default]
    Unplaced,
    Dock,
    AllApps,
    Desktop,
    Folder,
    /// Any other name a hand-made place may carry.
    Other,
}

impl Container {
    /// The container a name stands for.
    pub fn from_name(name: &str) -> Self {
        match name {
            "" => Self::Unplaced,
            "dock" => Self::Dock,
            "allApps" => Self::AllApps,
            "desktop" => Self::Desktop,
            "folder" => Self::Folder,
            _ => Self::Other,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unplaced | Self::Other => "",
            Self::Dock => "dock",
            Self::AllApps => "allApps",
            Self::Desktop => "desktop",
            Self::Folder => "folder",
        }
    }
}

/// Where an item lives: `index` in the dock, all apps or the folder; `col` and `row` on the desktop, -1 elsewhere.
#[derive(Debug, Clone, PartialEq)]
pub struct Location {
    pub container: Container,
    pub output: String,
    pub folder_id: String,
    pub index: i64,
    pub col: i32,
    pub row: i32,
}

impl Location {
    fn unplaced() -> Self {
        Self {
            container: Container::Unplaced,
            output: String::new(),
            folder_id: String::new(),
            index: -1,
            col: -1,
            row: -1,
        }
    }
}

// Where an item lives: { container: "dock" | "allApps" | "desktop" | "folder" | "", output, folderId, index, col, row }
// ("" for an unplaced or unknown item; index in the dock, all apps or the folder; col and row on the desktop, -1
// elsewhere).
pub fn container_of(model: &Model, id: &str) -> Location {
    let result = Location::unplaced();
    if let Some(index) = model.dock.iter().position(|member| member == id) {
        return Location {
            container: Container::Dock,
            index: index as i64,
            ..result
        };
    }
    if let Some(index) = model.all_apps.iter().position(|member| member == id) {
        return Location {
            container: Container::AllApps,
            index: index as i64,
            ..result
        };
    }
    for (output, list) in model.desktop.iter() {
        if let Some(placement) = list.iter().find(|entry| entry.item == id) {
            return Location {
                container: Container::Desktop,
                output: output.to_string(),
                col: placement.col,
                row: placement.row,
                ..result
            };
        }
    }
    for (folder_id, folder) in &model.items {
        if let Item::Folder { items, .. } = folder
            && let Some(index) = items.iter().position(|member| member == id)
        {
            return Location {
                container: Container::Folder,
                folder_id: folder_id.to_string(),
                index: index as i64,
                ..result
            };
        }
    }
    result
}

/// An item with its id; a folder with its entries.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Resolved {
    pub id: String,
    pub kind: Kind,
    /// An app: the desktop entry id.
    pub app: String,
    /// A folder: its name.
    pub name: String,
    /// A folder: the ids of its app items.
    pub items: Vec<String>,
    /// A folder: its app items resolved, in order.
    pub entries: Vec<Resolved>,
    /// On a desktop (`desktop()`): the cell.
    pub col: Option<i32>,
    pub row: Option<i32>,
}

// An item with its id; a folder with entries, its app items resolved in order. None for an unknown id.
pub fn resolve(model: &Model, id: &str) -> Option<Resolved> {
    let found = item(model, id)?;
    Some(match found {
        Item::App { app } => Resolved {
            id: id.to_string(),
            kind: Kind::App,
            app: app.clone(),
            ..Resolved::default()
        },
        Item::Folder { name, items } => Resolved {
            id: id.to_string(),
            kind: Kind::Folder,
            name: name.clone(),
            items: items.clone(),
            entries: items
                .iter()
                .filter_map(|member| resolve(model, member))
                .collect(),
            ..Resolved::default()
        },
    })
}

pub fn dock(model: &Model) -> Vec<Resolved> {
    model
        .dock
        .iter()
        .filter_map(|id| resolve(model, id))
        .collect()
}

// The items on an output's desktop, each resolved with its col and row.
pub fn desktop(model: &Model, output: &str) -> Vec<Resolved> {
    model
        .desktop
        .get(output)
        .map_or_else(Vec::new, |list| list.iter().collect())
        .into_iter()
        .filter_map(|placement| {
            resolve(model, &placement.item).map(|entry| Resolved {
                col: Some(placement.col),
                row: Some(placement.row),
                ..entry
            })
        })
        .collect()
}

pub fn all_apps_folders(model: &Model) -> Vec<Resolved> {
    model
        .all_apps
        .iter()
        .filter_map(|id| resolve(model, id))
        .collect()
}

fn same_app(item: &Item, app_id: &str, key: KeyOf, wanted: &str) -> bool {
    matches!(item, Item::App { app } if app == app_id || key(app) == wanted)
}

// The ids of every app item of an app, wherever they are (also unplaced ones).
pub fn app_item_ids(model: &Model, app_id: &str, key_of: Option<KeyOf>) -> Vec<String> {
    let key: KeyOf = key_of.unwrap_or(&default_key);
    let wanted = key(app_id);
    model
        .items
        .iter()
        .filter(|(_, item)| same_app(item, app_id, key, &wanted))
        .map(|(id, _)| id.to_string())
        .collect()
}

// A new app item, unplaced.
pub fn create_app(model: &Model, app_id: &str) -> Made {
    let mut made = new_id(model);
    if let Some(key) = id_key(&made.id) {
        made.model.items.insert(
            key,
            Item::App {
                app: app_id.to_string(),
            },
        );
    }
    made
}

// Takes an item out of its container (in place, on a copy the caller owns); returns where it was.
fn detach_in_place(model: &mut Model, id: &str) -> Location {
    let location = container_of(model, id);
    match location.container {
        Container::Dock => {
            model.dock.remove(location.index as usize);
        }
        Container::AllApps => {
            model.all_apps.remove(location.index as usize);
        }
        Container::Desktop => {
            let mut list = model
                .desktop
                .get(&location.output)
                .cloned()
                .unwrap_or_default();
            list.retain(|entry| entry.item != id);
            if list.is_empty() {
                model.desktop.remove(&location.output);
            } else {
                model.desktop.insert(&location.output, list);
            }
        }
        Container::Folder => {
            if let Some(Item::Folder { items, .. }) = item_mut(model, &location.folder_id) {
                items.remove(location.index as usize);
            }
        }
        Container::Unplaced | Container::Other => {}
    }
    location
}

/// Where an item is placed (`where` of `place`): `container` "dock", "allApps", "desktop" or "folder"; `index` (dock,
/// all apps, folder: in the list without the item; none or -1 appends); `output`, `col`, `row` (desktop); `folder_id`
/// (folder).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Where {
    pub container: Container,
    pub index: Option<i64>,
    pub output: String,
    pub col: Option<f64>,
    pub row: Option<f64>,
    pub folder_id: String,
}

impl From<&Location> for Where {
    fn from(location: &Location) -> Self {
        Self {
            container: location.container,
            index: Some(location.index),
            output: location.output.clone(),
            col: Some(f64::from(location.col)),
            row: Some(f64::from(location.row)),
            folder_id: location.folder_id.clone(),
        }
    }
}

fn splice_at(list: &mut Vec<String>, wanted: Option<i64>, key: &str) {
    let index = match wanted {
        Some(wanted) if wanted >= 0 && wanted as usize <= list.len() => wanted as usize,
        _ => list.len(),
    };
    list.insert(index, key.to_string());
}

// Puts an unplaced item where `where` says (in place).
fn attach_in_place(model: &mut Model, id: &str, place: &Where) {
    match place.container {
        Container::Dock => splice_at(&mut model.dock, place.index, id),
        Container::AllApps => splice_at(&mut model.all_apps, place.index, id),
        Container::Desktop => {
            let mut list = model
                .desktop
                .get(&place.output)
                .cloned()
                .unwrap_or_default();
            list.push(Placement::new(
                id,
                place.col.unwrap_or(0.0) as i32,
                place.row.unwrap_or(0.0) as i32,
            ));
            model.desktop.insert(&place.output, list);
        }
        Container::Folder => {
            if let Some(Item::Folder { items, .. }) = item_mut(model, &place.folder_id) {
                splice_at(items, place.index, id);
            }
        }
        Container::Unplaced | Container::Other => {}
    }
}

// Deletes an item and, for a folder, its members (in place); the item must be detached.
fn delete_in_place(model: &mut Model, id: &str) {
    let Some(key) = id_key(id) else {
        return;
    };
    let Some(found) = model.items.get(&key).cloned() else {
        return;
    };
    if let Item::Folder { items, .. } = found {
        for member in items {
            if let Some(member_key) = id_key(&member) {
                model.items.remove(&member_key);
            }
        }
    }
    model.items.remove(&key);
}

// Folder.replaceFolderWithFinalItem (in place): a folder left with one item is replaced by it, which takes the folder's
// place; an empty folder goes. In all apps, where an app item may not live, a folder left with one item goes with that
// item (the app is back in the plain list). A folder with more items is left as it is.
fn collapse_in_place(model: &mut Model, folder_id: &str) {
    let Some(Item::Folder { items, .. }) = item(model, folder_id).cloned() else {
        return;
    };
    if items.len() > 1 {
        return;
    }
    let location = container_of(model, folder_id);
    if items.is_empty()
        || location.container == Container::AllApps
        || location.container == Container::Unplaced
    {
        detach_in_place(model, folder_id);
        delete_in_place(model, folder_id);
        return;
    }
    let last = items[0].clone();
    if let Some(Item::Folder { items, .. }) = item_mut(model, folder_id) {
        items.clear();
    }
    detach_in_place(model, folder_id);
    if let Some(key) = id_key(folder_id) {
        model.items.remove(&key);
    }
    attach_in_place(model, &last, &Where::from(&location));
}

// Removes an item: out of its container and deleted, a folder with its members. A folder it leaves with one item
// collapses.
pub fn remove(model: &Model, id: &str) -> Model {
    if item(model, id).is_none() {
        return model.clone();
    }
    let mut result = model.clone();
    let location = detach_in_place(&mut result, id);
    delete_in_place(&mut result, id);
    if location.container == Container::Folder {
        collapse_in_place(&mut result, &location.folder_id);
    }
    result
}

// Places an item, taking it out of where it was first: where = { container: "dock" | "allApps" | "desktop" | "folder",
// index (dock, all apps, folder: in the list without the item; -1 or missing appends), output, col, row (desktop),
// folderId (folder) }. All apps takes folders only, a folder takes apps only and not into itself; anything else
// returns the model unchanged. A desktop cell is not checked: the caller frees it first (moveOnDesktop) or fitDesktop
// sorts doubles out. A folder the item leaves collapses when one item is left, unless the item goes back into it.
pub fn place(model: &Model, id: &str, place: &Where) -> Model {
    let Some(found) = item(model, id) else {
        return model.clone();
    };
    if place.container == Container::AllApps && found.kind() != Kind::Folder {
        return model.clone();
    }
    if place.container == Container::Folder {
        let folder_is_a_folder = matches!(item(model, &place.folder_id), Some(Item::Folder { .. }));
        if !folder_is_a_folder || found.kind() != Kind::App {
            return model.clone();
        }
    }
    let integral = |value: Option<f64>| {
        value.is_some_and(|number| number.is_finite() && number == number.trunc())
    };
    if place.container == Container::Desktop
        && (place.output.is_empty() || !integral(place.col) || !integral(place.row))
    {
        return model.clone();
    }
    if !matches!(
        place.container,
        Container::Dock | Container::AllApps | Container::Desktop | Container::Folder
    ) {
        return model.clone();
    }
    let mut result = model.clone();
    let from = detach_in_place(&mut result, id);
    attach_in_place(&mut result, id, place);
    if from.container == Container::Folder
        && !(place.container == Container::Folder && place.folder_id == from.folder_id)
    {
        collapse_in_place(&mut result, &from.folder_id);
    }
    result
}

// An output's desktop after a reorder: placements is the whole list (HomeGrid.reorder's result). Entries naming items
// that live elsewhere (not on this output's desktop) are ignored; items of this output the list leaves out stay.
pub fn move_on_desktop(model: &Model, output: &str, placements: &[Placement]) -> Model {
    let current: Vec<Placement> = model.desktop.get(output).cloned().unwrap_or_default();
    let mut given: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut list: Vec<Placement> = Vec::new();
    for placement in placements {
        let here = current.iter().any(|entry| entry.item == placement.item);
        if !here || given.contains(placement.item.as_str()) {
            continue;
        }
        given.insert(&placement.item);
        list.push(Placement::new(
            &placement.item,
            placement.col,
            placement.row,
        ));
    }
    for placement in &current {
        if !given.contains(placement.item.as_str()) {
            list.push(placement.clone());
        }
    }
    let mut result = model.clone();
    if !list.is_empty() {
        result.desktop.insert(output, list);
    }
    result
}

pub fn insert_in_dock(model: &Model, id: &str, index: i64) -> Model {
    place(
        model,
        id,
        &Where {
            container: Container::Dock,
            index: Some(index),
            ..Where::default()
        },
    )
}

/// The result of `create_folder`: the folder's id is "" when nothing was made.
#[derive(Debug, Clone, PartialEq)]
pub struct FolderMade {
    pub model: Model,
    pub folder_id: String,
}

// Workspace.onDrop -> createUserFolderIfNecessary: an app dropped on an app makes a folder of both, the target first,
// which takes the target's place (its container and index or cell; unplaced when the target was unplaced), the dropped
// app first. Dropped on a folder, the app is added to it as its first. Returns { model, folderId }; folderId "" when nothing was made (the dropped item
// is a folder, the target is in a folder or unknown, both are one item). The dropped item leaves its place first (a
// folder it leaves with one item collapses).
pub fn create_folder(model: &Model, target_id: &str, dropped_id: &str, name: &str) -> FolderMade {
    let unchanged = || FolderMade {
        model: model.clone(),
        folder_id: String::new(),
    };
    let (Some(target), Some(dropped)) = (item(model, target_id), item(model, dropped_id)) else {
        return unchanged();
    };
    if target_id == dropped_id || dropped.kind() != Kind::App {
        return unchanged();
    }
    if target.kind() == Kind::Folder {
        return FolderMade {
            model: add_to_folder(model, target_id, dropped_id, 0),
            folder_id: target_id.to_string(),
        };
    }
    if container_of(model, target_id).container == Container::Folder {
        return unchanged();
    }
    let made = new_id(model);
    let mut result = made.model;
    let from = detach_in_place(&mut result, dropped_id);
    if from.container == Container::Folder {
        collapse_in_place(&mut result, &from.folder_id);
    }
    // The target's place, looked up after the dropped item left (indices may have moved).
    let location = detach_in_place(&mut result, target_id);
    // The newest app first: the dropped one, then the target (Launcher3 keeps the target first and appends; this shell
    // shows a folder's newest apps first, at its top left and in its icon's preview).
    if let Some(key) = id_key(&made.id) {
        result.items.insert(
            key,
            Item::Folder {
                name: name.to_string(),
                items: vec![dropped_id.to_string(), target_id.to_string()],
            },
        );
    }
    attach_in_place(&mut result, &made.id, &Where::from(&location));
    FolderMade {
        model: result,
        folder_id: made.id,
    }
}

// Folder.onDrop: an app into a folder at index (in the folder without the app; -1 appends); within the same folder a
// reorder.
pub fn add_to_folder(model: &Model, folder_id: &str, id: &str, index: i64) -> Model {
    place(
        model,
        id,
        &Where {
            container: Container::Folder,
            folder_id: folder_id.to_string(),
            index: Some(index),
            ..Where::default()
        },
    )
}

// An app out of its folder, unplaced afterwards; the folder collapses when one item is left.
pub fn take_out_of_folder(model: &Model, id: &str) -> Model {
    let location = container_of(model, id);
    if location.container != Container::Folder {
        return model.clone();
    }
    let mut result = model.clone();
    detach_in_place(&mut result, id);
    collapse_in_place(&mut result, &location.folder_id);
    result
}

pub fn collapse_folder(model: &Model, folder_id: &str) -> Model {
    let mut result = model.clone();
    collapse_in_place(&mut result, folder_id);
    result
}

pub fn rename_folder(model: &Model, folder_id: &str, name: &str) -> Model {
    match item(model, folder_id) {
        Some(Item::Folder { name: current, .. }) if current != name => {}
        _ => return model.clone(),
    }
    let mut result = model.clone();
    if let Some(Item::Folder { name: current, .. }) = item_mut(&mut result, folder_id) {
        *current = name.to_string();
    }
    result
}

// Every item of an app goes (an uninstalled app), with the collapses that follow.
pub fn remove_app(model: &Model, app_id: &str, key_of: Option<KeyOf>) -> Model {
    let mut result = model.clone();
    for id in app_item_ids(model, app_id, key_of) {
        result = remove(&result, &id);
    }
    result
}

// The dock's own app items (not those in its folders) of an app.
pub fn dock_app_ids(model: &Model, app_id: &str, key_of: Option<KeyOf>) -> Vec<String> {
    let key: KeyOf = key_of.unwrap_or(&default_key);
    let wanted = key(app_id);
    model
        .dock
        .iter()
        .filter(|id| item(model, id).is_some_and(|found| same_app(found, app_id, key, &wanted)))
        .cloned()
        .collect()
}

pub fn is_app_in_dock(model: &Model, app_id: &str, key_of: Option<KeyOf>) -> bool {
    !dock_app_ids(model, app_id, key_of).is_empty()
}

// "Keep in dock" / "Remove from dock": a new app item at the dock's end, or every dock app item of that app removed.
pub fn toggle_dock_app(model: &Model, app_id: &str, key_of: Option<KeyOf>) -> Model {
    let present = dock_app_ids(model, app_id, key_of);
    if !present.is_empty() {
        let mut result = model.clone();
        for id in present {
            result = remove(&result, &id);
        }
        return result;
    }
    let mut made = create_app(model, app_id);
    made.model.dock.push(made.id);
    made.model
}

/// The result of `migrate_pinned`: `consumed` tells whether there was anything to take.
#[derive(Debug, Clone, PartialEq)]
pub struct Migrated {
    pub model: Model,
    pub consumed: bool,
}

// The legacy Settings.pinnedApps (desktop entry ids in order): each pinned app that is not yet a dock app item is
// appended as one. consumed tells whether there was anything to take (the caller then empties pinnedApps).
pub fn migrate_pinned(model: &Model, pinned_apps: &[Value], key_of: Option<KeyOf>) -> Migrated {
    let mut result = model.clone();
    for pin in pinned_apps {
        let Some(app_id) = pin.as_str().filter(|app_id| !app_id.is_empty()) else {
            continue;
        };
        if is_app_in_dock(&result, app_id, key_of) {
            continue;
        }
        let mut made = create_app(&result, app_id);
        made.model.dock.push(made.id);
        result = made.model;
    }
    Migrated {
        model: result,
        consumed: !pinned_apps.is_empty(),
    }
}

// An output's desktop fitted into a grid of columns x rows (HomeGrid.fit); the model unchanged when it already fits.
pub fn fit_desktop(model: &Model, output: &str, columns: i32, rows: i32) -> Model {
    let Some(placements) = model.desktop.get(output) else {
        return model.clone();
    };
    if home_grid::fits(placements, columns, rows) {
        return model.clone();
    }
    let mut result = model.clone();
    result
        .desktop
        .insert(output, home_grid::fit(placements, columns, rows));
    result
}

// The ids of the unplaced items (in no container and in no folder).
pub fn unplaced_ids(model: &Model) -> Vec<String> {
    model
        .items
        .keys()
        .map(u64::to_string)
        .filter(|id| container_of(model, id).container == Container::Unplaced)
        .collect()
}

// The model without unplaced items, but those in keep (ids just made and about to be placed): the garbage an
// interrupted drop or an edited file leaves. The model itself when there is nothing to drop.
pub fn prune(model: &Model, keep: &[&str]) -> Model {
    let garbage: Vec<String> = unplaced_ids(model)
        .into_iter()
        .filter(|id| !keep.contains(&id.as_str()))
        .collect();
    if garbage.is_empty() {
        return model.clone();
    }
    let mut result = model.clone();
    for id in garbage {
        delete_in_place(&mut result, &id);
    }
    result
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super as items;
    use super::{Container, Item, Model, Placement, Value, Where};

    // firefox and konsole in the dock, a folder "Internet" of nautilus and thunderbird on the desktop.
    fn sample() -> Model {
        items::normalize(&json!({
            "version": 1,
            "next": 5,
            "items": {
                "1": { "kind": "app", "app": "firefox" },
                "2": { "kind": "app", "app": "org.kde.konsole" },
                "3": { "kind": "folder", "name": "Internet", "items": ["4", "5"] },
                "4": { "kind": "app", "app": "org.gnome.Nautilus" },
                "5": { "kind": "app", "app": "org.mozilla.Thunderbird" }
            },
            "dock": ["1", "2"],
            "allApps": [],
            "desktop": { "eDP-1": [{ "item": "3", "col": 1, "row": 2 }] }
        }))
    }

    fn get<'a>(model: &'a Model, id: &str) -> Option<&'a Item> {
        items::item(model, id)
    }

    fn folder_items(model: &Model, id: &str) -> Vec<String> {
        match get(model, id) {
            Some(Item::Folder { items, .. }) => items.clone(),
            other => panic!("not a folder: {other:?}"),
        }
    }

    fn app_of(model: &Model, id: &str) -> String {
        match get(model, id) {
            Some(Item::App { app }) => app.clone(),
            other => panic!("not an app: {other:?}"),
        }
    }

    fn ids(entries: &[items::Resolved]) -> Vec<&str> {
        entries.iter().map(|entry| entry.id.as_str()).collect()
    }

    fn at(container: Container, output: &str, col: f64, row: f64) -> Where {
        Where {
            container,
            output: output.to_string(),
            col: Some(col),
            row: Some(row),
            ..Where::default()
        }
    }

    fn dock_at(index: i64) -> Where {
        Where {
            container: Container::Dock,
            index: Some(index),
            ..Where::default()
        }
    }

    fn cell(location: &items::Location) -> (Container, &str, i32, i32) {
        (
            location.container,
            location.output.as_str(),
            location.col,
            location.row,
        )
    }

    #[test]
    fn empty_and_unknown_versions() {
        assert_eq!(items::normalize(&json!({})), items::empty());
        assert_eq!(items::normalize(&Value::Null), items::empty());
        assert_eq!(
            items::normalize(
                &json!({ "version": 2, "items": { "1": { "kind": "app", "app": "a" } } })
            ),
            items::empty()
        );
        assert_eq!(items::normalize(&json!([1, 2])), items::empty());
    }

    #[test]
    fn normalize_repairs_a_broken_model() {
        let model = items::normalize(&json!({
            "version": 1,
            "next": 2,
            "items": {
                "1": { "kind": "app", "app": "a" },
                "2": { "kind": "app", "app": "b" },
                "3": { "kind": "folder", "name": "F", "items": ["4", "5", "3", "9"] },
                "4": { "kind": "app", "app": "c" },
                "5": { "kind": "app", "app": "d" },
                "6": { "kind": "widget" },
                "x": { "kind": "app", "app": "e" },
                "7": { "kind": "app" }
            },
            "dock": ["1", "1", "9", 2],
            "allApps": ["1", "3"],
            "desktop": { "eDP-1": [{ "item": "2", "col": 0, "row": 0 }, { "item": "4", "col": 1.5, "row": 0 }, { "item": "6", "col": 2, "row": 0 }], "DP-2": "nonsense" }
        }));
        assert_eq!(
            model.dock,
            ["1", "2"],
            "doubles and dangling ids go; numbers become strings"
        );
        assert_eq!(model.all_apps, ["3"], "an app never lives in all apps");
        assert!(
            model.desktop.is_empty(),
            "an item already in the dock and a broken cell are dropped"
        );
        assert_eq!(
            folder_items(&model, "3"),
            ["4", "5"],
            "a folder holds apps only, and not itself"
        );
        assert_eq!(get(&model, "6"), None);
        assert_eq!(get(&model, "x"), None);
        assert_eq!(get(&model, "7"), None);
        assert_eq!(model.next, 6, "next is past the highest id");
    }

    #[test]
    fn normalize_collapses_folders_of_one_item() {
        let model = items::normalize(&json!({
            "version": 1,
            "items": { "1": { "kind": "folder", "name": "", "items": ["2"] }, "2": { "kind": "app", "app": "a" } },
            "dock": ["1"]
        }));
        assert_eq!(model.dock, ["2"]);
        assert_eq!(get(&model, "1"), None);
    }

    #[test]
    fn normalize_does_not_change_its_argument() {
        let raw = json!({ "version": 1, "items": { "1": { "kind": "app", "app": "a" } }, "dock": ["1", "1"] });
        items::normalize(&raw);
        assert_eq!(raw["dock"], json!(["1", "1"]));
    }

    #[test]
    fn container_of() {
        let model = sample();
        assert_eq!(items::container_of(&model, "2").container, Container::Dock);
        assert_eq!(items::container_of(&model, "2").index, 1);
        let on_desktop = items::container_of(&model, "3");
        assert_eq!(cell(&on_desktop), (Container::Desktop, "eDP-1", 1, 2));
        let in_folder = items::container_of(&model, "5");
        assert_eq!(
            (
                in_folder.container,
                in_folder.folder_id.as_str(),
                in_folder.index
            ),
            (Container::Folder, "3", 1)
        );
        assert_eq!(
            items::container_of(&model, "42").container,
            Container::Unplaced
        );
    }

    #[test]
    fn resolve_and_views() {
        let model = sample();
        let folder = items::resolve(&model, "3").unwrap();
        assert_eq!(folder.id, "3");
        let apps: Vec<&str> = folder
            .entries
            .iter()
            .map(|entry| entry.app.as_str())
            .collect();
        assert_eq!(apps, ["org.gnome.Nautilus", "org.mozilla.Thunderbird"]);
        assert_eq!(ids(&items::dock(&model)), ["1", "2"]);
        let desk = items::desktop(&model, "eDP-1");
        assert_eq!(desk.len(), 1);
        assert_eq!(
            (desk[0].id.as_str(), desk[0].col, desk[0].row, desk[0].kind),
            ("3", Some(1), Some(2), items::Kind::Folder)
        );
        assert_eq!(items::desktop(&model, "HDMI-A-1"), []);
        assert_eq!(items::resolve(&model, "99"), None);
    }

    #[test]
    fn create_place_and_remove() {
        let model = sample();
        let made = items::create_app(&model, "mpv");
        assert_eq!(made.id, "6");
        assert_eq!(
            items::container_of(&made.model, &made.id).container,
            Container::Unplaced,
            "a new item is unplaced"
        );
        assert_eq!(get(&model, "6"), None, "the argument stays as it was");
        let mut next = items::place(
            &made.model,
            &made.id,
            &at(Container::Desktop, "eDP-1", 0.0, 0.0),
        );
        assert_eq!(ids(&items::desktop(&next, "eDP-1")), ["3", "6"]);
        next = items::place(&next, &made.id, &dock_at(0));
        assert_eq!(
            next.dock,
            ["6", "1", "2"],
            "placing takes the item out of where it was"
        );
        assert_eq!(ids(&items::desktop(&next, "eDP-1")), ["3"]);
        next = items::remove(&next, "6");
        assert_eq!(next.dock, ["1", "2"]);
        assert_eq!(get(&next, "6"), None);
    }

    #[test]
    fn place_refuses_what_cannot_be() {
        let model = sample();
        let folder_in = |folder_id: &str| Where {
            container: Container::Folder,
            folder_id: folder_id.to_string(),
            ..Where::default()
        };
        let all_apps = Where {
            container: Container::AllApps,
            ..Where::default()
        };
        assert_eq!(
            items::place(&model, "1", &all_apps),
            model,
            "an app never goes to all apps"
        );
        assert_eq!(
            items::place(&model, "3", &folder_in("3")),
            model,
            "no folder in a folder"
        );
        assert_eq!(
            items::place(&model, "1", &folder_in("2")),
            model,
            "an app is no folder"
        );
        assert_eq!(
            items::place(&model, "1", &at(Container::Desktop, "eDP-1", 0.5, 0.0)),
            model
        );
        assert_eq!(
            items::place(
                &model,
                "1",
                &Where {
                    container: Container::from_name("moon"),
                    ..Where::default()
                }
            ),
            model
        );
        assert_eq!(items::place(&model, "77", &dock_at(-1)), model);
    }

    #[test]
    fn dock_reorder_uses_the_index_without_the_item() {
        let mut model = sample();
        model = items::insert_in_dock(&items::create_app(&model, "mpv").model, "6", -1);
        assert_eq!(model.dock, ["1", "2", "6"]);
        assert_eq!(items::insert_in_dock(&model, "1", 2).dock, ["2", "6", "1"]);
        assert_eq!(items::insert_in_dock(&model, "6", 0).dock, ["6", "1", "2"]);
    }

    #[test]
    fn remove_folder_takes_its_apps() {
        let next = items::remove(&sample(), "3");
        assert_eq!(get(&next, "3"), None);
        assert_eq!(get(&next, "4"), None);
        assert_eq!(get(&next, "5"), None);
        assert!(next.desktop.is_empty());
    }

    #[test]
    fn create_folder_takes_the_targets_place() {
        // In the dock: firefox dropped on konsole.
        let in_dock = items::create_folder(&sample(), "2", "1", "Tools");
        assert_eq!(in_dock.folder_id, "6");
        assert_eq!(in_dock.model.dock, ["6"]);
        assert_eq!(
            get(&in_dock.model, "6"),
            Some(&Item::Folder {
                name: "Tools".to_string(),
                items: vec!["1".to_string(), "2".to_string()]
            }),
            "the dropped app first"
        );
        // On the desktop: a new app dropped on an app keeps the target's cell.
        let mut model = sample();
        let mut made = items::create_app(&model, "mpv");
        model = items::place(
            &made.model,
            &made.id,
            &at(Container::Desktop, "eDP-1", 3.0, 0.0),
        );
        made = items::create_app(&model, "vlc");
        let on_desktop = items::create_folder(&made.model, "6", &made.id, "");
        let location = items::container_of(&on_desktop.model, &on_desktop.folder_id);
        assert_eq!(cell(&location), (Container::Desktop, "eDP-1", 3, 0));
        assert_eq!(
            folder_items(&on_desktop.model, &on_desktop.folder_id),
            ["7", "6"]
        );
        // In all apps: the target is a new unplaced item; the folder is then placed in all apps.
        model = sample();
        let target = items::create_app(&model, "gimp");
        let dropped = items::create_app(&target.model, "inkscape");
        let unplaced = items::create_folder(&dropped.model, &target.id, &dropped.id, "Graphics");
        assert_eq!(
            items::container_of(&unplaced.model, &unplaced.folder_id).container,
            Container::Unplaced
        );
        let in_all_apps = items::place(
            &unplaced.model,
            &unplaced.folder_id,
            &Where {
                container: Container::AllApps,
                ..Where::default()
            },
        );
        assert_eq!(
            in_all_apps.all_apps,
            std::slice::from_ref(&unplaced.folder_id)
        );
        let apps: Vec<String> = items::all_apps_folders(&in_all_apps)[0]
            .entries
            .iter()
            .map(|entry| entry.app.clone())
            .collect();
        assert_eq!(apps, ["inkscape", "gimp"]);
    }

    #[test]
    fn create_folder_on_a_folder_adds() {
        let made = items::create_app(&sample(), "mpv");
        let result = items::create_folder(&made.model, "3", &made.id, "ignored");
        assert_eq!(result.folder_id, "3");
        assert_eq!(
            folder_items(&result.model, "3"),
            ["6", "4", "5"],
            "added as the folder's first"
        );
        assert!(
            matches!(get(&result.model, "3"), Some(Item::Folder { name, .. }) if name == "Internet")
        );
    }

    #[test]
    fn create_folder_refusals() {
        let model = sample();
        assert_eq!(
            items::create_folder(&model, "1", "3", "").folder_id,
            "",
            "a folder does not fold"
        );
        assert_eq!(
            items::create_folder(&model, "1", "1", "").folder_id,
            "",
            "not onto itself"
        );
        assert_eq!(
            items::create_folder(&model, "4", "1", "").folder_id,
            "",
            "not onto an app inside a folder"
        );
        assert_eq!(items::create_folder(&model, "1", "77", "").folder_id, "");
    }

    #[test]
    fn create_folder_from_a_folder_member() {
        // Thunderbird out of "Internet" onto konsole in the dock: "Internet" collapses into Nautilus on its cell.
        let result = items::create_folder(&sample(), "2", "5", "");
        assert_eq!(
            result.model.dock,
            ["1".to_string(), result.folder_id.clone()]
        );
        assert_eq!(get(&result.model, "3"), None);
        let location = items::container_of(&result.model, "4");
        assert_eq!(cell(&location), (Container::Desktop, "eDP-1", 1, 2));
    }

    #[test]
    fn add_to_folder_and_reorder_inside() {
        let mut model = items::create_app(&sample(), "mpv").model;
        model = items::add_to_folder(&model, "3", "6", 0);
        assert_eq!(folder_items(&model, "3"), ["6", "4", "5"]);
        model = items::add_to_folder(&model, "3", "6", 2);
        assert_eq!(
            folder_items(&model, "3"),
            ["4", "5", "6"],
            "within the folder a reorder"
        );
        model = items::add_to_folder(&model, "3", "1", -1);
        assert_eq!(folder_items(&model, "3"), ["4", "5", "6", "1"]);
        assert_eq!(model.dock, ["2"]);
    }

    #[test]
    fn take_out_collapses_to_the_final_item() {
        let model = items::take_out_of_folder(&sample(), "4");
        assert_eq!(
            items::container_of(&model, "4").container,
            Container::Unplaced,
            "unplaced afterwards"
        );
        assert_eq!(get(&model, "3"), None, "the folder is gone");
        let location = items::container_of(&model, "5");
        assert_eq!(
            cell(&location),
            (Container::Desktop, "eDP-1", 1, 2),
            "its last item takes its cell"
        );
        assert_eq!(
            items::take_out_of_folder(&model, "1"),
            model,
            "not in a folder: nothing"
        );
    }

    #[test]
    fn collapse_in_all_apps_goes_back_to_the_list() {
        let mut model = sample();
        model = items::place(
            &model,
            "3",
            &Where {
                container: Container::AllApps,
                ..Where::default()
            },
        );
        model = items::take_out_of_folder(&model, "4");
        assert!(model.all_apps.is_empty());
        assert_eq!(
            get(&model, "5"),
            None,
            "an app item never stays in all apps"
        );
    }

    #[test]
    fn collapse_folder_explicitly() {
        let mut model = sample();
        model = items::collapse_folder(&model, "3");
        assert_eq!(folder_items(&model, "3").len(), 2, "two items: unchanged");
        let empty = items::normalize(
            &json!({ "version": 1, "items": { "1": { "kind": "folder", "name": "", "items": [] } }, "dock": ["1"] }),
        );
        assert!(empty.dock.is_empty(), "an empty folder goes");
    }

    #[test]
    fn remove_a_folder_member_collapses() {
        let model = items::remove(&sample(), "5");
        assert_eq!(get(&model, "3"), None);
        assert_eq!(
            items::container_of(&model, "4").container,
            Container::Desktop
        );
    }

    #[test]
    fn rename_folder() {
        let model = sample();
        assert!(
            matches!(get(&items::rename_folder(&model, "3", "Web"), "3"), Some(Item::Folder { name, .. }) if name == "Web")
        );
        assert_eq!(
            items::rename_folder(&model, "3", "Internet"),
            model,
            "the same name changes nothing"
        );
        assert_eq!(
            items::rename_folder(&model, "1", "x"),
            model,
            "an app has no name to change"
        );
    }

    #[test]
    fn remove_app_everywhere() {
        let mut model = sample();
        let made = items::create_app(&model, "org.mozilla.thunderbird");
        model = items::insert_in_dock(&made.model, &made.id, -1);
        model = items::remove_app(&model, "org.mozilla.Thunderbird", None);
        assert_eq!(
            model.dock,
            ["1", "2"],
            "the other spelling goes too (lower case by default)"
        );
        assert_eq!(get(&model, "3"), None, "the folder collapsed");
        assert_eq!(
            items::container_of(&model, "4").container,
            Container::Desktop
        );
    }

    #[test]
    fn toggle_dock_app() {
        let mut model = sample();
        assert!(items::is_app_in_dock(&model, "firefox", None));
        assert!(
            !items::is_app_in_dock(&model, "org.gnome.Nautilus", None),
            "an app inside a folder is not the dock's own"
        );
        model = items::toggle_dock_app(&model, "firefox", None);
        assert_eq!(model.dock, ["2"]);
        model = items::toggle_dock_app(&model, "mpv", None);
        let apps: Vec<String> = items::dock(&model)
            .into_iter()
            .map(|entry| entry.app)
            .collect();
        assert_eq!(apps, ["org.kde.konsole", "mpv"]);
    }

    #[test]
    fn migrate_pinned() {
        let key_of = |id: &str| {
            if id == "org.mozilla.firefox" {
                "firefox".to_string()
            } else {
                id.to_lowercase()
            }
        };
        let result = items::migrate_pinned(
            &sample(),
            &[
                json!("org.mozilla.firefox"),
                json!("mpv"),
                json!("mpv"),
                json!(""),
                json!(3),
            ],
            Some(&key_of),
        );
        assert!(result.consumed);
        let apps: Vec<String> = items::dock(&result.model)
            .into_iter()
            .map(|entry| entry.app)
            .collect();
        assert_eq!(
            apps,
            ["firefox", "org.kde.konsole", "mpv"],
            "a pin spelled otherwise is already there"
        );
        let none = items::migrate_pinned(&sample(), &[], Some(&key_of));
        assert!(!none.consumed);
        assert_eq!(
            items::migrate_pinned(&items::empty(), &[json!("a"), json!("b")], None)
                .model
                .dock,
            ["1", "2"]
        );
    }

    #[test]
    fn move_on_desktop() {
        let mut model = sample();
        let made = items::create_app(&model, "mpv");
        model = items::place(
            &made.model,
            &made.id,
            &at(Container::Desktop, "eDP-1", 0.0, 0.0),
        );
        let next = items::move_on_desktop(
            &model,
            "eDP-1",
            &[Placement::new("6", 2, 2), Placement::new("1", 0, 0)],
        );
        let placements = next.desktop.get("eDP-1").unwrap();
        assert_eq!(
            placements
                .iter()
                .find(|entry| entry.item == "6")
                .map(|entry| entry.col),
            Some(2),
            "moved"
        );
        assert_eq!(
            placements
                .iter()
                .find(|entry| entry.item == "3")
                .map(|entry| entry.col),
            Some(1),
            "left out: stays"
        );
        assert!(
            !placements.iter().any(|entry| entry.item == "1"),
            "an item of the dock is not taken"
        );
    }

    #[test]
    fn fit_desktop() {
        let mut model = sample();
        let made = items::create_app(&model, "mpv");
        model = items::place(
            &made.model,
            &made.id,
            &at(Container::Desktop, "eDP-1", 5.0, 4.0),
        );
        let fitted = items::fit_desktop(&model, "eDP-1", 4, 4);
        let moved = fitted
            .desktop
            .get("eDP-1")
            .unwrap()
            .iter()
            .find(|entry| entry.item == "6")
            .unwrap();
        assert_eq!((moved.col, moved.row), (0, 0));
        assert_eq!(
            items::fit_desktop(&fitted, "eDP-1", 4, 4),
            fitted,
            "already fitting: the same model"
        );
        assert_eq!(items::fit_desktop(&model, "nowhere", 4, 4), model);
    }

    #[test]
    fn app_item_ids() {
        let model = items::create_app(&sample(), "FIREFOX").model;
        let mut found = items::app_item_ids(&model, "firefox", None);
        found.sort();
        assert_eq!(found, ["1", "6"]);
        let identity = |id: &str| id.to_string();
        let mut exact = items::app_item_ids(&model, "firefox", Some(&identity));
        exact.sort();
        assert_eq!(exact, ["1"]);
    }

    #[test]
    fn prune_drops_unplaced_items_but_the_kept_ones() {
        let mut model = items::create_app(&sample(), "a").model;
        model = items::create_app(&model, "b").model;
        let mut unplaced = items::unplaced_ids(&model);
        unplaced.sort();
        assert_eq!(unplaced, ["6", "7"]);
        let pruned = items::prune(&model, &["7"]);
        assert_eq!(get(&pruned, "6"), None);
        assert_eq!(app_of(&pruned, "7"), "b");
        assert_eq!(
            app_of(&pruned, "4"),
            "org.gnome.Nautilus",
            "folder members are placed"
        );
        assert_eq!(items::prune(&sample(), &[]), sample(), "nothing to drop");
        let x = items::create_app(&items::empty(), "x").model;
        let y = items::create_app(&x, "y").model;
        let folder = items::create_folder(&y, "1", "2", "").model;
        assert!(
            items::prune(&folder, &[]).items.is_empty(),
            "an unplaced folder goes with its apps"
        );
    }

    // JS lists the integer-like keys of an object in ascending numeric order, not in string order.
    #[test]
    fn items_loop_in_numeric_order() {
        let model = items::normalize(&json!({
            "version": 1,
            "items": { "10": { "kind": "app", "app": "b" }, "9": { "kind": "app", "app": "a" } }
        }));
        assert_eq!(items::unplaced_ids(&model), ["9", "10"]);
        assert_eq!(model.next, 11);
        let text = serde_json::to_string(&model).unwrap();
        assert!(
            text.find("\"9\"").unwrap() < text.find("\"10\"").unwrap(),
            "{text}"
        );
        assert_eq!(serde_json::from_str::<Model>(&text).unwrap(), model);
    }

    // The first place wins in the order a JS object lists its keys: insertion order, not alphabetical.
    #[test]
    fn outputs_are_read_in_insertion_order() {
        let model = items::normalize(&json!({
            "version": 1,
            "items": { "1": { "kind": "app", "app": "a" } },
            "desktop": { "HDMI-A-1": [{ "item": "1", "col": 0, "row": 0 }], "DP-2": [{ "item": "1", "col": 1, "row": 1 }] }
        }));
        assert_eq!(items::container_of(&model, "1").output, "HDMI-A-1");
        assert!(model.desktop.get("DP-2").is_none());
    }

    // `Number(raw.next)` converts strings and booleans; a next that is not past the highest id is replaced.
    #[test]
    fn next_is_read_as_a_javascript_number() {
        let with_next = |next: Value| {
            items::normalize(&json!({ "version": 1, "next": next, "items": { "3": { "kind": "app", "app": "a" } } })).next
        };
        assert_eq!(with_next(json!("7")), 7);
        assert_eq!(with_next(json!(7.5)), 4);
        assert_eq!(with_next(json!(2)), 4);
        assert_eq!(with_next(json!(true)), 4);
        assert_eq!(with_next(json!(null)), 4);
    }
}
