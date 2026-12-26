// Ported from hyper-shell (Apache-2.0):
//   Modules/Home/DesktopGrid.qml
// See LICENSES/Apache-2.0.txt.
//
// The desktop follows Launcher3's Workspace and CellLayout (AOSP android17-qpr2-release) as the QML file describes it.
//
// PORT: the `Repeater` over `items` is a HyperTK `Repeater` over a model following `items` by id (a cell keeps its
// delegate while its item stays, its data updated in place; the QML makes them again, which looks the same). The
// icons' `layer.effect: MultiEffect` is a `MultiEffect` item holding the cells, its shadow on while there are items.
// The `Repeater` of the two outlines (model 2 while spring-loaded and dragged here, else 0) is the two outlines in an
// item shown under the same condition. `Qt.callLater(fit)` is a `CallLater`.
//
// Owner: p3-home.

use std::rc::{Rc, Weak};

use hyper_shell_logic::app_drawer::all_apps_layout::DockEdge;
use hyper_shell_logic::core::drag_motion;
use hyper_shell_logic::core::home_grid::{self, Cell, Layout, Placement};
use hyper_shell_logic::core::home_items::{Kind, Resolved};
use hyper_shell_logic::core::profile::Edge;
use hyper_shell_logic::geometry::Rect;
use hyper_shell_logic::home::home_desktop::{self, GridInput, IconMetrics, IconMetricsInput};
use hypertk::anim::Easing;
use hypertk::input::{CursorShape, DeviceSet};
use hypertk::model::model_from_prop;
use hypertk::{Anim, Delegate, HoverHandler, Item, Memo, MultiEffect, Prop, Rectangle, Repeater};

use crate::context::Shell;
use crate::core::drag_controller::{DragController, DragPhase};
use crate::core::now_ms;
use crate::core::screen_profile::ScreenProfile;
use crate::widgets::app_icon::AppIcon;
use crate::widgets::drop_outline::DropOutline;
use crate::widgets::folder_icon::PreviewItem;
use crate::widgets::icon::CallLater;

/// `mode`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GridMode {
    /// The desktop on the wallpaper (it also fits its items into a grid that changed with the screen).
    #[default]
    Static,
    /// Launcher3's spring-loaded desktop during a drag (the home overlay's): outlines, reorders, folder rings.
    SpringLoaded,
}

/// A desktop item as drawn (`decorate(entry)`): `{ id, kind, app, name, iconName, folderItems, col, row }`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DesktopItem {
    pub id: String,
    /// "app" or "folder".
    pub kind: String,
    pub app: String,
    pub name: String,
    /// The theme icon of an app ("" for a folder or an app without one).
    pub icon_name: String,
    pub col: i32,
    pub row: i32,
    /// A folder's apps (empty for an app).
    pub folder_items: Vec<PreviewItem>,
}

/// How long after a touch a moving pointer lights the icons again, ms (`HoverHandler.onPointChanged`).
const HOVER_AFTER_TOUCH_MS: f64 = 500.0;
/// The folder creation ring's accept animation (PreviewBackground.animateToAccept: CONSUMPTION_ANIMATION_DURATION).
const RING_MS: u64 = 100;
/// PreviewBackground's ACCEPT_SCALE_FACTOR.
const RING_ACCEPT_SCALE: f32 = 1.2;

/// The desktop of one screen (`DesktopGrid.qml`): the apps and folders placed on it in the cells of the screen's grid
/// option inside the work area, each an icon with its label at all apps' icon size. It takes no input itself: the
/// window it is in finds the item under a point (`item_at`) and feeds the presses.
#[allow(
    dead_code,
    reason = "the QML component's members (docs/SHELL-P3.md) and the elements it keeps; not every member has a reader yet"
)]
pub struct DesktopGrid {
    /// The item (fill the window with it: its coordinates are the window's).
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    pub mode: Prop<GridMode>,
    /// `pressedItem`: the id of the item under the press, "" for none.
    pub pressed_item: Prop<String>,
    /// `pressShown`.
    pub press_shown: Prop<bool>,
    /// `hoverEnabled`.
    pub hover_enabled: Prop<bool>,
    /// `pointerLive`: the pointer has moved since the last touch.
    pub pointer_live: Prop<bool>,
    /// `screenName`.
    pub screen_name: String,
    /// `icons`: `Desktop.iconMetrics(...)` (all apps' icon size on this screen).
    pub icons: Memo<IconMetrics>,
    /// `layout`: `Desktop.grid(...)`.
    pub layout: Memo<Layout>,
    /// `items`: this screen's desktop, resolved and decorated.
    pub items: Memo<Vec<DesktopItem>>,
    /// `placements`: `Desktop.zonePlacements(items)`.
    pub placements: Memo<Vec<Placement>>,
    /// `drawnPlacements`: spring-loaded during a drag here, with the pending reorder's cells.
    pub drawn_placements: Memo<Vec<Placement>>,
    /// `dragged`: what the dragged item looks like, for its outline.
    pub dragged: Memo<Option<DesktopItem>>,
    /// `outlineKey`: `"col,row"` while a drop there would place the icon, else "".
    pub outline_key: Memo<String>,
    /// `outlineTurn` (0 or 1) and `outlineCells`: the two outlines take turns.
    pub outline_turn: Prop<usize>,
    pub outline_cells: Prop<[Option<Cell>; 2]>,
    shell: Shell,
    this: Weak<DesktopGrid>,
    /// The model's rows (`items`), kept with the grid.
    _rows: Prop<Vec<DesktopItem>>,
    /// `touchedAt`.
    touched_at: Prop<f64>,
    /// `springLoaded`.
    spring_loaded: Memo<bool>,
    /// `dragHere`.
    drag_here: Memo<bool>,
    /// `gridKey`.
    grid_key: Memo<String>,
    /// The icon layer (`iconLayer` with its shadow).
    icon_layer: MultiEffect,
    cells: Repeater<DesktopItem>,
    /// The two outlines and the item that holds them.
    outlines: [Rc<DropOutline>; 2],
    outline_layer: Item,
    hover: HoverHandler,
    fit_later: CallLater,
}

