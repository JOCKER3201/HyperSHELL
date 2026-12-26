// Ported from hyper-shell (Apache-2.0):
//   Modules/Recents/DeskTile.qml
// See LICENSES/Apache-2.0.txt.
//
// The tile follows Launcher3's DesktopTaskView, DesktopTaskContentView, TaskHeaderView and IconAppChipView (AOSP
// android17-qpr2-release) as the QML file describes them.
//
// PORT: the `Repeater` over the desk's windows (a `ScriptModel` keyed by `address`) is a list of private `Miniature`s
// kept by address: a window that stays keeps its miniature (its entry updated), the others are made and destroyed,
// and the miniatures are re-stacked in the desk's order. A miniature's `ScreencopyView` is a `CaptureView` whose source
// is a `Thumbnail` (`Thumbnails::window`), made while `captureSource` would be set (`live && !restarting`) and dropped
// otherwise. The `MouseArea`s of the buttons are a `TapHandler` (clicked) and a `HoverHandler` (hover, cursor) on an
// item with the MouseArea's margins; the tile's own `HoverHandler` and the miniatures' accept the mouse and the
// touchpad, as in the QML. The theme icon of an app is a HyperTK `Icon` with `IconSource::Theme` (not found: the
// letter tile, as `Quickshell.iconPath(name, true)` giving ""). Font sizes are QML's `int` `font.pixelSize`.
//
// Owner: p3-recents.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::geometry::{Point, Rect, Size};
use hyper_shell_logic::recents::motion;
use hyper_shell_logic::recents::recents_layout::{self, Desk};
use hypertk::core::geom::Color;
use hypertk::input::{CursorShape, DeviceClass, DeviceSet};
use hypertk::text::Elide;
use hypertk::{
    CaptureView, ClippingRectangle, HoverHandler, IconSource, ImageStatus, Item, Memo, Prop,
    Rectangle, Signal, TapHandler, Text, Timer,
};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::core::theme::Theme;
use crate::recents::recents_window::{DeskEntry, HiddenWindow, WindowEntry};
use crate::recents::spring::Spring;
use crate::recents::thumbnails::{Thumbnail, Thumbnails};
use crate::widgets::folder_icon::initial;
use crate::widgets::icon::{self, Icon};
use crate::widgets::wallpaper_view::WallpaperView;

/// `cloned!(a, b => expr)`: `expr` evaluated with clones of the named handles in scope (for closures that keep them).
macro_rules! cloned {
    ($($name:ident),+ => $body:expr) => {{
        $(let $name = $name.clone();)+
        $body
    }};
}

/// How often a window's picture is started again after the compositor ended it, while live (`capture.restarts < 5`).
pub const MAX_RESTARTS: u32 = 5;

/// How long a picture stays off before it starts again (`restartTimer`), ms.
pub const RESTART_MS: u64 = 300;

/// The devices of the hover handlers (`PointerDevice.Mouse | PointerDevice.TouchPad`).
fn pointer_devices() -> DeviceSet {
    DeviceSet::of(DeviceClass::Mouse) | DeviceSet::of(DeviceClass::TouchPad)
}

/// `Qt.tint(base, tint)`: `tint` laid over `base` by its alpha.
pub(crate) fn tint(base: Color, tint: Color) -> Color {
    let a = tint.a;
    let inv = 1.0 - a;
    Color::new(
        tint.r * a + base.r * inv,
        tint.g * a + base.g * inv,
        tint.b * a + base.b * inv,
        a + inv * base.a,
    )
}

/// The miniatures of a desk, in the desk's order (compared by identity).
#[derive(Clone, Default)]
struct Miniatures(Vec<Rc<Miniature>>);

impl PartialEq for Miniatures {
    fn eq(&self, other: &Self) -> bool {
        self.0.len() == other.0.len() && self.0.iter().zip(&other.0).all(|(a, b)| Rc::ptr_eq(a, b))
    }
}

/// One desk in the overview (`DeskTile.qml`): a tile shaped like the area windows get, the wallpaper behind, the
/// desk's windows where they are and as large as they are, scaled down, each a live picture (or its app's icon) with
/// its app's header; the desk's chip; with a pointer a border and the dismiss button. It moves on Android's springs.
#[allow(
    dead_code,
    reason = "DeskTile.qml's properties are the contract's public items (the bindings hold their handles, the tests \
              read the fields); the elements and handlers are kept with the tile"
)]
pub struct DeskTile {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `desk`.
    pub desk: Prop<DeskEntry>,
    /// `layoutRect`: where the layout puts the tile at scroll 0.
    pub layout_rect: Prop<Rect>,
    /// `layoutX`, `layoutY`: `layoutRect` on springs.
    pub layout_x: Memo<f64>,
    pub layout_y: Memo<f64>,
    /// `animateMoves`.
    pub animate_moves: Prop<bool>,
    /// `placed`: where the tile is drawn now.
    pub placed: Prop<Rect>,
    /// `curveScale`.
    pub curve_scale: Prop<f64>,
    /// `areaSize`, `areaOrigin`, `screenSize`.
    pub area_size: Prop<Size>,
    pub area_origin: Prop<Point>,
    pub screen_size: Prop<Size>,
    /// `cornerRadius`, `windowRadius`.
    pub corner_radius: Prop<f64>,
    pub window_radius: Prop<f64>,
    /// `decorations`: 0 while the tile fills the screen, 1 in the overview.
    pub decorations: Prop<f64>,
    /// `live`.
    pub live: Prop<bool>,
    /// `keyboardFocused`, `dropTarget`.
    pub keyboard_focused: Prop<bool>,
    pub drop_target: Prop<bool>,
    /// `carriedWindow`.
    pub carried_window: Prop<String>,
    /// `hiddenWindows`.
    pub hidden_windows: Prop<BTreeMap<String, HiddenWindow>>,
    /// `fade`.
    pub fade: Prop<f64>,
    /// `tileScale`: `width / areaSize.width`.
    pub tile_scale: Memo<f64>,
    /// `touchFirst`, `pointer`.
    pub touch_first: Memo<bool>,
    pub pointer: Memo<bool>,
    /// `pictured`: every window has its miniature and a picture in it (a desk without windows never is).
    pub pictured: Memo<bool>,
    /// `hovered`.
    pub hovered: Memo<bool>,
    /// `label`: `desk_label(desk.name)`.
    pub label: Memo<String>,
    /// `dismissLength`: `(layoutRect.y + layoutRect.height) / 0.975`.
    pub dismiss_length: Memo<f64>,
    /// `committed`, `gone`.
    pub committed: Prop<bool>,
    pub gone: Prop<bool>,
    /// `dismissed`: the tile has left the screen.
    pub dismissed: Signal<()>,
    /// `dismissClicked`.
    pub dismiss_clicked: Signal<()>,
    /// `closeWindowClicked(address)`.
    pub close_window_clicked: Signal<String>,
    /// `xSpring`, `ySpring`, `dismissSpring`, `spawnSpring`.
    pub x_spring: Rc<Spring>,
    pub y_spring: Rc<Spring>,
    pub dismiss_spring: Rc<Spring>,
    pub spawn_spring: Rc<Spring>,
    shell: Shell,
    thumbnails: Rc<Thumbnails>,
    this: Weak<DeskTile>,
    /// The windows' miniatures (the `Repeater`).
    miniatures: Prop<Miniatures>,
    /// The miniatures' parent, over the wallpaper in the clipped content.
    windows_box: Item,
    content: ClippingRectangle,
    wallpaper: Rc<WallpaperView>,
    empty_icon: Rc<Icon>,
    chip: Rectangle,
    chip_text: Text,
    border: Rectangle,
    dismiss_button: Rectangle,
    dismiss_hover: HoverHandler,
    hover: HoverHandler,
}

impl DeskTile {
    /// A tile for a desk, its pictures from `thumbnails`.
    pub fn new(
        shell: &Shell,
        profile: Rc<ScreenProfile>,
        thumbnails: &Rc<Thumbnails>,
        desk: DeskEntry,
    ) -> Rc<DeskTile> {
        let tile =
            Rc::new_cyclic(|this| DeskTile::build(shell, profile, thumbnails, desk, this.clone()));
        tile.connect();
        tile.sync_miniatures();
        tile
    }

