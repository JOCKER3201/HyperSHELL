// Ported from DankMaterialShell (MIT):
//   quickshell/Modals/Settings/SettingsModal.qml (page history, compact mode, the read-only banner),
//   quickshell/Modals/Settings/SettingsSidebar.qml and quickshell/Modules/Settings/Widgets/SettingsSidebarItem.qml
//   (the sidebar: search field, avatar button, categories in groups, search results), quickshell/DCommon/Widgets/
//   DSearchField.qml, quickshell/Modals/Settings/SettingsContent.qml (the content pane: page stack, back button,
//   title, enter and exit transitions), quickshell/Modules/Settings/SettingsHubPage.qml and
//   quickshell/Modules/Settings/Widgets/SettingsNavRow.qml (hub pages), quickshell/Modals/Settings/
//   SettingsPaneNavigation.qml (Escape, Alt+Left, Ctrl+F)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: the content of the settings window as HyperTK items under the toplevel's content item (also built on a
// headless window by the tests): the sidebar of docs/SETTINGS.md section 4.1's categories, the content pane with the
// page header and the pages and hubs, the search over our index (section 10), the navigation and
// back order of section 12.1, and the layout report of section 12.3. DMS's settings service, its tabs' own data and
// its plugin pages are not ported.
//
// Owner: settings-core.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::Duration;

use hypertk::a11y::Role;
use hypertk::core::geom::Color;
use hypertk::focus::is_press;
use hypertk::image::ImageSource;
use hypertk::input::{Button, Buttons, DeviceSet, InputEvent, Keysym};
use hypertk::scene::FillMode;
use hypertk::text::{Elide, Wrap};
use hypertk::{
    Anim, Animation, BoundsBehavior, ClippingRectangle, Flickable, FlickableDirection,
    FrameAnimation, HAlign, Image, Item, Memo, PauseAnimation, PointHandler, Prop,
    PropertyAnimation, Rectangle, ScriptAction, SequentialAnimation, TextInput, VAlign, WeakItem,
};
use serde_json::{Value, json};

use crate::controls::parts::{self, Parts, clickable};
use crate::controls::{self, Kit, ListRowSpec};
use crate::frame::page_view::{PageView, rect_json};
use crate::frame::scrollbar::{self, Scrollbar};
use crate::page::{Availability, HubGroup, PageContext, PageSpec};
use crate::registry::{self, CATEGORIES, Resolved};
use crate::search::{MAX_RESULTS, SearchIndex, SearchResult, Target};
use crate::style;
use crate::theme::{Surface, Theme, group_accent, roles};

/// The keyboard region (DMS's `SettingsPaneNavigation.activePane`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    /// The sidebar: the search field, the avatar, the categories or the results.
    Sidebar,
    /// The content pane: the page.
    Content,
}

/// What Alt with a horizontal arrow does (DMS's pane navigation; the content takes Alt+back as "back" first).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneMove {
    /// Focus the page.
    ToContent,
    /// Focus the sidebar.
    ToSidebar,
    /// The key is not the pane navigation's.
    None,
}

/// DMS's Alt+Left/Right between the panes: forward (Right, Left when mirrored) moves from the sidebar to the page,
/// backward from the page to the sidebar; in the other pane the key does nothing.
pub fn pane_move(right: bool, pane: Pane, rtl: bool) -> PaneMove {
    let forward = right != rtl;
    match (forward, pane) {
        (true, Pane::Sidebar) => PaneMove::ToContent,
        (false, Pane::Content) => PaneMove::ToSidebar,
        _ => PaneMove::None,
    }
}

/// Whether `item` is `ancestor` or inside it.
fn contains(ancestor: &Item, item: &Item) -> bool {
    let mut node = Some(item.clone());
    while let Some(current) = node {
        if current == *ancestor {
            return true;
        }
        node = current.parent();
    }
    false
}

/// What the content pane shows for an id.
enum View {
    Page(Rc<PageView>),
    Hub(Rc<HubView>),
}

impl View {
    fn item(&self) -> Item {
        match self {
            View::Page(view) => view.item().clone(),
            View::Hub(view) => view.root.clone(),
        }
    }

    /// The view's scrolling content.
    fn flickable(&self) -> Flickable {
        match self {
            View::Page(view) => view.flickable().clone(),
            View::Hub(view) => view.flick.clone(),
        }
    }

    /// The height its content has now (the settle frames watch it).
    fn content_height(&self) -> f32 {
        self.flickable().content_height.get_untracked()
    }
}

/// A sidebar or result entry on screen.
struct Entry {
    item: Item,
    id: String,
    title: String,
    result: Option<SearchResult>,
    /// A category's badge and glyph.
    badge: Option<(Rectangle, hypertk::Icon)>,
    /// A category's row (its corners follow its place in its group).
    row: Option<Rectangle>,
}

/// What the view's handlers share.
struct Inner {
    context: Rc<PageContext>,
    pages: Rc<Vec<PageSpec>>,
    index: Rc<SearchIndex>,
    parts: Parts,
    root: Item,
    compact: Memo<bool>,
    menu_visible: Prop<bool>,
    current: Prop<String>,
    history: RefCell<Vec<String>>,
    history_len: Prop<usize>,
    search_input: TextInput,
    search_field: Item,
    categories: RefCell<Vec<Entry>>,
    category_list: Item,
    results: RefCell<Vec<Entry>>,
    results_list: Item,
    result_selected: Prop<usize>,
    no_matches: Item,
    sidebar: Item,
    sidebar_flick: Flickable,
    pane: Rectangle,
    back_button: Item,
    menu_button: Item,
    title: Prop<String>,
    page_host: Item,
    views: RefCell<HashMap<String, View>>,
    banner: Item,
    /// The keyboard region.
    pane_state: Prop<Pane>,
    /// The sidebar's last focused item (Alt+Left returns there).
    sidebar_focus: RefCell<Option<WeakItem>>,
    /// The last focused item of each page (DMS's `rememberedFocus`).
    remembered: RefCell<HashMap<String, WeakItem>>,
    /// Whether the last navigation came from the keyboard (then the page takes the focus when it settles).
    keyboard_navigation: Cell<bool>,
    /// Parked focus in the content (DMS's `focusAnchor`): highlights nothing.
    focus_anchor: Item,
    /// The category the keys highlight from the search field (DMS's `keyboardHighlightId`).
    highlight: Prop<Option<&'static str>>,
    /// Whether the current page has settled (DMS's `presented`).
    presented: Prop<bool>,
    /// The pointer and touch presses the window received (`Down`) and where the last one was, in window coordinates,
    /// and its last pointer events other than hover moves (action and place): the layout report's `presses`, so a test
    /// tells a press that never arrived from one the page ignored.
    presses: Cell<(u64, Option<(f32, f32)>)>,
    pointer_events: RefCell<std::collections::VecDeque<String>>,
    settle: RefCell<Option<FrameAnimation>>,
    /// The page spinner (DMS's `pageSpinner`) and its delay.
    spinner: Item,
    spinner_delay: RefCell<Option<SequentialAnimation>>,
    /// The running page transitions.
    transitions: RefCell<Vec<SequentialAnimation>>,
    /// The scrollbars of the views and of the sidebar.
    scrollbars: RefCell<HashMap<String, Scrollbar>>,
    sidebar_scrollbar: RefCell<Option<Scrollbar>>,
    /// The avatar's picture (`IconFile` of AccountsService, `None` without one).
    avatar_picture: Prop<Option<PathBuf>>,
    /// The connection the avatar follows.
    accounts: RefCell<Option<Rc<crate::pages::system::users::accounts::Accounts>>>,
    /// What the view holds while it lives (the window's input hook, AccountsService's signal).
    subscriptions: RefCell<Vec<hypertk::Subscription>>,
    /// Mirrored layout (DMS's `I18n.isRtl`): the texts are English, so false.
    rtl: bool,
    this: Weak<Inner>,
}

/// The window's content (docs/SETTINGS.md section 6).
pub struct SettingsView {
    inner: Rc<Inner>,
}