/// `decorate(entry)` with the shell's entries.
fn decorate(shell: &Shell, entry: &Resolved) -> DesktopItem {
    if entry.kind == Kind::Folder {
        return DesktopItem {
            id: entry.id.clone(),
            kind: "folder".to_owned(),
            app: String::new(),
            name: entry.name.clone(),
            icon_name: String::new(),
            folder_items: entry
                .entries
                .iter()
                .map(|member| {
                    let member_entry = shell.home_items.entry_of(&member.app);
                    PreviewItem {
                        id: member.id.clone(),
                        kind: "app".to_owned(),
                        app: member.app.clone(),
                        icon_name: member_entry
                            .as_ref()
                            .map(|entry| entry.icon().to_owned())
                            .unwrap_or_default(),
                        name: member_entry
                            .as_ref()
                            .map(|entry| entry.name().to_owned())
                            .filter(|name| !name.is_empty())
                            .unwrap_or_else(|| member.app.clone()),
                    }
                })
                .collect(),
            col: entry.col.unwrap_or(-1),
            row: entry.row.unwrap_or(-1),
        };
    }
    let desktop_entry = shell.home_items.entry_of(&entry.app);
    let entry_name = desktop_entry
        .as_ref()
        .map(|found| found.name().to_owned())
        .unwrap_or_default();
    let name = [entry_name, entry.name.clone(), entry.app.clone()]
        .into_iter()
        .find(|name| !name.is_empty())
        .unwrap_or_default();
    DesktopItem {
        id: entry.id.clone(),
        kind: "app".to_owned(),
        app: entry.app.clone(),
        name,
        icon_name: desktop_entry
            .map(|found| found.icon().to_owned())
            .unwrap_or_default(),
        folder_items: Vec::new(),
        col: entry.col.unwrap_or(-1),
        row: entry.row.unwrap_or(-1),
    }
}