    fn build(
        shell: &Shell,
        profile: Rc<ScreenProfile>,
        thumbnails: &Rc<Thumbnails>,
        desk: DeskEntry,
        this: Weak<DeskTile>,
    ) -> DeskTile {
        let theme = shell.theme.clone();
        let item = Item::new();
        item.set_debug_name("DeskTile");
        let desk = Prop::new(desk);
        let layout_rect = Prop::new(Rect::default());
        let animate_moves = Prop::new(false);
        let placed = Prop::new(Rect::default());
        let curve_scale = Prop::new(1.0);
        let area_size = Prop::new(Size::new(1.0, 1.0));
        let area_origin = Prop::new(Point::default());
        let screen_size = Prop::new(Size::new(1.0, 1.0));
        let corner_radius = Prop::new(0.0);
        let window_radius = Prop::new(0.0);
        let decorations = Prop::new(1.0);
        let live = Prop::new(false);
        let keyboard_focused = Prop::new(false);
        let drop_target = Prop::new(false);
        let carried_window = Prop::new(String::new());
        let hidden_windows = Prop::new(BTreeMap::new());
        let fade = Prop::new(1.0);
        let committed = Prop::new(false);
        let gone = Prop::new(false);

        // xSpring, ySpring: the layout's place on springs, jumped there when made.
        let x_spring = Spring::new();
        x_spring
            .target
            .bind(cloned!(layout_rect => move || layout_rect.with(|rect| rect.x)));
        x_spring
            .animated
            .bind(cloned!(animate_moves => move || animate_moves.get()));
        x_spring.jump(None);
        let y_spring = Spring::new();
        y_spring
            .target
            .bind(cloned!(layout_rect => move || layout_rect.with(|rect| rect.y)));
        y_spring
            .animated
            .bind(cloned!(animate_moves => move || animate_moves.get()));
        y_spring.jump(None);
        let dismiss_spring = Spring::new();
        dismiss_spring.use_spring(motion::DISMISS);
        let spawn_spring = Spring::new();
        spawn_spring.use_spring(motion::NEW_DESK);
        let layout_x = x_spring.value.read_only();
        let layout_y = y_spring.value.read_only();

        let tile_scale = cloned!(placed, area_size => Memo::new(move || {
            placed.with(|rect| rect.width) / area_size.with(|size| size.width).max(1.0)
        }));
        let touch_first = cloned!(profile => Memo::new(move || profile.touch_first.get()));
        let pointer = cloned!(touch_first => Memo::new(move || !touch_first.get()));
        let label =
            cloned!(desk => Memo::new(move || desk.with(|desk| desk_label(&desk.desk.name))));
        let dismiss_length = cloned!(layout_rect => Memo::new(move || {
            layout_rect.with(|rect| (rect.y + rect.height) / 0.975)
        }));
        let miniatures: Prop<Miniatures> = Prop::new(Miniatures::default());
        let pictured = cloned!(desk, miniatures => Memo::new(move || {
            let expected = desk.with(|desk| desk.windows.len());
            miniatures.with(|list| {
                expected != 0 && list.0.len() == expected && list.0.iter().all(|m| m.has_content.get())
            })
        }));

        // The tile on the screen.
        item.x.bind(cloned!(placed, spawn_spring => move || {
            (placed.with(|rect| rect.x) + spawn_spring.value.get()) as f32
        }));
        item.y.bind(cloned!(placed, dismiss_spring => move || {
            (placed.with(|rect| rect.y) + dismiss_spring.value.get()) as f32
        }));
        item.width
            .bind(cloned!(placed => move || placed.with(|rect| rect.width) as f32));
        item.height
            .bind(cloned!(placed => move || placed.with(|rect| rect.height) as f32));
        item.scale
            .bind(cloned!(curve_scale => move || curve_scale.get() as f32));
        item.opacity.bind(
            cloned!(fade, committed, dismiss_spring, dismiss_length => move || {
                let leaving = if committed.get() {
                    (1.0 + dismiss_spring.value.get() / dismiss_length.get().max(1.0)).max(0.0)
                } else {
                    1.0
                };
                (fade.get() * leaving) as f32
            }),
        );

        // Shadow of Material's level 1 elevation, under the tile.
        let shadow = Rectangle::new();
        item.add_child(&shadow);
        shadow.anchors().fill(Some(&item));
        shadow
            .anchors()
            .top_margin
            .bind(cloned!(profile => move || profile.dp(1.0) as f32));
        shadow
            .anchors()
            .bottom_margin
            .bind(cloned!(profile => move || -profile.dp(2.0) as f32));
        shadow
            .radius
            .bind(cloned!(corner_radius => move || corner_radius.get() as f32));
        shadow
            .opacity
            .bind(cloned!(decorations => move || decorations.get() as f32));
        shadow
            .color
            .bind(cloned!(theme => move || Theme::with_alpha(theme.shadow.get(), 0.3)));

        let content = ClippingRectangle::new();
        item.add_child(&content);
        content.anchors().fill(Some(&item));
        content
            .radius
            .bind(cloned!(corner_radius => move || corner_radius.get() as f32));
        content
            .color
            .bind(cloned!(theme => move || theme.surface_container.get()));

        // The desk's background: the wallpaper where it lies behind the area windows get, as the desk shows it.
        let wallpaper = WallpaperView::new(shell);
        content.add_child(&wallpaper.item);
        {
            let settings = shell.settings.clone();
            wallpaper
                .item
                .visible
                .bind(move || settings.draw_wallpaper.get());
        }
        wallpaper
            .item
            .x
            .bind(cloned!(area_origin, tile_scale => move || {
                (-area_origin.with(|p| p.x) * tile_scale.get()) as f32
            }));
        wallpaper
            .item
            .y
            .bind(cloned!(area_origin, tile_scale => move || {
                (-area_origin.with(|p| p.y) * tile_scale.get()) as f32
            }));
        wallpaper
            .item
            .width
            .bind(cloned!(screen_size, tile_scale => move || {
                (screen_size.with(|s| s.width) * tile_scale.get()) as f32
            }));
        wallpaper
            .item
            .height
            .bind(cloned!(screen_size, tile_scale => move || {
                (screen_size.with(|s| s.height) * tile_scale.get()) as f32
            }));

        let windows_box = Item::new();
        windows_box.set_debug_name("DeskTile.windows");
        content.add_child(&windows_box);
        windows_box.anchors().fill(Some(&content));

        // An empty desk.
        let empty_icon = Icon::new(shell);
        content.add_child(&empty_icon.item);
        empty_icon.item.anchors().center_in(Some(&content));
        empty_icon
            .item
            .visible
            .bind(cloned!(desk => move || desk.with(|desk| desk.windows.is_empty())));
        empty_icon.name.bind(cloned!(desk => move || {
            if desk.with(|desk| desk.desk.pending) { "add" } else { "desktop_windows" }.to_owned()
        }));
        empty_icon.size.bind(cloned!(profile, placed => move || {
            let (w, h) = placed.with(|rect| (rect.width, rect.height));
            profile.dp(48.0).min(w.min(h) * 0.25)
        }));
        empty_icon
            .item
            .opacity
            .bind(cloned!(decorations => move || (0.6 * decorations.get()) as f32));
        empty_icon
            .color
            .bind(cloned!(theme => move || theme.surface_text.get()));

        // The dismiss button's visibility (the chip's room depends on it).
        let hover = HoverHandler::new(&item);
        hover.accepted_devices.set(pointer_devices());
        let hovered = hover.hovered.clone();
        let dismiss_visible = cloned!(decorations, committed, pointer, hovered, keyboard_focused => Memo::new(move || {
            decorations.get() >= 1.0
                && !committed.get()
                && pointer.get()
                && (hovered.get() || keyboard_focused.get())
        }));

        // The desk's chip (icon_app_chip_view.xml collapsed: 36 dp high, a 24 dp icon, 14 sp text, 8 dp from the
        // corner).
        let chip = Rectangle::new();
        item.add_child(&chip);
        let inset = cloned!(profile => Memo::new(move || profile.dp(8.0)));
        let room = cloned!(placed, inset, dismiss_visible, profile => Memo::new(move || {
            let width = placed.with(|rect| rect.width);
            let inset = inset.get();
            width - 2.0 * inset - if dismiss_visible.get() { profile.dp(24.0) + inset } else { 0.0 }
        }));
        chip.visible
            .bind(cloned!(decorations, room, profile => move || {
                decorations.get() > 0.0 && room.get() > profile.dp(40.0)
            }));
        chip.opacity
            .bind(cloned!(decorations => move || decorations.get() as f32));
        chip.x.bind(cloned!(inset => move || inset.get() as f32));
        chip.y.bind(cloned!(inset => move || inset.get() as f32));
        chip.height.bind(cloned!(profile, touch_first => move || {
            profile.dp(if touch_first.get() { 44.0 } else { 36.0 }) as f32
        }));
        chip.radius
            .bind(cloned!(chip => move || chip.height.get() / 2.0));
        chip.color.bind(cloned!(theme => move || {
            Theme::with_alpha(theme.surface_container_highest.get(), 0.94)
        }));
        chip.clip.set(true);
        let chip_icon = Icon::new(shell);
        chip.add_child(&chip_icon.item);
        chip_icon.name.set("desktop_windows".to_owned());
        chip_icon
            .size
            .bind(cloned!(profile => move || profile.dp(24.0)));
        chip_icon
            .color
            .bind(cloned!(theme => move || theme.surface_text.get()));
        chip_icon
            .item
            .x
            .bind(cloned!(profile => move || profile.dp(8.0) as f32));
        chip_icon
            .item
            .anchors()
            .vertical_center(Some(chip.vertical_center()));
        let chip_text = icon::text(shell);
        chip.add_child(&chip_text);
        chip_text
            .x
            .bind(cloned!(profile => move || profile.dp(8.0 + 24.0 + 8.0) as f32));
        chip_text
            .anchors()
            .vertical_center(Some(chip.vertical_center()));
        chip_text.text.bind(cloned!(label => move || label.get()));
        chip_text.elide.set(Elide::End);
        chip_text
            .color
            .bind(cloned!(theme => move || theme.surface_text.get()));
        chip_text
            .font_size
            .bind(cloned!(profile => move || icon::pixel_size(profile.dp(14.0))));
        chip_text.font_weight.set(icon::MEDIUM);
        {
            let implicit = chip_text.implicit_width.clone();
            chip_text.width.bind(cloned!(room, profile => move || {
                f64::from(implicit.get())
                    .min((room.get() - profile.dp(52.0)).max(0.0))
                    .min(profile.dp(86.0)) as f32
            }));
        }
        {
            // min(room, chipRow.implicitWidth + dp(20), dp(156)); the row: an icon, 8 dp, the text.
            let text_width = chip_text.width.clone();
            chip.width.bind(cloned!(room, profile => move || {
                let row = profile.dp(24.0) + profile.dp(8.0) + f64::from(text_width.get());
                room.get().min(row + profile.dp(20.0)).min(profile.dp(156.0)) as f32
            }));
        }

        // Hover, keyboard focus and a window carried over: a border around the tile (task_hover_focus_border_width
        // 3 dp, task_hover_focus_offset_size 2 dp; the desk's hover border in the primary colour, its focus border in
        // outline).
        let border = Rectangle::new();
        item.add_child(&border);
        border.anchors().fill(Some(&item));
        border
            .anchors()
            .margins
            .bind(cloned!(profile => move || -profile.dp(2.0 + 3.0) as f32));
        border.visible.bind(cloned!(decorations, committed, drop_target, keyboard_focused, pointer, hovered => move || {
            decorations.get() >= 1.0
                && !committed.get()
                && (drop_target.get() || keyboard_focused.get() || (pointer.get() && hovered.get()))
        }));
        border
            .radius
            .bind(cloned!(corner_radius, profile => move || {
                (corner_radius.get() + profile.dp(5.0)) as f32
            }));
        border.color.set(Color::TRANSPARENT);
        border
            .border_width
            .bind(cloned!(profile => move || profile.dp(3.0) as f32));
        border
            .border_color
            .bind(cloned!(theme, keyboard_focused, drop_target => move || {
                if keyboard_focused.get() && !drop_target.get() {
                    theme.outline.get()
                } else {
                    theme.primary.get()
                }
            }));

        // The dismiss button at the top-end corner, with a pointer (task_dismiss_button.xml: 24 dp, 4 dp padding,
        // 8 dp margin, on the primary colour).
        let dismiss_button = Rectangle::new();
        item.add_child(&dismiss_button);
        dismiss_button
            .visible
            .bind(cloned!(dismiss_visible => move || dismiss_visible.get()));
        dismiss_button
            .width
            .bind(cloned!(profile => move || profile.dp(24.0) as f32));
        dismiss_button
            .height
            .bind(cloned!(dismiss_button => move || dismiss_button.width.get()));
        dismiss_button.x.bind(cloned!(placed, profile, dismiss_button => move || {
            (placed.with(|rect| rect.width) - f64::from(dismiss_button.width.get()) - profile.dp(8.0 + 4.0)) as f32
        }));
        dismiss_button
            .y
            .bind(cloned!(profile => move || profile.dp(8.0 + 4.0) as f32));
        dismiss_button
            .radius
            .bind(cloned!(dismiss_button => move || dismiss_button.width.get() / 2.0));
        let dismiss_icon = Icon::new(shell);
        dismiss_button.add_child(&dismiss_icon.item);
        dismiss_icon.item.anchors().center_in(Some(&dismiss_button));
        dismiss_icon.name.set("close".to_owned());
        dismiss_icon
            .size
            .bind(cloned!(profile => move || profile.dp(18.0)));
        dismiss_icon
            .color
            .bind(cloned!(theme => move || theme.primary_text.get()));
        let dismiss_area = Item::new();
        dismiss_button.add_child(&dismiss_area);
        dismiss_area.anchors().fill(Some(&dismiss_button));
        dismiss_area
            .anchors()
            .margins
            .bind(cloned!(profile => move || -profile.dp(4.0) as f32));
        let dismiss_hover = HoverHandler::new(&dismiss_area);
        dismiss_hover.cursor_shape.set(Some(CursorShape::Pointer));
        {
            let hovered = dismiss_hover.hovered.clone();
            dismiss_button.color.bind(cloned!(theme => move || {
                if hovered.get() {
                    tint(theme.primary.get(), Theme::with_alpha(theme.primary_text.get(), 0.12))
                } else {
                    theme.primary.get()
                }
            }));
        }
        let dismiss_clicked: Signal<()> = Signal::new();
        let dismiss_tap = TapHandler::new(&dismiss_area);
        dismiss_area.scope().add(
            dismiss_tap
                .tapped
                .connect(cloned!(dismiss_clicked => move |_| dismiss_clicked.emit(()))),
        );
        item.scope()
            .on_drop(move || drop((chip_icon, dismiss_icon, shadow)));

        DeskTile {
            item,
            profile,
            desk,
            layout_rect,
            layout_x,
            layout_y,
            animate_moves,
            placed,
            curve_scale,
            area_size,
            area_origin,
            screen_size,
            corner_radius,
            window_radius,
            decorations,
            live,
            keyboard_focused,
            drop_target,
            carried_window,
            hidden_windows,
            fade,
            tile_scale,
            touch_first,
            pointer,
            pictured,
            hovered,
            label,
            dismiss_length,
            committed,
            gone,
            dismissed: Signal::new(),
            dismiss_clicked,
            close_window_clicked: Signal::new(),
            x_spring,
            y_spring,
            dismiss_spring,
            spawn_spring,
            shell: shell.clone(),
            thumbnails: thumbnails.clone(),
            this,
            miniatures,
            windows_box,
            content,
            wallpaper,
            empty_icon,
            chip,
            chip_text,
            border,
            dismiss_button,
            dismiss_hover,
            hover,
        }
    }

