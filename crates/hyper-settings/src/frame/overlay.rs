// Ported from DankMaterialShell (MIT):
//   quickshell/DCommon/Widgets/DDialog.qml (and DConfirmDialogContent.qml, DDropdown.qml's popup, the toast of
//   quickshell/Modules/Toast.qml for the snackbar)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: one overlay item over the window's content holds at most one dialog or menu (a scrim under dialogs, Escape or
// a tap outside closes), and the snackbar (DMS's toast) at the bottom; secrets typed into a prompt are handed over as
// `hypertk_dbus::Secret` and never kept in a string. Kept from the build of 26 December (its overlay.rs) with the
// prompt, confirmation and file chooser dialogs added.
//
// Owner: settings-core (the API page builders call).

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::time::Duration;

use hypertk::a11y::{Role, States};
use hypertk::core::geom::{Color, Point, Rect};
use hypertk::focus::is_press;
use hypertk::input::Keysym;
use hypertk::text::Elide;
use hypertk::{
    Animation, BoundsBehavior, Item, Memo, PauseAnimation, Prop, Rectangle, ScriptAction,
    SequentialAnimation, TapHandler, VAlign,
};

use crate::controls::parts::{ButtonKind, Parts as Kit, clickable, scrim};
use crate::controls::{ButtonStyle, FileKind};
use crate::style::{self, Style};
use crate::theme::{Theme, roles};
use hypertk::text_input::EchoMode;
use hypertk::{Flickable, FlickableDirection, TextInput};
use hypertk_dbus::Secret;

/// A button of a custom dialog.
#[derive(Clone)]
pub struct DialogButton {
    /// Its label.
    pub label: String,
    /// Its style.
    pub style: ButtonStyle,
    /// What it does (then the dialog closes).
    pub on_click: Rc<dyn Fn()>,
}

impl DialogButton {
    /// A text button (dialogs' Cancel).
    pub fn text(label: &str, on_click: Rc<dyn Fn()>) -> DialogButton {
        DialogButton {
            label: label.to_owned(),
            style: ButtonStyle::Text,
            on_click,
        }
    }
}

/// One field of a prompt dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptField {
    /// Its label.
    pub label: String,
    /// Its initial text (never given for secrets).
    pub initial: String,
    /// Placeholder text.
    pub placeholder: String,
    /// Echo off; the answer is a [`Secret`].
    pub secret: bool,
}

/// A dialog with text fields (Wi-Fi passwords, a hidden network, the hotspot's name).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptSpec {
    /// The heading.
    pub title: String,
    /// A sentence under it (`""`: none).
    pub text: String,
    /// The fields in order.
    pub fields: Vec<PromptField>,
    /// The accept button's label (the other is "Cancel").
    pub accept: String,
}

/// One field's answer.
pub enum PromptValue {
    /// A plain field's text.
    Text(String),
    /// A secret field's text.
    Secret(Secret),
}

/// The entries of a chooser's directory: (path, is a directory, name), directories first, then the files `kind`
/// keeps, each by name; hidden entries left out; at most 500.
pub fn chooser_entries(dir: &Path, kind: FileKind) -> Vec<(PathBuf, bool, String)> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut entries: Vec<(PathBuf, bool, String)> = read
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                return None;
            }
            let path = entry.path();
            let is_dir = path.is_dir();
            let keep = is_dir
                || match kind {
                    FileKind::Directory => false,
                    FileKind::Any => true,
                    FileKind::Image => has_extension(&name, IMAGE_EXTENSIONS),
                    FileKind::Video => has_extension(&name, VIDEO_EXTENSIONS),
                };
            keep.then_some((path, is_dir, name))
        })
        .collect();
    entries.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| a.2.to_lowercase().cmp(&b.2.to_lowercase()))
    });
    entries.truncate(500);
    entries
}

/// The image files a chooser lists.
pub const IMAGE_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "svg", "gif", "bmp", "avif", "jxl",
];
/// The video files a chooser lists.
pub const VIDEO_EXTENSIONS: &[&str] = &["mp4", "mkv", "webm", "mov", "avi", "m4v", "ts"];

/// Whether a file name ends in one of the extensions (case-insensitive).
fn has_extension(name: &str, extensions: &[&str]) -> bool {
    name.rsplit_once('.').is_some_and(|(_, extension)| {
        extensions
            .iter()
            .any(|known| known.eq_ignore_ascii_case(extension))
    })
}

/// A callback called at most once, shared by a dialog's buttons and its cancel path.
type Once<T> = Rc<RefCell<Option<Box<dyn FnOnce(T)>>>>;
/// A shared callback.
type Callback = Rc<dyn Fn()>;

/// The open menu (DMS `DDropdown`'s popup state).
struct MenuState {
    /// Every label, in the caller's order.
    labels: Vec<String>,
    /// The caller's current option.
    current: Option<usize>,
    /// The labels the search keeps (indices into `labels`), in the order shown.
    filtered: Prop<Vec<usize>>,
    /// The keyboard's selection (a position in `filtered`; DMS's `selectedIndex`).
    selected: Prop<Option<usize>>,
    /// The scrolling list.
    list: Flickable,
    /// The list's content (the rows' parent).
    rows: Item,
    /// The rows made so far, in filter order.
    built: RefCell<Vec<Item>>,
    /// Picks an index of `labels` (then the menu closes).
    pick: Rc<dyn Fn(usize)>,
    /// A row and the gap under it.
    pitch: Memo<f32>,
    /// A row.
    item_height: Memo<f32>,
    /// The search field's input.
    input: Option<TextInput>,
    /// What the menu holds while open (the window's input hook).
    subscriptions: RefCell<Vec<hypertk::Subscription>>,
}

impl MenuState {
    /// Picks the selection; `first`: without a selection the first match (Return in the search field).
    fn pick_selection(&self, first: bool) {
        let filtered = self.filtered.get_untracked();
        let position = match self.selected.get_untracked() {
            Some(position) => Some(position),
            None if first && !filtered.is_empty() => Some(0),
            None => None,
        };
        if let Some(index) = position.and_then(|position| filtered.get(position).copied()) {
            (self.pick)(index);
        }
    }

    /// Scrolls the list so that the row at `position` shows (DMS's `ListView.Contain`).
    fn reveal(&self, position: usize) {
        hypertk::settle();
        let pitch = self.pitch.get_untracked();
        let view = self.list.height.get_untracked();
        let content = self.list.content_height.get_untracked();
        let item = self.item_height.get_untracked();
        let top = position as f32 * pitch;
        let current = self.list.content_y.get_untracked();
        let target = if top < current {
            top
        } else if top + item > current + view {
            top + item - view
        } else {
            current
        };
        self.list
            .content_y
            .set(target.clamp(0.0, (content - view).max(0.0)));
    }
}

/// The positions a menu's search keeps of `labels` for `query` (DMS uses fzf with a limit of 50, sorted by score,
/// shorter labels first on a tie): case-insensitive; exact matches, then prefixes, then matches at a word start,
/// then other substrings, then the query's letters in order; earlier and shorter matches first; at most
/// [`style::MENU_SEARCH_LIMIT`]. An empty query keeps every label in order.
pub fn menu_filter(labels: &[String], query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return (0..labels.len()).collect();
    }
    let mut scored: Vec<(u8, usize, usize, usize)> = labels
        .iter()
        .enumerate()
        .filter_map(|(index, label)| {
            let text = label.to_lowercase();
            let length = text.chars().count();
            if text == query {
                return Some((0, 0, length, index));
            }
            if text.starts_with(&query) {
                return Some((1, 0, length, index));
            }
            if let Some(at) = text.find(&query) {
                let word_start = text[..at]
                    .chars()
                    .last()
                    .is_some_and(|before| !before.is_alphanumeric());
                return Some((if word_start { 2 } else { 3 }, at, length, index));
            }
            // The query's characters in order (fzf's fuzzy match).
            let mut chars = text.char_indices();
            let mut first = None;
            for wanted in query.chars() {
                let (at, _) = chars.find(|(_, c)| *c == wanted)?;
                first.get_or_insert(at);
            }
            Some((4, first.unwrap_or(0), length, index))
        })
        .collect();
    scored.sort_unstable();
    scored.truncate(style::MENU_SEARCH_LIMIT);
    scored.into_iter().map(|(_, _, _, index)| index).collect()
}

/// The items under `root` that Tab reaches, in tree order (visible, enabled, `active_focus_on_tab`).
fn focus_chain(root: &Item) -> Vec<Item> {
    let mut chain = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(item) = stack.pop() {
        if !item.effective_visible() || !item.effective_enabled() {
            continue;
        }
        if item.active_focus_on_tab().get_untracked() {
            chain.push(item.clone());
        }
        for child in item.children().into_iter().rev() {
            stack.push(child);
        }
    }
    chain
}

/// Moves the focus within `root`'s chain: `Some(true)` the next, `Some(false)` the previous (both wrapping), `None`
/// with `last` the last, else the first; whether there was anything to focus.
fn move_focus_within(root: &Item, step: Option<bool>, last: bool) -> bool {
    let chain = focus_chain(root);
    if chain.is_empty() {
        return false;
    }
    let current = chain
        .iter()
        .position(|item| item.active_focus().get_untracked());
    let target = match (step, current) {
        (Some(true), Some(at)) => (at + 1) % chain.len(),
        (Some(false), Some(at)) => (at + chain.len() - 1) % chain.len(),
        (Some(true), None) | (None, _) if !last => 0,
        _ => chain.len() - 1,
    };
    chain[target].force_active_focus();
    true
}

/// What a dialog shows.
#[derive(Clone)]
pub struct DialogSpec {
    /// The heading (headline small).
    pub title: String,
    /// The supporting text (body medium, `onSurfaceVariant`), '' for none.
    pub text: String,
    /// Content under the text (a colour editor, a radio list), laid out at the dialog's content width.
    pub content: Option<Item>,
    /// The buttons, right-aligned in this order (Cancel first, the confirming action last).
    pub buttons: Vec<DialogButton>,
}