impl DesktopGrid {
    /// The grid of a screen, static (the owner sets `mode`); fitted once its items are ready
    /// (`Component.onCompleted: Qt.callLater(fit)`).
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>) -> Rc<DesktopGrid> {
        let drag = shell.drag_controller.clone();
        let screen_name = profile.screen.name.clone();
        let item = Item::new();
        item.set_debug_name("DesktopGrid");
        let mode = Prop::new(GridMode::Static);
        let spring_loaded = {
            let mode = mode.clone();
            Memo::new(move || mode.get() == GridMode::SpringLoaded)
        };
        let icons = {
            let profile = profile.clone();
            Memo::new(move || {
                let area = profile.drawer_area.get();
                let dp = |value: f64| profile.dp(value);
                home_desktop::icon_metrics(&IconMetricsInput {
                    large_screen: profile.large_screen.get(),
                    touch_first: profile.touch_first.get(),
                    area_width: area.width,
                    area_height: area.height,
                    screen_width: profile.screen.width.get(),
                    screen_height: profile.screen.height.get(),
                    px_per_dp: Some(profile.px_per_dp.get()),
                    dp: Some(&dp),
                    dock_edge: match profile.dock_edge.get() {
                        Edge::Right => DockEdge::Right,
                        Edge::Bottom => DockEdge::Bottom,
                    },
                })
            })
        };
        let layout = {
            let (profile, icons) = (profile.clone(), icons.clone());
            Memo::new(move || {
                let metrics = profile.metrics.get();
                let icons = icons.get();
                let dp = |value: f64| profile.dp(value);
                home_desktop::grid(&GridInput {
                    work_area: profile.work_area.get(),
                    width_dp: metrics.width_dp,
                    height_dp: metrics.height_dp,
                    large_screen: profile.large_screen.get(),
                    touch_first: profile.touch_first.get(),
                    icon_size: icons.icon_size,
                    label_line_height: Some(icons.label_line_height),
                    dp: Some(&dp),
                })
            })
        };
        let grid_key = {
            let layout = layout.clone();
            Memo::new(move || layout.with(|layout| format!("{}x{}", layout.columns, layout.rows)))
        };
        // The desktop entries load after the shell starts: their list is read (through entryOf) so that the names and
        // icons follow.
        let items = {
            let (shell, screen_name) = (shell.clone(), screen_name.clone());
            Memo::new(move || {
                shell.services.desktop_entries.entries.with(|_| ());
                shell
                    .home_items
                    .desktop(&screen_name)
                    .iter()
                    .map(|entry| decorate(&shell, entry))
                    .collect::<Vec<_>>()
            })
        };
        let placements = {
            let (shell, screen_name) = (shell.clone(), screen_name.clone());
            Memo::new(move || {
                home_desktop::zone_placements(&shell.home_items.desktop(&screen_name))
            })
        };
        let drag_here = {
            let (drag, screen_name) = (drag.clone(), screen_name.clone());
            Memo::new(move || drag.active.get() && drag.screen.with(|on| *on == screen_name))
        };
        let drawn_placements = {
            let (spring_loaded, drag_here, placements, drag) = (
                spring_loaded.clone(),
                drag_here.clone(),
                placements.clone(),
                drag.clone(),
            );
            Memo::new(move || {
                if spring_loaded.get() && drag_here.get() {
                    let preview = drag.reorder_preview.get();
                    placements.with(|placements| {
                        home_desktop::with_preview(placements, preview.as_deref())
                    })
                } else {
                    placements.get()
                }
            })
        };
        let dragged = {
            let (shell, drag, drag_here) = (shell.clone(), drag.clone(), drag_here.clone());
            Memo::new(move || {
                shell.home_items.model.with(|_| ());
                let item = drag.item.get()?;
                if !drag_here.get() {
                    return None;
                }
                if !item.id.is_empty()
                    && let Some(resolved) = shell.home_items.resolve(&item.id)
                {
                    return Some(decorate(&shell, &resolved));
                }
                Some(decorate(
                    &shell,
                    &Resolved {
                        id: String::new(),
                        kind: item.kind,
                        app: item.app.clone(),
                        name: item.name.clone(),
                        ..Resolved::default()
                    },
                ))
            })
        };
        let outline_key = {
            let (drag, drag_here) = (drag.clone(), drag_here.clone());
            Memo::new(move || {
                if !drag_here.get() || drag.phase.get() != DragPhase::Dragging {
                    return String::new();
                }
                let preview_set = drag.reorder_preview.with(Option::is_some);
                drag.target.with(|target| match target {
                    hyper_shell_logic::core::drag_targets::Target::Desktop(drop)
                        if drop.mode == home_grid::DropKind::Place
                            || (drop.mode == home_grid::DropKind::Reorder && preview_set) =>
                    {
                        format!("{},{}", drop.col, drop.row)
                    }
                    _ => String::new(),
                })
            })
        };

        let pressed_item = Prop::new(String::new());
        let press_shown = Prop::new(false);
        let hover_enabled = Prop::new(false);
        let pointer_live = Prop::new(true);

        // The icons, with Launcher3's text shadow on the wallpaper (BubbleTextView's ShadowInfo on the workspace).
        let icon_layer = MultiEffect::new();
        icon_layer.set_debug_name("DesktopGrid.iconLayer");
        item.add_child(&icon_layer);
        icon_layer.anchors().fill(Some(&item));
        {
            let (items, visible) = (items.clone(), item.visible.clone());
            icon_layer
                .shadow_enabled
                .bind(move || items.with(|items| !items.is_empty()) && visible.get());
        }
        icon_layer.shadow_blur.set(0.25);
        icon_layer.shadow_opacity.set(0.55);
        {
            let profile = profile.clone();
            icon_layer
                .shadow_vertical_offset
                .bind(move || profile.dp(1.0) as f32);
        }
        {
            let theme = shell.theme.clone();
            icon_layer.shadow_color.bind(move || theme.shadow.get());
        }

        let cells = {
            let context = CellContext {
                shell: shell.clone(),
                profile: profile.clone(),
                screen_name: screen_name.clone(),
                layout: layout.clone(),
                icons: icons.clone(),
                drawn_placements: drawn_placements.clone(),
                spring_loaded: spring_loaded.clone(),
                drag_here: drag_here.clone(),
                pressed_item: pressed_item.clone(),
                press_shown: press_shown.clone(),
                hover_enabled: hover_enabled.clone(),
                pointer_live: pointer_live.clone(),
            };
            Repeater::new(move |delegate: &Delegate<DesktopItem>| context.cell(delegate))
        };
        icon_layer.add_child(&cells);
        let rows = Prop::new(Vec::new());
        {
            let items = items.clone();
            rows.bind(move || items.get());
        }
        cells
            .model
            .set(Some(model_from_prop(&rows, |entry: &DesktopItem| {
                entry.id.clone()
            })));

        // Where the dragged icon will land.
        let outline_layer = Item::new();
        outline_layer.set_debug_name("DesktopGrid.outlines");
        item.add_child(&outline_layer);
        {
            let (spring_loaded, drag_here) = (spring_loaded.clone(), drag_here.clone());
            outline_layer
                .visible
                .bind(move || spring_loaded.get() && drag_here.get());
        }
        let outline_turn = Prop::new(0usize);
        let outline_cells: Prop<[Option<Cell>; 2]> = Prop::new([None, None]);
        let make_outline = |index: usize| {
            let outline = DropOutline::new(shell, profile.clone());
            outline_layer.add_child(&outline.item);
            let cell = {
                let cells = outline_cells.clone();
                Memo::new(move || cells.with(|cells| cells[index]))
            };
            let icon = {
                let (cell, layout) = (cell.clone(), layout.clone());
                Memo::new(move || {
                    cell.get().map(|cell| {
                        layout.with(|layout| home_grid::icon_rect(layout, cell.col, cell.row))
                    })
                })
            };
            {
                let icon = icon.clone();
                outline
                    .item
                    .x
                    .bind(move || icon.get().map_or(0.0, |icon| icon.x as f32));
            }
            outline
                .item
                .y
                .bind(move || icon.get().map_or(0.0, |icon| icon.y as f32));
            {
                let layout = layout.clone();
                outline
                    .size
                    .bind(move || layout.with(|layout| layout.icon_size));
            }
            {
                let dragged = dragged.clone();
                outline.icon_name.bind(move || {
                    dragged.with(|item| {
                        item.as_ref()
                            .map(|item| item.icon_name.clone())
                            .unwrap_or_default()
                    })
                });
            }
            {
                let dragged = dragged.clone();
                outline.label.bind(move || {
                    dragged.with(|item| {
                        item.as_ref()
                            .map(|item| item.name.clone())
                            .unwrap_or_default()
                    })
                });
            }
            {
                let dragged = dragged.clone();
                outline.folder_items.bind(move || {
                    dragged.with(|item| {
                        item.as_ref()
                            .filter(|item| item.kind == "folder")
                            .map(|item| item.folder_items.clone())
                    })
                });
            }
            {
                let (turn, key) = (outline_turn.clone(), outline_key.clone());
                outline.shown.bind(move || {
                    cell.get().is_some() && turn.get() == index && !key.with(String::is_empty)
                });
            }
            outline
        };
        let outlines = [make_outline(0), make_outline(1)];

        // The pointer moving (not a cursor left behind by a finger, nor the motion that put it there) makes hover live
        // again.
        let hover = HoverHandler::new(&item);
        {
            let enabled = hover_enabled.clone();
            hover.enabled.bind(move || enabled.get());
        }
        hover.accepted_devices.set(DeviceSet::POINTER);

        let grid = Rc::new_cyclic(|this| DesktopGrid {
            this: this.clone(),
            item,
            profile,
            mode,
            pressed_item,
            press_shown,
            hover_enabled,
            pointer_live,
            screen_name,
            icons,
            layout,
            items,
            placements,
            drawn_placements,
            dragged,
            outline_key,
            outline_turn,
            outline_cells,
            shell: shell.clone(),
            touched_at: Prop::new(0.0),
            spring_loaded,
            drag_here,
            grid_key,
            icon_layer,
            cells,
            outlines,
            outline_layer,
            hover,
            fit_later: CallLater::new(),
            _rows: rows,
        });
        grid.connect();
        grid
    }

    /// The handlers (`onOutlineKeyChanged`, `onGridKeyChanged`, `Component.onCompleted`, `HomeItems.onReadyChanged`,
    /// the hover's `onPointChanged`), in the item's scope.
    fn connect(self: &Rc<Self>) {
        let scope = self.item.scope();
        let weak = Rc::downgrade(self);
        let with = |f: fn(&DesktopGrid)| {
            let weak: Weak<DesktopGrid> = weak.clone();
            move || {
                if let Some(grid) = weak.upgrade() {
                    f(&grid);
                }
            }
        };
        {
            let f = with(DesktopGrid::outline_key_changed);
            scope.add(self.outline_key.on_change(move |_| f()));
        }
        {
            let f = with(DesktopGrid::fit_soon);
            scope.add(self.grid_key.on_change(move |_| f()));
        }
        {
            let f = with(DesktopGrid::fit_soon);
            scope.add(self.shell.home_items.ready.on_change(move |_| f()));
        }
        {
            let f = with(DesktopGrid::pointer_moved);
            scope.add(self.hover.point.on_change(move |_| f()));
        }
        self.fit_soon();
    }

    /// `onOutlineKeyChanged`: off the grid's free cells the outline fades out where it was; else the other outline takes
    /// its turn at the new cell.
    fn outline_key_changed(&self) {
        if self.outline_key.get_untracked().is_empty() {
            return;
        }
        let Some(cell) = self
            .shell
            .drag_controller
            .target
            .with(|target| match target {
                hyper_shell_logic::core::drag_targets::Target::Desktop(drop) => Some(Cell {
                    col: drop.col,
                    row: drop.row,
                }),
                _ => None,
            })
        else {
            return;
        };
        let next = 1 - self.outline_turn.get_untracked();
        let mut cells = self.outline_cells.get_untracked();
        cells[next] = Some(cell);
        self.outline_cells.set(cells);
        self.outline_turn.set(next);
    }

    /// `HoverHandler.onPointChanged`.
    fn pointer_moved(&self) {
        if !self.pointer_live.get_untracked()
            && now_ms() - self.touched_at.get_untracked() > HOVER_AFTER_TOUCH_MS
        {
            self.pointer_live.set(true);
        }
    }

    /// `Qt.callLater(fit)`.
    fn fit_soon(&self) {
        let grid = self.this.clone();
        self.fit_later.call(move || {
            if let Some(grid) = grid.upgrade() {
                grid.fit();
            }
        });
    }

    /// `decorate(entry)`: an item as drawn (its name and icon from its desktop entry; a folder's name and apps).
    #[allow(
        dead_code,
        reason = "DesktopGrid.qml's interface (docs/SHELL-P3.md); its callers use the free function"
    )]
    pub fn decorate(&self, entry: &Resolved) -> DesktopItem {
        decorate(&self.shell, entry)
    }

    /// `placementOf(id)`: in `drawn_placements`.
    #[allow(
        dead_code,
        reason = "DesktopGrid.qml's interface (docs/SHELL-P3.md); the cells read the placements themselves"
    )]
    pub fn placement_of(&self, id: &str) -> Option<Placement> {
        self.drawn_placements.with(|placements| {
            placements
                .iter()
                .find(|placement| placement.item == id)
                .cloned()
        })
    }

    /// `itemAt(x, y)`: the item at a point of the window, `None` on the empty desktop.
    pub fn item_at(&self, x: f64, y: f64) -> Option<DesktopItem> {
        let layout = self.layout.get_untracked();
        let placements = self.placements.get_untracked();
        let placement = home_desktop::item_at(Some(&layout), &placements, x, y)?;
        self.items
            .get_untracked()
            .into_iter()
            .find(|entry| entry.id == placement.item)
    }

    /// `iconRectOf(id)`: an item's icon in the screen's logical px (an empty rect for an item not placed here).
    pub fn icon_rect_of(&self, id: &str) -> Rect {
        let placements = self.placements.get_untracked();
        let Some(placement) = placements.iter().find(|entry| entry.item == id) else {
            return Rect::default();
        };
        let layout = self.layout.get_untracked();
        home_grid::icon_rect(&layout, placement.col, placement.row)
    }

    /// `touched()`: a finger touched the screen: hover waits for the pointer to move again (500 ms).
    pub fn touched(&self) {
        self.pointer_live.set(false);
        self.touched_at.set(now_ms());
    }

    /// `fit()`: the static desktop fits its items into its grid (`HomeItems.fitDesktop`) once the settings are ready.
    pub fn fit(&self) {
        if !self.spring_loaded.get_untracked() && self.shell.home_items.ready.get_untracked() {
            let layout = self.layout.get_untracked();
            self.shell
                .home_items
                .fit_desktop(&self.screen_name, layout.columns, layout.rows);
        }
    }
}