    /// The handlers that need the finished tile, held in the item's scope.
    fn connect(self: &Rc<Self>) {
        let scope = self.item.scope();
        let this = self.this.clone();
        // dismissSpring.onValueChanged: gone once past the dismiss length.
        scope.add(
            cloned!(this => self.dismiss_spring.value.on_change(move |&value| {
                if let Some(tile) = this.upgrade()
                    && tile.committed.get_untracked()
                    && !tile.gone.get_untracked()
                    && value <= -tile.dismiss_length.get_untracked()
                {
                    tile.gone.set(true);
                    tile.dismissed.emit(());
                }
            })),
        );
        // The Repeater's model.
        scope.add(cloned!(this => self.desk.on_change(move |_| {
            if let Some(tile) = this.upgrade() {
                tile.sync_miniatures();
            }
        })));
    }

    /// The miniatures for the desk's windows, kept by address and stacked in the desk's order.
    fn sync_miniatures(self: &Rc<Self>) {
        let entries = self.desk.with_untracked_clone();
        let old = self.miniatures.get_untracked();
        let mut kept: Vec<Rc<Miniature>> = Vec::with_capacity(entries.len());
        for (index, entry) in entries.iter().enumerate() {
            let miniature = match old.0.iter().find(|m| m.address == entry.window.address) {
                Some(existing) => {
                    existing.model.set(entry.clone());
                    existing.clone()
                }
                None => Miniature::new(self, entry.clone()),
            };
            self.windows_box.insert_child(index, &miniature.item);
            kept.push(miniature);
        }
        for gone in old
            .0
            .iter()
            .filter(|m| !kept.iter().any(|k| Rc::ptr_eq(k, m)))
        {
            gone.destroy();
        }
        self.miniatures.set(Miniatures(kept));
    }