impl SettingsView {
    /// Builds the content under `parent` (the toplevel's content item, or a headless window's) on the shown pages, at
    /// the first category.
    pub fn new(
        parent: &Item,
        context: Rc<PageContext>,
        pages: Vec<PageSpec>,
        index: SearchIndex,
    ) -> SettingsView {
        let parts = Parts::new(context.theme.clone(), context.style.clone());
        let root = Item::new();
        parent.add_child(&root);
        root.anchors().fill(Some(parent));
        root.set_debug_name("settings");
        let background = Rectangle::new();
        root.add_child(&background);
        background.anchors().fill(Some(&root));
        {
            let color = context.theme.surface(Surface::Window);
            background.color.bind(move || color.get());
        }
        let compact = {
            let (width, dp) = (root.width.clone(), context.style.dp.clone());
            Memo::new(move || {
                f64::from(width.get()) / dp.get().max(0.1) < f64::from(style::COMPACT_BREAKPOINT)
            })
        };
        let first = pages
            .first()
            .map(|page| page.category.to_owned())
            .unwrap_or_default();
        let current = Prop::new(first);
        let menu_visible = Prop::new(false);

        // The content pane (DMS `SettingsContent`): `surfaceContainer`, radius 16, 12 dp from the window's edges.
        let pane = Rectangle::new();
        root.add_child(&pane);
        {
            let color = context.theme.surface(Surface::Pane);
            pane.color.bind(move || color.get());
        }
        parts.bind_shape(&pane, style::PANE_RADIUS);
        let margin = parts.px(style::PANE_MARGIN);
        let sidebar_width = parts.px(style::SIDEBAR_WIDTH);
        {
            let (compact, margin, sidebar) =
                (compact.clone(), margin.clone(), sidebar_width.clone());
            pane.x.bind(move || {
                if compact.get() {
                    margin.get()
                } else {
                    sidebar.get()
                }
            });
        }
        {
            let margin = margin.clone();
            pane.y.bind(move || margin.get());
        }
        {
            let (width, x, margin) = (root.width.clone(), pane.x.clone(), margin.clone());
            pane.width
                .bind(move || (width.get() - x.get() - margin.get()).max(0.0));
        }
        {
            let (height, margin) = (root.height.clone(), margin.clone());
            pane.height
                .bind(move || (height.get() - 2.0 * margin.get()).max(0.0));
        }
        // The header: back (and the menu button when compact), the title at 28.
        let header = Item::new();
        pane.add_child(&header);
        let pad = parts.px(style::PANE_PADDING);
        {
            let pad = pad.clone();
            header.x.bind(move || pad.get());
        }
        {
            let pad = parts.px(style::SPACING_M);
            header.y.bind(move || pad.get());
        }
        {
            let (width, pad) = (pane.width.clone(), pad.clone());
            header
                .width
                .bind(move || (width.get() - 2.0 * pad.get()).max(0.0));
        }
        parts.bind_px(&header.height, style::PAGE_HEADER_HEIGHT);
        let (menu_button, _, menu_interaction) =
            parts.icon_button("menu", "Categories", roles::ON_SURFACE, None);
        header.add_child(&menu_button);
        menu_button
            .anchors()
            .vertical_center(Some(header.vertical_center()));
        {
            let compact = compact.clone();
            menu_button.visible.bind(move || compact.get());
        }
        let (back_button, _, back_interaction) =
            parts.icon_button("arrow_back", "Back", roles::ON_SURFACE, None);
        header.add_child(&back_button);
        back_button
            .anchors()
            .vertical_center(Some(header.vertical_center()));
        {
            let (visible, width) = (menu_button.visible.clone(), menu_button.width.clone());
            back_button
                .x
                .bind(move || if visible.get() { width.get() } else { 0.0 });
        }
        let title = Prop::new(String::new());
        let title_text = parts.text((style::FONT_XX_LARGE, 36.0), roles::ON_SURFACE, "");
        header.add_child(&title_text);
        {
            let title = title.clone();
            title_text.text.bind(move || title.get());
        }
        title_text.elide.set(Elide::End);
        title_text
            .anchors()
            .vertical_center(Some(header.vertical_center()));
        {
            let (back_x, back_width, back_visible, menu_visible, menu_width, gap) = (
                back_button.x.clone(),
                back_button.width.clone(),
                back_button.visible.clone(),
                menu_button.visible.clone(),
                menu_button.width.clone(),
                parts.px(style::SPACING_S),
            );
            title_text.x.bind(move || {
                if back_visible.get() {
                    back_x.get() + back_width.get() + gap.get()
                } else if menu_visible.get() {
                    menu_width.get() + gap.get()
                } else {
                    0.0
                }
            });
        }
        {
            let (width, x) = (header.width.clone(), title_text.x.clone());
            title_text
                .width
                .bind(move || (width.get() - x.get()).max(0.0));
        }
        {
            let accessible = title_text.accessible();
            accessible.role.set(Role::Heading);
            let title = title.clone();
            accessible.name.bind(move || title.get());
        }
        // The persistent banners (DMS's read-only banner): files that fail to load and safe mode (the application is
        // read-only then).
        let banners = context.store.banners();
        let banner_texts = {
            let banners = banners.clone();
            Memo::new(move || {
                banners
                    .get()
                    .iter()
                    .map(|banner| banner.text.clone())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
        };
        let banner = Rectangle::new();
        pane.add_child(&banner);
        parts.bind_color(&banner.color, roles::ERROR, None);
        banner.opacity.set(0.92);
        parts.bind_shape(&banner, style::RADIUS_M);
        let banner_text = parts.text(style::BODY_MEDIUM, "onError", "");
        banner.add_child(&banner_text);
        banner_text.wrap_mode.set(Wrap::Word);
        {
            let texts = banner_texts.clone();
            banner_text.text.bind(move || texts.get());
        }
        {
            let pad = parts.px(style::SPACING_M);
            banner_text.x.bind(move || pad.get());
        }
        {
            let pad = parts.px(style::SPACING_S);
            banner_text.y.bind(move || pad.get());
        }
        {
            let (width, pad) = (banner.width.clone(), parts.px(style::SPACING_M));
            banner_text
                .width
                .bind(move || (width.get() - 2.0 * pad.get()).max(0.0));
        }
        {
            let banners = banners.clone();
            banner.visible.bind(move || !banners.get().is_empty());
        }
        {
            let pad = pad.clone();
            banner.x.bind(move || pad.get());
        }
        {
            let (y, height) = (header.y.clone(), header.height.clone());
            banner.y.bind(move || y.get() + height.get());
        }
        {
            let (width, pad) = (pane.width.clone(), pad.clone());
            banner
                .width
                .bind(move || (width.get() - 2.0 * pad.get()).max(0.0));
        }
        {
            let (visible, min, text_height, pad) = (
                banner.visible.clone(),
                parts.px(style::BUTTON_HEIGHT_S),
                banner_text.height.clone(),
                parts.px(style::SPACING_S),
            );
            banner.height.bind(move || {
                if visible.get() {
                    (text_height.get() + 2.0 * pad.get()).max(min.get())
                } else {
                    0.0
                }
            });
        }
        {
            let accessible = banner.accessible();
            accessible.role.set(Role::Alert);
            let texts = banner_texts.clone();
            accessible.name.bind(move || texts.get());
        }
        // The page host under the header.
        let page_host = Item::new();
        pane.add_child(&page_host);
        page_host.clip.set(true);
        {
            let (y, height, visible, gap) = (
                banner.y.clone(),
                banner.height.clone(),
                banner.visible.clone(),
                parts.px(style::SPACING_S),
            );
            page_host.y.bind(move || {
                y.get()
                    + if visible.get() {
                        height.get() + gap.get()
                    } else {
                        0.0
                    }
            });
        }
        {
            let width = pane.width.clone();
            page_host.width.bind(move || width.get());
        }
        {
            let (height, y) = (pane.height.clone(), page_host.y.clone());
            page_host
                .height
                .bind(move || (height.get() - y.get()).max(0.0));
        }

        // The sidebar (DMS `SettingsSidebar`): a search field with the avatar button, then the categories.
        let sidebar = Rectangle::new();
        root.add_child(&sidebar);
        {
            let (compact, color) = (compact.clone(), context.theme.surface(Surface::Window));
            sidebar.color.bind(move || {
                if compact.get() {
                    color.get()
                } else {
                    Color::TRANSPARENT
                }
            });
        }
        {
            let (compact, margin) = (compact.clone(), margin.clone());
            sidebar
                .x
                .bind(move || if compact.get() { margin.get() } else { 0.0 });
        }
        {
            let margin = margin.clone();
            sidebar.y.bind(move || margin.get());
        }
        {
            let (sidebar_width, root_width, margin, compact) = (
                sidebar_width.clone(),
                root.width.clone(),
                margin.clone(),
                compact.clone(),
            );
            sidebar.width.bind(move || {
                if compact.get() {
                    (root_width.get() - 2.0 * margin.get()).min(sidebar_width.get())
                } else {
                    sidebar_width.get()
                }
            });
        }
        {
            let (height, margin) = (root.height.clone(), margin.clone());
            sidebar
                .height
                .bind(move || (height.get() - 2.0 * margin.get()).max(0.0));
        }
        parts.bind_shape(&sidebar, style::PANE_RADIUS);
        {
            let (compact, menu) = (compact.clone(), menu_visible.clone());
            sidebar.visible.bind(move || !compact.get() || menu.get());
        }
        sidebar.z.set(10.0);
        // DMS's `DSearchField`: inset by the pane margin, 8 dp while searching (animated over 350 ms), the avatar
        // inside at its end while not searching, the clear button while searching.
        let search = Rectangle::new();
        sidebar.add_child(&search);
        parts.bind_color(&search.color, Surface::Row.role(), None);
        parts.bind_pill(&search);
        parts.bind_px(&search.height, style::FIELD_HEIGHT + 6.0);
        let search_text: Prop<String> = Prop::new(String::new());
        let inset = Prop::new(0.0f32);
        {
            let (text, narrow, wide) = (
                search_text.clone(),
                parts.px(style::SPACING_S),
                parts.px(style::PANE_MARGIN),
            );
            inset.bind(move || {
                if text.get().trim().is_empty() {
                    wide.get()
                } else {
                    narrow.get()
                }
            });
        }
        if context.style.animations.get_untracked() {
            inset.behavior(
                Anim::duration_ms(style::DURATION_FAST_SPATIAL_MS)
                    .easing(bezier(style::CURVE_FAST_SPATIAL)),
            );
        }
        {
            let inset = inset.clone();
            search.x.bind(move || inset.get());
        }
        {
            let (width, inset) = (sidebar.width.clone(), inset.clone());
            search
                .width
                .bind(move || (width.get() - 2.0 * inset.get()).max(0.0));
        }
        let search_icon = parts.style.icon("search", style::ICON_SIZE);
        search.add_child(&search_icon);
        parts.bind_color(&search_icon.color, roles::ON_SURFACE_VARIANT, None);
        search_icon
            .anchors()
            .vertical_center(Some(search.vertical_center()));
        {
            let pad = parts.px(style::SPACING_M);
            search_icon.x.bind(move || pad.get());
        }
        let search_input = TextInput::new();
        search.add_child(&search_input);
        {
            let text = search_input.text.clone();
            search_text.bind(move || text.get());
        }
        {
            let families = parts.style.families();
            search_input.font_families.bind(move || families.get());
        }
        {
            let size = context.style.font_px(style::FONT_MEDIUM);
            search_input.font_size.bind(move || size.get());
        }
        parts.bind_color(&search_input.color, roles::ON_SURFACE, None);
        parts.bind_color(
            &search_input.placeholder_color,
            roles::ON_SURFACE_VARIANT,
            None,
        );
        search_input
            .placeholder_text
            .set("Search settings".to_owned());
        search_input.vertical_alignment.set(VAlign::Center);
        search_input
            .anchors()
            .vertical_center(Some(search.vertical_center()));
        {
            let x = parts.px(style::SPACING_M * 2.0 + style::ICON_SIZE);
            search_input.x.bind(move || x.get());
        }
        {
            let (width, x, pad) = (
                search.width.clone(),
                search_input.x.clone(),
                parts.px(style::AVATAR_SIZE + style::SPACING_XS + style::SPACING_S),
            );
            search_input
                .width
                .bind(move || (width.get() - x.get() - pad.get()).max(0.0));
        }
        search_input.active_focus_on_tab().set(true);
        {
            let accessible = search_input.accessible();
            accessible.name.set("Search settings".to_owned());
        }
        let (clear_button, _, clear_interaction) =
            parts.icon_button("close", "Clear the search", roles::ON_SURFACE_VARIANT, None);
        search.add_child(&clear_button);
        clear_button
            .anchors()
            .vertical_center(Some(search.vertical_center()));
        {
            let (width, own) = (search.width.clone(), clear_button.width.clone());
            clear_button.x.bind(move || width.get() - own.get());
        }
        {
            let text = search_input.text.clone();
            clear_button.visible.bind(move || !text.get().is_empty());
        }
        // The avatar (DMS's `avatarButton` with `DCircularImage`): the user's picture, else the initial of the
        // user's name, else the account glyph; opens Users. Hidden while searching.
        let avatar_picture: Prop<Option<PathBuf>> = Prop::new(None);
        let avatar = ClippingRectangle::new();
        search.add_child(&avatar);
        avatar.set_debug_name("avatar");
        parts.bind_px(&avatar.width, style::AVATAR_SIZE);
        parts.bind_px(&avatar.height, style::AVATAR_SIZE);
        {
            let height = avatar.height.clone();
            avatar.radius.bind(move || height.get() / 2.0);
        }
        parts.bind_color(&avatar.color, roles::PRIMARY_CONTAINER, None);
        avatar
            .anchors()
            .vertical_center(Some(search.vertical_center()));
        {
            let (width, own, height) = (
                search.width.clone(),
                avatar.width.clone(),
                search.height.clone(),
            );
            avatar
                .x
                .bind(move || width.get() - own.get() - (height.get() - own.get()) / 2.0);
        }
        {
            let text = search_input.text.clone();
            avatar.visible.bind(move || text.get().is_empty());
        }
        let picture = Image::new();
        avatar.add_child(&picture);
        picture.anchors().fill(Some(&avatar));
        picture.fill_mode.set(FillMode::PreserveAspectCrop);
        {
            let path = avatar_picture.clone();
            picture
                .source
                .bind(move || path.get().map(ImageSource::Path));
        }
        {
            let path = avatar_picture.clone();
            picture.visible.bind(move || path.get().is_some());
        }
        let initial = context
            .services
            .config()
            .user
            .as_deref()
            .and_then(|name| name.chars().next())
            .map(|first| first.to_uppercase().collect::<String>());
        let fallback: Item = match &initial {
            Some(letter) => {
                let text = parts.text(style::TITLE_MEDIUM, roles::ON_PRIMARY_CONTAINER, letter);
                text.horizontal_alignment.set(HAlign::Center);
                text.vertical_alignment.set(VAlign::Center);
                text.item.clone()
            }
            None => {
                let glyph = parts.style.icon("person", style::ICON_SIZE);
                parts.bind_color(&glyph.color, roles::ON_PRIMARY_CONTAINER, None);
                glyph.item.clone()
            }
        };
        avatar.add_child(&fallback);
        fallback.anchors().center_in(Some(&avatar));
        {
            let path = avatar_picture.clone();
            fallback.visible.bind(move || path.get().is_none());
        }
        let avatar_interaction = clickable(&avatar, None);
        parts.state_layer(&avatar, roles::ON_SURFACE, &avatar_interaction);
        {
            let accessible = avatar.accessible();
            accessible.role.set(Role::Button);
            accessible.name.set("Users".to_owned());
        }
        let sidebar_flick = Flickable::new();
        sidebar.add_child(&sidebar_flick);
        sidebar_flick.clip.set(true);
        sidebar_flick
            .flickable_direction
            .set(FlickableDirection::Vertical);
        sidebar_flick
            .bounds_behavior
            .set(BoundsBehavior::StopAtBounds);
        {
            let (y, height, gap) = (
                search.y.clone(),
                search.height.clone(),
                parts.px(style::SEARCH_BAR_GAP),
            );
            sidebar_flick
                .y
                .bind(move || y.get() + height.get() + gap.get());
        }
        {
            let width = sidebar.width.clone();
            sidebar_flick.width.bind(move || width.get());
        }
        {
            let (height, y) = (sidebar.height.clone(), sidebar_flick.y.clone());
            sidebar_flick
                .height
                .bind(move || (height.get() - y.get()).max(0.0));
        }
        let category_list = Item::new();
        sidebar_flick.add_content(&category_list);
        let results_list = Item::new();
        sidebar_flick.add_content(&results_list);
        for list in [&category_list, &results_list] {
            let (width, pad) = (sidebar_flick.width.clone(), parts.px(style::SPACING_M));
            list.width
                .bind(move || (width.get() - 2.0 * pad.get()).max(0.0));
            let pad = parts.px(style::SPACING_M);
            list.x.bind(move || pad.get());
        }
        {
            let text = search_input.text.clone();
            category_list
                .visible
                .bind(move || text.get().trim().is_empty());
        }
        {
            let text = search_input.text.clone();
            results_list
                .visible
                .bind(move || !text.get().trim().is_empty());
        }
        let no_matches = parts.text(style::BODY_MEDIUM, roles::ON_SURFACE_VARIANT, "No matches");
        results_list.add_child(&no_matches);
        {
            let pad = parts.px(style::SPACING_L);
            no_matches.x.bind(move || pad.get());
        }
        {
            let pad = parts.px(style::SPACING_L);
            no_matches.y.bind(move || pad.get());
        }

        // Parked focus in the content highlights nothing (DMS's `focusAnchor`).
        let focus_anchor = Item::new();
        page_host.add_child(&focus_anchor);
        focus_anchor.set_debug_name("focus-anchor");
        // DMS's `pageSpinner`: centred over the page while it has not settled after 500 ms.
        let spinner = Kit::new(&context).spinner();
        pane.add_child(&spinner);
        spinner.anchors().center_in(Some(&page_host));
        spinner.visible.set(false);
        spinner.z.set(20.0);
        parts::bind_focus_rings(&context.theme, &context.style);

        let inner = Rc::new_cyclic(|this| Inner {
            context: context.clone(),
            pages: Rc::new(pages),
            index: Rc::new(index),
            parts: parts.clone(),
            root: root.clone(),
            compact,
            menu_visible,
            current,
            history: RefCell::new(Vec::new()),
            history_len: Prop::new(0),
            search_input: search_input.clone(),
            search_field: search.item.clone(),
            categories: RefCell::new(Vec::new()),
            category_list,
            results: RefCell::new(Vec::new()),
            results_list,
            result_selected: Prop::new(0),
            no_matches: no_matches.item.clone(),
            sidebar: sidebar.item.clone(),
            sidebar_flick,
            pane,
            back_button: back_button.clone(),
            menu_button: menu_button.clone(),
            title,
            page_host,
            views: RefCell::new(HashMap::new()),
            banner: banner.item.clone(),
            pane_state: Prop::new(Pane::Sidebar),
            sidebar_focus: RefCell::new(None),
            remembered: RefCell::new(HashMap::new()),
            keyboard_navigation: Cell::new(false),
            focus_anchor,
            highlight: Prop::new(None),
            presented: Prop::new(true),
            presses: Cell::new((0, None)),
            pointer_events: RefCell::default(),
            settle: RefCell::new(None),
            spinner,
            spinner_delay: RefCell::new(None),
            transitions: RefCell::new(Vec::new()),
            scrollbars: RefCell::new(HashMap::new()),
            sidebar_scrollbar: RefCell::new(None),
            avatar_picture,
            accounts: RefCell::new(None),
            subscriptions: RefCell::new(Vec::new()),
            rtl: false,
            this: this.clone(),
        });
        inner.build_categories();
        *inner.sidebar_scrollbar.borrow_mut() = Some(Scrollbar::attach(
            &parts,
            &inner.sidebar_flick,
            &inner.sidebar,
            context.style.animations.get_untracked(),
        ));
        {
            let weak = Rc::downgrade(&inner);
            let has_back = {
                let (len, current) = (inner.history_len.clone(), inner.current.clone());
                let pages = inner.pages.clone();
                Memo::new(move || len.get() > 0 || parent_hub(&pages, &current.get()).is_some())
            };
            back_button.visible.bind(move || has_back.get());
            back_interaction
                .clicked
                .connect(move |()| {
                    if let Some(inner) = weak.upgrade() {
                        inner.back();
                    }
                })
                .detach();
        }
        {
            let menu = inner.menu_visible.clone();
            menu_interaction
                .clicked
                .connect(move |()| menu.set(!menu.get_untracked()))
                .detach();
        }
        {
            let input = search_input.clone();
            clear_interaction
                .clicked
                .connect(move |()| input.text.set(String::new()))
                .detach();
        }
        {
            let weak = Rc::downgrade(&inner);
            avatar_interaction
                .clicked
                .connect(move |()| {
                    if let Some(inner) = weak.upgrade() {
                        inner
                            .keyboard_navigation
                            .set(parts::focus_visible().get_untracked());
                        inner.context.navigator.open("users");
                    }
                })
                .detach();
        }
        inner.follow_avatar();
        // The search: results replace the categories while the field has text; the list starts at the top.
        {
            let weak = Rc::downgrade(&inner);
            root.scope().effect(move || {
                let text = search_input.text.get();
                if let Some(inner) = weak.upgrade() {
                    hypertk::untracked(|| {
                        inner.rebuild_results(&text);
                        inner.sidebar_flick.content_y.set(0.0);
                    });
                }
            });
        }
        // DMS's search field keys (`keyHandler`): Return opens the selected result or the highlighted category,
        // Tab cycles while there is something to cycle, Escape clears the search, then the highlight. Up and Down
        // come through the window's input hook below (the field moves its cursor with them itself).
        {
            let weak = Rc::downgrade(&inner);
            inner
                .search_input
                .accepted
                .connect(move |()| {
                    if let Some(inner) = weak.upgrade() {
                        inner.search_select();
                    }
                })
                .detach();
        }
        {
            let weak = Rc::downgrade(&inner);
            inner
                .search_input
                .on_key(move |event| {
                    let Some(inner) = weak.upgrade() else {
                        return false;
                    };
                    let searching = !inner.search_input.text.get_untracked().trim().is_empty();
                    match event.keysym {
                        Keysym::TAB | Keysym::ISO_LEFT_TAB => {
                            let cycles = !event.modifiers.ctrl()
                                && (searching || inner.highlight.get_untracked().is_some());
                            if cycles && is_press(event) {
                                let back =
                                    event.keysym == Keysym::ISO_LEFT_TAB || event.modifiers.shift();
                                inner.search_step(if back { -1 } else { 1 });
                            }
                            cycles
                        }
                        Keysym::ESCAPE => {
                            if is_press(event) {
                                if searching {
                                    inner.search_input.text.set(String::new());
                                } else {
                                    inner.highlight.set(None);
                                }
                            }
                            true
                        }
                        _ => false,
                    }
                })
                .detach();
        }
        // The window's raw input after the items had it: key navigation shows focus (Qt's `visualFocus`), and Up
        // and Down in the search field move the results' selection or the categories' highlight.
        if let Some(window) = root.window() {
            let weak = Rc::downgrade(&inner);
            let subscription = window.on_input(move |_, event| {
                if let InputEvent::Motion(motion) = event
                    && let Some(inner) = weak.upgrade()
                {
                    let position = motion.position();
                    if motion.action == hypertk::input::MotionAction::Down {
                        let (count, _) = inner.presses.get();
                        inner
                            .presses
                            .set((count + 1, Some((position.x, position.y))));
                    }
                    if !matches!(
                        motion.action,
                        hypertk::input::MotionAction::HoverMove
                            | hypertk::input::MotionAction::Move
                    ) {
                        let mut events = inner.pointer_events.borrow_mut();
                        if events.len() == 16 {
                            events.pop_front();
                        }
                        events.push_back(format!(
                            "{:?} {:?} at {},{}",
                            motion.action, motion.buttons, position.x, position.y
                        ));
                    }
                }
                let InputEvent::Key(key) = event else {
                    return;
                };
                if !is_press(key) {
                    return;
                }
                if matches!(
                    key.keysym,
                    Keysym::TAB
                        | Keysym::ISO_LEFT_TAB
                        | Keysym::UP
                        | Keysym::DOWN
                        | Keysym::LEFT
                        | Keysym::RIGHT
                        | Keysym::HOME
                        | Keysym::END
                        | Keysym::PAGE_UP
                        | Keysym::PAGE_DOWN
                ) {
                    parts::focus_visible().set(true);
                }
                let Some(inner) = weak.upgrade() else {
                    return;
                };
                if !inner.search_input.active_focus().get_untracked()
                    || key.modifiers.ctrl()
                    || key.modifiers.alt()
                {
                    return;
                }
                match key.keysym {
                    Keysym::DOWN => inner.search_step(1),
                    Keysym::UP => inner.search_step(-1),
                    _ => {}
                }
            });
            inner.subscriptions.borrow_mut().push(subscription);
        }
        // The sidebar's keys (DMS `SettingsSidebar.moveRowFocus`): Up and Down move between its controls.
        {
            let weak = Rc::downgrade(&inner);
            sidebar
                .on_key(move |event| {
                    let Some(inner) = weak.upgrade() else {
                        return false;
                    };
                    if !matches!(event.keysym, Keysym::UP | Keysym::DOWN)
                        || event.modifiers.ctrl()
                        || event.modifiers.alt()
                        || event.modifiers.shift()
                    {
                        return false;
                    }
                    if !is_press(event) {
                        return true;
                    }
                    inner.move_sidebar_focus(event.keysym == Keysym::DOWN)
                })
                .detach();
        }
        // The content's keys (DMS `SettingsContent`): Up and Down move between the page's controls, Backspace and
        // Alt+back go back, Escape leaves a text field, else goes back, else to the sidebar.
        {
            let weak = Rc::downgrade(&inner);
            inner
                .pane
                .on_key(move |event| {
                    let Some(inner) = weak.upgrade() else {
                        return false;
                    };
                    inner.content_key(event)
                })
                .detach();
        }
        // DMS's pane navigation: Ctrl+Tab between the panes, Alt+Left/Right by the active pane, Ctrl+F searches;
        // Escape elsewhere goes back.
        {
            let weak = Rc::downgrade(&inner);
            root.on_key(move |event| {
                let Some(inner) = weak.upgrade() else {
                    return false;
                };
                if !is_press(event) {
                    return false;
                }
                let modifiers = event.modifiers;
                if event.keysym == Keysym::ESCAPE {
                    inner.back();
                    return true;
                }
                if modifiers.ctrl() && event.keysym.to_lower() == Keysym::from_char('f') {
                    inner.focus_search();
                    return true;
                }
                if modifiers.alt() && matches!(event.keysym, Keysym::LEFT | Keysym::RIGHT) {
                    let right = event.keysym == Keysym::RIGHT;
                    return match pane_move(right, inner.pane_state.get_untracked(), inner.rtl) {
                        PaneMove::ToContent => {
                            inner.focus_page(true);
                            true
                        }
                        PaneMove::ToSidebar => {
                            inner.focus_sidebar();
                            true
                        }
                        PaneMove::None => false,
                    };
                }
                if modifiers.ctrl()
                    && (event.keysym == Keysym::TAB || event.keysym == Keysym::ISO_LEFT_TAB)
                {
                    if inner.pane_state.get_untracked() == Pane::Sidebar {
                        inner.focus_page(true);
                    } else {
                        inner.focus_sidebar();
                    }
                    return true;
                }
                false
            })
            .detach();
        }
        // Pointer: a press anywhere hides the keyboard focus; a click in a pane makes it the keyboard region (a
        // click on its background parks the focus there, DMS's `pointerFocus`); the mouse's Back button goes back.
        {
            let watch = PointHandler::new(&root);
            watch.accepted_buttons.set(Buttons(
                Button::Primary.bit()
                    | Button::Secondary.bit()
                    | Button::Tertiary.bit()
                    | Button::Back.bit(),
            ));
            let weak = Rc::downgrade(&inner);
            watch
                .pressed
                .connect(move |point| {
                    parts::focus_visible().set(false);
                    if point.buttons.contains(Button::Back)
                        && let Some(inner) = weak.upgrade()
                        && inner.context.overlay.kind() == crate::frame::overlay::OverlayKind::None
                    {
                        inner.go_back(false);
                    }
                })
                .detach();
        }
        for (region, pane_kind) in [
            (inner.sidebar.clone(), Pane::Sidebar),
            (inner.pane.item.clone(), Pane::Content),
        ] {
            let watch = PointHandler::new(&region);
            watch.accepted_devices.set(DeviceSet::ALL);
            let weak = Rc::downgrade(&inner);
            watch
                .released
                .connect(move |_| {
                    if let Some(inner) = weak.upgrade() {
                        inner.pointer_focus(pane_kind);
                    }
                })
                .detach();
        }
        // The focus decides the keyboard region, is remembered per page, and keyboard focus scrolls into view
        // (DMS `SettingsPaneNavigation.onFocusedItemChanged`).
        if let Some(window) = root.window() {
            let weak = Rc::downgrade(&inner);
            root.scope().effect(move || {
                let focused = window.active_focus_item();
                let keyboard = parts::focus_visible().get();
                if let (Some(inner), Some(focused)) = (weak.upgrade(), focused) {
                    hypertk::untracked(|| inner.focus_changed(&focused, keyboard));
                }
            });
        }
        // Failed writes, notices about when a write applies and refused compositor requests in the snackbar.
        {
            let overlay = Rc::downgrade(&context.overlay);
            let subscription = context.store.errors().connect(move |error| {
                if let Some(overlay) = overlay.upgrade() {
                    overlay.snackbar(&error.to_string());
                }
            });
            root.scope().on_drop(move || drop(subscription));
        }
        {
            let overlay = Rc::downgrade(&context.overlay);
            let subscription = context.store.notices().connect(move |text| {
                if let Some(overlay) = overlay.upgrade() {
                    overlay.snackbar(text);
                }
            });
            root.scope().on_drop(move || drop(subscription));
        }
        {
            let overlay = Rc::downgrade(&context.overlay);
            let subscription = context.compositor.errors().connect(move |text| {
                if let Some(overlay) = overlay.upgrade() {
                    overlay.snackbar(text);
                }
            });
            root.scope().on_drop(move || drop(subscription));
        }
        root.add_child(context.overlay.item());
        context.overlay.item().anchors().fill(Some(&root));
        let first = inner.current.get_untracked();
        inner.show(&first, false);
        SettingsView { inner }
    }

    /// The root item.
    pub fn item(&self) -> &Item {
        &self.inner.root
    }

    /// Opens a target (docs/SETTINGS.md section 4.3), pushing the current page on the history. An unknown target
    /// keeps the page and the snackbar says `No page or key TARGET` (section 12.1), also when the window was
    /// already open.
    pub fn open_target(&self, target: &str) -> Result<(), String> {
        let result = self.inner.open_target(target);
        if let Err(message) = &result {
            self.inner.context.overlay.snackbar(&capitalised(message));
        }
        result
    }

    /// Puts text into the search field (`""` ends the search).
    pub fn search(&self, text: &str) {
        self.inner.search_input.text.set(text.to_owned());
        if !text.is_empty() {
            self.inner.search_input.force_active_focus();
        }
    }

    /// The current page id (a category id for a hub).
    pub fn current_page(&self) -> String {
        self.inner.current.get_untracked()
    }

    /// DMS's back (docs/SETTINGS.md section 12.1).
    pub fn back(&self) -> bool {
        self.inner.back()
    }

    /// The page history (ids).
    pub fn history(&self) -> Vec<String> {
        self.inner.history.borrow().clone()
    }

    /// The layout report (docs/SETTINGS.md section 12.3).
    pub fn layout_report(&self) -> String {
        self.inner.layout_report().to_string()
    }

    /// The report as JSON (tests).
    pub fn report(&self) -> Value {
        self.inner.layout_report()
    }

    /// The page view of an id (tests).
    pub fn page_view(&self, id: &str) -> Option<Rc<PageView>> {
        match self.inner.views.borrow().get(id) {
            Some(View::Page(view)) => Some(view.clone()),
            _ => None,
        }
    }

    /// The sidebar entry of a category (tests click it).
    pub fn category_item(&self, id: &str) -> Option<Item> {
        self.inner
            .categories
            .borrow()
            .iter()
            .find(|entry| entry.id == id)
            .map(|entry| entry.item.clone())
    }

    /// The corner radii (top left, top right, bottom right, bottom left) of a category's sidebar row (tests).
    pub fn category_corners(&self, id: &str) -> Option<[f32; 4]> {
        let categories = self.inner.categories.borrow();
        let row = categories
            .iter()
            .find(|entry| entry.id == id)?
            .row
            .as_ref()?;
        Some([
            row.top_left_radius.get_untracked(),
            row.top_right_radius.get_untracked(),
            row.bottom_right_radius.get_untracked(),
            row.bottom_left_radius.get_untracked(),
        ])
    }

    /// Whether the window is compact.
    pub fn compact(&self) -> bool {
        self.inner.compact.get_untracked()
    }

    /// The compact sidebar's menu state.
    pub fn menu_visible(&self) -> Prop<bool> {
        self.inner.menu_visible.clone()
    }

    /// The search field's input (tests).
    pub fn search_input(&self) -> &TextInput {
        &self.inner.search_input
    }

    /// The keyboard region.
    pub fn pane(&self) -> Pane {
        self.inner.pane_state.get_untracked()
    }

    /// Whether the current page settled (DMS's `presented`).
    pub fn presented(&self) -> bool {
        self.inner.presented.get_untracked()
    }

    /// Whether the page spinner shows.
    pub fn spinner_visible(&self) -> bool {
        self.inner.spinner.visible.get_untracked()
    }

    /// The parked focus of the content (tests).
    pub fn focus_anchor(&self) -> &Item {
        &self.inner.focus_anchor
    }

    /// The sidebar's list (tests: its viewport and scroll position).
    pub fn sidebar_list(&self) -> &Flickable {
        &self.inner.sidebar_flick
    }

    /// The sidebar's item (tests click its background).
    pub fn sidebar_item(&self) -> &Item {
        &self.inner.sidebar
    }

    /// The scrollbar of a view once shown, or of the sidebar for `"sidebar"` (tests).
    pub fn scrollbar_thumb(&self, id: &str) -> Option<Item> {
        if id == "sidebar" {
            return self
                .inner
                .sidebar_scrollbar
                .borrow()
                .as_ref()
                .map(|bar| bar.thumb().item.clone());
        }
        self.inner
            .scrollbars
            .borrow()
            .get(id)
            .map(|bar| bar.thumb().item.clone())
    }

    /// A category's badge: its colour, its glyph's colour, whether the glyph is filled (tests).
    pub fn category_badge(&self, id: &str) -> Option<(Color, Color, bool)> {
        self.inner
            .categories
            .borrow()
            .iter()
            .find(|entry| entry.id == id)
            .and_then(|entry| entry.badge.as_ref())
            .map(|(badge, glyph)| {
                (
                    badge.color.get_untracked(),
                    glyph.color.get_untracked(),
                    glyph.filled.get_untracked(),
                )
            })
    }

    /// The category the keys highlight from the search field.
    pub fn highlight(&self) -> Option<&'static str> {
        self.inner.highlight.get_untracked()
    }

    /// The avatar's picture (`None`: the initial or the glyph shows).
    pub fn avatar_picture(&self) -> Option<PathBuf> {
        self.inner.avatar_picture.get_untracked()
    }

    /// The selected search result's position.
    pub fn result_selected(&self) -> usize {
        self.inner.result_selected.get_untracked()
    }

    /// The search results' rows (tests).
    pub fn result_items(&self) -> Vec<Item> {
        self.inner
            .results
            .borrow()
            .iter()
            .map(|entry| entry.item.clone())
            .collect()
    }
}

impl Drop for SettingsView {
    /// Closing the window destroys the view: its pages' items with their controls (the kit's controls live in
    /// their items' scopes) and the page connections they hold; transitions and watches stop (docs/SETTINGS.md
    /// section 1). The overlay's item leaves first (it belongs to the page context).
    fn drop(&mut self) {
        let inner = &self.inner;
        if let Some(watch) = inner.settle.borrow_mut().take() {
            watch.stop();
        }
        if let Some(delay) = inner.spinner_delay.borrow_mut().take() {
            delay.stop();
        }
        for transition in inner.transitions.borrow_mut().drain(..) {
            transition.stop();
        }
        inner.subscriptions.borrow_mut().clear();
        inner.accounts.borrow_mut().take();
        inner.context.overlay.dismiss();
        inner.context.overlay.item().set_parent(None);
        let views: Vec<View> = inner
            .views
            .borrow_mut()
            .drain()
            .map(|(_, view)| view)
            .collect();
        inner.scrollbars.borrow_mut().clear();
        inner.sidebar_scrollbar.borrow_mut().take();
        drop(views);
        inner.root.destroy();
    }
}

/// The hub a page belongs to: its category when that category has a hub (several pages) and the page is not the hub.
fn parent_hub(pages: &[PageSpec], id: &str) -> Option<&'static str> {
    let page = pages.iter().find(|page| page.id == id)?;
    if page.id == page.category {
        return None;
    }
    let category = registry::category(page.category)?;
    (pages
        .iter()
        .filter(|page| page.category == category.id)
        .count()
        > 1)
    .then_some(category.id)
}