/// What is open.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OverlayKind {
    /// Nothing.
    None,
    /// A menu.
    Menu,
    /// A dialog.
    Dialog,
}

impl OverlayKind {
    /// The layout report's name (`none`, `menu`, `dialog`).
    pub fn name(self) -> &'static str {
        match self {
            OverlayKind::None => "none",
            OverlayKind::Menu => "menu",
            OverlayKind::Dialog => "dialog",
        }
    }
}

/// The overlay layer of a window: one menu or dialog at a time, and the snackbar.
pub struct Overlay {
    root: Item,
    /// This overlay (the handlers of its menus and dialogs hold it weakly).
    this: Weak<Overlay>,
    kit: Kit,
    /// What is open.
    kind: Prop<OverlayKind>,
    /// The open menu's or dialog's layer (destroyed when it closes).
    layer: RefCell<Option<Item>>,
    /// The open menu's items and the open dialog's buttons: (label, item).
    entries: RefCell<Vec<(String, Item)>>,
    /// The open dialog's card.
    card: RefCell<Option<Item>>,
    /// The snackbar's text while it shows.
    snackbar_text: Prop<Option<String>>,
    #[cfg_attr(not(test), allow(dead_code, reason = "read by the tests"))]
    snackbar: Rectangle,
    /// The snackbar's timeout.
    snackbar_timer: RefCell<Option<SequentialAnimation>>,
    /// What closing the open dialog without a button does (a prompt's or chooser's `None`).
    on_cancel: RefCell<Option<Box<dyn FnOnce()>>>,
    /// The open prompt's or chooser's fields.
    inputs: RefCell<Vec<TextInput>>,
    /// The open menu.
    menu: RefCell<Option<Rc<MenuState>>>,
}

impl Overlay {
    /// A new overlay (its item fills the window's content, above the pages), in Material's baseline colours and dp 1
    /// (tests); the window uses [`Overlay::styled`].
    pub fn new(item: Item) -> Rc<Overlay> {
        Overlay::styled(item, Theme::baseline(true), Style::fixed())
    }

    /// The overlay on an item, in the window's colours and sizes (transparent to input while nothing is open).
    pub fn styled(root: Item, theme: Rc<Theme>, style: Rc<Style>) -> Rc<Overlay> {
        let kit = Kit::new(theme, style);
        root.set_debug_name("overlay");
        root.z.set(1000.0);
        let snackbar_text: Prop<Option<String>> = Prop::new(None);
        let snackbar = Rectangle::new();
        root.add_child(&snackbar);
        kit.bind_color(&snackbar.color, roles::INVERSE_SURFACE, None);
        kit.bind_shape(&snackbar, 4.0);
        let label = kit.text(style::BODY_MEDIUM, roles::INVERSE_ON_SURFACE, "");
        label.elide.set(Elide::End);
        label.vertical_alignment.set(VAlign::Center);
        snackbar.add_child(&label);
        {
            let text = snackbar_text.clone();
            label.text.bind(move || text.get().unwrap_or_default());
        }
        {
            let text = snackbar_text.clone();
            snackbar.visible.bind(move || text.get().is_some());
        }
        kit.bind_px(&snackbar.height, style::SNACKBAR_HEIGHT);
        {
            let (natural, root_width, sixteen) = (
                label.implicit_width.clone(),
                root.width.clone(),
                kit.px(16.0),
            );
            snackbar.width.bind(move || {
                (natural.get() + 2.0 * sixteen.get()).min(root_width.get() - 2.0 * sixteen.get())
            });
        }
        {
            let (width, root_width) = (snackbar.width.clone(), root.width.clone());
            snackbar
                .x
                .bind(move || ((root_width.get() - width.get()) / 2.0).round());
        }
        {
            let (height, root_height, sixteen) =
                (snackbar.height.clone(), root.height.clone(), kit.px(16.0));
            snackbar
                .y
                .bind(move || root_height.get() - height.get() - sixteen.get());
        }
        {
            let sixteen = kit.px(16.0);
            label.x.bind(move || sixteen.get());
        }
        {
            let (width, sixteen) = (snackbar.width.clone(), kit.px(16.0));
            label
                .width
                .bind(move || (width.get() - 2.0 * sixteen.get()).max(0.0));
        }
        {
            let height = snackbar.height.clone();
            label.height.bind(move || height.get());
        }
        let accessible = snackbar.accessible();
        accessible.role.set(Role::Status);
        {
            let text = snackbar_text.clone();
            accessible.name.bind(move || text.get().unwrap_or_default());
        }
        Rc::new_cyclic(|this| Overlay {
            root,
            this: this.clone(),
            kit,
            kind: Prop::new(OverlayKind::None),
            layer: RefCell::new(None),
            entries: RefCell::new(Vec::new()),
            card: RefCell::new(None),
            snackbar_text,
            snackbar,
            snackbar_timer: RefCell::new(None),
            on_cancel: RefCell::new(None),
            inputs: RefCell::new(Vec::new()),
            menu: RefCell::new(None),
        })
    }

    /// The layer's item (the window puts it over everything).
    pub fn item(&self) -> &Item {
        &self.root
    }

    /// A full-size layer under the snackbar that closes the overlay on a tap (the scrim).
    fn open_layer(&self, color: Option<Memo<Color>>) -> Item {
        self.dismiss();
        let layer = Rectangle::new();
        self.root.insert_child(0, &layer);
        layer.anchors().fill(Some(&self.root));
        match color {
            Some(color) => layer.color.bind(move || color.get()),
            None => layer.color.set(Color::TRANSPARENT),
        }
        let tap = TapHandler::new(&layer);
        let weak = self.this.clone();
        tap.tapped
            .connect(move |_| {
                if let Some(overlay) = weak.upgrade() {
                    overlay.dismiss();
                }
            })
            .detach();
        let item = layer.item.clone();
        *self.layer.borrow_mut() = Some(item.clone());
        item
    }

    /// A menu (DMS `DDropdown`'s popup) under `anchor` (above it when it does not fit below), `labels` as items,
    /// `current` drawn selected; a list longer than [`style::MENU_SEARCH_THRESHOLD`] gets DMS's search field. A pick
    /// calls `on_pick(index)` and closes; a tap outside or Escape closes.
    pub fn menu(
        &self,
        anchor: &Item,
        labels: Vec<String>,
        current: Option<usize>,
        on_pick: Box<dyn FnOnce(usize)>,
    ) {
        let search = labels.len() > style::MENU_SEARCH_THRESHOLD;
        self.menu_with(anchor, labels, current, search, on_pick);
    }