/// What a cell's delegate reads of the grid.
struct CellContext {
    shell: Shell,
    profile: Rc<ScreenProfile>,
    screen_name: String,
    layout: Memo<Layout>,
    icons: Memo<IconMetrics>,
    drawn_placements: Memo<Vec<Placement>>,
    spring_loaded: Memo<bool>,
    drag_here: Memo<bool>,
    pressed_item: Prop<String>,
    press_shown: Prop<bool>,
    hover_enabled: Prop<bool>,
    pointer_live: Prop<bool>,
}

impl CellContext {
    /// A cell of the grid: the folder creation ring, the icon with its label and the pointing hand over it.
    fn cell(&self, delegate: &Delegate<DesktopItem>) -> Item {
        let data = delegate.data.clone();
        let drag: Rc<DragController> = self.shell.drag_controller.clone();
        let cell = Item::new();
        cell.set_debug_name("DesktopGrid.cell");
        let placement = {
            let (data, placements) = (data.clone(), self.drawn_placements.clone());
            Memo::new(move || {
                let id = data.with(|item| item.id.clone());
                placements.with(|placements| {
                    placements
                        .iter()
                        .find(|placement| placement.item == id)
                        .cloned()
                })
            })
        };
        let content = {
            let (placement, layout) = (placement.clone(), self.layout.clone());
            Memo::new(move || {
                placement.get().map(|placement| {
                    layout.with(|layout| {
                        home_grid::content_rect(layout, placement.col, placement.row)
                    })
                })
            })
        };
        let in_grid = {
            let (placement, layout) = (placement.clone(), self.layout.clone());
            Memo::new(move || {
                placement.get().is_some_and(|placement| {
                    layout.with(|layout| {
                        placement.col < layout.columns && placement.row < layout.rows
                    })
                })
            })
        };
        let accepting = {
            let (data, drag, drag_here) = (data.clone(), drag.clone(), self.drag_here.clone());
            Memo::new(move || {
                drag_here.get() && data.with(|item| drag.accepting_item.with(|on| *on == item.id))
            })
        };
        {
            let content = content.clone();
            cell.x
                .bind(move || content.get().map_or(0.0, |content| content.x as f32));
        }
        {
            let content = content.clone();
            cell.y
                .bind(move || content.get().map_or(0.0, |content| content.y as f32));
        }
        {
            let layout = self.layout.clone();
            cell.width
                .bind(move || layout.with(|layout| layout.cell_width as f32));
        }
        {
            let layout = self.layout.clone();
            cell.height
                .bind(move || layout.with(|layout| layout.content_height as f32));
        }
        // Launcher3 hides the picked up item's whole cell (Workspace.startDrag) and shows the dropped one once the icon
        // has landed.
        {
            let (in_grid, data, drag, screen) = (
                in_grid.clone(),
                data.clone(),
                drag.clone(),
                self.screen_name.clone(),
            );
            cell.visible.bind(move || {
                in_grid.get() && !data.with(|item| drag.hides_item(&screen, &item.id))
            });
        }
        let reorder = Anim::duration_ms(drag_motion::REORDER_ANIMATION_MS as u64);
        for behavior in [cell.x.behavior(reorder.clone()), cell.y.behavior(reorder)] {
            let spring_loaded = self.spring_loaded.clone();
            behavior.enabled.bind(move || spring_loaded.get());
        }

        // The folder creation ring behind an app that would take the drop as a folder (Workspace's mFolderCreateBg:
        // PreviewBackground.animateToAccept, ACCEPT_SCALE_FACTOR 1.2 in CONSUMPTION_ANIMATION_DURATION 100 ms).
        let ring = Rectangle::new();
        ring.set_debug_name("DesktopGrid.ring");
        cell.add_child(&ring);
        let ring_size = {
            let layout = self.layout.clone();
            Memo::new(move || layout.with(|layout| layout.icon_size * 0.92))
        };
        {
            let (size, width) = (ring_size.clone(), cell.width.clone());
            ring.x
                .bind(move || (f64::from(width.get()) - size.get()) as f32 / 2.0);
        }
        {
            let (size, layout) = (ring_size.clone(), self.layout.clone());
            ring.y.bind(move || {
                layout
                    .with(|layout| (layout.icon_top + (layout.icon_size - size.get()) / 2.0) as f32)
            });
        }
        {
            let size = ring_size.clone();
            ring.width.bind(move || size.get() as f32);
        }
        {
            let size = ring_size.clone();
            ring.height.bind(move || size.get() as f32);
        }
        {
            let size = ring_size.clone();
            ring.radius.bind(move || size.get() as f32 / 2.0);
        }
        {
            let theme = self.shell.theme.clone();
            ring.color
                .bind(move || theme.surface_container_highest.get());
        }
        {
            let profile = self.profile.clone();
            ring.border_width.bind(move || profile.dp(2.0) as f32);
        }
        {
            let theme = self.shell.theme.clone();
            ring.border_color.bind(move || theme.primary.get());
        }
        {
            let accepting = accepting.clone();
            ring.opacity
                .bind(move || if accepting.get() { 1.0 } else { 0.0 });
        }
        {
            let accepting = accepting.clone();
            ring.scale.bind(move || {
                if accepting.get() {
                    RING_ACCEPT_SCALE
                } else {
                    1.0
                }
            });
        }
        ring.scale
            .behavior(Anim::duration_ms(RING_MS).easing(Easing::InOutQuad));
        ring.opacity.behavior(Anim::duration_ms(RING_MS));
        {
            let (data, opacity) = (data.clone(), ring.opacity.clone());
            ring.visible
                .bind(move || data.with(|item| item.kind == "app") && opacity.get() > 0.0);
        }

        // The pointing hand over an icon, as over the panel.
        let hover = HoverHandler::new(&cell);
        {
            let enabled = self.hover_enabled.clone();
            hover.enabled.bind(move || enabled.get());
        }
        hover.accepted_devices.set(DeviceSet::POINTER);
        hover.cursor_shape.set(Some(CursorShape::Pointer));

        let icon = AppIcon::new(&self.shell, self.profile.clone());
        cell.add_child(&icon.item);
        icon.item.anchors().fill(Some(&cell));
        {
            let data = data.clone();
            icon.icon_name
                .bind(move || data.with(|item| item.icon_name.clone()));
        }
        {
            let data = data.clone();
            icon.label.bind(move || data.with(|item| item.name.clone()));
        }
        {
            let layout = self.layout.clone();
            icon.icon_size
                .bind(move || layout.with(|layout| layout.icon_size));
        }
        icon.label_lines.set(1);
        {
            let icons = self.icons.clone();
            icon.label_size
                .bind(move || icons.with(|icons| icons.label_size));
        }
        {
            let layout = self.layout.clone();
            icon.label_line_height
                .bind(move || layout.with(|layout| layout.label_line_height));
        }
        {
            let data = data.clone();
            icon.folder_items.bind(move || {
                data.with(|item| (item.kind == "folder").then(|| item.folder_items.clone()))
            });
        }
        {
            let data = data.clone();
            icon.running_apps.bind(move || {
                data.with(|item| {
                    if item.kind == "folder" {
                        item.folder_items
                            .iter()
                            .map(|member| member.app.clone())
                            .collect()
                    } else {
                        vec![item.app.clone()]
                    }
                })
            });
        }
        {
            let (data, accepting) = (data.clone(), accepting.clone());
            icon.accepting
                .bind(move || data.with(|item| item.kind == "folder") && accepting.get());
        }
        {
            let (data, shown, pressed) = (
                data.clone(),
                self.press_shown.clone(),
                self.pressed_item.clone(),
            );
            icon.pressed
                .bind(move || shown.get() && data.with(|item| pressed.with(|on| *on == item.id)));
        }
        {
            let (enabled, live, hovered, drag) = (
                self.hover_enabled.clone(),
                self.pointer_live.clone(),
                hover.hovered.clone(),
                drag.clone(),
            );
            icon.hovered
                .bind(move || enabled.get() && live.get() && hovered.get() && !drag.active.get());
        }
        let keep = (icon, hover, ring, placement, accepting);
        cell.scope().on_drop(move || drop(keep));
        cell
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hyper_shell_logic::core::drag_targets::{Source, Target};
    use hyper_shell_logic::core::home_grid::DropKind;
    use hyper_shell_logic::core::home_items::Container;
    use hypertk::core::geom::Size;
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::Shell;
    use crate::core::drag_controller::testing::{SCREEN, on_desktop, run_for, run_until, shell};
    use crate::core::drag_controller::{DragItem, Zone};
    use crate::core::screen_profile::ScreenInfo;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    struct Fixture {
        shell: Shell,
        profile: Rc<ScreenProfile>,
        window: HeadlessWindow,
        grid: Rc<DesktopGrid>,
    }

    fn fixture(mode: GridMode) -> Fixture {
        let shell = shell();
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed(SCREEN, 1280.0, 720.0, 1.0));
        let window = HeadlessWindow::new(Size::new(1280.0, 720.0));
        let grid = DesktopGrid::new(&shell, profile.clone());
        grid.mode.set(mode);
        window.content_item().add_child(&grid.item);
        grid.item.anchors().fill(Some(&window.content_item()));
        window.frame(ms(1000));
        Fixture {
            shell,
            profile,
            window,
            grid,
        }
    }