impl Inner {
    /// The categories with shown pages, in order.
    fn shown_categories(&self) -> Vec<&'static registry::Category> {
        CATEGORIES
            .iter()
            .filter(|category| self.pages.iter().any(|page| page.category == category.id))
            .collect()
    }

    /// The sidebar's category entries (DMS `SettingsSidebarItem`), grouped with 8 dp between groups: the badge in
    /// the group's accent (DMS's `SettingsTabs.accentFor`) with the glyph filled while active, the title and hint
    /// wrapping, the row `max(56, text + 16)` dp high, the keys' highlight as a hover layer.
    fn build_categories(&self) {
        let parts = &self.parts;
        let shown = self.shown_categories();
        let mut previous: Option<(Item, u8)> = None;
        let mut entries = Vec::new();
        let groups: Vec<u8> = {
            let mut groups: Vec<u8> = shown.iter().map(|category| category.group).collect();
            groups.dedup();
            groups
        };
        for (index, category) in shown.iter().enumerate() {
            let first_in_group = previous
                .as_ref()
                .is_none_or(|(_, group)| *group != category.group);
            let last_in_group = shown
                .get(index + 1)
                .is_none_or(|next| next.group != category.group);
            let row = Rectangle::new();
            self.category_list.add_child(&row);
            row.set_debug_name(category.id);
            let active = {
                let (current, pages, id) = (self.current.clone(), self.pages.clone(), category.id);
                Memo::new(move || {
                    let current = current.get();
                    current == id
                        || pages
                            .iter()
                            .any(|page| page.id == current && page.category == id)
                })
            };
            {
                let (active, selected, normal) = (
                    active.clone(),
                    self.context.theme.surface(Surface::Selected),
                    self.context.theme.surface(Surface::Row),
                );
                row.color.bind(move || {
                    if active.get() {
                        selected.get()
                    } else {
                        normal.get()
                    }
                });
            }
            let (outer, inner_radius) = (
                parts.group_outer(&row.width, &row.height),
                parts.group_inner(&row.width, &row.height),
            );
            // The corners are the item's place in its group, active or not: the outer radius on the group's outer
            // side, the small one inside, so a lone item is rounded all round and the active highlight is no pill.
            let corner_of = |round: bool| {
                let (outer, inner_radius) = (outer.clone(), inner_radius.clone());
                Memo::new(move || {
                    if round {
                        outer.get()
                    } else {
                        inner_radius.get()
                    }
                })
            };
            let (top, bottom) = (corner_of(first_in_group), corner_of(last_in_group));
            for (corner, radius) in [
                (&row.top_left_radius, &top),
                (&row.top_right_radius, &top),
                (&row.bottom_left_radius, &bottom),
                (&row.bottom_right_radius, &bottom),
            ] {
                let radius = radius.clone();
                corner.bind(move || radius.get());
            }
            {
                let width = self.category_list.width.clone();
                row.width.bind(move || width.get());
            }
            match &previous {
                Some((above, group)) => {
                    let gap = if *group == category.group {
                        parts.px(style::GROUP_GAP)
                    } else {
                        parts.px(style::SIDEBAR_GROUP_GAP)
                    };
                    let (y, height) = (above.y.clone(), above.height.clone());
                    row.y.bind(move || y.get() + height.get() + gap.get());
                }
                None => row.y.set(0.0),
            }
            let interaction = clickable(&row, None);
            // The state layer and the focus ring with the row's own corners.
            let highlighted = {
                let (highlight, id) = (self.highlight.clone(), category.id);
                Memo::new(move || highlight.get() == Some(id))
            };
            let layer = Rectangle::new();
            row.add_child(&layer);
            layer.anchors().fill(Some(&row));
            {
                let (color, hovered, pressed, focused, highlighted) = (
                    self.context.theme.color(roles::ON_SURFACE),
                    interaction.hovered.clone(),
                    interaction.pressed.clone(),
                    interaction.focused.clone(),
                    highlighted.clone(),
                );
                layer.color.bind(move || {
                    let alpha = if pressed.get() {
                        style::STATE_PRESS
                    } else if focused.get() {
                        style::STATE_FOCUS
                    } else if hovered.get() || highlighted.get() {
                        style::STATE_HOVER
                    } else {
                        0.0
                    };
                    Theme::with_alpha(color.get(), alpha)
                });
            }
            let ring_inset = parts.px(1.0);
            for (target, radius) in [
                (&layer.top_left_radius, &top),
                (&layer.top_right_radius, &top),
                (&layer.bottom_left_radius, &bottom),
                (&layer.bottom_right_radius, &bottom),
            ] {
                let radius = radius.clone();
                target.bind(move || radius.get());
            }
            for (target, radius) in [
                (&interaction.ring.top_left_radius, &top),
                (&interaction.ring.top_right_radius, &top),
                (&interaction.ring.bottom_left_radius, &bottom),
                (&interaction.ring.bottom_right_radius, &bottom),
            ] {
                let (radius, inset) = (radius.clone(), ring_inset.clone());
                target.bind(move || (radius.get() - inset.get()).max(0.0));
            }
            // The badge (36 dp, round) in the group's accent, with its glyph (filled while active).
            let group_index = groups
                .iter()
                .position(|group| *group == category.group)
                .unwrap_or(0);
            let (container, content) = group_accent(&self.context.theme, group_index);
            let badge = Rectangle::new();
            row.add_child(&badge);
            parts.bind_px(&badge.width, style::NAV_ICON_SIZE);
            parts.bind_px(&badge.height, style::NAV_ICON_SIZE);
            {
                let height = badge.height.clone();
                badge.radius.bind(move || height.get() / 2.0);
            }
            badge.color.bind(move || container.get());
            badge.anchors().vertical_center(Some(row.vertical_center()));
            {
                let pad = parts.px(style::SPACING_L);
                badge.x.bind(move || pad.get());
            }
            let glyph = parts.style.icon(category.icon, style::ICON_SIZE_MEDIUM);
            badge.add_child(&glyph);
            glyph.anchors().center_in(Some(&badge));
            glyph.color.bind(move || content.get());
            {
                let active = active.clone();
                glyph.filled.bind(move || active.get());
            }
            let title = parts.text(style::BODY_MEDIUM, roles::ON_SURFACE, category.title);
            let hint = parts.text(style::BODY_SMALL, roles::ON_SURFACE_VARIANT, category.hint);
            for (text, role, selected_role) in [
                (&title, roles::ON_SURFACE, roles::ON_SECONDARY_CONTAINER),
                (
                    &hint,
                    roles::ON_SURFACE_VARIANT,
                    roles::ON_SECONDARY_CONTAINER,
                ),
            ] {
                row.add_child(text);
                text.wrap_mode.set(Wrap::Word);
                text.horizontal_alignment.set(HAlign::Left);
                let (active, normal, selected) = (
                    active.clone(),
                    self.context.theme.color(role),
                    self.context.theme.color(selected_role),
                );
                text.color.bind(move || {
                    if active.get() {
                        selected.get()
                    } else {
                        normal.get()
                    }
                });
                let x = parts.px(style::SPACING_L + style::NAV_ICON_SIZE + style::SPACING_M);
                {
                    let x = x.clone();
                    text.x.bind(move || x.get());
                }
                let (width, pad) = (row.width.clone(), parts.px(style::SPACING_L));
                text.width
                    .bind(move || (width.get() - x.get() - pad.get()).max(0.0));
            }
            // `height: max(navItemMinHeight, textColumn.implicitHeight + spacingS × 2)`.
            let block = {
                let (title_height, hint_height, gap) = (
                    title.height.clone(),
                    hint.height.clone(),
                    parts.px(style::SPACING_XXS),
                );
                Memo::new(move || title_height.get() + gap.get() + hint_height.get())
            };
            {
                let (block, min, pad) = (
                    block.clone(),
                    parts.px(style::NAV_ITEM_MIN_HEIGHT),
                    parts.px(style::SPACING_S),
                );
                row.height
                    .bind(move || (block.get() + 2.0 * pad.get()).max(min.get()));
            }
            {
                let (height, block) = (row.height.clone(), block.clone());
                title
                    .y
                    .bind(move || ((height.get() - block.get()) / 2.0).round());
            }
            {
                let (y, height, gap) = (
                    title.y.clone(),
                    title.height.clone(),
                    parts.px(style::SPACING_XXS),
                );
                hint.y.bind(move || y.get() + height.get() + gap.get());
            }
            {
                let (weak, id) = (self.this.clone(), category.id);
                interaction
                    .clicked
                    .connect(move |()| {
                        if let Some(inner) = weak.upgrade() {
                            inner.menu_visible.set(false);
                            inner.highlight.set(None);
                            inner
                                .keyboard_navigation
                                .set(parts::focus_visible().get_untracked());
                            inner.show(id, true);
                        }
                    })
                    .detach();
            }
            let accessible = row.accessible();
            accessible.role.set(Role::Tab);
            accessible.name.set(category.title.to_owned());
            accessible.description.set(category.hint.to_owned());
            accessible
                .states
                .bind(move || crate::controls::parts::checked_states(active.get()));
            entries.push(Entry {
                item: row.item.clone(),
                id: category.id.to_owned(),
                title: category.title.to_owned(),
                result: None,
                badge: Some((badge.clone(), glyph.clone())),
                row: Some(row.clone()),
            });
            previous = Some((row.item.clone(), category.group));
        }
        if let Some((last, _)) = &previous {
            let (y, height, pad) = (
                last.y.clone(),
                last.height.clone(),
                parts.px(style::SPACING_M),
            );
            self.category_list
                .implicit_height
                .bind(move || y.get() + height.get() + pad.get());
        }
        *self.categories.borrow_mut() = entries;
        self.sync_flick_height();
    }

    /// The sidebar's content height: the list that shows.
    fn sync_flick_height(&self) {
        let (categories, results, text) = (
            self.category_list.height.clone(),
            self.results_list.implicit_height.clone(),
            self.search_input.text.clone(),
        );
        self.sidebar_flick.content_height.bind(move || {
            if text.get().trim().is_empty() {
                categories.get()
            } else {
                results.get()
            }
        });
    }

    /// The search results (DMS's sidebar: they replace the categories; the first is selected).
    fn rebuild_results(&self, text: &str) {
        for entry in self.results.borrow_mut().drain(..) {
            entry.item.destroy();
        }
        self.result_selected.set(0);
        let results = self.index.search(text, MAX_RESULTS);
        self.no_matches
            .visible
            .set(!text.trim().is_empty() && results.is_empty());
        let parts = &self.parts;
        let height = parts.px(style::LIST_ITEM_TWO_LINE_HEIGHT - style::SPACING_S);
        let gap = parts.px(style::GROUP_GAP);
        let count = results.len();
        let mut entries = Vec::new();
        for (index, result) in results.into_iter().enumerate() {
            let row = Rectangle::new();
            self.results_list.add_child(&row);
            {
                let (selected, sel, normal) = (
                    self.result_selected.clone(),
                    self.context.theme.surface(Surface::Selected),
                    self.context.theme.surface(Surface::Row),
                );
                row.color.bind(move || {
                    if selected.get() == index {
                        sel.get()
                    } else {
                        normal.get()
                    }
                });
            }
            let (outer, inner_radius) = (
                parts.group_outer(&row.width, &row.height),
                parts.group_inner(&row.width, &row.height),
            );
            for (corner, round) in [
                (&row.top_left_radius, index == 0),
                (&row.top_right_radius, index == 0),
                (&row.bottom_left_radius, index + 1 == count),
                (&row.bottom_right_radius, index + 1 == count),
            ] {
                let (outer, inner_radius) = (outer.clone(), inner_radius.clone());
                corner.bind(move || {
                    if round {
                        outer.get()
                    } else {
                        inner_radius.get()
                    }
                });
            }
            {
                let width = self.results_list.width.clone();
                row.width.bind(move || width.get());
            }
            {
                let height = height.clone();
                row.height.bind(move || height.get());
            }
            {
                let (height, gap) = (height.clone(), gap.clone());
                row.y
                    .bind(move || (height.get() + gap.get()) * index as f32);
            }
            let interaction = clickable(&row, None);
            parts.state_layer_rect(&row, roles::ON_SURFACE, &interaction);
            let icon = parts.style.icon(result.icon, style::ICON_SIZE);
            row.add_child(&icon);
            parts.bind_color(
                &icon.color,
                if matches!(result.target, Target::Absent { .. }) {
                    roles::ON_SURFACE_VARIANT
                } else {
                    roles::PRIMARY
                },
                None,
            );
            icon.anchors().vertical_center(Some(row.vertical_center()));
            {
                let pad = parts.px(style::SPACING_L);
                icon.x.bind(move || pad.get());
            }
            let title = parts.text(style::BODY_MEDIUM, roles::ON_SURFACE, &result.title);
            let context = parts.text(
                style::BODY_SMALL,
                roles::ON_SURFACE_VARIANT,
                &result.context,
            );
            for text in [&title, &context] {
                row.add_child(text);
                text.elide.set(Elide::End);
                let x = parts.px(style::SPACING_L * 2.0 + style::ICON_SIZE);
                {
                    let x = x.clone();
                    text.x.bind(move || x.get());
                }
                let (width, pad) = (row.width.clone(), parts.px(style::SPACING_L));
                text.width
                    .bind(move || (width.get() - x.get() - pad.get()).max(0.0));
            }
            {
                let (height, a, b) = (
                    row.height.clone(),
                    title.height.clone(),
                    context.height.clone(),
                );
                title
                    .y
                    .bind(move || ((height.get() - a.get() - b.get()) / 2.0).round());
            }
            {
                let (y, height) = (title.y.clone(), title.height.clone());
                context.y.bind(move || y.get() + height.get());
            }
            {
                let (weak, result) = (self.this.clone(), result.clone());
                interaction
                    .clicked
                    .connect(move |()| {
                        if let Some(inner) = weak.upgrade() {
                            inner.result_selected.set(index);
                            inner.open_result(&result);
                        }
                    })
                    .detach();
            }
            let accessible = row.accessible();
            accessible.role.set(Role::ListItem);
            accessible.name.set(result.title.clone());
            accessible.description.set(result.context.clone());
            entries.push(Entry {
                item: row.item.clone(),
                id: result.title.clone(),
                title: result.title.clone(),
                result: Some(result),
                badge: None,
                row: None,
            });
        }
        {
            let (height, gap, pad) = (
                height.clone(),
                gap.clone(),
                parts.px(style::SPACING_XL * 2.0),
            );
            let none = count == 0;
            self.results_list.implicit_height.bind(move || {
                if none {
                    pad.get()
                } else {
                    (height.get() + gap.get()) * count as f32
                }
            });
        }
        *self.results.borrow_mut() = entries;
    }

    /// Opens a search result (an absent panel answers in the snackbar).
    fn open_result(&self, result: &SearchResult) {
        self.menu_visible.set(false);
        match &result.target {
            Target::Category { category } => self.show(category, true),
            Target::Page { page } => self.show(page, true),
            Target::Row { page, row } => {
                self.show(page, true);
                self.reveal(page, row);
            }
            Target::Absent { reason } => self.context.overlay.snackbar(reason),
        }
    }

    /// Opens a target (docs/SETTINGS.md section 4.3).
    fn open_target(&self, target: &str) -> Result<(), String> {
        match registry::resolve_target(&self.pages, self.context.store.model(), target) {
            Some(Resolved::Category(id) | Resolved::Page(id)) => {
                self.show(id, true);
                Ok(())
            }
            Some(Resolved::Row { page, row }) => {
                self.show(page, true);
                self.reveal(page, &row);
                Ok(())
            }
            None => Err(format!("no page or key {target}")),
        }
    }

    /// Scrolls to and highlights a row of a page.
    fn reveal(&self, page: &str, row: &str) {
        let animations = self.context.style.animations.get_untracked();
        if let Some(View::Page(view)) = self.views.borrow().get(page) {
            view.reveal(row, animations);
        }
    }

    /// Shows a page or hub; `push`: the current one goes on the history (a push transition, else a pop).
    fn show(&self, id: &str, push: bool) {
        let previous = self.current.get_untracked();
        if previous != id && push && self.views.borrow().contains_key(&previous) {
            self.history.borrow_mut().push(previous.clone());
            self.history_len.set(self.history.borrow().len());
        }
        self.ensure_view(id);
        self.current.set(id.to_owned());
        self.title.set(self.title_of(id));
        let animations = self.context.style.animations.get_untracked();
        let views = self.views.borrow();
        for (view_id, view) in views.iter() {
            let item = view.item();
            if view_id == id {
                item.visible.set(true);
            } else if view_id == &previous && animations && item.visible.get_untracked() {
                self.exit(&item, push);
            } else {
                item.visible.set(false);
            }
        }
        if previous != id
            && let Some(view) = views.get(id)
        {
            self.enter(&view.item(), push);
        }
        drop(views);
        if previous != id {
            self.settle_page();
        }
    }

    /// The title of a page or hub.
    fn title_of(&self, id: &str) -> String {
        self.pages
            .iter()
            .find(|page| page.id == id)
            .map(|page| page.title.to_owned())
            .or_else(|| registry::category(id).map(|category| category.title.to_owned()))
            .unwrap_or_default()
    }

    /// A transition on the window's clock, kept while it runs.
    fn run(&self, sequence: SequentialAnimation) {
        if let Some(window) = self.root.window() {
            sequence.set_clock(window.clock());
        }
        sequence.start();
        let mut transitions = self.transitions.borrow_mut();
        transitions.retain(|running| running.running().get_untracked());
        transitions.push(sequence);
    }

    /// DMS's `PageExit`: the leaving page slides 24 dp against the navigation and fades out in 150 ms, then hides.
    fn exit(&self, item: &Item, push: bool) {
        let offset = self.parts.style.px_now(style::PAGE_OFFSET) * if push { -1.0 } else { 1.0 };
        let slide = PropertyAnimation::new(
            &item.x,
            Anim::duration_ms(style::EXIT_MS).easing(bezier(style::CURVE_STANDARD)),
        );
        slide.set_to(offset);
        let fade = PropertyAnimation::new(
            &item.opacity,
            Anim::duration_ms(style::EXIT_MS).easing(bezier(style::CURVE_EFFECTS)),
        );
        fade.set_to(0.0);
        let parallel = hypertk::ParallelAnimation::new();
        parallel.add(slide);
        parallel.add(fade);
        let sequence = SequentialAnimation::new();
        sequence.add(parallel);
        {
            let (weak, view_item) = (self.this.clone(), item.downgrade());
            sequence.add(ScriptAction::new(move || {
                let (Some(inner), Some(item)) = (weak.upgrade(), view_item.upgrade()) else {
                    return;
                };
                let current = inner.current.get_untracked();
                let still_current = inner
                    .views
                    .borrow()
                    .get(&current)
                    .is_some_and(|view| view.item() == item);
                if !still_current {
                    item.visible.set(false);
                    item.x.set(0.0);
                    item.opacity.set(1.0);
                }
            }));
        }
        self.run(sequence);
    }

    /// DMS's `PageEnter`: after the exit's 150 ms the page slides from 24 dp in the navigation's direction (350 ms)
    /// and fades in (200 ms); immediate without animations.
    fn enter(&self, item: &Item, forward: bool) {
        let offset = self.parts.style.px_now(style::PAGE_OFFSET) * if forward { 1.0 } else { -1.0 };
        item.y.set(0.0);
        if !self.context.style.animations.get_untracked() {
            item.opacity.set(1.0);
            item.x.set(0.0);
            return;
        }
        item.opacity.set(0.0);
        item.x.set(offset);
        let fade = PropertyAnimation::new(
            &item.opacity,
            Anim::duration_ms(style::FADE_MS).easing(bezier(style::CURVE_EFFECTS)),
        );
        fade.set_to(1.0);
        let slide = PropertyAnimation::new(
            &item.x,
            Anim::duration_ms(style::TRANSITION_MS).easing(bezier(style::CURVE_STANDARD)),
        );
        slide.set_to(0.0);
        let sequence = SequentialAnimation::new();
        sequence.add(PauseAnimation::new(Duration::from_millis(style::EXIT_MS)));
        let parallel = hypertk::ParallelAnimation::new();
        parallel.add(fade);
        parallel.add(slide);
        sequence.add(parallel);
        self.run(sequence);
    }

    /// DMS's settle watch: the page is presented once its content height held for two frames, or after 250 ms;
    /// the spinner shows when it has not settled after 500 ms. Once presented a keyboard navigation focuses the page.
    fn settle_page(&self) {
        if let Some(old) = self.settle.borrow_mut().take() {
            old.stop();
        }
        if let Some(old) = self.spinner_delay.borrow_mut().take() {
            old.stop();
        }
        self.spinner.visible.set(false);
        let Some(window) = self.root.window() else {
            self.presented.set(true);
            return;
        };
        self.presented.set(false);
        let watch = FrameAnimation::new();
        watch.set_clock(window.clock());
        let last = Cell::new(f32::NAN);
        let stable = Cell::new(0u32);
        {
            let weak = self.this.clone();
            let handle = watch.clone();
            watch
                .triggered
                .connect(move |tick| {
                    let Some(inner) = weak.upgrade() else {
                        handle.stop();
                        return;
                    };
                    let current = inner.current.get_untracked();
                    let height = inner
                        .views
                        .borrow()
                        .get(&current)
                        .map_or(0.0, View::content_height);
                    if (height - last.get()).abs() < 0.5 {
                        stable.set(stable.get() + 1);
                    } else {
                        last.set(height);
                        stable.set(0);
                    }
                    if stable.get() < style::PAGE_SETTLE_FRAMES
                        && tick.elapsed < Duration::from_millis(style::PAGE_SETTLE_DEADLINE_MS)
                    {
                        return;
                    }
                    handle.stop();
                    inner.presented.set(true);
                    inner.spinner.visible.set(false);
                    inner.page_presented();
                })
                .detach();
        }
        watch.start();
        *self.settle.borrow_mut() = Some(watch);
        let delay = SequentialAnimation::new();
        delay.add(PauseAnimation::new(Duration::from_millis(
            style::PAGE_SPINNER_DELAY_MS,
        )));
        {
            let weak = self.this.clone();
            delay.add(ScriptAction::new(move || {
                if let Some(inner) = weak.upgrade() {
                    inner.spinner.visible.set(!inner.presented.get_untracked());
                }
            }));
        }
        delay.set_clock(window.clock());
        delay.start();
        *self.spinner_delay.borrow_mut() = Some(delay);
    }

    /// The page settled: a keyboard navigation focuses it (DMS's `_focusPage`), a pointer one parks the focus.
    fn page_presented(&self) {
        if self.pane_state.get_untracked() == Pane::Sidebar && !self.keyboard_navigation.get() {
            return;
        }
        let keyboard = self.keyboard_navigation.get();
        if keyboard {
            self.focus_page(true);
        }
    }

    /// The view of an id, created on first use (with its scrollbar).
    fn ensure_view(&self, id: &str) {
        if self.views.borrow().contains_key(id) {
            return;
        }
        let view = if let Some(spec) = self.pages.iter().find(|page| page.id == id) {
            View::Page(PageView::new(&self.context, spec))
        } else if registry::category(id).is_some() {
            View::Hub(HubView::new(self, id))
        } else {
            return;
        };
        let item = view.item();
        self.page_host.add_child(&item);
        {
            let width = self.page_host.width.clone();
            item.width.bind(move || width.get());
        }
        {
            let height = self.page_host.height.clone();
            item.height.bind(move || height.get());
        }
        if let View::Page(page) = &view {
            let compact = self.compact.clone();
            page.compact().bind(move || compact.get());
        }
        let flickable = view.flickable();
        let host = flickable.parent().unwrap_or_else(|| item.clone());
        self.scrollbars.borrow_mut().insert(
            id.to_owned(),
            Scrollbar::attach(
                &self.parts,
                &flickable,
                &host,
                self.context.style.animations.get_untracked(),
            ),
        );
        self.views.borrow_mut().insert(id.to_owned(), view);
    }

    /// The focus moved (DMS `SettingsPaneNavigation.onFocusedItemChanged`): its pane becomes the keyboard region,
    /// the item is remembered (the sidebar's, or the page's), and keyboard focus scrolls into view. Focus in a
    /// dialog or menu changes nothing.
    fn focus_changed(&self, focused: &Item, keyboard: bool) {
        if contains(self.context.overlay.item(), focused) {
            return;
        }
        if contains(&self.sidebar, focused) {
            self.pane_state.set(Pane::Sidebar);
            if *focused != self.sidebar {
                *self.sidebar_focus.borrow_mut() = Some(focused.downgrade());
                if keyboard && contains(&self.sidebar_flick.content_item, focused) {
                    scrollbar::ensure_visible(&self.sidebar_flick, focused);
                }
            }
            return;
        }
        if !contains(&self.pane, focused) {
            return;
        }
        self.pane_state.set(Pane::Content);
        let current = self.current.get_untracked();
        let views = self.views.borrow();
        let Some(view) = views.get(&current) else {
            return;
        };
        let page = view.item();
        if *focused != page && *focused != self.focus_anchor && contains(&page, focused) {
            self.remembered
                .borrow_mut()
                .insert(current.clone(), focused.downgrade());
            let flickable = view.flickable();
            if keyboard && contains(&flickable.content_item, focused) {
                scrollbar::reveal(
                    &flickable,
                    focused,
                    self.parts.style.px_now(style::SPACING_L),
                );
            }
        }
    }

    /// The page's remembered focus while it is still a visible, enabled item of the page.
    fn remembered_focus(&self, page: &Item) -> Option<Item> {
        let current = self.current.get_untracked();
        let item = self.remembered.borrow().get(&current)?.upgrade()?;
        (!item.is_destroyed()
            && item.effective_visible()
            && item.effective_enabled()
            && contains(page, &item))
        .then_some(item)
    }

    /// Focuses the page (DMS `SettingsContent._focusPage`): with `keyboard` its remembered control, else its first
    /// control in view, else the page; without it the focus is parked (nothing highlighted).
    fn focus_page(&self, keyboard: bool) {
        self.pane_state.set(Pane::Content);
        if self.compact.get_untracked() {
            self.menu_visible.set(false);
        }
        self.keyboard_navigation.set(keyboard);
        if keyboard {
            parts::focus_visible().set(true);
        }
        let current = self.current.get_untracked();
        let views = self.views.borrow();
        let Some(view) = views.get(&current) else {
            return;
        };
        let page = view.item();
        if !keyboard {
            let focused = self
                .root
                .window()
                .and_then(|window| window.active_focus_item());
            if !focused.is_some_and(|item| contains(&page, &item)) {
                self.focus_anchor.force_active_focus();
            }
            return;
        }
        if let Some(item) = self.remembered_focus(&page) {
            item.force_active_focus();
            let flickable = view.flickable();
            if contains(&flickable.content_item, &item) {
                scrollbar::reveal(&flickable, &item, self.parts.style.px_now(style::SPACING_L));
            }
            return;
        }
        let flickable = view.flickable();
        let margin = self.parts.style.px_now(style::SPACING_L);
        let target = focus_chain(&page).into_iter().find(|item| {
            !contains(&flickable.content_item, item)
                || scrollbar::in_viewport(&flickable, item, margin)
        });
        match target {
            Some(item) => item.force_active_focus(),
            None => page.force_active_focus(),
        }
    }

    /// Focuses the sidebar (DMS `focusSidebar`): its last focused item, else the active category (DMS's
    /// `focusNavigation`), else the search field; the compact window shows its menu.
    fn focus_sidebar(&self) {
        self.pane_state.set(Pane::Sidebar);
        parts::focus_visible().set(true);
        if self.compact.get_untracked() {
            self.menu_visible.set(true);
        }
        let remembered = self
            .sidebar_focus
            .borrow()
            .as_ref()
            .and_then(WeakItem::upgrade)
            .filter(|item| {
                !item.is_destroyed()
                    && item.effective_visible()
                    && item.effective_enabled()
                    && contains(&self.sidebar, item)
            });
        if let Some(item) = remembered {
            item.force_active_focus();
            if contains(&self.sidebar_flick.content_item, &item) {
                scrollbar::ensure_visible(&self.sidebar_flick, &item);
            }
            return;
        }
        let searching = !self.search_input.text.get_untracked().trim().is_empty();
        let current = self.current.get_untracked();
        let entry = (!searching)
            .then(|| {
                self.categories
                    .borrow()
                    .iter()
                    .find(|entry| self.category_is_active(entry.id.as_str(), &current))
                    .map(|entry| entry.item.clone())
            })
            .flatten();
        match entry {
            Some(item) => {
                item.force_active_focus();
                scrollbar::ensure_visible(&self.sidebar_flick, &item);
            }
            None => self.search_input.force_active_focus(),
        }
    }

    /// Ctrl+F: the search field (the compact window shows its menu).
    fn focus_search(&self) {
        self.pane_state.set(Pane::Sidebar);
        if self.compact.get_untracked() {
            self.menu_visible.set(true);
        }
        self.search_input.force_active_focus();
    }

    /// Whether a category is the current page's.
    fn category_is_active(&self, category: &str, current: &str) -> bool {
        category == current
            || self
                .pages
                .iter()
                .any(|page| page.id == current && page.category == category)
    }

    /// A pointer release in a pane (DMS's `pointerFocus`): it becomes the keyboard region; a click on its background
    /// moves the focus there without highlighting anything.
    fn pointer_focus(&self, pane: Pane) {
        if self.context.overlay.kind() != crate::frame::overlay::OverlayKind::None {
            return;
        }
        self.pane_state.set(pane);
        let Some(window) = self.root.window() else {
            return;
        };
        // While the window has no keyboard focus no item holds the active focus, also not a text field the press has
        // just focused: moving the focus now would take it from that field. The field gets the active focus when the
        // window gets the keyboard.
        if !window.active() {
            return;
        }
        let focused = window.active_focus_item();
        match pane {
            Pane::Sidebar => {
                if !focused.is_some_and(|item| contains(&self.sidebar, &item)) {
                    self.sidebar.force_active_focus();
                }
            }
            Pane::Content => {
                if !focused.is_some_and(|item| contains(&self.pane, &item)) {
                    self.focus_anchor.force_active_focus();
                }
            }
        }
    }

    /// DMS `SettingsSidebar.moveRowFocus`: Up and Down move to the previous or next control of the sidebar.
    fn move_sidebar_focus(&self, forward: bool) -> bool {
        let focused = self
            .root
            .window()
            .and_then(|window| window.active_focus_item());
        if focused.as_ref() == Some(&self.sidebar) {
            self.focus_sidebar();
            return true;
        }
        let chain = focus_chain(&self.sidebar);
        let Some(position) = focused
            .as_ref()
            .and_then(|focused| chain.iter().position(|item| item == focused))
        else {
            return false;
        };
        let target = if forward {
            chain.get(position + 1)
        } else {
            position.checked_sub(1).and_then(|at| chain.get(at))
        };
        let Some(target) = target else {
            return false;
        };
        self.highlight.set(None);
        target.force_active_focus();
        if contains(&self.sidebar_flick.content_item, target) {
            scrollbar::ensure_visible(&self.sidebar_flick, target);
        }
        true
    }

    /// DMS's back with the keyboard's or the pointer's reason (`goBack`): whether there was somewhere to go.
    fn go_back(&self, keyboard: bool) -> bool {
        let can = self.history_len.get_untracked() > 0
            || parent_hub(&self.pages, &self.current.get_untracked()).is_some()
            || (self.compact.get_untracked() && !self.menu_visible.get_untracked());
        if !can {
            return false;
        }
        if self.compact.get_untracked()
            && !self.menu_visible.get_untracked()
            && self.history_len.get_untracked() == 0
            && parent_hub(&self.pages, &self.current.get_untracked()).is_none()
        {
            self.menu_visible.set(true);
            return true;
        }
        self.keyboard_navigation.set(keyboard);
        let previous = self.history.borrow_mut().pop();
        if let Some(previous) = previous {
            self.history_len.set(self.history.borrow().len());
            self.show(&previous, false);
            return true;
        }
        if let Some(hub) = parent_hub(&self.pages, &self.current.get_untracked()) {
            self.show(hub, false);
            return true;
        }
        false
    }

    /// The content pane's keys (DMS `SettingsContent`'s `Keys.onPressed`); whether the key was used.
    fn content_key(&self, event: &hypertk::input::KeyEvent) -> bool {
        let modifiers = event.modifiers;
        let plain =
            !modifiers.ctrl() && !modifiers.alt() && !modifiers.shift() && !modifiers.logo();
        let back_key = if self.rtl {
            Keysym::RIGHT
        } else {
            Keysym::LEFT
        };
        let ours = (plain && matches!(event.keysym, Keysym::UP | Keysym::DOWN | Keysym::BACKSPACE))
            || (modifiers.alt() && event.keysym == back_key)
            || (plain && event.keysym == Keysym::ESCAPE);
        if !ours {
            return false;
        }
        if !is_press(event) {
            return matches!(event.keysym, Keysym::UP | Keysym::DOWN);
        }
        match event.keysym {
            Keysym::UP | Keysym::DOWN if plain => {
                self.move_page_focus(event.keysym == Keysym::DOWN)
            }
            Keysym::BACKSPACE => self.go_back(true),
            Keysym::ESCAPE => {
                let focused = self
                    .root
                    .window()
                    .and_then(|window| window.active_focus_item());
                let in_field = focused
                    .as_ref()
                    .is_some_and(|item| item.debug_name() == parts::TEXT_INPUT);
                if in_field {
                    let current = self.current.get_untracked();
                    if let Some(view) = self.views.borrow().get(&current) {
                        view.item().force_active_focus();
                    }
                } else if !self.back() {
                    self.focus_sidebar();
                }
                true
            }
            // Alt+back: back when there is somewhere to go, else the pane navigation's (to the sidebar).
            _ => self.go_back(true),
        }
    }

    /// DMS `SettingsContent._moveFocus`: the previous or next control of the page (from parked focus its
    /// remembered control); revealed.
    fn move_page_focus(&self, forward: bool) -> bool {
        let current = self.current.get_untracked();
        let views = self.views.borrow();
        let Some(view) = views.get(&current) else {
            return false;
        };
        let page = view.item();
        let focused = self
            .root
            .window()
            .and_then(|window| window.active_focus_item());
        let flickable = view.flickable();
        let margin = self.parts.style.px_now(style::SPACING_L);
        let reveal = |item: &Item| {
            if contains(&flickable.content_item, item) {
                scrollbar::reveal(&flickable, item, margin);
            }
        };
        let parked = focused.as_ref() == Some(&self.focus_anchor);
        if parked && let Some(item) = self.remembered_focus(&page) {
            item.force_active_focus();
            reveal(&item);
            return true;
        }
        if !parked && !focused.as_ref().is_some_and(|item| contains(&page, item)) {
            return false;
        }
        let chain = focus_chain(&page);
        let position = focused
            .as_ref()
            .and_then(|focused| chain.iter().position(|item| item == focused));
        let target = match (position, forward) {
            (Some(at), true) => chain.get(at + 1),
            (Some(at), false) => at.checked_sub(1).and_then(|at| chain.get(at)),
            (None, true) => chain.first(),
            (None, false) => chain.last(),
        };
        let Some(target) = target else {
            return false;
        };
        target.force_active_focus();
        reveal(target);
        true
    }

    /// The search field's Up, Down and Tab (DMS's `navNext`/`navPrev`): the results' selection while searching
    /// (revealed), else the highlight over the categories.
    fn search_step(&self, delta: i32) {
        let searching = !self.search_input.text.get_untracked().trim().is_empty();
        if searching {
            let count = self.results.borrow().len();
            if count == 0 {
                return;
            }
            let at = self.result_selected.get_untracked() as i32 + delta;
            let at = at.clamp(0, count as i32 - 1) as usize;
            self.result_selected.set(at);
            let row = self
                .results
                .borrow()
                .get(at)
                .map(|entry| entry.item.clone());
            if let Some(row) = row {
                scrollbar::reveal(
                    &self.sidebar_flick,
                    &row,
                    self.parts.style.px_now(style::SPACING_S),
                );
            }
            return;
        }
        let ids: Vec<&'static str> = self
            .shown_categories()
            .into_iter()
            .map(|category| category.id)
            .collect();
        if ids.is_empty() {
            return;
        }
        let current = self.current.get_untracked();
        let position = self
            .highlight
            .get_untracked()
            .and_then(|id| ids.iter().position(|known| *known == id))
            .or_else(|| {
                ids.iter()
                    .position(|id| self.category_is_active(id, &current))
            })
            .unwrap_or(0) as i32;
        let next = (position + delta).rem_euclid(ids.len() as i32) as usize;
        self.highlight.set(Some(ids[next]));
        let row = self
            .categories
            .borrow()
            .iter()
            .find(|entry| entry.id == ids[next])
            .map(|entry| entry.item.clone());
        if let Some(row) = row {
            scrollbar::ensure_visible(&self.sidebar_flick, &row);
        }
    }

    /// Return in the search field (DMS's `navSelect`): the selected result, else the highlighted category, else the
    /// page's focus.
    fn search_select(&self) {
        let searching = !self.search_input.text.get_untracked().trim().is_empty();
        if searching {
            let index = self.result_selected.get_untracked();
            let result = self
                .results
                .borrow()
                .get(index)
                .and_then(|entry| entry.result.clone());
            if let Some(result) = result {
                self.keyboard_navigation.set(true);
                self.open_result(&result);
            }
            return;
        }
        match self.highlight.get_untracked() {
            Some(id) => {
                self.highlight.set(None);
                self.keyboard_navigation.set(true);
                self.menu_visible.set(false);
                self.show(id, true);
            }
            None => self.focus_page(true),
        }
    }

    /// Follows the user's picture (AccountsService's `IconFile`) for the avatar; none without the service.
    fn follow_avatar(&self) {
        let Some(user) = self.context.services.config().user.clone() else {
            return;
        };
        let services = self.context.services.clone();
        let weak = self.this.clone();
        self.context.services.spawn(async move {
            let Ok(bus) = services.system_bus().await else {
                return;
            };
            let Ok(accounts) =
                crate::pages::system::users::accounts::Accounts::connect(&bus, &user).await
            else {
                return;
            };
            let Some(inner) = weak.upgrade() else {
                return;
            };
            let picture = |icon: &str| {
                let path = PathBuf::from(icon);
                (!icon.is_empty() && path.is_file()).then_some(path)
            };
            inner
                .avatar_picture
                .set(picture(&accounts.record().icon_file));
            let follow = inner.avatar_picture.clone();
            let subscription =
                accounts.subscribe(move |record| follow.set(picture(&record.icon_file)));
            inner
                .subscriptions
                .borrow_mut()
                .push(hypertk::Subscription::new(move || drop(subscription)));
            *inner.accounts.borrow_mut() = Some(Rc::new(accounts));
        });
    }

    /// DMS's back: the overlay, the search, the history, the parent hub.
    fn back(&self) -> bool {
        if self.context.overlay.kind() != crate::frame::overlay::OverlayKind::None {
            self.context.overlay.close();
            return true;
        }
        if !self.search_input.text.get_untracked().is_empty() {
            self.search_input.text.set(String::new());
            return true;
        }
        if self.compact.get_untracked() && self.menu_visible.get_untracked() {
            self.menu_visible.set(false);
            return true;
        }
        let previous = self.history.borrow_mut().pop();
        if let Some(previous) = previous {
            self.history_len.set(self.history.borrow().len());
            self.show(&previous, false);
            return true;
        }
        if let Some(hub) = parent_hub(&self.pages, &self.current.get_untracked()) {
            self.show(hub, false);
            return true;
        }
        false
    }

    /// The layout report (docs/SETTINGS.md section 12.3).
    fn layout_report(&self) -> Value {
        let size = self.root.window_bounds();
        let current = self.current.get_untracked();
        let searching = !self.search_input.text.get_untracked().trim().is_empty();
        let sidebar: Vec<Value> = if searching {
            self.results
                .borrow()
                .iter()
                .filter_map(|entry| {
                    let result = entry.result.as_ref()?;
                    let (target, page, id) = match &result.target {
                        Target::Category { category } => {
                            ("category", (*category).to_owned(), (*category).to_owned())
                        }
                        Target::Page { page } => ("page", (*page).to_owned(), (*page).to_owned()),
                        Target::Row { page, row } => ("row", (*page).to_owned(), row.clone()),
                        Target::Absent { .. } => ("absent", String::new(), String::new()),
                    };
                    Some(json!({
                        "target": target,
                        "page": page,
                        "id": id,
                        "title": entry.title,
                        "rect": rect_json(entry.item.window_bounds()),
                    }))
                })
                .collect()
        } else {
            self.categories
                .borrow()
                .iter()
                .map(|entry| {
                    let active = entry.id == current
                        || self
                            .pages
                            .iter()
                            .any(|page| page.id == current && page.category == entry.id);
                    json!({
                        "id": entry.id,
                        "title": entry.title,
                        "rect": rect_json(entry.item.window_bounds()),
                        "active": active,
                    })
                })
                .collect()
        };
        let views = self.views.borrow();
        let (hub, rows): (Vec<Value>, Vec<Value>) = match views.get(&current) {
            Some(View::Hub(hub)) => (hub.report(), Vec::new()),
            Some(View::Page(page)) => (
                Vec::new(),
                page.visible_rows().iter().map(|row| row.report()).collect(),
            ),
            None => (Vec::new(), Vec::new()),
        };
        let overlay = &self.context.overlay;
        let unavailable = match views.get(&current) {
            Some(View::Page(page)) if !page.available() => page.unavailable_reason(),
            _ => None,
        };
        let focus = self
            .root
            .window()
            .and_then(|window| window.active_focus_item())
            .map(|item| item.debug_name());
        let avatar = self
            .search_field
            .children()
            .into_iter()
            .find(|child| child.debug_name() == "avatar")
            .filter(Item::effective_visible)
            .map(|item| rect_json(item.window_bounds()));
        let scrollbar = self.scrollbars.borrow().get(&current).map(Scrollbar::shown);
        json!({
            "width": size.width,
            "height": size.height,
            "dp": self.context.style.dp.get_untracked(),
            "compact": self.compact.get_untracked(),
            "menu_visible": self.menu_visible.get_untracked(),
            "page": current,
            "history": *self.history.borrow(),
            "search": self.search_input.text.get_untracked(),
            "search_field": rect_json(self.search_field.window_bounds()),
            "sidebar": sidebar,
            "sidebar_visible": self.sidebar.effective_visible(),
            "header": {
                "back": self.back_button.effective_visible().then(|| rect_json(self.back_button.window_bounds())),
                "menu": self.menu_button.effective_visible().then(|| rect_json(self.menu_button.window_bounds())),
                "title": self.title.get_untracked(),
            },
            "pane": rect_json(self.pane.window_bounds()),
            "hub": hub,
            "rows": rows,
            "overlay": overlay.kind().name(),
            "menu": if overlay.kind() == crate::frame::overlay::OverlayKind::Menu {
                overlay.entries().into_iter().map(|(label, rect)| json!({"label": label, "rect": rect_json(rect)})).collect::<Vec<_>>()
            } else {
                Vec::new()
            },
            "dialog_buttons": if overlay.kind() == crate::frame::overlay::OverlayKind::Dialog {
                overlay.entries().into_iter().map(|(label, rect)| json!({"label": label, "rect": rect_json(rect)})).collect::<Vec<_>>()
            } else {
                Vec::new()
            },
            "snackbar": overlay.snackbar_text(),
            "banner": self.banner.effective_visible().then(|| {
                self.context
                    .store
                    .banners()
                    .get_untracked()
                    .iter()
                    .map(|banner| banner.text.clone())
                    .collect::<Vec<_>>()
                    .join("\n")
            }),
            "unavailable": unavailable,
            "keyboard_pane": match self.pane_state.get_untracked() {
                Pane::Sidebar => "sidebar",
                Pane::Content => "content",
            },
            "focus": focus,
            "avatar": avatar,
            "scrollbar": scrollbar,
            "presented": self.presented.get_untracked(),
            "presses": {
                "count": self.presses.get().0,
                "last": self.presses.get().1.map(|(x, y)| json!([x, y])),
                "events": self.pointer_events.borrow().iter().cloned().collect::<Vec<_>>(),
            },
            "icon_theme": self.context.app.as_ref().map(|app| app.icon_theme().name()),
            "theme": theme_report(&self.context.theme),
            "compositor": self.context.compositor.history().into_iter().map(|(request, answer)| json!({"request": request, "answer": answer})).collect::<Vec<_>>(),
        })
    }
}