    /// [`Overlay::menu`] with DMS's search field (`enableFuzzySearch`) on or off. The menu is at most
    /// [`style::MENU_MAX_HEIGHT`] high and shows ten rows; the rest scroll, and rows are made as they scroll in.
    /// Keys: Up and Down move the selection (wrapping), Home and End, Page Up and Page Down, Return picks the
    /// selection, Escape closes, Tab stays in the menu.
    pub fn menu_with(
        &self,
        anchor: &Item,
        labels: Vec<String>,
        current: Option<usize>,
        search: bool,
        on_pick: Box<dyn FnOnce(usize)>,
    ) {
        let on_pick = RefCell::new(Some(on_pick));
        let pick: Rc<dyn Fn(usize)> = {
            let weak = self.this.clone();
            Rc::new(move |index| {
                let pick = on_pick.borrow_mut().take();
                if let Some(overlay) = weak.upgrade() {
                    overlay.dismiss();
                }
                if let Some(pick) = pick {
                    pick(index);
                }
            })
        };
        let kit = self.kit.clone();
        // The anchor's rectangle before anything changes (DMS positions the popup once, when it opens).
        let anchor_rect = {
            hypertk::settle();
            let top_left = anchor.map_to_item(Point::ZERO, Some(&self.root));
            Rect::new(
                top_left.x,
                top_left.y,
                anchor.width.get_untracked(),
                anchor.height.get_untracked(),
            )
        };
        let layer = self.open_layer(None);
        let menu = Rectangle::new();
        layer.add_child(&menu);
        kit.bind_color(&menu.color, roles::SURFACE_CONTAINER, None);
        kit.bind_shape(&menu, style::MENU_RADIUS);
        // Taps on the menu's own area stay in the menu.
        let _ = TapHandler::new(&menu);
        menu.accessible().role.set(Role::Menu);
        let pad = kit.px(style::MENU_PADDING);
        let pitch = kit.px(style::MENU_ITEM_HEIGHT + style::MENU_SPACING);
        let search_height = kit.px(if search {
            style::MENU_SEARCH_HEIGHT + style::SPACING_XS
        } else {
            0.0
        });
        let field = search.then(|| {
            let field = kit.field(false, None);
            menu.add_child(&field.item);
            field.input.placeholder_text.set("Search…".to_owned());
            {
                let pad = pad.clone();
                field.item.x.bind(move || pad.get());
            }
            {
                let pad = pad.clone();
                field.item.y.bind(move || pad.get());
            }
            {
                let (width, pad) = (menu.width.clone(), pad.clone());
                field
                    .item
                    .width
                    .bind(move || (width.get() - 2.0 * pad.get()).max(0.0));
            }
            kit.bind_px(&field.item.height, style::MENU_SEARCH_HEIGHT);
            field
                .input
                .accessible()
                .name
                .set("Search the options".to_owned());
            field
        });
        let list = Flickable::new();
        menu.add_child(&list);
        list.clip.set(true);
        list.flickable_direction.set(FlickableDirection::Vertical);
        list.bounds_behavior.set(BoundsBehavior::StopAtBounds);
        {
            let pad = pad.clone();
            list.x.bind(move || pad.get());
        }
        {
            let (pad, search_height) = (pad.clone(), search_height.clone());
            list.y.bind(move || pad.get() + search_height.get());
        }
        {
            let (width, pad) = (menu.width.clone(), pad.clone());
            list.width
                .bind(move || (width.get() - 2.0 * pad.get()).max(0.0));
        }
        {
            let (height, y, pad) = (menu.height.clone(), list.y.clone(), pad.clone());
            list.height
                .bind(move || (height.get() - y.get() - pad.get()).max(0.0));
        }
        let rows = Item::new();
        list.add_content(&rows);
        {
            let width = list.width.clone();
            rows.width.bind(move || width.get());
        }
        let count = labels.len();
        let state = Rc::new(MenuState {
            labels,
            current,
            filtered: Prop::new((0..count).collect()),
            selected: Prop::new(None),
            list: list.clone(),
            rows: rows.clone(),
            built: RefCell::new(Vec::new()),
            pick,
            pitch: pitch.clone(),
            item_height: kit.px(style::MENU_ITEM_HEIGHT),
            input: field.as_ref().map(|field| field.input.clone()),
            subscriptions: RefCell::new(Vec::new()),
        });
        let no_matches = kit.text(style::BODY_MEDIUM, roles::ON_SURFACE_VARIANT, "No matches");
        rows.add_child(&no_matches);
        no_matches.vertical_alignment.set(VAlign::Center);
        {
            let px = kit.px(style::SPACING_M);
            no_matches.x.bind(move || px.get());
        }
        kit.bind_px(&no_matches.height, style::MENU_ITEM_HEIGHT);
        {
            let filtered = state.filtered.clone();
            no_matches.visible.bind(move || filtered.get().is_empty());
        }
        {
            let (filtered, pitch, spacing) = (
                state.filtered.clone(),
                pitch.clone(),
                kit.px(style::MENU_SPACING),
            );
            rows.implicit_height.bind(move || {
                let shown = filtered.get().len().max(1);
                (shown as f32 * pitch.get() - spacing.get()).max(0.0)
            });
        }
        {
            let height = rows.height.clone();
            list.content_height.bind(move || height.get());
        }
        // DMS's `menuWidth`: the widest label with its margins, at least the anchor's width (and 112 dp), at most
        // 280 dp or the anchor's width; measured on the longest labels only (a font list has hundreds).
        let widths: Vec<Memo<f32>> = {
            let mut longest: Vec<&String> = state.labels.iter().collect();
            longest.sort_by_key(|label| std::cmp::Reverse(label.chars().count()));
            longest
                .into_iter()
                .take(12)
                .map(|label| {
                    let probe = kit.text(style::BODY_MEDIUM, roles::ON_SURFACE, label);
                    menu.add_child(&probe);
                    probe.opacity.set(0.0);
                    let natural = probe.implicit_width.clone();
                    Memo::new(move || natural.get())
                })
                .collect()
        };
        {
            let (min, max, anchor_width, margins) = (
                kit.px(112.0),
                kit.px(280.0),
                anchor_rect.width,
                kit.px(style::SPACING_M * 3.0 + style::MENU_PADDING * 2.0),
            );
            menu.width.bind(move || {
                let widest = widths.iter().map(Memo::get).fold(0.0f32, f32::max) + margins.get();
                let floor = anchor_width.max(min.get());
                widest.max(floor).min(max.get().max(anchor_width))
            });
        }
        {
            let (filtered, pitch, pad, search_height, max) = (
                state.filtered.clone(),
                pitch.clone(),
                pad.clone(),
                search_height.clone(),
                kit.px(style::MENU_MAX_HEIGHT),
            );
            menu.height.bind(move || {
                let shown = filtered.get().len().clamp(1, style::MENU_VISIBLE_ROWS);
                (search_height.get() + shown as f32 * pitch.get() + 2.0 * pad.get()).min(max.get())
            });
        }
        // DMS's `positionMenuInHost`: left-aligned with the anchor (right-aligned when it would leave the window),
        // under it with a 4 dp gap, above it when it does not fit below and fits above; inside the window.
        {
            hypertk::settle();
            let (width, height) = (menu.width.get_untracked(), menu.height.get_untracked());
            let (root_width, root_height) = (
                self.root.width.get_untracked(),
                self.root.height.get_untracked(),
            );
            let gap = kit.style.px_now(style::SPACING_XS);
            let mut x = anchor_rect.x;
            if x + width > root_width && anchor_rect.right() - width >= 0.0 {
                x = anchor_rect.right() - width;
            }
            let mut up = anchor_rect.bottom() + height + gap > root_height;
            if up && anchor_rect.y - height - gap < 0.0 {
                up = false;
            }
            let y = if up {
                anchor_rect.y - height - gap
            } else {
                anchor_rect.bottom() + gap
            };
            menu.x.set(x.min(root_width - width).max(0.0).round());
            let below = y.min(root_height - height).max(0.0).round();
            if up {
                // The menu grows upwards from its bottom edge while the search narrows it.
                let bottom = anchor_rect.y - gap;
                let own = menu.height.clone();
                menu.y.bind(move || (bottom - own.get()).max(0.0).round());
            } else {
                menu.y.set(below);
            }
        }
        // Rows are made as they scroll in.
        {
            let (weak, state_weak) = (self.this.clone(), Rc::downgrade(&state));
            let (content_y, height) = (list.content_y.clone(), list.height.clone());
            let (filtered, pitch) = (state.filtered.clone(), pitch.clone());
            layer.scope().effect(move || {
                let wanted = ((content_y.get() + 2.0 * height.get()) / pitch.get().max(1.0)).ceil();
                let _ = filtered.get();
                if let (Some(overlay), Some(state)) = (weak.upgrade(), state_weak.upgrade()) {
                    hypertk::untracked(|| {
                        overlay.build_menu_rows(&state, wanted.max(0.0) as usize)
                    });
                }
            });
        }
        // DMS's search: the filter replaces the list, the selection clears.
        if let Some(field) = &field {
            let (weak, state_weak, text) = (
                self.this.clone(),
                Rc::downgrade(&state),
                field.input.text.clone(),
            );
            field
                .input
                .text_edited
                .connect(move |()| {
                    if let (Some(overlay), Some(state)) = (weak.upgrade(), state_weak.upgrade()) {
                        overlay.filter_menu(&state, &text.get_untracked());
                    }
                })
                .detach();
            let state_weak = Rc::downgrade(&state);
            field
                .input
                .accepted
                .connect(move |()| {
                    if let Some(state) = state_weak.upgrade() {
                        state.pick_selection(true);
                    }
                })
                .detach();
        }
        // Keys on the menu (the search field consumes Up, Down, Home and End itself; the window's input hook
        // below gives Up and Down to the menu as DMS's field does, and Home and End while the field is empty).
        {
            let (weak, state_weak) = (self.this.clone(), Rc::downgrade(&state));
            layer
                .on_key(move |event| {
                    let (Some(overlay), Some(state)) = (weak.upgrade(), state_weak.upgrade())
                    else {
                        return false;
                    };
                    if !is_press(event) {
                        return matches!(
                            event.keysym,
                            Keysym::UP
                                | Keysym::DOWN
                                | Keysym::HOME
                                | Keysym::END
                                | Keysym::PAGE_UP
                                | Keysym::PAGE_DOWN
                                | Keysym::TAB
                                | Keysym::ISO_LEFT_TAB
                        );
                    }
                    overlay.menu_key(&state, event.keysym)
                })
                .detach();
        }
        if let (Some(field), Some(window)) = (&field, self.root.window()) {
            let (weak, state_weak, input) = (
                self.this.clone(),
                Rc::downgrade(&state),
                field.input.clone(),
            );
            let subscription = window.on_input(move |_, event| {
                let hypertk::input::InputEvent::Key(key) = event else {
                    return;
                };
                if !is_press(key) || !input.active_focus().get_untracked() {
                    return;
                }
                // Home and End belong to the field while it has text.
                let menu_key = match key.keysym {
                    Keysym::UP | Keysym::DOWN | Keysym::PAGE_UP | Keysym::PAGE_DOWN => true,
                    Keysym::HOME | Keysym::END => input.text.get_untracked().is_empty(),
                    _ => false,
                };
                if !menu_key {
                    return;
                }
                if let (Some(overlay), Some(state)) = (weak.upgrade(), state_weak.upgrade()) {
                    overlay.menu_key(&state, key.keysym);
                }
            });
            state.subscriptions.borrow_mut().push(subscription);
        }
        // DMS: the list opens at the current value, which is selected.
        let position = current.and_then(|current| {
            state
                .filtered
                .get_untracked()
                .iter()
                .position(|index| *index == current)
        });
        state.selected.set(position);
        if let Some(position) = position {
            hypertk::settle();
            let view = list.height.get_untracked();
            let content = list.content_height.get_untracked();
            list.content_y.set(
                (position as f32 * pitch.get_untracked()).clamp(0.0, (content - view).max(0.0)),
            );
        }
        self.build_menu_rows(&state, 0);
        match &field {
            Some(field) => field.input.force_active_focus(),
            None => layer.force_active_focus(),
        }
        *self.menu.borrow_mut() = Some(state);
        self.kind.set(OverlayKind::Menu);
    }