    #[test]
    fn layout_and_icons_are_the_desktop_logics() {
        let f = fixture(GridMode::Static);
        let profile = &f.profile;
        let dp = |value: f64| profile.dp(value);
        let icons = home_desktop::icon_metrics(&IconMetricsInput {
            large_screen: profile.large_screen.get(),
            touch_first: profile.touch_first.get(),
            area_width: profile.drawer_area.get().width,
            area_height: profile.drawer_area.get().height,
            screen_width: 1280.0,
            screen_height: 720.0,
            px_per_dp: Some(profile.px_per_dp.get()),
            dp: Some(&dp),
            dock_edge: match profile.dock_edge.get() {
                Edge::Right => DockEdge::Right,
                Edge::Bottom => DockEdge::Bottom,
            },
        });
        assert_eq!(f.grid.icons.get(), icons);
        let metrics = profile.metrics.get();
        let layout = home_desktop::grid(&GridInput {
            work_area: profile.work_area.get(),
            width_dp: metrics.width_dp,
            height_dp: metrics.height_dp,
            large_screen: profile.large_screen.get(),
            touch_first: profile.touch_first.get(),
            icon_size: icons.icon_size,
            label_line_height: Some(icons.label_line_height),
            dp: Some(&dp),
        });
        assert_eq!(f.grid.layout.get(), layout);
        assert_eq!(
            f.grid.grid_key.get(),
            format!("{}x{}", layout.columns, layout.rows)
        );
    }