    /// `dp(value)`: the profile's snapped dp.
    fn dp(&self, value: f64) -> f64 {
        self.profile.dp(value)
    }

    /// `jumpToPlace()`.
    pub fn jump_to_place(&self) {
        self.x_spring.jump(None);
        self.y_spring.jump(None);
        self.spawn_spring.jump(Some(0.0));
        if !self.committed.get_untracked() {
            self.dismiss_spring.jump(Some(0.0));
        }
    }

    /// `settleLayout()`.
    pub fn settle_layout(&self) {
        self.x_spring.jump(None);
        self.y_spring.jump(None);
    }

    /// `shiftLayout(dx)`.
    pub fn shift_layout(&self, dx: f64) {
        self.x_spring.offset(dx);
    }

    /// `drag(offset)`: a finger dragging the tile by `offset` (upwards negative).
    pub fn drag(&self, offset: f64) {
        if self.committed.get_untracked() {
            return;
        }
        self.dismiss_spring.jump(Some(motion::dismiss_drag(
            offset,
            self.profile.px_per_dp.get_untracked(),
        )));
    }

    /// `release(velocity)`: px per ms; the tile leaves or springs back.
    pub fn release(&self, velocity: f64) {
        if motion::dismiss_commits(
            self.dismiss_spring.value.get_untracked(),
            velocity,
            self.dismiss_length.get_untracked(),
            self.profile.px_per_dp.get_untracked(),
        ) {
            self.dismiss(velocity);
        } else {
            self.dismiss_spring.animate(0.0, Some(velocity * 1000.0));
        }
    }

    /// `dismiss(velocity)`.
    pub fn dismiss(&self, velocity: f64) {
        if self.committed.get_untracked() {
            return;
        }
        self.committed.set(true);
        self.dismiss_spring.animate(
            -self.dismiss_length.get_untracked() - self.dp(24.0),
            Some((velocity * 1000.0).min(0.0)),
        );
    }

    /// `spawn(offset)`: comes in from `offset` px to the side, as a new desk does.
    pub fn spawn(&self, offset: f64) {
        self.spawn_spring.jump(Some(offset));
        self.spawn_spring.animate(0.0, None);
    }

    /// `windowAt(x, y)`: the topmost window whose picture is at a point of the tile, "" for none.
    pub fn window_at(&self, x: f64, y: f64) -> String {
        let list = self.miniatures.get_untracked();
        for miniature in list.0.iter().rev() {
            let item = &miniature.item;
            let (ix, iy) = (
                f64::from(item.x.get_untracked()),
                f64::from(item.y.get_untracked()),
            );
            let (iw, ih) = (
                f64::from(item.width.get_untracked()),
                f64::from(item.height.get_untracked()),
            );
            if item.visible.get_untracked() && x >= ix && y >= iy && x <= ix + iw && y <= iy + ih {
                return miniature.address.clone();
            }
        }
        String::new()
    }

    /// `windowItem(address)`: a window's picture item.
    pub fn window_item(&self, address: &str) -> Option<Item> {
        self.miniatures
            .get_untracked()
            .0
            .iter()
            .find(|miniature| miniature.address == address)
            .map(|miniature| miniature.item.item.clone())
    }

    /// The miniatures' addresses, bottom to top (tests).
    #[cfg(test)]
    fn miniature_addresses(&self) -> Vec<String> {
        self.miniatures
            .get_untracked()
            .0
            .iter()
            .map(|m| m.address.clone())
            .collect()
    }
}

/// `Prop::get_untracked` of the desk's window entries.
trait EntriesOf {
    fn with_untracked_clone(&self) -> Vec<WindowEntry>;
}

impl EntriesOf for Prop<DeskEntry> {
    fn with_untracked_clone(&self) -> Vec<WindowEntry> {
        self.get_untracked().windows
    }
}

/// `label`: a numeric name (`/^-?\d+$/`) is "Desktop N", any other name itself.
pub fn desk_label(name: &str) -> String {
    let digits = name.strip_prefix('-').unwrap_or(name);
    if !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()) {
        format!("Desktop {name}")
    } else {
        name.to_owned()
    }
}

/// The desk of an empty `DeskEntry` (the logic's `Desk` with its window list), for constructors and tests.
#[allow(dead_code, reason = "the contract's helper for constructors and tests")]
pub fn empty_desk(key: &str, id: i64) -> DeskEntry {
    DeskEntry {
        desk: Desk {
            key: key.to_owned(),
            id,
            name: id.to_string(),
            pending: false,
            current: false,
            windows: Vec::new(),
            last_active: 0.0,
        },
        windows: Vec::new(),
    }
}

/// DeskTile.qml's `component AppIcon`: the app's theme icon, else the first letter of its name on a tile.
#[allow(
    dead_code,
    reason = "the elements are kept with the icon (the tests read them)"
)]
struct TileAppIcon {
    item: Item,
    size: Prop<f64>,
    source: Prop<String>,
    name: Prop<String>,
    image: hypertk::Icon,
    tile: Rectangle,
    letter: Text,
}

impl TileAppIcon {
    fn new(shell: &Shell) -> TileAppIcon {
        let theme = shell.theme.clone();
        let item = Item::new();
        let size = Prop::new(24.0);
        let source = Prop::new(String::new());
        let name = Prop::new(String::new());
        item.width.bind(cloned!(size => move || size.get() as f32));
        item.height.bind(cloned!(size => move || size.get() as f32));
        let image = hypertk::Icon::new();
        item.add_child(&image);
        image.anchors().fill(Some(&item));
        image.source.bind(cloned!(source => move || {
            let name = source.get();
            if name.is_empty() {
                IconSource::None
            } else {
                IconSource::Theme(name)
            }
        }));
        image.size.bind(cloned!(size => move || size.get() as f32));
        let no_icon = {
            let status = image.status.clone();
            cloned!(source => Memo::new(move || source.with(String::is_empty) || status.get() == ImageStatus::Error))
        };
        image
            .visible
            .bind(cloned!(no_icon => move || !no_icon.get()));
        // An app without an icon in the theme: the first letter of its name on a tile.
        let tile = Rectangle::new();
        item.add_child(&tile);
        tile.anchors().fill(Some(&item));
        tile.visible.bind(cloned!(no_icon => move || no_icon.get()));
        tile.radius
            .bind(cloned!(tile => move || tile.width.get() * 0.28));
        tile.color
            .bind(cloned!(theme => move || theme.tertiary_container.get()));
        let letter = icon::text(shell);
        tile.add_child(&letter);
        letter.anchors().center_in(Some(&tile));
        letter
            .text
            .bind(cloned!(name => move || name.with(|name| initial(name))));
        letter
            .color
            .bind(cloned!(theme => move || theme.tertiary_container_text.get()));
        letter.font_size.bind(cloned!(tile => move || {
            icon::pixel_size(f64::from(tile.height.get()) * 0.5)
        }));
        letter.font_weight.set(icon::MEDIUM);
        TileAppIcon {
            item,
            size,
            source,
            name,
            image,
            tile,
            letter,
        }
    }
}

/// A window of the desk (the Repeater's delegate), rounded as it is on the desk (TaskThumbnailView's corner radius):
/// its picture and its header are clipped to its corners.
#[allow(
    dead_code,
    reason = "the elements and handlers are kept with the miniature (the tests read them)"
)]
struct Miniature {
    item: ClippingRectangle,
    /// `address`.
    address: String,
    /// `modelData`.
    model: Prop<WindowEntry>,
    /// `hasContent`.
    has_content: Memo<bool>,
    capture: CaptureView,
    /// The picture while `captureSource` is set.
    thumbnail: RefCell<Option<Thumbnail>>,
    /// The picture's `stopped` subscription.
    stopped: RefCell<Option<hypertk::Subscription>>,
    /// `capture.restarting`, `capture.restarts`.
    restarting: Prop<bool>,
    restarts: Cell<u32>,
    restart_timer: Timer,
    fallback: Rectangle,
    window_hover: HoverHandler,
    close_hover: HoverHandler,
    header: Rectangle,
    title: Text,
    window_close: Rectangle,
    icons: [TileAppIcon; 2],
    tile: Weak<DeskTile>,
    this: Weak<Miniature>,
}

impl Miniature {
    fn new(tile: &Rc<DeskTile>, entry: WindowEntry) -> Rc<Miniature> {
        let miniature =
            Rc::new_cyclic(|this: &Weak<Miniature>| Miniature::build(tile, entry, this.clone()));
        miniature.connect();
        miniature.update_capture();
        miniature
    }