    /// Makes the open menu's rows up to `wanted` (at least through the selection), in filter order.
    fn build_menu_rows(&self, state: &Rc<MenuState>, wanted: usize) {
        let filtered = state.filtered.get_untracked();
        let selection = state
            .selected
            .get_untracked()
            .map_or(0, |position| position + 1);
        let end = wanted.max(selection).min(filtered.len());
        let start = state.built.borrow().len();
        if start >= end {
            return;
        }
        let kit = &self.kit;
        let item_height = kit.px(style::MENU_ITEM_HEIGHT);
        let mut entries = Vec::new();
        for (position, &index) in filtered.iter().enumerate().take(end).skip(start) {
            let label_text = state.labels[index].clone();
            let row = Rectangle::new();
            state.rows.add_child(&row);
            {
                let pitch = state.pitch.clone();
                row.y.bind(move || position as f32 * pitch.get());
            }
            {
                let height = item_height.clone();
                row.height.bind(move || height.get());
            }
            {
                let width = state.rows.width.clone();
                row.width.bind(move || width.get());
            }
            kit.bind_shape(&row, style::MENU_RADIUS - style::MENU_PADDING);
            let is_current = state.current == Some(index);
            let interaction = clickable(&row, None);
            // DMS's delegates take no focus: the menu's selection is the keyboard's.
            row.active_focus_on_tab().set(false);
            {
                let (selected, hovered, pressed) = (
                    state.selected.clone(),
                    interaction.hovered.clone(),
                    interaction.pressed.clone(),
                );
                let (container, layer) = (
                    kit.theme.color(roles::SECONDARY_CONTAINER),
                    kit.theme.color(roles::ON_SURFACE),
                );
                row.color.bind(move || {
                    if is_current {
                        return container.get();
                    }
                    let alpha = if pressed.get() {
                        style::STATE_PRESS
                    } else if selected.get() == Some(position) {
                        style::STATE_FOCUS
                    } else if hovered.get() {
                        style::STATE_HOVER
                    } else {
                        0.0
                    };
                    Theme::with_alpha(layer.get(), alpha)
                });
            }
            let role = if is_current {
                roles::ON_SECONDARY_CONTAINER
            } else {
                roles::ON_SURFACE
            };
            let label = kit.text(style::BODY_MEDIUM, role, &label_text);
            row.add_child(&label);
            label.vertical_alignment.set(VAlign::Center);
            label.elide.set(Elide::End);
            {
                let px = kit.px(style::SPACING_M);
                label.x.bind(move || px.get());
            }
            {
                let (width, px) = (row.width.clone(), kit.px(style::SPACING_M * 2.0));
                label.width.bind(move || (width.get() - px.get()).max(0.0));
            }
            {
                let height = row.height.clone();
                label.height.bind(move || height.get());
            }
            {
                let pick = state.pick.clone();
                interaction.clicked.connect(move |()| pick(index)).detach();
            }
            let accessible = row.accessible();
            accessible.role.set(Role::MenuItem);
            accessible.name.set(label_text.clone());
            if is_current {
                accessible.states.set(States::SELECTED);
            }
            state.built.borrow_mut().push(row.item.clone());
            entries.push((label_text, row.item.clone()));
        }
        self.entries.borrow_mut().extend(entries);
    }

    /// The menu's filter changed: the matches replace the rows; nothing is selected (DMS's search).
    fn filter_menu(&self, state: &Rc<MenuState>, query: &str) {
        let filtered = menu_filter(&state.labels, query);
        if filtered == state.filtered.get_untracked() {
            return;
        }
        for row in state.built.borrow_mut().drain(..) {
            row.destroy();
        }
        self.entries.borrow_mut().clear();
        state.selected.set(None);
        state.list.content_y.set(0.0);
        state.filtered.set(filtered);
        hypertk::settle();
        let view = state.list.height.get_untracked();
        let wanted = (2.0 * view / state.pitch.get_untracked().max(1.0)).ceil() as usize;
        self.build_menu_rows(state, wanted);
    }

    /// A key on the open menu; whether it was used.
    fn menu_key(&self, state: &Rc<MenuState>, keysym: Keysym) -> bool {
        let count = state.filtered.get_untracked().len();
        let selected = state.selected.get_untracked();
        let page = style::MENU_VISIBLE_ROWS;
        let target = match keysym {
            Keysym::DOWN if count > 0 => Some(selected.map_or(0, |at| (at + 1) % count)),
            Keysym::UP if count > 0 => {
                Some(selected.map_or(count - 1, |at| if at == 0 { count - 1 } else { at - 1 }))
            }
            Keysym::HOME if count > 0 => Some(0),
            Keysym::END if count > 0 => Some(count - 1),
            Keysym::PAGE_DOWN if count > 0 => {
                Some(selected.map_or(0, |at| (at + page).min(count - 1)))
            }
            Keysym::PAGE_UP if count > 0 => Some(selected.map_or(0, |at| at.saturating_sub(page))),
            Keysym::RETURN | Keysym::KP_ENTER => {
                state.pick_selection(false);
                return true;
            }
            Keysym::ESCAPE => {
                self.dismiss();
                return true;
            }
            // The focus stays in the menu (DMS's popup is a window of its own).
            Keysym::TAB | Keysym::ISO_LEFT_TAB => return true,
            Keysym::UP
            | Keysym::DOWN
            | Keysym::HOME
            | Keysym::END
            | Keysym::PAGE_UP
            | Keysym::PAGE_DOWN => {
                return true;
            }
            _ => None,
        };
        let Some(target) = target else {
            return false;
        };
        state.selected.set(Some(target));
        self.build_menu_rows(state, target + 1);
        state.reveal(target);
        true
    }

    /// The open menu's labels after its filter, and the selected position (tests).
    pub fn menu_state(&self) -> Option<(Vec<String>, Option<usize>)> {
        let state = self.menu.borrow().clone()?;
        let labels = state
            .filtered
            .get_untracked()
            .iter()
            .map(|index| state.labels[*index].clone())
            .collect();
        Some((labels, state.selected.get_untracked()))
    }

    /// The open menu's list (tests: its viewport and scroll position).
    pub fn menu_list(&self) -> Option<Flickable> {
        self.menu.borrow().as_ref().map(|state| state.list.clone())
    }

    /// The open menu's search field (tests type into it).
    pub fn menu_search(&self) -> Option<TextInput> {
        self.menu
            .borrow()
            .as_ref()
            .and_then(|state| state.input.clone())
    }

    /// A modal dialog over a scrim (`scrim` at 32 %), centred; a tap on the scrim or Escape closes it without an
    /// action.
    pub fn show_dialog(&self, spec: DialogSpec) {
        let kit = self.kit.clone();
        let layer = self.open_layer(Some(scrim(&kit.theme)));
        let card = Rectangle::new();
        layer.add_child(&card);
        let _ = TapHandler::new(&card);
        kit.bind_color(&card.color, roles::SURFACE_CONTAINER_HIGH, None);
        kit.bind_shape(&card, style::DIALOG_RADIUS);
        {
            let accessible = card.accessible();
            accessible.role.set(Role::Dialog);
            accessible.name.set(spec.title.clone());
            accessible.states.set(States::MODAL);
        }
        {
            let (root_width, min, max, margin) = (
                self.root.width.clone(),
                kit.px(style::DIALOG_MIN_WIDTH),
                kit.px(style::DIALOG_MAX_WIDTH),
                kit.px(48.0),
            );
            card.width.bind(move || {
                (root_width.get() - margin.get())
                    .max(min.get())
                    .min(max.get())
                    .round()
            });
        }
        let padding = kit.px(style::DIALOG_PADDING);
        let inner = {
            let (width, padding) = (card.width.clone(), padding.clone());
            Memo::new(move || (width.get() - 2.0 * padding.get()).max(0.0))
        };
        // The column: heading, text, content, buttons; each placed under the previous one.
        let mut bottom: Memo<f32> = {
            let padding = padding.clone();
            Memo::new(move || padding.get())
        };
        let place = |item: &Item, gap: Memo<f32>, bottom: &Memo<f32>| -> Memo<f32> {
            let (above, padding) = (bottom.clone(), padding.clone());
            let first = {
                let padding = padding.clone();
                let above = above.clone();
                Memo::new(move || (above.get() - padding.get()).abs() < 0.01)
            };
            {
                let (above, gap, first) = (above.clone(), gap.clone(), first.clone());
                item.y.bind(move || {
                    if first.get() {
                        above.get()
                    } else {
                        above.get() + gap.get()
                    }
                });
            }
            {
                let padding = padding.clone();
                item.x.bind(move || padding.get());
            }
            let (y, height) = (item.y.clone(), item.height.clone());
            Memo::new(move || y.get() + height.get())
        };
        if !spec.title.is_empty() {
            let title = kit.wrapped(style::HEADLINE_SMALL, roles::ON_SURFACE, &spec.title);
            card.add_child(&title);
            {
                let inner = inner.clone();
                title.width.bind(move || inner.get());
            }
            bottom = place(&title, kit.px(16.0), &bottom);
        }
        if !spec.text.is_empty() {
            let text = kit.wrapped(style::BODY_MEDIUM, roles::ON_SURFACE_VARIANT, &spec.text);
            card.add_child(&text);
            {
                let inner = inner.clone();
                text.width.bind(move || inner.get());
            }
            bottom = place(&text, kit.px(16.0), &bottom);
        }
        if let Some(content) = &spec.content {
            card.add_child(content);
            {
                let inner = inner.clone();
                content.width.bind(move || inner.get());
            }
            bottom = place(content, kit.px(16.0), &bottom);
        }
        let mut entries = Vec::new();
        if !spec.buttons.is_empty() {
            let row = Item::new();
            card.add_child(&row);
            {
                let inner = inner.clone();
                row.width.bind(move || inner.get());
            }
            kit.bind_px(&row.height, style::BUTTON_HEIGHT);
            let gap = kit.px(8.0);
            let mut widths: Vec<Prop<f32>> = Vec::new();
            let mut buttons = Vec::new();
            for button in &spec.buttons {
                let built = kit.button(&button.label, ButtonKind::of(button.style), None);
                row.add_child(&built.item);
                {
                    let (weak, action) = (self.this.clone(), button.on_click.clone());
                    built
                        .interaction
                        .clicked
                        .connect(move |()| {
                            if let Some(overlay) = weak.upgrade() {
                                overlay.on_cancel.borrow_mut().take();
                                overlay.dismiss();
                            }
                            action();
                        })
                        .detach();
                }
                widths.push(built.item.width.clone());
                entries.push((button.label.clone(), built.item.clone()));
                buttons.push(built);
            }
            // Right-aligned in order: each button's x is the row's width less the widths after it.
            for (index, button) in buttons.iter().enumerate() {
                let (row_width, widths, gap) = (row.width.clone(), widths.clone(), gap.clone());
                button.item.x.bind(move || {
                    let after: f32 = widths[index..].iter().map(Prop::get).sum::<f32>()
                        + gap.get() * (widths.len() - index - 1) as f32;
                    row_width.get() - after
                });
            }
            bottom = place(&row, kit.px(24.0), &bottom);
            if let Some(last) = buttons.last() {
                last.item.force_active_focus();
            }
        }
        {
            let (bottom, padding) = (bottom.clone(), padding.clone());
            card.height.bind(move || bottom.get() + padding.get());
        }
        {
            let (width, root_width) = (card.width.clone(), self.root.width.clone());
            card.x
                .bind(move || ((root_width.get() - width.get()) / 2.0).round());
        }
        {
            let (height, root_height) = (card.height.clone(), self.root.height.clone());
            card.y
                .bind(move || ((root_height.get() - height.get()) / 2.0).max(0.0).round());
        }
        // DDialog's keys: the focus stays in the dialog (Tab and Shift+Tab wrap), Up and Down move it like Tab
        // (text fields keep their own), Home and End go to the first and the last control, Escape closes.
        {
            let (weak, card_item) = (self.this.clone(), card.item.downgrade());
            layer
                .on_key(move |event| {
                    let Some(card) = card_item.upgrade() else {
                        return false;
                    };
                    let navigation = matches!(
                        event.keysym,
                        Keysym::TAB
                            | Keysym::ISO_LEFT_TAB
                            | Keysym::UP
                            | Keysym::DOWN
                            | Keysym::HOME
                            | Keysym::END
                    );
                    if !is_press(event) {
                        return navigation;
                    }
                    let shift = event.modifiers.shift() || event.keysym == Keysym::ISO_LEFT_TAB;
                    match event.keysym {
                        Keysym::TAB | Keysym::ISO_LEFT_TAB if event.modifiers.ctrl() => false,
                        Keysym::TAB | Keysym::ISO_LEFT_TAB => {
                            move_focus_within(&card, Some(!shift), false);
                            true
                        }
                        Keysym::DOWN => move_focus_within(&card, Some(true), false),
                        Keysym::UP => move_focus_within(&card, Some(false), false),
                        Keysym::HOME => move_focus_within(&card, None, false),
                        Keysym::END => move_focus_within(&card, None, true),
                        Keysym::ESCAPE => weak.upgrade().is_some_and(|overlay| overlay.dismiss()),
                        _ => false,
                    }
                })
                .detach();
        }
        *self.card.borrow_mut() = Some(card.item.clone());
        *self.entries.borrow_mut() = entries;
        self.kind.set(OverlayKind::Dialog);
    }