    #[test]
    fn items_are_decorated_from_the_entries() {
        let f = fixture(GridMode::Static);
        let home = &f.shell.home_items;
        let browser = home.place_app("org.example.Browser", &on_desktop(0, 0));
        let unknown = home.place_app("org.example.Unknown", &on_desktop(1, 0));
        let a = home.place_app("org.example.Terminal", &on_desktop(2, 0));
        let b = home.place_app("org.example.Notes", &on_desktop(3, 0));
        let folder = home.create_folder(&a, &b);
        let items = f.grid.items.get();
        assert_eq!(items.len(), 3);
        let by_id = |id: &str| items.iter().find(|item| item.id == id).cloned().unwrap();
        assert_eq!(by_id(&browser).name, "Browser");
        assert_eq!(by_id(&browser).kind, "app");
        // No entry: the app id names it (the letter tile's name).
        assert_eq!(by_id(&unknown).name, "org.example.Unknown");
        let folder_item = by_id(&folder);
        assert_eq!(folder_item.kind, "folder");
        assert_eq!(folder_item.app, "");
        let names: Vec<_> = folder_item
            .folder_items
            .iter()
            .map(|member| member.name.clone())
            .collect();
        // The newest app first (createFolder), both by their entries' names; the folder takes the target's cell.
        assert_eq!(names, ["Notes", "Terminal"]);
        assert_eq!((folder_item.col, folder_item.row), (2, 0));
        // The placements are the zone's.
        assert_eq!(
            f.grid.placements.get(),
            home_desktop::zone_placements(&home.desktop(SCREEN))
        );
        assert_eq!(f.grid.cells.count(), 3, "one cell per item");
    }