    fn build(tile: &Rc<DeskTile>, entry: WindowEntry, this: Weak<Miniature>) -> Miniature {
        let shell = &tile.shell;
        let theme = shell.theme.clone();
        let profile = tile.profile.clone();
        let address = entry.window.address.clone();
        let model = Prop::new(entry);
        let tile_scale = tile.tile_scale.clone();
        let rect = cloned!(model => Memo::new(move || {
            model.with(|entry| {
                recents_layout::miniature(
                    &Rect::new(entry.x, entry.y, entry.width, entry.height),
                    tile_scale.get(),
                )
            })
        }));
        // DesktopEntries.heuristicLookup(appId): the app's name and icon.
        let entries = shell.services.desktop_entries.clone();
        let app = cloned!(model => Memo::new(move || {
            let app_id = model.with(|entry| entry.app_id.clone());
            let found = if app_id.is_empty() { None } else { entries.heuristic_lookup(&app_id) };
            let name = found
                .as_ref()
                .map(|entry| entry.name().to_owned())
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| if app_id.is_empty() { "Window".to_owned() } else { app_id.clone() });
            let icon = found.map(|entry| entry.icon().to_owned()).unwrap_or_default();
            (name, icon)
        }));

        let item = ClippingRectangle::new();
        item.set_debug_name("DeskTile.miniature");
        {
            let (carried, hidden, desk, address) = (
                tile.carried_window.clone(),
                tile.hidden_windows.clone(),
                tile.desk.clone(),
                address.clone(),
            );
            item.visible.bind(move || {
                let key = desk.with(|desk| desk.desk.key.clone());
                carried.with(|carried| *carried != address)
                    && hidden.with(|hidden| {
                        hidden
                            .get(&address)
                            .is_none_or(|why| why.key != "*" && why.key != key)
                    })
            });
        }
        item.x.bind(cloned!(rect => move || rect.get().x as f32));
        item.y.bind(cloned!(rect => move || rect.get().y as f32));
        item.width
            .bind(cloned!(rect => move || rect.get().width.max(1.0) as f32));
        item.height
            .bind(cloned!(rect => move || rect.get().height.max(1.0) as f32));
        {
            let (window_radius, width, height) = (
                tile.window_radius.clone(),
                item.width.clone(),
                item.height.clone(),
            );
            item.radius.bind(move || {
                (window_radius.get() as f32)
                    .min(width.get() / 2.0)
                    .min(height.get() / 2.0)
            });
        }
        item.color.set(Color::TRANSPARENT);

        // The picture keeps its own shape: after the window has been resized on a workspace not shown, its last
        // picture is of the old size, and stretching it would show what the window never showed.
        let capture = CaptureView::new();
        let has_content = capture.has_content.clone();
        let source_aspect = {
            let (has_content, source_size, width, height) = (
                has_content.clone(),
                capture.source_size.clone(),
                item.width.clone(),
                item.height.clone(),
            );
            Memo::new(move || {
                let size = source_size.get();
                if has_content.get() && size.height > 0.0 {
                    f64::from(size.width) / f64::from(size.height)
                } else {
                    f64::from(width.get()) / f64::from(height.get())
                }
            })
        };
        {
            let (width, height, aspect) = (
                item.width.clone(),
                item.height.clone(),
                source_aspect.clone(),
            );
            capture.width.bind(move || {
                f64::from(width.get()).min(f64::from(height.get()) * aspect.get()) as f32
            });
        }
        {
            let (width, aspect) = (capture.width.clone(), source_aspect.clone());
            capture
                .height
                .bind(move || (f64::from(width.get()) / aspect.get()) as f32);
        }
        capture
            .opacity
            .bind(cloned!(has_content => move || if has_content.get() { 1.0 } else { 0.0 }));

        // No picture (yet), or one smaller than the window: the window as a plain surface with its app's icon.
        let fallback = Rectangle::new();
        item.add_child(&fallback);
        fallback.anchors().fill(Some(&item));
        {
            let (has_content, cw, ch, mw, mh) = (
                has_content.clone(),
                capture.width.clone(),
                capture.height.clone(),
                item.width.clone(),
                item.height.clone(),
            );
            fallback.visible.bind(move || {
                !has_content.get() || cw.get() < mw.get() - 1.0 || ch.get() < mh.get() - 1.0
            });
        }
        fallback
            .color
            .bind(cloned!(theme => move || theme.surface_container_high.get()));
        let fallback_icon = TileAppIcon::new(shell);
        fallback.add_child(&fallback_icon.item);
        fallback_icon.item.anchors().center_in(Some(&fallback));
        {
            let (width, height) = (fallback.width.clone(), fallback.height.clone());
            fallback_icon.size.bind(cloned!(profile => move || {
                profile
                    .dp(48.0)
                    .min(f64::from(width.get().min(height.get())) * 0.4)
            }));
        }
        fallback_icon
            .source
            .bind(cloned!(app => move || app.get().1));
        fallback_icon.name.bind(cloned!(app => move || app.get().0));
        item.add_child(&capture);

        // The window's header (task_header_view.xml): 6 dp above and below an 18 dp icon, 12 dp at the sides.
        let header = Rectangle::new();
        item.add_child(&header);
        let roomy = {
            let width = item.width.clone();
            cloned!(profile => Memo::new(move || f64::from(width.get()) >= profile.dp(96.0)))
        };
        {
            let (decorations, width, height) = (
                tile.decorations.clone(),
                item.width.clone(),
                item.height.clone(),
            );
            header.visible.bind(cloned!(profile => move || {
                decorations.get() > 0.0
                    && f64::from(height.get()) >= profile.dp(48.0)
                    && f64::from(width.get()) >= profile.dp(30.0)
            }));
        }
        header.width.bind(cloned!(item => move || item.width.get()));
        header
            .height
            .bind(cloned!(profile => move || profile.dp(30.0) as f32));
        {
            let decorations = tile.decorations.clone();
            header.opacity.bind(move || decorations.get() as f32);
        }
        header.color.bind(cloned!(theme => move || {
            Theme::with_alpha(theme.secondary_container.get(), 0.92)
        }));
        let header_icon = TileAppIcon::new(shell);
        header.add_child(&header_icon.item);
        header_icon
            .item
            .x
            .bind(cloned!(roomy, profile, header => move || {
                if roomy.get() {
                    profile.dp(12.0) as f32
                } else {
                    (header.width.get() - profile.dp(18.0) as f32) / 2.0
                }
            }));
        header_icon
            .item
            .anchors()
            .vertical_center(Some(header.vertical_center()));
        header_icon
            .size
            .bind(cloned!(profile => move || profile.dp(18.0)));
        header_icon.source.bind(cloned!(app => move || app.get().1));
        header_icon.name.bind(cloned!(app => move || app.get().0));

        // task_header_close_button_size, at the header's end, for a pointer on the window.
        let window_close = Rectangle::new();
        let window_hover = HoverHandler::new(&item);
        window_hover.accepted_devices.set(pointer_devices());
        let title = icon::text(shell);
        header.add_child(&title);
        title
            .x
            .bind(cloned!(profile => move || profile.dp(12.0 + 18.0 + 8.0) as f32));
        {
            let (close_visible, close_width) =
                (window_close.visible.clone(), window_close.width.clone());
            title.width.bind(cloned!(header, title, profile => move || {
                let close = if close_visible.get() {
                    f64::from(close_width.get()) + profile.dp(8.0)
                } else {
                    0.0
                };
                (f64::from(header.width.get()) - f64::from(title.x.get()) - profile.dp(12.0) - close).max(0.0) as f32
            }));
        }
        title
            .anchors()
            .vertical_center(Some(header.vertical_center()));
        title.visible.bind(cloned!(roomy => move || roomy.get()));
        title.text.bind(cloned!(model, app => move || {
            let title = model.with(|entry| entry.title.clone());
            if title.is_empty() { app.get().0 } else { title }
        }));
        title.elide.set(Elide::End);
        title
            .color
            .bind(cloned!(theme => move || theme.secondary_container_text.get()));
        title
            .font_size
            .bind(cloned!(profile => move || icon::pixel_size(profile.dp(12.0))));