    /// A snackbar at the bottom centre for [`crate::style::SNACKBAR_MS`] (a new one replaces it).
    pub fn snackbar(&self, text: &str) {
        if let Some(timer) = self.snackbar_timer.borrow_mut().take() {
            timer.stop();
        }
        self.snackbar_text.set(Some(text.to_owned()));
        let timer = SequentialAnimation::new();
        timer.add(PauseAnimation::new(Duration::from_millis(
            style::SNACKBAR_MS,
        )));
        {
            let text = self.snackbar_text.clone();
            timer.add(ScriptAction::new(move || text.set(None)));
        }
        if let Some(window) = self.root.window() {
            timer.set_clock(window.clock());
        }
        timer.start();
        *self.snackbar_timer.borrow_mut() = Some(timer);
    }

    /// Closes the open menu or dialog; whether one was open (Escape and the back button ask this first).
    pub fn dismiss(&self) -> bool {
        let cancel = self.on_cancel.borrow_mut().take();
        self.inputs.borrow_mut().clear();
        let menu = self.menu.borrow_mut().take();
        drop(menu);
        let layer = self.layer.borrow_mut().take();
        self.entries.borrow_mut().clear();
        self.card.borrow_mut().take();
        let open = layer.is_some();
        if let Some(layer) = layer {
            // The layer, its card and a dialog's content go together (content is made for one dialog).
            layer.destroy();
        }
        self.kind.set(OverlayKind::None);
        if let Some(cancel) = cancel {
            cancel();
        }
        open
    }

    /// Closes the menu or dialog (Cancel's effect).
    pub fn close(&self) {
        self.dismiss();
    }

    /// A dialog with a page builder's own content (the Displays page's "Keep these display settings?" countdown).
    pub fn dialog(&self, title: &str, content: Item, buttons: Vec<DialogButton>) {
        self.show_dialog(DialogSpec {
            title: title.to_owned(),
            text: String::new(),
            content: Some(content),
            buttons,
        });
    }

    /// A confirmation dialog (DMS `DConfirmDialogContent`): `title`, `text`, Cancel and `accept`; `on_accept` runs on
    /// accept only. `danger`: the accept button in `error`.
    pub fn confirm(
        &self,
        title: &str,
        text: &str,
        accept: &str,
        danger: bool,
        on_accept: Box<dyn FnOnce()>,
    ) {
        let on_accept = RefCell::new(Some(on_accept));
        self.show_dialog(DialogSpec {
            title: title.to_owned(),
            text: text.to_owned(),
            content: None,
            buttons: vec![
                DialogButton::text("Cancel", Rc::new(|| {})),
                DialogButton {
                    label: accept.to_owned(),
                    style: if danger {
                        ButtonStyle::Danger
                    } else {
                        ButtonStyle::Text
                    },
                    on_click: Rc::new(move || {
                        if let Some(accept) = on_accept.borrow_mut().take() {
                            accept();
                        }
                    }),
                },
            ],
        });
    }

    /// A dialog with text fields; `on_done` gets the answers in field order, or `None` on Cancel.
    pub fn prompt(&self, spec: PromptSpec, on_done: Box<dyn FnOnce(Option<Vec<PromptValue>>)>) {
        let kit = self.kit.clone();
        let content = Item::new();
        let mut inputs: Vec<(TextInput, bool)> = Vec::new();
        let mut previous: Option<Item> = None;
        let gap = kit.px(style::SPACING_M);
        for field in &spec.fields {
            let label = kit.text(style::BODY_SMALL, roles::ON_SURFACE_VARIANT, &field.label);
            content.add_child(&label);
            let built = kit.field(false, None);
            content.add_child(&built.item);
            if field.secret {
                built.input.echo_mode.set(EchoMode::Password);
                built
                    .input
                    .input_method_hints
                    .set(hypertk::text_input::InputMethodHints::SENSITIVE_DATA);
            } else {
                built.input.text.set(field.initial.clone());
            }
            built.input.placeholder_text.set(field.placeholder.clone());
            {
                let width = content.width.clone();
                label.width.bind(move || width.get());
            }
            {
                let width = content.width.clone();
                built.item.width.bind(move || width.get());
            }
            match &previous {
                Some(above) => {
                    let (y, height, gap) = (above.y.clone(), above.height.clone(), gap.clone());
                    label.y.bind(move || y.get() + height.get() + gap.get());
                }
                None => label.y.set(0.0),
            }
            {
                let (y, height, four) = (
                    label.y.clone(),
                    label.height.clone(),
                    kit.px(style::SPACING_XS),
                );
                built
                    .item
                    .y
                    .bind(move || y.get() + height.get() + four.get());
            }
            previous = Some(built.item.clone());
            inputs.push((built.input.clone(), field.secret));
        }
        if let Some(last) = &previous {
            let (y, height) = (last.y.clone(), last.height.clone());
            content.implicit_height.bind(move || y.get() + height.get());
        }
        let done: Once<Option<Vec<PromptValue>>> = Rc::new(RefCell::new(Some(on_done)));
        let wipe = {
            let inputs: Vec<TextInput> = inputs.iter().map(|(input, _)| input.clone()).collect();
            move || {
                for input in &inputs {
                    // Dropping the taken text overwrites it.
                    drop(input.take_text());
                }
            }
        };
        let accept = {
            let (done, inputs) = (done.clone(), inputs.clone());
            Rc::new(move || {
                let values: Vec<PromptValue> = inputs
                    .iter()
                    .map(|(input, secret)| {
                        if *secret {
                            PromptValue::Secret(Secret::new(input.take_text().into_string()))
                        } else {
                            PromptValue::Text(input.text.get_untracked())
                        }
                    })
                    .collect();
                if let Some(done) = done.borrow_mut().take() {
                    done(Some(values));
                }
            })
        };
        let cancel = {
            let (done, wipe) = (done.clone(), wipe.clone());
            move || {
                wipe();
                if let Some(done) = done.borrow_mut().take() {
                    done(None);
                }
            }
        };
        let first = inputs.first().map(|(input, _)| input.clone());
        {
            let accept = accept.clone();
            for (input, _) in &inputs {
                let accept = accept.clone();
                let weak = self.this.clone();
                input
                    .accepted
                    .connect(move |()| {
                        if let Some(overlay) = weak.upgrade() {
                            overlay.on_cancel.borrow_mut().take();
                            accept();
                            overlay.dismiss();
                        }
                    })
                    .detach();
            }
        }
        let cancel_button = {
            let cancel = RefCell::new(Some(cancel.clone()));
            Rc::new(move || {
                if let Some(cancel) = cancel.borrow_mut().take() {
                    cancel();
                }
            })
        };
        self.show_dialog(DialogSpec {
            title: spec.title,
            text: spec.text,
            content: Some(content),
            buttons: vec![
                DialogButton::text("Cancel", cancel_button),
                DialogButton {
                    label: spec.accept,
                    style: ButtonStyle::Text,
                    on_click: accept,
                },
            ],
        });
        *self.on_cancel.borrow_mut() = Some(Box::new(cancel));
        *self.inputs.borrow_mut() = inputs.iter().map(|(input, _)| input.clone()).collect();
        if let Some(first) = first {
            first.force_active_focus();
        }
    }