    #[test]
    fn item_at_and_icon_rect_of_are_the_grids() {
        let f = fixture(GridMode::Static);
        let id = f
            .shell
            .home_items
            .place_app("org.example.Browser", &on_desktop(1, 1));
        let layout = f.grid.layout.get();
        let content = home_grid::content_rect(&layout, 1, 1);
        let inside = (content.x + 2.0, content.y + content.height - 2.0);
        assert_eq!(
            f.grid.item_at(inside.0, inside.1).map(|item| item.id),
            Some(id.clone())
        );
        let placements = f.grid.placements.get();
        assert_eq!(
            home_desktop::item_at(Some(&layout), &placements, inside.0, inside.1)
                .map(|p| p.item.clone()),
            Some(id.clone())
        );
        assert_eq!(f.grid.item_at(content.x - 2.0, content.y), None);
        assert_eq!(
            f.grid.icon_rect_of(&id),
            home_grid::icon_rect(&layout, 1, 1)
        );
        assert_eq!(f.grid.icon_rect_of("nothing"), Rect::default());
        // The cell is drawn at its content rect, a cell wide and the content high.
        let cell = f.grid.cells.item_at(0).expect("the cell");
        assert_eq!(f64::from(cell.x.get()), (content.x as f32) as f64);
        assert_eq!(
            f64::from(cell.height.get()),
            (layout.content_height as f32) as f64
        );
    }