        header.add_child(&window_close);
        {
            let (pointer, hovered, committed) = (
                tile.pointer.clone(),
                window_hover.hovered.clone(),
                tile.committed.clone(),
            );
            window_close.visible.bind(cloned!(roomy => move || {
                roomy.get() && pointer.get() && hovered.get() && !committed.get()
            }));
        }
        window_close
            .x
            .bind(cloned!(header, window_close, profile => move || {
                header.width.get() - window_close.width.get() - profile.dp(12.0) as f32
            }));
        window_close
            .anchors()
            .vertical_center(Some(header.vertical_center()));
        window_close
            .width
            .bind(cloned!(profile => move || profile.dp(20.0) as f32));
        window_close
            .height
            .bind(cloned!(window_close => move || window_close.width.get()));
        window_close
            .radius
            .bind(cloned!(window_close => move || window_close.width.get() / 2.0));
        let close_icon = Icon::new(shell);
        window_close.add_child(&close_icon.item);
        close_icon.item.anchors().center_in(Some(&window_close));
        close_icon.name.set("close".to_owned());
        close_icon
            .size
            .bind(cloned!(profile => move || profile.dp(16.0)));
        close_icon
            .color
            .bind(cloned!(theme => move || theme.secondary_container_text.get()));
        let close_area = Item::new();
        window_close.add_child(&close_area);
        close_area.anchors().fill(Some(&window_close));
        close_area
            .anchors()
            .margins
            .bind(cloned!(profile => move || -profile.dp(14.0) as f32));
        let close_hover = HoverHandler::new(&close_area);
        close_hover.cursor_shape.set(Some(CursorShape::Pointer));
        {
            let hovered = close_hover.hovered.clone();
            window_close.color.bind(cloned!(theme => move || {
                if hovered.get() {
                    Theme::with_alpha(theme.secondary_container_text.get(), 0.16)
                } else {
                    Color::TRANSPARENT
                }
            }));
        }
        let close_tap = TapHandler::new(&close_area);
        {
            let (tile, address) = (Rc::downgrade(tile), address.clone());
            close_area.scope().add(close_tap.tapped.connect(move |_| {
                if let Some(tile) = tile.upgrade() {
                    tile.close_window_clicked.emit(address.clone());
                }
            }));
        }
        item.scope().on_drop(move || drop(close_icon));