    /// A file chooser dialog (a path field and the files of `start`, filtered by `kind`); `on_done` gets an absolute
    /// path of an existing file (or directory), or `None` on Cancel.
    pub fn choose_file(
        &self,
        title: &str,
        kind: FileKind,
        start: Option<PathBuf>,
        on_done: Box<dyn FnOnce(Option<PathBuf>)>,
    ) {
        let kit = self.kit.clone();
        let content = Item::new();
        let field = kit.field(false, None);
        content.add_child(&field.item);
        {
            let width = content.width.clone();
            field.item.width.bind(move || width.get());
        }
        field.input.placeholder_text.set("Path".to_owned());
        let directory: Prop<PathBuf> = Prop::new(
            start
                .clone()
                .map(|path| {
                    if path.is_dir() {
                        path
                    } else {
                        path.parent().map(Path::to_path_buf).unwrap_or(path)
                    }
                })
                .unwrap_or_else(|| PathBuf::from("/")),
        );
        if let Some(start) = &start {
            field.input.text.set(start.display().to_string());
        }
        let list = Flickable::new();
        content.add_child(&list);
        list.clip.set(true);
        list.flickable_direction.set(FlickableDirection::Vertical);
        {
            let (y, height, gap) = (
                field.item.y.clone(),
                field.item.height.clone(),
                kit.px(style::SPACING_S),
            );
            list.y.bind(move || y.get() + height.get() + gap.get());
        }
        {
            let width = content.width.clone();
            list.width.bind(move || width.get());
        }
        kit.bind_px(&list.height, 280.0);
        {
            let (y, height) = (list.y.clone(), list.height.clone());
            content.implicit_height.bind(move || y.get() + height.get());
        }
        let rows = Item::new();
        list.add_content(&rows);
        {
            let width = list.width.clone();
            rows.width.bind(move || width.get());
        }
        let refill: Rc<RefCell<Option<Callback>>> = Rc::default();
        let fill: Rc<dyn Fn()> = {
            let (kit, rows, directory, input, refill) = (
                kit.clone(),
                rows.clone(),
                directory.clone(),
                field.input.clone(),
                Rc::downgrade(&refill),
            );
            Rc::new(move || {
                for child in rows.children() {
                    child.destroy();
                }
                let dir = directory.get_untracked();
                let mut entries = chooser_entries(&dir, kind);
                if let Some(parent) = dir.parent() {
                    entries.insert(0, (parent.to_path_buf(), true, "..".to_owned()));
                }
                let height = kit.px(style::MENU_ITEM_HEIGHT);
                for (index, (path, is_dir, name)) in entries.into_iter().enumerate() {
                    let row = Rectangle::new();
                    rows.add_child(&row);
                    row.color.set(Color::TRANSPARENT);
                    {
                        let height = height.clone();
                        row.height.bind(move || height.get());
                    }
                    {
                        let height = height.clone();
                        row.y.bind(move || height.get() * index as f32);
                    }
                    {
                        let width = rows.width.clone();
                        row.width.bind(move || width.get());
                    }
                    kit.bind_shape(&row, style::RADIUS_S);
                    let interaction = clickable(&row, None);
                    kit.state_layer(&row, roles::ON_SURFACE, &interaction);
                    let icon = kit.style.icon(
                        if is_dir { "folder" } else { "draft" },
                        style::ICON_SIZE_MEDIUM,
                    );
                    row.add_child(&icon);
                    kit.bind_color(&icon.color, roles::ON_SURFACE_VARIANT, None);
                    icon.anchors().vertical_center(Some(row.vertical_center()));
                    {
                        let px = kit.px(style::SPACING_S);
                        icon.x.bind(move || px.get());
                    }
                    let label = kit.text(style::BODY_MEDIUM, roles::ON_SURFACE, &name);
                    row.add_child(&label);
                    label.elide.set(Elide::Middle);
                    label.anchors().vertical_center(Some(row.vertical_center()));
                    {
                        let (px, width) = (
                            kit.px(style::SPACING_S * 2.0 + style::ICON_SIZE_MEDIUM),
                            row.width.clone(),
                        );
                        label.x.bind(move || px.get());
                        let px2 = kit.px(style::SPACING_S * 3.0 + style::ICON_SIZE_MEDIUM);
                        label.width.bind(move || (width.get() - px2.get()).max(0.0));
                    }
                    let accessible = row.accessible();
                    accessible.role.set(Role::ListItem);
                    accessible.name.set(name.clone());
                    let (directory, input, refill) =
                        (directory.clone(), input.clone(), refill.clone());
                    interaction
                        .clicked
                        .connect(move |()| {
                            input.text.set(path.display().to_string());
                            if is_dir {
                                directory.set(path.clone());
                                if let Some(refill) = refill.upgrade()
                                    && let Some(fill) = refill.borrow().clone()
                                {
                                    fill();
                                }
                            }
                        })
                        .detach();
                }
                let count = rows.children().len();
                let height = height.clone();
                rows.implicit_height
                    .bind(move || height.get() * count as f32);
            })
        };
        *refill.borrow_mut() = Some(fill.clone());
        fill();
        let done: Once<Option<PathBuf>> = Rc::new(RefCell::new(Some(on_done)));
        let accept = {
            let (done, input, weak) = (done.clone(), field.input.clone(), self.this.clone());
            Rc::new(move || {
                let text = input.text.get_untracked();
                let path = PathBuf::from(text.trim());
                let fits = path.is_absolute()
                    && match kind {
                        FileKind::Directory => path.is_dir(),
                        _ => path.is_file(),
                    };
                if let Some(done) = done.borrow_mut().take() {
                    if fits {
                        done(Some(path));
                    } else {
                        if let Some(overlay) = weak.upgrade() {
                            overlay.snackbar("Choose an existing file");
                        }
                        done(None);
                    }
                }
            })
        };
        let cancel = {
            let done = done.clone();
            move || {
                if let Some(done) = done.borrow_mut().take() {
                    done(None);
                }
            }
        };
        let cancel_button = {
            let cancel = RefCell::new(Some(cancel.clone()));
            Rc::new(move || {
                if let Some(cancel) = cancel.borrow_mut().take() {
                    cancel();
                }
            })
        };
        let _keep = refill;
        self.show_dialog(DialogSpec {
            title: title.to_owned(),
            text: String::new(),
            content: Some(content),
            buttons: vec![
                DialogButton::text("Cancel", cancel_button),
                DialogButton {
                    label: "Choose".to_owned(),
                    style: ButtonStyle::Text,
                    on_click: accept,
                },
            ],
        });
        *self.inputs.borrow_mut() = vec![field.input.clone()];
        // The refill closure lives as long as the dialog's rows do.
        *self.on_cancel.borrow_mut() = Some(Box::new(move || {
            drop(_keep);
            cancel();
        }));
    }