    #[test]
    fn the_static_grid_fits_its_items_once_ready_and_on_a_grid_change() {
        let shell = shell();
        shell.settings.ready.set(false);
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed(SCREEN, 1280.0, 720.0, 1.0));
        // An item beyond the grid, written while the settings were ready.
        shell.settings.ready.set(true);
        let id = shell
            .home_items
            .place_app("org.example.Browser", &on_desktop(40, 0));
        shell.settings.ready.set(false);
        let grid = DesktopGrid::new(&shell, profile.clone());
        let layout = grid.layout.get();
        run_for(ms(200));
        assert_eq!(
            shell.home_items.container_of(&id).col,
            40,
            "not ready: nothing fitted"
        );
        shell.settings.ready.set(true);
        assert!(run_until(ms(1000), || shell
            .home_items
            .container_of(&id)
            .col
            < layout.columns));
        let location = shell.home_items.container_of(&id);
        assert_eq!(
            (location.col, location.row),
            (0, 0),
            "the first free cell (HomeGrid.fit)"
        );
        // A spring-loaded grid only shows.
        let spring = DesktopGrid::new(&shell, profile);
        spring.mode.set(GridMode::SpringLoaded);
        let other = shell
            .home_items
            .place_app("org.example.Terminal", &on_desktop(50, 0));
        spring.fit();
        assert_eq!(shell.home_items.container_of(&other).col, 50);
    }

    /// Lifts the app at (col, row) of the spring-loaded grid.
    fn lift(f: &Fixture, id: &str, col: i32, row: i32) {
        let layout = f.grid.layout.get();
        let rect = home_grid::icon_rect(&layout, col, row);
        let drag = &f.shell.drag_controller;
        drag.publish_zone(
            SCREEN,
            Zone::Desktop(Some(hyper_shell_logic::core::drag_targets::DesktopZone {
                layout: Some(layout),
                icon_size: layout.icon_size,
                placements: f.grid.placements.get(),
            })),
        );
        assert!(drag.begin(
            SCREEN,
            DragItem {
                id: id.to_owned(),
                kind: hyper_shell_logic::core::home_items::Kind::App,
                app: "org.example.Terminal".to_owned(),
                name: String::new(),
                items: Vec::new(),
            },
            Source {
                output: SCREEN.to_owned(),
                col: Some(col),
                row: Some(row),
                rect: Some(rect),
                ..Source::new(Container::Desktop, Container::Desktop)
            },
            rect.x + 24.0,
            rect.y + 24.0,
            -24.0,
            -24.0,
            rect.width,
            false,
            false
        ));
    }

    #[test]
    fn the_outlines_take_turns_and_fade_over_500_ms() {
        let f = fixture(GridMode::SpringLoaded);
        let id = f
            .shell
            .home_items
            .place_app("org.example.Terminal", &on_desktop(3, 3));
        lift(&f, &id, 3, 3);
        assert!(
            f.grid.outline_layer.visible.get(),
            "spring-loaded and dragged here"
        );
        let layout = f.grid.layout.get();
        let to = |col: i32, row: i32| {
            let center = home_grid::icon_center(&layout, col, row);
            f.shell.drag_controller.move_to(center.x, center.y, 0.0);
        };
        // Lifted over its own cell, which counts as free: the first outline's turn is there.
        assert_eq!(f.grid.outline_key.get(), "3,3");
        assert_eq!(f.grid.outline_turn.get(), 1);
        to(0, 0);
        assert_eq!(f.grid.outline_key.get(), "0,0");
        assert_eq!(f.grid.outline_turn.get(), 0);
        assert_eq!(
            f.grid.outline_cells.get(),
            [Some(Cell { col: 0, row: 0 }), Some(Cell { col: 3, row: 3 })]
        );
        f.window.frames(ms(2000), ms(2600), ms(16));
        let shown = &f.grid.outlines[0];
        assert!(shown.shown.get());
        assert!(!f.grid.outlines[1].shown.get());
        assert_eq!(
            f64::from(shown.item.x.get()),
            home_grid::icon_rect(&layout, 0, 0).x as f32 as f64
        );
        assert_eq!(
            f64::from(shown.item.opacity.get()),
            0.5,
            "DropOutline's maxOpacity"
        );
        to(1, 0);
        assert_eq!(f.grid.outline_turn.get(), 1);
        assert_eq!(
            f.grid.outline_cells.get(),
            [Some(Cell { col: 0, row: 0 }), Some(Cell { col: 1, row: 0 })]
        );
        // The one left fades out over config_dragOutlineFadeTime 500 ms (OutCubic): at 250 ms it is at
        // 0.5 × 0.5³ = 0.0625, the other comes in.
        f.window.frame(ms(3000));
        f.window.frame(ms(3250));
        let fading = f64::from(f.grid.outlines[0].item.opacity.get());
        assert!((fading - 0.0625).abs() < 0.01, "{fading}");
        f.window.frames(ms(3266), ms(3600), ms(16));
        assert_eq!(f.grid.outlines[0].item.opacity.get(), 0.0);
        assert_eq!(f.grid.outlines[1].item.opacity.get(), 0.5);
        // Off the grid's free cells the outline fades where it was: no new turn.
        f.shell.drag_controller.move_to(1279.0, 2.0, 0.0);
        assert_eq!(f.shell.drag_controller.target.get(), Target::None);
        assert_eq!(f.grid.outline_key.get(), "");
        assert_eq!(f.grid.outline_turn.get(), 1);
        f.shell.drag_controller.cancel();
    }

    #[test]
    fn a_reorder_preview_moves_the_occupant_over_150_ms() {
        let f = fixture(GridMode::SpringLoaded);
        let occupant = f
            .shell
            .home_items
            .place_app("org.example.Browser", &on_desktop(0, 0));
        let dragged = f
            .shell
            .home_items
            .place_app("org.example.Terminal", &on_desktop(3, 3));
        lift(&f, &dragged, 3, 3);
        let layout = f.grid.layout.get();
        let center = home_grid::icon_center(&layout, 0, 0);
        f.shell
            .drag_controller
            .move_to(center.x + layout.icon_size * 0.6, center.y, 0.0);
        assert!(matches!(
            f.shell.drag_controller.target.get(),
            Target::Desktop(drop) if drop.mode == DropKind::Reorder
        ));
        // The occupant was placed first: its cell is the first.
        let cell = f.grid.cells.item_at(0).expect("the occupant's cell");
        let from_x = cell.x.get();
        assert!(run_until(ms(2000), || f
            .shell
            .drag_controller
            .reorder_preview
            .get()
            .is_some()));
        let placement = f.grid.placement_of(&occupant).expect("drawn");
        let to = home_grid::content_rect(&layout, placement.col, placement.row);
        assert_ne!((placement.col, placement.row), (0, 0));
        // REORDER_ANIMATION_DURATION 150 ms, linear: half way at 75 ms (the first frame starts it).
        f.window.frame(ms(3000));
        f.window.frame(ms(3075));
        let half = cell.x.get();
        let expected = from_x + (to.x as f32 - from_x) * 0.5;
        assert!((half - expected).abs() < 1.0, "{half} vs {expected}");
        f.window.frames(ms(3091), ms(3300), ms(16));
        assert_eq!(cell.x.get(), to.x as f32);
        f.shell.drag_controller.cancel();
    }

    #[test]
    fn the_dragged_cell_hides_and_the_folder_ring_accepts() {
        let f = fixture(GridMode::SpringLoaded);
        let target = f
            .shell
            .home_items
            .place_app("org.example.Browser", &on_desktop(0, 0));
        let dragged = f
            .shell
            .home_items
            .place_app("org.example.Terminal", &on_desktop(3, 3));
        lift(&f, &dragged, 3, 3);
        let cells: Vec<_> = (0..f.grid.cells.count())
            .filter_map(|index| f.grid.cells.item_at(index))
            .collect();
        let visible: Vec<_> = cells.iter().map(|cell| cell.visible.get()).collect();
        assert_eq!(
            visible.iter().filter(|shown| !**shown).count(),
            1,
            "the lifted cell hides"
        );
        let layout = f.grid.layout.get();
        let center = home_grid::icon_center(&layout, 0, 0);
        f.shell.drag_controller.move_to(center.x, center.y, 0.0);
        assert_eq!(f.shell.drag_controller.accepting_item.get(), target);
        assert_eq!(f.grid.outline_key.get(), "", "a folder drop has no outline");
        f.shell.drag_controller.cancel();
    }

    #[test]
    fn hover_after_a_touch_waits_500_ms() {
        let f = fixture(GridMode::Static);
        f.grid.touched();
        assert!(!f.grid.pointer_live.get());
        f.grid.pointer_moved();
        assert!(
            !f.grid.pointer_live.get(),
            "the motion that put the cursor there"
        );
        f.grid.touched_at.set(now_ms() - HOVER_AFTER_TOUCH_MS - 1.0);
        f.grid.pointer_moved();
        assert!(f.grid.pointer_live.get());
    }
}