        Miniature {
            item,
            address,
            model,
            has_content,
            capture,
            thumbnail: RefCell::new(None),
            stopped: RefCell::new(None),
            restarting: Prop::new(false),
            restarts: Cell::new(0),
            restart_timer: Timer::with_interval(Duration::from_millis(RESTART_MS)),
            fallback,
            window_hover,
            close_hover,
            header,
            title,
            window_close,
            icons: [fallback_icon, header_icon],
            tile: Rc::downgrade(tile),
            this,
        }
    }

    fn connect(self: &Rc<Self>) {
        let scope = self.item.scope();
        let this = self.this.clone();
        let Some(tile) = self.tile.upgrade() else {
            return;
        };
        // captureSource: root.live && !restarting ? the window : null; live: root.live.
        scope.add(cloned!(this => tile.live.on_change(move |_| {
            if let Some(miniature) = this.upgrade() {
                // Connections { onLiveChanged: capture.restarts = 0 }
                miniature.restarts.set(0);
                miniature.update_capture();
            }
        })));
        scope.add(cloned!(this => self.restarting.on_change(move |_| {
            if let Some(miniature) = this.upgrade() {
                miniature.update_capture();
            }
        })));
        // restartTimer.onTriggered: capture.restarting = false
        scope.add(
            cloned!(this => self.restart_timer.triggered.connect(move |()| {
                if let Some(miniature) = this.upgrade() {
                    miniature.restarting.set(false);
                }
            })),
        );
    }

    /// `captureSource`: a picture of the window while live and not restarting, none otherwise.
    fn update_capture(self: &Rc<Self>) {
        let Some(tile) = self.tile.upgrade() else {
            return;
        };
        let live = tile.live.get_untracked();
        let wanted = live && !self.restarting.get_untracked();
        if !wanted {
            self.capture.source.set(None);
            drop(self.stopped.borrow_mut().take());
            drop(self.thumbnail.borrow_mut().take());
            return;
        }
        if let Some(thumbnail) = self.thumbnail.borrow().as_ref() {
            thumbnail.set_live(live);
            return;
        }
        let Some(thumbnail) = tile.thumbnails.window(&self.address, live) else {
            self.capture.source.set(None);
            return;
        };
        let weak = self.this.clone();
        let stopped = thumbnail.stopped.connect(move |()| {
            if let Some(miniature) = weak.upgrade() {
                miniature.stopped();
            }
        });
        self.capture.source.set(Some(thumbnail.texture.clone()));
        *self.stopped.borrow_mut() = Some(stopped);
        *self.thumbnail.borrow_mut() = Some(thumbnail);
    }

    /// `capture.onStopped`: off for a moment to start again, while live, at most `MAX_RESTARTS` times.
    fn stopped(&self) {
        let live = self
            .tile
            .upgrade()
            .is_some_and(|tile| tile.live.get_untracked());
        if live && self.restarts.get() < MAX_RESTARTS {
            self.restarts.set(self.restarts.get() + 1);
            self.restarting.set(true);
            self.restart_timer.restart();
        }
    }

    /// The delegate goes: its item and its picture.
    fn destroy(&self) {
        self.restart_timer.stop();
        drop(self.stopped.borrow_mut().take());
        drop(self.thumbnail.borrow_mut().take());
        self.item.destroy();
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use hyper_shell_logic::recents::recents_layout::Window;
    use hypertk::core::EventLoop;
    use hypertk::core::geom::Size as TkSize;
    use hypertk::scene::LiveFrame;
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;

    const POINTER: &str =
        r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;
    const TOUCH: &str =
        r#"{"touch": true, "pointer": false, "keyboard": false, "tabletMode": true}"#;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    struct Fixture {
        shell: Shell,
        window: HeadlessWindow,
        tile: Rc<DeskTile>,
    }

    fn fixture_with(input: &str, thumbnails: Rc<Thumbnails>, desk: DeskEntry) -> Fixture {
        let shell = ShellContext::headless(HeadlessOptions {
            input: Some(input.to_owned()),
            ..HeadlessOptions::default()
        });
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
        let window = HeadlessWindow::new(TkSize::new(1280.0, 720.0));
        let tile = DeskTile::new(&shell, profile, &thumbnails, desk);
        window.content_item().add_child(&tile.item);
        tile.area_size.set(Size::new(1280.0, 672.0));
        tile.layout_rect.set(Rect::new(100.0, 50.0, 640.0, 336.0));
        tile.placed.set(Rect::new(100.0, 50.0, 640.0, 336.0));
        window.frame(ms(1000));
        Fixture {
            shell,
            window,
            tile,
        }
    }

    fn entry(address: &str, x: f64, y: f64, w: f64, h: f64) -> WindowEntry {
        WindowEntry {
            window: Window {
                address: address.to_owned(),
                workspace: 1,
                ..Window::default()
            },
            x,
            y,
            width: w,
            height: h,
            app_id: "org.example.App".to_owned(),
            title: format!("Window {address}"),
        }
    }

    fn desk_with(windows: Vec<WindowEntry>) -> DeskEntry {
        let mut desk = empty_desk("workspace:1", 1);
        desk.desk.windows = windows.iter().map(|entry| entry.window.clone()).collect();
        desk.windows = windows;
        desk
    }

    fn frame(texture: &hypertk::scene::LiveTexture, width: u32, height: u32, serial: u64) {
        texture.set_frame(Some(LiveFrame {
            texture: hypertk::scene::TextureId(1),
            size: (width, height),
            transform: hypertk::scene::BufferTransform::Normal,
            serial,
        }));
    }

    #[test]
    fn labels_name_numeric_desks() {
        // /^-?\d+$/.test(name) ? qsTr("Desktop %1").arg(name) : name
        assert_eq!(desk_label("3"), "Desktop 3");
        assert_eq!(desk_label("-98"), "Desktop -98");
        assert_eq!(desk_label("work"), "work");
        assert_eq!(desk_label("1a"), "1a");
        assert_eq!(desk_label(""), "");
        assert_eq!(desk_label("-"), "-");
        let f = fixture_with(POINTER, Thumbnails::none(), empty_desk("workspace:4", 4));
        assert_eq!(f.tile.label.get(), "Desktop 4");
        assert_eq!(f.tile.chip_text.text.get(), "Desktop 4");
    }

    #[test]
    fn the_tile_springs_to_the_layout_and_follows_placed() {
        let f = fixture_with(POINTER, Thumbnails::none(), empty_desk("workspace:1", 1));
        let tile = &f.tile;
        // Made: the springs are at the layout's place (Component.onCompleted: jump()).
        assert_eq!((tile.layout_x.get(), tile.layout_y.get()), (100.0, 50.0));
        // animateMoves off: a new place at once.
        tile.layout_rect.set(Rect::new(300.0, 60.0, 640.0, 336.0));
        assert_eq!((tile.layout_x.get(), tile.layout_y.get()), (300.0, 60.0));
        // animateMoves on: REFLOW's spring frame by frame.
        tile.animate_moves.set(true);
        tile.layout_rect.set(Rect::new(0.0, 60.0, 640.0, 336.0));
        assert_eq!(tile.layout_x.get(), 300.0);
        f.window.frame(ms(1016));
        let step = motion::step(
            300.0,
            0.0,
            0.0,
            motion::REFLOW.stiffness,
            motion::REFLOW.damping_ratio,
            1000.0 / 60.0,
        );
        assert_eq!(tile.layout_x.get(), step.value);
        // The item: placed plus the spawn and dismiss springs, scaled by curveScale.
        tile.placed.set(Rect::new(10.0, 20.0, 400.0, 210.0));
        tile.curve_scale.set(0.9);
        assert_eq!(tile.item.x.get(), 10.0);
        assert_eq!(tile.item.y.get(), 20.0);
        assert_eq!(
            (tile.item.width.get(), tile.item.height.get()),
            (400.0, 210.0)
        );
        assert_eq!(tile.item.scale.get(), 0.9);
        assert_eq!(tile.tile_scale.get(), 400.0 / 1280.0);
        // dismissLength: to the bottom edge over 0.975.
        assert_eq!(tile.dismiss_length.get(), (60.0 + 336.0) / 0.975);
    }

    #[test]
    fn a_dismiss_drag_follows_the_finger_and_a_release_leaves_or_springs_back() {
        let f = fixture_with(POINTER, Thumbnails::none(), empty_desk("workspace:1", 1));
        let tile = &f.tile;
        let dismissed = Rc::new(Cell::new(0));
        let _s = {
            let dismissed = dismissed.clone();
            tile.dismissed
                .connect(move |()| dismissed.set(dismissed.get() + 1))
        };
        // Upwards fully, downwards with resistance (Motion.dismissDrag).
        tile.drag(-80.0);
        assert_eq!(tile.dismiss_spring.value.get(), -80.0);
        assert_eq!(tile.item.y.get(), 50.0 - 80.0);
        tile.drag(40.0);
        assert_eq!(
            tile.dismiss_spring.value.get(),
            motion::dismiss_drag(40.0, 1.0)
        );
        // Released short of half the way and slow: back with the finger's velocity (px/ms × 1000).
        tile.drag(-100.0);
        tile.release(-0.5);
        assert!(!motion::dismiss_commits(
            -100.0,
            -0.5,
            tile.dismiss_length.get(),
            1.0
        ));
        assert!(!tile.committed.get());
        assert_eq!(tile.dismiss_spring.target.get(), 0.0);
        assert_eq!(tile.dismiss_spring.velocity.get(), -500.0);
        // Flung up: committed, towards -dismissLength - dp(24), fading as it goes, dismissed once past.
        tile.dismiss_spring.jump(Some(-100.0));
        tile.release(-2.0);
        assert!(tile.committed.get());
        let length = tile.dismiss_length.get();
        assert_eq!(tile.dismiss_spring.target.get(), -length - 24.0);
        assert_eq!(tile.dismiss_spring.velocity.get(), -2000.0);
        let opacity = (1.0 + -100.0 / length) as f32;
        assert!((tile.item.opacity.get() - opacity).abs() < 1e-6);
        // A committed tile follows no finger.
        tile.drag(-10.0);
        assert_eq!(tile.dismiss_spring.value.get(), -100.0);
        let mut t = 1000;
        while dismissed.get() == 0 && t < 4000 {
            t += 16;
            f.window.frame(ms(t));
        }
        assert_eq!(dismissed.get(), 1);
        assert!(tile.gone.get());
        assert!(tile.dismiss_spring.value.get() <= -length);
        f.window.frame(ms(t + 16));
        assert_eq!(dismissed.get(), 1, "once");
        // dismiss(v): no upward velocity is kept downwards (min(0, v × 1000)).
        let other = fixture_with(POINTER, Thumbnails::none(), empty_desk("workspace:2", 2));
        other.tile.dismiss(0.7);
        assert_eq!(other.tile.dismiss_spring.velocity.get(), 0.0);
    }

    #[test]
    fn spawn_comes_in_from_the_side_and_jump_to_place_resets_the_springs() {
        let f = fixture_with(POINTER, Thumbnails::none(), empty_desk("workspace:1", 1));
        let tile = &f.tile;
        tile.spawn(200.0);
        assert_eq!(tile.spawn_spring.value.get(), 200.0);
        assert_eq!(tile.spawn_spring.target.get(), 0.0);
        assert_eq!(
            tile.spawn_spring.stiffness.get(),
            motion::NEW_DESK.stiffness
        );
        assert_eq!(tile.item.x.get(), 300.0);
        f.window.frame(ms(1016));
        let step = motion::step(200.0, 0.0, 0.0, 380.0, 0.8, 1000.0 / 60.0);
        assert_eq!(tile.spawn_spring.value.get(), step.value);
        tile.drag(-30.0);
        tile.jump_to_place();
        assert_eq!(tile.spawn_spring.value.get(), 0.0);
        assert_eq!(tile.dismiss_spring.value.get(), 0.0);
        // shiftLayout: offset from the layout, springing back.
        tile.shift_layout(50.0);
        assert_eq!(tile.layout_x.get(), 150.0);
        tile.settle_layout();
        assert_eq!(tile.layout_x.get(), 100.0);
    }

    #[test]
    fn windows_are_miniatures_kept_by_address_and_window_at_finds_the_topmost() {
        let desk = desk_with(vec![
            entry("a1", 0.0, 0.0, 640.0, 400.0),
            entry("b2", 320.0, 200.0, 640.0, 400.0),
        ]);
        let f = fixture_with(POINTER, Thumbnails::none(), desk);
        let tile = &f.tile;
        assert_eq!(tile.miniature_addresses(), ["a1", "b2"]);
        // Scaled by tileScale = 640 / 1280 (Layout.miniature).
        let first = tile.window_item("a1").expect("a1");
        assert_eq!(
            (
                first.x.get(),
                first.y.get(),
                first.width.get(),
                first.height.get()
            ),
            (0.0, 0.0, 320.0, 200.0)
        );
        let second = tile.window_item("b2").expect("b2");
        assert_eq!((second.x.get(), second.y.get()), (160.0, 100.0));
        // Where they overlap, the later (upper) one.
        assert_eq!(tile.window_at(200.0, 150.0), "b2");
        assert_eq!(tile.window_at(10.0, 10.0), "a1");
        assert_eq!(tile.window_at(600.0, 330.0), "");
        // A carried or hidden window is not there.
        tile.carried_window.set("b2".to_owned());
        assert_eq!(tile.window_at(200.0, 150.0), "a1");
        tile.carried_window.set(String::new());
        tile.hidden_windows.set(BTreeMap::from([(
            "b2".to_owned(),
            HiddenWindow {
                key: "workspace:1".to_owned(),
                until: 0.0,
            },
        )]));
        assert_eq!(tile.window_at(200.0, 150.0), "a1");
        tile.hidden_windows.set(BTreeMap::from([(
            "b2".to_owned(),
            HiddenWindow {
                key: "workspace:9".to_owned(),
                until: 0.0,
            },
        )]));
        assert_eq!(
            tile.window_at(200.0, 150.0),
            "b2",
            "hidden from another desk only"
        );
        tile.hidden_windows.set(BTreeMap::from([(
            "b2".to_owned(),
            HiddenWindow {
                key: "*".to_owned(),
                until: 0.0,
            },
        )]));
        assert_eq!(
            tile.window_at(200.0, 150.0),
            "a1",
            "\"*\" hides it everywhere"
        );
        tile.hidden_windows.set(BTreeMap::new());
        // A new order keeps the miniatures (the same items), restacked.
        let kept = tile.window_item("a1").expect("a1");
        tile.desk.set(desk_with(vec![
            entry("b2", 320.0, 200.0, 640.0, 400.0),
            entry("a1", 0.0, 0.0, 640.0, 400.0),
            entry("c3", 0.0, 0.0, 100.0, 100.0),
        ]));
        assert_eq!(tile.miniature_addresses(), ["b2", "a1", "c3"]);
        assert_eq!(tile.window_item("a1").expect("a1"), kept);
        assert_eq!(tile.window_at(200.0, 150.0), "a1");
        tile.desk
            .set(desk_with(vec![entry("c3", 0.0, 0.0, 100.0, 100.0)]));
        assert_eq!(tile.miniature_addresses(), ["c3"]);
        assert!(kept.is_destroyed());
    }

    #[test]
    fn pictured_needs_a_picture_in_every_window_and_a_desk_without_windows_never_is() {
        type Made = Vec<(String, hypertk::scene::LiveTexture, Signal<()>)>;
        let made: Rc<RefCell<Made>> = Rc::default();
        let thumbnails = {
            let made = made.clone();
            Thumbnails::with_factory(move |address, _live| {
                let thumbnail = Thumbnail::detached();
                made.borrow_mut().push((
                    address.to_owned(),
                    thumbnail.texture.clone(),
                    thumbnail.stopped.clone(),
                ));
                Some(thumbnail)
            })
        };
        let f = fixture_with(
            POINTER,
            thumbnails.clone(),
            desk_with(vec![
                entry("a1", 0.0, 0.0, 640.0, 400.0),
                entry("b2", 0.0, 0.0, 1280.0, 672.0),
            ]),
        );
        let tile = &f.tile;
        assert!(made.borrow().is_empty(), "not live: no pictures");
        assert!(!tile.pictured.get());
        tile.live.set(true);
        assert_eq!(made.borrow().len(), 2);
        assert!(!tile.pictured.get());
        let textures: Vec<_> = made.borrow().iter().map(|(_, t, _)| t.clone()).collect();
        frame(&textures[0], 640, 400, 1);
        assert!(!tile.pictured.get());
        frame(&textures[1], 1280, 672, 1);
        assert!(tile.pictured.get());
        // The picture keeps its aspect inside the miniature; an exact fit hides the plain surface.
        let miniature = tile.miniatures.get().0[1].clone();
        assert_eq!(miniature.capture.width.get(), 640.0);
        assert_eq!(miniature.capture.height.get(), 336.0);
        assert!(!miniature.fallback.visible.get());
        // A picture of another shape is smaller than the window: the surface shows around it.
        frame(&textures[1], 1000, 1000, 2);
        assert_eq!(miniature.capture.width.get(), 336.0);
        assert!(miniature.fallback.visible.get());
        // Not live: the pictures go.
        tile.live.set(false);
        assert!(!tile.pictured.get());
        let empty = fixture_with(POINTER, thumbnails, empty_desk("workspace:3", 3));
        empty.tile.live.set(true);
        assert!(
            !empty.tile.pictured.get(),
            "a desk without windows never is"
        );
        assert!(empty.tile.empty_icon.item.visible.get());
        assert_eq!(empty.tile.empty_icon.name.get(), "desktop_windows");
    }

    #[test]
    fn a_stopped_picture_restarts_after_300_ms_at_most_five_times() {
        let event_loop = EventLoop::current().unwrap_or_else(|| EventLoop::new().expect("a loop"));
        let made: Rc<RefCell<Vec<Signal<()>>>> = Rc::default();
        let thumbnails = {
            let made = made.clone();
            Thumbnails::with_factory(move |_address, _live| {
                let thumbnail = Thumbnail::detached();
                made.borrow_mut().push(thumbnail.stopped.clone());
                Some(thumbnail)
            })
        };
        let f = fixture_with(
            POINTER,
            thumbnails,
            desk_with(vec![entry("a1", 0.0, 0.0, 640.0, 400.0)]),
        );
        let tile = &f.tile;
        tile.live.set(true);
        assert_eq!(made.borrow().len(), 1);
        let miniature = tile.miniatures.get().0[0].clone();
        let run_until = |done: &dyn Fn() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(3);
            while !done() && Instant::now() < deadline {
                event_loop.dispatch(Some(ms(10))).expect("the loop");
            }
            done()
        };
        for restart in 1..=MAX_RESTARTS {
            let last = made.borrow().last().cloned().expect("a picture");
            let started = Instant::now();
            last.emit(());
            assert!(miniature.restarting.get(), "off for a moment");
            assert!(miniature.capture.source.get().is_none());
            assert!(
                run_until(&|| made.borrow().len() == restart as usize + 1),
                "restart {restart}"
            );
            assert!(started.elapsed() >= ms(RESTART_MS - 5), "after 300 ms");
        }
        // The sixth stop is final.
        let last = made.borrow().last().cloned().expect("a picture");
        last.emit(());
        assert!(!miniature.restarting.get());
        assert_eq!(made.borrow().len(), 6);
        // A change of live resets the count.
        tile.live.set(false);
        tile.live.set(true);
        assert_eq!(made.borrow().len(), 7);
        made.borrow().last().cloned().expect("a picture").emit(());
        assert!(miniature.restarting.get());
    }

    #[test]
    fn decorations_show_by_pointer_hover_focus_and_drop() {
        let f = fixture_with(POINTER, Thumbnails::none(), empty_desk("workspace:1", 1));
        let tile = &f.tile;
        assert!(tile.pointer.get());
        // Nothing hovered, focused or dropped on: no border, no dismiss button; the chip shows.
        assert!(!tile.border.visible.get());
        assert!(!tile.dismiss_button.visible.get());
        assert!(tile.chip.visible.get());
        assert_eq!(tile.chip.height.get(), 36.0);
        // Keyboard focus: the outline border and the dismiss button; a drop target: the primary border.
        tile.keyboard_focused.set(true);
        assert!(tile.border.visible.get());
        assert_eq!(tile.border.border_color.get(), f.shell.theme.outline.get());
        assert!(tile.dismiss_button.visible.get());
        assert_eq!(tile.dismiss_button.x.get(), 640.0 - 24.0 - 12.0);
        assert_eq!(tile.border.border_width.get(), 3.0);
        tile.drop_target.set(true);
        assert_eq!(tile.border.border_color.get(), f.shell.theme.primary.get());
        // Below full decorations no border or button; at 0 no chip.
        tile.decorations.set(0.5);
        assert!(!tile.border.visible.get());
        assert!(!tile.dismiss_button.visible.get());
        assert!(tile.chip.visible.get());
        tile.decorations.set(0.0);
        assert!(!tile.chip.visible.get());
        // Committed: no border.
        tile.decorations.set(1.0);
        tile.committed.set(true);
        assert!(!tile.border.visible.get());
        // A touch-first screen: no dismiss button, a 44 dp chip.
        let touch = fixture_with(TOUCH, Thumbnails::none(), empty_desk("workspace:1", 1));
        touch.tile.keyboard_focused.set(true);
        assert!(!touch.tile.pointer.get());
        assert!(!touch.tile.dismiss_button.visible.get());
        assert_eq!(touch.tile.chip.height.get(), 44.0);
        // A narrow tile has no room for the chip (room > dp(40)).
        touch.tile.placed.set(Rect::new(0.0, 0.0, 50.0, 30.0));
        assert!(!touch.tile.chip.visible.get());
    }

    #[test]
    fn a_window_header_shows_on_large_enough_miniatures() {
        let f = fixture_with(
            POINTER,
            Thumbnails::none(),
            desk_with(vec![
                entry("a1", 0.0, 0.0, 640.0, 400.0),
                entry("b2", 0.0, 0.0, 100.0, 60.0),
            ]),
        );
        let tile = &f.tile;
        let list = tile.miniatures.get().0.clone();
        // 320 × 200: roomy (≥ 96 dp), the title shows; the close button only for a hovering pointer.
        assert!(list[0].header.visible.get());
        assert!(list[0].title.visible.get());
        assert_eq!(list[0].title.text.get(), "Window a1");
        assert!(!list[0].window_close.visible.get());
        // 50 × 30: no header (< 48 dp high).
        assert!(!list[1].header.visible.get());
        tile.decorations.set(0.0);
        assert!(!list[0].header.visible.get());
        // The app's name without a desktop entry: its id.
        assert_eq!(list[0].icons[0].name.get(), "org.example.App");
        assert_eq!(list[0].icons[0].source.get(), "");
        assert!(list[0].icons[0].tile.visible.get());
        assert_eq!(list[0].icons[0].letter.text.get(), "O");
    }

    #[test]
    fn buttons_emit_their_signals() {
        let f = fixture_with(
            POINTER,
            Thumbnails::none(),
            desk_with(vec![entry("a1", 0.0, 0.0, 640.0, 400.0)]),
        );
        let tile = &f.tile;
        let clicked = Rc::new(Cell::new(0));
        let _s = {
            let clicked = clicked.clone();
            tile.dismiss_clicked
                .connect(move |()| clicked.set(clicked.get() + 1))
        };
        tile.keyboard_focused.set(true);
        f.window.frame(ms(1016));
        // A click in the dismiss button (in the window: the tile at 100, 50; the button at width - 36, 12).
        let (x, y) = (100.0 + 640.0 - 36.0 + 12.0, 50.0 + 12.0 + 12.0);
        let at = hypertk::core::geom::Point::new(x, y);
        let primary = hypertk::input::Button::Primary;
        f.window
            .mouse(hypertk::input::MotionAction::Down, primary, at, ms(2000));
        f.window
            .mouse(hypertk::input::MotionAction::Up, primary, at, ms(2050));
        assert_eq!(clicked.get(), 1);
        assert!(!tile.dismiss_hover.hovered.get() || tile.dismiss_button.visible.get());
        let _ = &tile.close_window_clicked;
    }
}