    /// Whether a menu or dialog is open.
    #[allow(
        dead_code,
        reason = "contract API of docs/SETTINGS.md (the page modules may use it)"
    )]
    pub fn is_open(&self) -> Memo<bool> {
        let kind = self.kind.clone();
        Memo::new(move || kind.get() != OverlayKind::None)
    }

    /// What is open (tracked).
    pub fn kind(&self) -> OverlayKind {
        self.kind.get()
    }

    /// The open menu's items or the open dialog's buttons with their window rectangles (the layout report).
    pub fn entries(&self) -> Vec<(String, Rect)> {
        hypertk::settle();
        self.entries
            .borrow()
            .iter()
            .map(|(label, item)| (label.clone(), item.window_bounds()))
            .collect()
    }

    /// The open dialog's card in window coordinates.
    #[cfg(test)]
    pub fn card(&self) -> Option<Rect> {
        self.card.borrow().as_ref().map(Item::window_bounds)
    }

    /// Activates the open menu's item or dialog's button with this label (tests, the accessibility path).
    #[cfg(test)]
    pub fn activate(&self, label: &str) -> bool {
        let menu = self.menu.borrow().clone();
        if let Some(state) = menu {
            let filtered = state.filtered.get_untracked();
            let Some(index) = filtered
                .iter()
                .copied()
                .find(|index| state.labels[*index] == label)
            else {
                return false;
            };
            (state.pick)(index);
            return true;
        }
        let item = self
            .entries
            .borrow()
            .iter()
            .find(|(entry, _)| entry == label)
            .map(|(_, item)| item.clone());
        match item {
            Some(item) => {
                item.accessible().activated.emit(());
                true
            }
            None => false,
        }
    }

    /// The open prompt's or file chooser's text fields (tests and the accessibility path).
    pub fn inputs(&self) -> Vec<TextInput> {
        self.inputs.borrow().clone()
    }

    /// The snackbar's text while it shows.
    pub fn snackbar_text(&self) -> Option<String> {
        self.snackbar_text.get_untracked()
    }

    /// The snackbar's rectangle (window coordinates) while it shows.
    #[cfg(test)]
    pub fn snackbar_rect(&self) -> Option<Rect> {
        self.snackbar_text
            .get_untracked()
            .map(|_| self.snackbar.window_bounds())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::time::Duration;

    use hypertk::core::geom::Point;
    use hypertk::input::{DeviceClass, Keysym, MotionAction};

    use super::*;
    use crate::testing;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    /// One wheel notch down.
    pub(crate) fn wheel_notch() -> hypertk::input::Scroll {
        hypertk::input::Scroll {
            source: hypertk::input::ScrollSource::Wheel,
            delta: Point::new(0.0, 15.0),
            value120: (0, 120),
            stop: false,
            inverted: false,
        }
    }

    fn tap(window: &hypertk::testing::HeadlessWindow, at: Point, time: u64) {
        window.motion(MotionAction::Down, DeviceClass::Mouse, at, ms(time));
        window.motion(MotionAction::Up, DeviceClass::Mouse, at, ms(time + 50));
    }

    #[test]
    fn a_dialog_runs_its_button_and_closes() {
        let (window, context) = testing::context(1000.0, 700.0);
        let overlay = context.overlay.clone();
        let picked = Rc::new(Cell::new(0));
        let button = |label: &str, value: u32| DialogButton {
            label: label.to_owned(),
            style: ButtonStyle::Text,
            on_click: {
                let picked = picked.clone();
                Rc::new(move || picked.set(value))
            },
        };
        overlay.dialog(
            "Reset this page?",
            Item::new(),
            vec![button("Cancel", 1), button("Reset", 2)],
        );
        window.frame(ms(16));
        assert_eq!(overlay.kind(), OverlayKind::Dialog);
        assert!(overlay.is_open().get());
        let entries = overlay.entries();
        assert_eq!(
            entries.iter().map(|(l, _)| l.as_str()).collect::<Vec<_>>(),
            ["Cancel", "Reset"]
        );
        // DDialog: min(560, max(280, 1000 − 48)) = 560 wide, centred; Reset right of Cancel.
        let card = overlay.card().unwrap();
        assert_eq!(card.width, 560.0);
        assert_eq!(card.x, 220.0);
        assert!(entries[0].1.right() <= entries[1].1.x);
        tap(&window, entries[1].1.center(), 100);
        window.frame(ms(200));
        assert_eq!(picked.get(), 2);
        assert_eq!(overlay.kind(), OverlayKind::None);
        assert!(overlay.entries().is_empty());
    }

    #[test]
    fn a_confirmation_runs_only_on_accept() {
        let (window, context) = testing::context(1000.0, 700.0);
        let overlay = context.overlay.clone();
        let accepted = Rc::new(Cell::new(0));
        for (label, expected) in [("Cancel", 0), ("Forget", 1)] {
            let accepted_now = accepted.clone();
            overlay.confirm(
                "Forget this network?",
                "Its password is removed too.",
                "Forget",
                true,
                Box::new(move || accepted_now.set(accepted_now.get() + 1)),
            );
            window.frame(ms(16));
            assert!(overlay.activate(label));
            assert_eq!(accepted.get(), expected);
            assert_eq!(overlay.kind(), OverlayKind::None);
        }
        // Escape's path (close) is Cancel.
        let accepted_now = accepted.clone();
        overlay.confirm("T", "", "OK", false, Box::new(move || accepted_now.set(99)));
        overlay.close();
        assert_eq!(accepted.get(), 1);
    }

    #[test]
    fn a_prompt_hands_over_texts_and_secrets_and_cancels_with_none() {
        let (window, context) = testing::context(1000.0, 700.0);
        let overlay = context.overlay.clone();
        let spec = PromptSpec {
            title: "Hidden network".to_owned(),
            text: String::new(),
            fields: vec![
                PromptField {
                    label: "Name".to_owned(),
                    initial: "home".to_owned(),
                    placeholder: String::new(),
                    secret: false,
                },
                PromptField {
                    label: "Password".to_owned(),
                    initial: String::new(),
                    placeholder: String::new(),
                    secret: true,
                },
            ],
            accept: "Connect".to_owned(),
        };
        type Answers = Rc<RefCell<Option<Option<(String, String)>>>>;
        let answers: Answers = Rc::default();
        {
            let answers = answers.clone();
            overlay.prompt(
                spec.clone(),
                Box::new(move |values| {
                    let got = values.map(|values| {
                        let text = match &values[0] {
                            PromptValue::Text(text) => text.clone(),
                            PromptValue::Secret(_) => String::new(),
                        };
                        let secret = match &values[1] {
                            PromptValue::Secret(secret) => secret.expose().to_owned(),
                            PromptValue::Text(_) => String::new(),
                        };
                        (text, secret)
                    });
                    *answers.borrow_mut() = Some(got);
                }),
            );
        }
        window.frame(ms(16));
        // The typed secret goes into the second field (the toolkit's input path is tested by HyperTK).
        let inputs = overlay.inputs();
        assert_eq!(inputs.len(), 2);
        assert_eq!(inputs[0].text.get_untracked(), "home");
        inputs[1].text.set("hunter22".to_owned());
        assert!(overlay.activate("Connect"));
        assert_eq!(
            *answers.borrow(),
            Some(Some(("home".to_owned(), "hunter22".to_owned())))
        );
        // A tap on the scrim cancels: `None`.
        answers.borrow_mut().take();
        {
            let answers = answers.clone();
            overlay.prompt(
                spec,
                Box::new(move |values| {
                    *answers.borrow_mut() = Some(values.map(|_| (String::new(), String::new())))
                }),
            );
        }
        window.frame(ms(32));
        tap(&window, Point::new(5.0, 5.0), 100);
        assert_eq!(*answers.borrow(), Some(None));
        assert_eq!(overlay.kind(), OverlayKind::None);
    }

    #[test]
    fn the_chooser_lists_kept_files_and_returns_an_existing_path() {
        let dir = testing::tmp_dir("settings-chooser");
        testing::write_file(&dir, "a.png", "x");
        testing::write_file(&dir, "b.txt", "x");
        testing::write_file(&dir, ".hidden.png", "x");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let entries = chooser_entries(&dir, FileKind::Image);
        let names: Vec<&str> = entries.iter().map(|(_, _, name)| name.as_str()).collect();
        assert_eq!(names, ["sub", "a.png"]);
        assert_eq!(chooser_entries(&dir, FileKind::Directory).len(), 1);
        assert_eq!(chooser_entries(&dir, FileKind::Any).len(), 3);
        let (window, context) = testing::context(1000.0, 700.0);
        let chosen: Rc<RefCell<Option<Option<PathBuf>>>> = Rc::default();
        {
            let chosen = chosen.clone();
            context.overlay.choose_file(
                "Wallpaper",
                FileKind::Image,
                Some(dir.join("a.png")),
                Box::new(move |path| *chosen.borrow_mut() = Some(path)),
            );
        }
        window.frame(ms(16));
        assert!(context.overlay.activate("Choose"));
        assert_eq!(*chosen.borrow(), Some(Some(dir.join("a.png"))));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_tap_on_the_scrim_closes_without_an_action() {
        let (window, context) = testing::context(1000.0, 700.0);
        let overlay = context.overlay.clone();
        let picked = Rc::new(Cell::new(false));
        overlay.show_dialog(DialogSpec {
            title: "T".to_owned(),
            text: String::new(),
            content: None,
            buttons: vec![DialogButton::text("OK", {
                let picked = picked.clone();
                Rc::new(move || picked.set(true))
            })],
        });
        window.frame(ms(16));
        tap(&window, Point::new(10.0, 10.0), 100);
        assert!(!picked.get());
        assert_eq!(overlay.kind(), OverlayKind::None);
        // Dismissing with nothing open says so.
        assert!(!overlay.dismiss());
    }

    #[test]
    fn a_menu_opens_under_its_anchor_and_picks() {
        let (window, context) = testing::context(800.0, 600.0);
        let anchor = Item::new();
        window.content_item().add_child(&anchor);
        anchor.x.set(100.0);
        anchor.y.set(100.0);
        anchor.width.set(150.0);
        anchor.height.set(40.0);
        window.frame(ms(16));
        let picked = Rc::new(Cell::new(usize::MAX));
        {
            let picked = picked.clone();
            context.overlay.menu(
                &anchor,
                vec!["One".into(), "Two".into(), "Three".into()],
                Some(1),
                Box::new(move |index| picked.set(index)),
            );
        }
        window.frame(ms(32));
        let entries = context.overlay.entries();
        assert_eq!(entries.len(), 3);
        // DDropdown: 4 dp under the anchor, 8 dp padding, 40 dp rows 2 dp apart.
        assert_eq!(entries[0].1.y, 152.0);
        assert_eq!(entries[1].1.y, 194.0);
        assert_eq!(entries[0].1.x, 108.0);
        assert!(entries[0].1.width >= 150.0 - 16.0);
        // Three rows: no search field (DMS turns it on for long lists only).
        assert!(context.overlay.menu_search().is_none());
        tap(&window, entries[2].1.center(), 100);
        assert_eq!(picked.get(), 2);
        assert_eq!(context.overlay.kind(), OverlayKind::None);
        // Near the bottom it opens above the anchor, 4 dp from it.
        anchor.y.set(560.0);
        window.frame(ms(200));
        context.overlay.menu(
            &anchor,
            vec!["A".into(), "B".into()],
            None,
            Box::new(|_| {}),
        );
        window.frame(ms(216));
        let entries = context.overlay.entries();
        // DMS counts each row with its 2 dp gap, the last one too.
        assert_eq!(entries[1].1.bottom(), 560.0 - 4.0 - 8.0 - 2.0);
    }

    /// `count` labels `Family 000`, `Family 001`, … (a font list).
    fn families(count: usize) -> Vec<String> {
        (0..count).map(|n| format!("Family {n:03}")).collect()
    }

    #[test]
    fn a_long_menu_is_capped_scrolls_and_makes_rows_as_they_come() {
        let (window, context) = testing::context(800.0, 600.0);
        let anchor = Item::new();
        window.content_item().add_child(&anchor);
        anchor.x.set(100.0);
        anchor.y.set(40.0);
        anchor.width.set(200.0);
        anchor.height.set(40.0);
        window.frame(ms(16));
        let picked = Rc::new(Cell::new(usize::MAX));
        {
            let picked = picked.clone();
            context.overlay.menu(
                &anchor,
                families(300),
                Some(250),
                Box::new(move |index| picked.set(index)),
            );
        }
        window.frame(ms(32));
        // DDropdown's `menuHeight`: min(400, 40 + 4 + 10 × (40 + 2) + 2 × 8) = 400; the list is what is left.
        let list = context.overlay.menu_list().expect("the list");
        assert_eq!(list.height.get_untracked(), 400.0 - 16.0 - 44.0);
        assert_eq!(
            list.content_height.get_untracked(),
            300.0 * 42.0 - 2.0,
            "every option has its place"
        );
        // It opens at the current option (selected), not at the top, and inside the window.
        let (labels, selected) = context.overlay.menu_state().unwrap();
        assert_eq!(labels.len(), 300);
        assert_eq!(selected, Some(250));
        assert!(list.content_y.get_untracked() > 0.0);
        let entries = context.overlay.entries();
        assert!(entries.len() < 300, "rows are made as they scroll in");
        let current = entries
            .iter()
            .find(|(label, _)| label == "Family 250")
            .expect("the current row is made")
            .1;
        let viewport = list.window_bounds();
        assert!(current.y >= viewport.y && current.bottom() <= viewport.bottom() + 0.5);
        // Down and Up move the selection, End goes to the last option, which comes into view.
        window.press_key(Keysym::DOWN, 0, None, ms(100));
        assert_eq!(context.overlay.menu_state().unwrap().1, Some(251));
        window.press_key(Keysym::END, 0, None, ms(120));
        window.frame(ms(140));
        assert_eq!(context.overlay.menu_state().unwrap().1, Some(299));
        let last = context
            .overlay
            .entries()
            .into_iter()
            .find(|(label, _)| label == "Family 299")
            .expect("the last row is made")
            .1;
        assert!(last.bottom() <= list.window_bounds().bottom() + 0.5);
        // Down wraps to the first (DMS's selectNext).
        window.press_key(Keysym::DOWN, 0, None, ms(160));
        window.frame(ms(180));
        assert_eq!(context.overlay.menu_state().unwrap().1, Some(0));
        assert_eq!(list.content_y.get_untracked(), 0.0);
        // A wheel notch scrolls the list.
        let at = list.window_bounds().center();
        window.scroll(DeviceClass::Mouse, at, wheel_notch(), ms(200));
        window.frames(ms(216), ms(700), ms(16));
        assert!(list.content_y.get_untracked() > 0.0);
        // Return picks the selection.
        window.press_key(Keysym::RETURN, 0, None, ms(300));
        assert_eq!(picked.get(), 0);
        assert_eq!(context.overlay.kind(), OverlayKind::None);
    }

    #[test]
    fn a_long_menu_searches_and_keeps_the_focus() {
        let (window, context) = testing::context(800.0, 600.0);
        let anchor = Item::new();
        window.content_item().add_child(&anchor);
        anchor.width.set(200.0);
        anchor.height.set(40.0);
        window.frame(ms(16));
        let picked = Rc::new(Cell::new(usize::MAX));
        let mut labels = families(200);
        labels.push("Noto Sans Mono".to_owned());
        labels.push("Noto Sans".to_owned());
        {
            let picked = picked.clone();
            context.overlay.menu(
                &anchor,
                labels,
                None,
                Box::new(move |index| picked.set(index)),
            );
        }
        window.frame(ms(32));
        let search = context
            .overlay
            .menu_search()
            .expect("a long list has the search field");
        assert!(
            search.active_focus().get_untracked(),
            "DMS focuses the field"
        );
        search.text.set("noto sans".to_owned());
        search.text_edited.emit(());
        window.frame(ms(48));
        let (shown, selected) = context.overlay.menu_state().unwrap();
        // The exact match first, then the longer one; nothing selected after typing (DMS).
        assert_eq!(shown, ["Noto Sans", "Noto Sans Mono"]);
        assert_eq!(selected, None);
        // The menu shrinks to its matches: 44 + 2 × 42 + 16.
        let list = context.overlay.menu_list().unwrap();
        assert_eq!(list.height.get_untracked(), 2.0 * 42.0);
        // Down from the field selects the first match (the field moves its cursor itself; the menu takes the key).
        window.press_key(Keysym::DOWN, 0, None, ms(100));
        window.press_key(Keysym::DOWN, 0, None, ms(120));
        assert_eq!(context.overlay.menu_state().unwrap().1, Some(1));
        // Tab stays in the menu.
        window.press_key(Keysym::TAB, 0, None, ms(140));
        assert!(search.active_focus().get_untracked());
        assert_eq!(context.overlay.kind(), OverlayKind::Menu);
        // Return in the field picks the selection: "Noto Sans Mono", index 200.
        window.press_key(Keysym::RETURN, 0, None, ms(160));
        assert_eq!(picked.get(), 200);
        // No match: "No matches", nothing to pick.
        context
            .overlay
            .menu(&anchor, families(20), None, Box::new(|_| {}));
        window.frame(ms(200));
        let search = context.overlay.menu_search().unwrap();
        search.text.set("zzz".to_owned());
        search.text_edited.emit(());
        assert!(context.overlay.menu_state().unwrap().0.is_empty());
        window.press_key(Keysym::ESCAPE, 0, None, ms(220));
        assert_eq!(context.overlay.kind(), OverlayKind::None);
    }

    #[test]
    fn the_menu_filter_ranks_as_fzf_does() {
        let labels: Vec<String> = [
            "Sans Serif",
            "DejaVu Sans",
            "Sans",
            "Noto Sans Mono",
            "Symbola",
        ]
        .iter()
        .map(|label| (*label).to_owned())
        .collect();
        // Exact, prefix, word start (the earlier one first), then letters in order; shorter first on a tie.
        assert_eq!(menu_filter(&labels, "sans"), [2, 0, 3, 1]);
        assert_eq!(menu_filter(&labels, "SYM"), [4]);
        assert_eq!(menu_filter(&labels, "nsm"), [3]);
        assert_eq!(menu_filter(&labels, "  "), [0, 1, 2, 3, 4]);
        let many = families(80);
        assert_eq!(menu_filter(&many, "family").len(), style::MENU_SEARCH_LIMIT);
    }

    #[test]
    fn a_menu_without_search_takes_the_keys_itself() {
        let (window, context) = testing::context(800.0, 600.0);
        let anchor = Item::new();
        window.content_item().add_child(&anchor);
        anchor.width.set(100.0);
        anchor.height.set(40.0);
        window.frame(ms(16));
        let picked = Rc::new(Cell::new(usize::MAX));
        {
            let picked = picked.clone();
            context.overlay.menu(
                &anchor,
                vec!["A".into(), "B".into(), "C".into()],
                Some(0),
                Box::new(move |index| picked.set(index)),
            );
        }
        window.frame(ms(32));
        window.press_key(Keysym::UP, 0, None, ms(100));
        assert_eq!(context.overlay.menu_state().unwrap().1, Some(2), "Up wraps");
        window.press_key(Keysym::HOME, 0, None, ms(110));
        assert_eq!(context.overlay.menu_state().unwrap().1, Some(0));
        window.press_key(Keysym::PAGE_DOWN, 0, None, ms(120));
        assert_eq!(context.overlay.menu_state().unwrap().1, Some(2));
        window.press_key(Keysym::TAB, 0, None, ms(130));
        assert_eq!(context.overlay.kind(), OverlayKind::Menu, "the focus stays");
        window.press_key(Keysym::KP_ENTER, 0, None, ms(140));
        assert_eq!(picked.get(), 2);
    }

    #[test]
    fn a_dialog_keeps_the_focus_and_moves_it_with_the_arrows() {
        let (window, context) = testing::context(1000.0, 700.0);
        let outside = Item::new();
        window.content_item().add_child(&outside);
        outside.active_focus_on_tab().set(true);
        outside.width.set(10.0);
        outside.height.set(10.0);
        let overlay = context.overlay.clone();
        let button = |label: &str| DialogButton::text(label, Rc::new(|| {}));
        overlay.show_dialog(DialogSpec {
            title: "Three".to_owned(),
            text: String::new(),
            content: None,
            buttons: vec![button("One"), button("Two"), button("Three")],
        });
        window.frame(ms(16));
        let focused = |label: &str| {
            overlay
                .entries
                .borrow()
                .iter()
                .find(|(entry, _)| entry == label)
                .is_some_and(|(_, item)| item.active_focus().get_untracked())
        };
        // The confirming (last) button has the focus; Tab wraps to the first instead of leaving the dialog.
        assert!(focused("Three"));
        window.press_key(Keysym::TAB, 0, None, ms(100));
        assert!(focused("One"), "Tab wraps inside the dialog");
        assert!(!outside.active_focus().get_untracked());
        window.press_key(Keysym::ISO_LEFT_TAB, 1, None, ms(110));
        assert!(focused("Three"), "Shift+Tab wraps back");
        window.press_key(Keysym::UP, 0, None, ms(120));
        assert!(focused("Two"));
        window.press_key(Keysym::HOME, 0, None, ms(130));
        assert!(focused("One"));
        window.press_key(Keysym::END, 0, None, ms(140));
        assert!(focused("Three"));
        window.press_key(Keysym::DOWN, 0, None, ms(150));
        assert!(focused("One"));
        window.press_key(Keysym::ESCAPE, 0, None, ms(160));
        assert_eq!(overlay.kind(), OverlayKind::None);
    }

    #[test]
    fn the_snackbar_shows_for_four_seconds() {
        let (window, context) = testing::context(800.0, 600.0);
        window.frame(ms(1000));
        context.overlay.snackbar("Not saved: x");
        window.frame(ms(1016));
        assert_eq!(
            context.overlay.snackbar_text().as_deref(),
            Some("Not saved: x")
        );
        let rect = context.overlay.snackbar_rect().unwrap();
        assert_eq!(rect.height, 48.0);
        assert_eq!(rect.bottom(), 600.0 - 16.0);
        window.frames(ms(1032), ms(5200), ms(100));
        assert_eq!(context.overlay.snackbar_text(), None);
    }
}