/// The colours the window wears now, which are the host's (the shell's) theme: the mode and a few roles as `#rrggbb`
/// (the layout report's `theme`).
fn theme_report(theme: &Theme) -> Value {
    let hex = |role: &str| {
        format!(
            "#{:06x}",
            crate::theme::argb_of_color(theme.pick(role)) & 0x00ff_ffff
        )
    };
    json!({
        "dark": theme.dark().get_untracked(),
        "primary": hex(roles::PRIMARY),
        "surface": hex(roles::SURFACE),
        "secondary_container": hex(roles::SECONDARY_CONTAINER),
        "tertiary": hex(roles::TERTIARY),
    })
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

/// A DMS curve as an easing.
fn bezier(curve: style::Curve) -> hypertk::anim::Interpolator {
    hypertk::anim::Interpolator::cubic(curve[0], curve[1], curve[2], curve[3])
}

/// A hub page (DMS `SettingsHubPage`): the category's main pages as navigation rows in one group, one card per named
/// group, then "More".
pub struct HubView {
    root: Item,
    flick: Flickable,
    entries: Vec<(String, String, Item, String)>,
    _keep: Vec<Item>,
}

impl HubView {
    fn new(inner: &Inner, category: &str) -> Rc<HubView> {
        let context = &inner.context;
        let parts = &inner.parts;
        let kit = Kit::new(context);
        let root = Item::new();
        let flick = Flickable::new();
        root.add_child(&flick);
        flick.anchors().fill(Some(&root));
        flick.clip.set(true);
        flick.flickable_direction.set(FlickableDirection::Vertical);
        let column = Item::new();
        flick.add_content(&column);
        {
            let (width, max, margin) = (
                flick.width.clone(),
                parts.px(style::CONTENT_MAX_WIDTH),
                parts.px(style::PAGE_PADDING_H),
            );
            column
                .width
                .bind(move || (width.get() - 2.0 * margin.get()).min(max.get()).max(0.0));
        }
        {
            let (width, own) = (flick.width.clone(), column.width.clone());
            column
                .x
                .bind(move || ((width.get() - own.get()) / 2.0).round());
        }
        let pages: Vec<&PageSpec> = inner
            .pages
            .iter()
            .filter(|page| page.category == category)
            .collect();
        let mut groups: Vec<(Option<&'static str>, Vec<&PageSpec>)> = Vec::new();
        let titled: Vec<(Option<&'static str>, &PageSpec)> = pages
            .iter()
            .filter(|page| page.hub_group == HubGroup::Main)
            .map(|page| (None, *page))
            .chain(pages.iter().filter_map(|page| match page.hub_group {
                HubGroup::Named(title) => Some((Some(title), *page)),
                _ => None,
            }))
            .chain(
                pages
                    .iter()
                    .filter(|page| page.hub_group == HubGroup::More)
                    .map(|page| (Some("More"), *page)),
            )
            .collect();
        for (title, page) in titled {
            match groups.iter_mut().find(|(known, _)| *known == title) {
                Some((_, list)) => list.push(page),
                None => groups.push((title, vec![page])),
            }
        }
        let mut entries = Vec::new();
        let mut keep = Vec::new();
        let mut previous: Option<Item> = None;
        for (title, list) in groups {
            let section = Item::new();
            column.add_child(&section);
            {
                let width = column.width.clone();
                section.width.bind(move || width.get());
            }
            let mut top: Memo<f32> = Prop::new(0.0).read_only();
            if let Some(title) = title {
                let label = parts.text(style::LABEL_LARGE, roles::PRIMARY, title);
                section.add_child(&label);
                {
                    let pad = parts.px(style::SECTION_LABEL_TOP_GAP);
                    label.y.bind(move || pad.get());
                }
                let (y, height, gap) = (
                    label.y.clone(),
                    label.height.clone(),
                    parts.px(style::SECTION_LABEL_BOTTOM_GAP),
                );
                top = Memo::new(move || y.get() + height.get() + gap.get());
            }
            let mut rows = Vec::new();
            for page in list {
                let availability: Memo<Availability> = match page.available {
                    Some(available) => available(context),
                    None => Prop::new(Availability::Available).read_only(),
                };
                let hint = {
                    let (availability, hint) = (availability.clone(), page.hint);
                    Memo::new(move || match availability.get() {
                        Availability::Available => hint.to_owned(),
                        Availability::Unavailable(reason) => reason,
                    })
                };
                let chevron = parts.style.icon("chevron_right", style::ICON_SIZE);
                parts.bind_color(&chevron.color, roles::ON_SURFACE_VARIANT, None);
                let (weak, id) = (inner.this.clone(), page.id);
                let row = kit.list_row(ListRowSpec {
                    icon: Some(Prop::new(page.icon.to_owned()).read_only()),
                    title: Prop::new(page.title.to_owned()).read_only(),
                    hint,
                    trailing: vec![chevron.item.clone()],
                    on_click: Some(Rc::new(move || {
                        if let Some(inner) = weak.upgrade() {
                            inner.show(id, true);
                        }
                    })),
                    selected: Prop::new(false).read_only(),
                    enabled: Prop::new(true).read_only(),
                });
                row.set_debug_name(page.id);
                entries.push((
                    page.id.to_owned(),
                    page.title.to_owned(),
                    row.clone(),
                    title.unwrap_or("Main").to_owned(),
                ));
                rows.push(row);
            }
            keep.extend(rows.iter().cloned());
            let group = controls::group_of(context, Prop::new(rows).read_only());
            section.add_child(&group);
            {
                let width = section.width.clone();
                group.width.bind(move || width.get());
            }
            {
                let top = top.clone();
                group.y.bind(move || top.get());
            }
            {
                let (y, height) = (group.y.clone(), group.height.clone());
                section.implicit_height.bind(move || y.get() + height.get());
            }
            match &previous {
                Some(above) => {
                    let (y, height, gap) = (
                        above.y.clone(),
                        above.height.clone(),
                        parts.px(style::CARD_GAP),
                    );
                    section.y.bind(move || y.get() + height.get() + gap.get());
                }
                None => section.y.set(0.0),
            }
            previous = Some(section);
        }
        if let Some(last) = &previous {
            let (y, height, pad) = (
                last.y.clone(),
                last.height.clone(),
                parts.px(style::PAGE_PADDING_V),
            );
            column
                .implicit_height
                .bind(move || y.get() + height.get() + pad.get());
        }
        {
            let height = column.height.clone();
            flick.content_height.bind(move || height.get());
        }
        Rc::new(HubView {
            root,
            flick,
            entries,
            _keep: keep,
        })
    }

    /// The report's `hub`.
    fn report(&self) -> Vec<Value> {
        self.entries
            .iter()
            .map(|(id, title, item, group)| {
                json!({
                    "id": id,
                    "title": title,
                    "rect": rect_json(item.window_bounds()),
                    "group": group,
                })
            })
            .collect()
    }

    /// The row of a page (tests click it).
    pub fn row(&self, id: &str) -> Option<Item> {
        self.entries
            .iter()
            .find(|(known, ..)| known == id)
            .map(|(_, _, item, _)| item.clone())
    }
}

impl Inner {
    #[allow(dead_code, reason = "the window's tests reach the hub through it")]
    fn hub(&self, id: &str) -> Option<Rc<HubView>> {
        match self.views.borrow().get(id) {
            Some(View::Hub(hub)) => Some(hub.clone()),
            _ => None,
        }
    }
}

impl SettingsView {
    /// The hub view of a category once shown (tests).
    pub fn hub_view(&self, id: &str) -> Option<Rc<HubView>> {
        self.inner.hub(id)
    }
}

/// A message with its first letter in upper case (the snackbar's sentence).
pub(crate) fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}
