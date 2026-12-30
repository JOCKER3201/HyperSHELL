// Ported from hyper-shell (Apache-2.0):
//   Widgets/FolderPanel.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the zone is published as `drag_controller::Zone::FolderPanel`; the name field is a HyperTK `TextInput`; the
// keyboard's callbacks are `ShellFieldCallbacks` (its Left and Right move by grapheme, the field's positions being
// byte offsets). A mouse wheel's pixel delta is taken as 0, as Qt gives wheels none (HyperTK passes the compositor's
// pixels), so a notch scrolls a slot. The Repeater over `shown` makes its cells again whenever `shown` changes (a
// Repeater over a JS array). The hint "Edit Name" is a `Text` over the field, as in the QML (shown while the field is empty and has no
// focus). `Component.onDestruction` is `Drop`.
//
// Owner: shell-surfaces (P1); in P3 p3-home. Hosted by all apps' window (its folders) and the home overlay (the
// desktop's and the dock's).

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::core::drag_motion;
use hyper_shell_logic::core::drag_targets::{FolderCell, FolderPanelZone, Slot, Target};
use hyper_shell_logic::core::folder_preview::{self, PanelGrid};
use hyper_shell_logic::core::home_items::{Item as ModelItem, Kind, Resolved};
use hyper_shell_logic::geometry::{Point, Rect};
use hypertk::anim::Easing;
use hypertk::core::geom::Point as ItemPoint;
use hypertk::input::{CursorShape, DeviceClass, DeviceSet, KeyEvent, Keysym};
use hypertk::text::editing::{next_grapheme, prev_grapheme};
use hypertk::{
    Anim, HAlign, HoverHandler, Item, Memo, Prop, Rectangle, Signal, TapHandler, Text, TextInput,
    Timer, VAlign, WheelHandler,
};

use crate::context::Shell;
use crate::core::drag_controller::{DragPhase, Zone};
use crate::core::folder_state::FolderHost;
use crate::core::keyboard_state::ShellFieldCallbacks;
use crate::core::screen_profile::ScreenProfile;
use crate::services::desktop_entries::AppEntry;
use crate::services::hyperwm::CANCEL_LONG_PRESS_DISPATCH;
use crate::widgets::app_icon::AppIcon;
use crate::widgets::icon::{self, CallLater};
use crate::widgets::press_tracker::PressTracker;

/// A folder's app, resolved: `{ id, kind, app, name, iconName, entry }`.
#[derive(Clone, Debug, PartialEq)]
pub struct FolderEntry {
    pub id: String,
    pub app: String,
    pub name: String,
    pub icon_name: String,
    pub entry: Option<AppEntry>,
}

/// An open folder, as Launcher3's Folder: a panel over the folder's icon with a grid of its apps (more scroll) and a
/// footer with its name, which a keyboard edits ("Edit Name"). A tap starts an app, a finger's long press lifts it
/// (`long_pressed`, the host begins the drag); the host closes the panel when a press falls outside it
/// (`close_requested`). The host fills its window with this item (its coordinates are the screen's logical px) and
/// forwards its window-level pointer (`pointer_*`). While open, the panel publishes its zone `folderPanel`.
#[allow(
    dead_code,
    reason = "FolderPanel.qml's members (`entries`, `grid`) without a reader in the shell"
)]
pub struct FolderPanel {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `host`: the initial value `new`'s argument (the home overlay binds it to `FolderState.host`); the name field's id
    /// follows it.
    pub host: Prop<FolderHost>,
    /// `folderId`.
    pub folder_id: Prop<String>,
    /// `anchorRect`: the folder icon, in this item's coordinates.
    pub anchor_rect: Prop<Rect>,
    /// `area`: where the panel may stand (default: the whole item).
    pub area: Prop<Rect>,
    /// `iconSize` (default `dp(48)`).
    pub icon_size: Prop<f64>,
    /// `cellWidth` (default `iconSize + 2 * dp(20)`).
    pub cell_width: Prop<f64>,
    /// `cellHeight`.
    pub cell_height: Prop<f64>,
    /// `labelLines` (default 1).
    pub label_lines: Prop<u32>,
    /// `maxColumns` (default 3).
    pub max_columns: Prop<i32>,
    /// `maxRows` (default 3).
    pub max_rows: Prop<i32>,
    /// `hoverEnabled` (default `!profile.touchFirst`).
    pub hover_enabled: Prop<bool>,
    /// `open`.
    pub open: Memo<bool>,
    /// `entries`.
    pub entries: Memo<Vec<FolderEntry>>,
    /// `shown`: without the app dragged out once the drag has started.
    pub shown: Memo<Vec<FolderEntry>>,
    /// `dropIndex`: -1 unless an icon is held over the panel.
    pub drop_index: Memo<i32>,
    /// `grid`.
    pub grid: Memo<PanelGrid>,
    /// `panelRect`: an empty rect while closed.
    pub panel_rect: Memo<Rect>,
    /// `scroll`.
    pub scroll: Prop<f64>,
    /// `nameField`.
    pub name_field: TextInput,
    /// `launch(itemId)`.
    pub launch: Signal<String>,
    /// `longPressed(itemId, x, y, iconRect)`: the finger and the icon in screen px.
    pub long_pressed: Signal<(String, f64, f64, Rect)>,
    /// `closeRequested`.
    pub close_requested: Signal<()>,
    state: PanelState,
    shell: Shell,
}

/// The QML's internal properties and children.
#[allow(
    dead_code,
    reason = "the QML's internal properties and the elements the panel keeps"
)]
struct PanelState {
    screen_name: String,
    folder: Memo<Option<Resolved>>,
    gap_index: Prop<i32>,
    columns: Memo<i32>,
    total_rows: Memo<i32>,
    padding_top: Memo<f64>,
    padding_side: Memo<f64>,
    footer_height: Memo<f64>,
    cell_padding_x: Memo<f64>,
    cell_padding_y: Memo<f64>,
    slot_width: Memo<f64>,
    slot_height: Memo<f64>,
    visible_rows: Memo<i32>,
    max_scroll: Memo<f64>,
    pressed_item: Prop<String>,
    current_index: Prop<i32>,
    touch_recently: Prop<bool>,
    scroll_start: Cell<f64>,
    press_touch: Cell<bool>,
    tracker: Rc<PressTracker>,
    gap_timer: Timer,
    touch_cooldown: Timer,
    panel: Rectangle,
    grid_item: Item,
    cells: RefCell<Vec<Rc<AppIcon>>>,
    cell_hovers: RefCell<Vec<HoverHandler>>,
    publish_later: CallLater,
    /// `nameField.fieldId`: `folder-name:<screen>:<host>`.
    field_id: Memo<String>,
    hint: Text,
    _wheel: WheelHandler,
    _field_tap: TapHandler,
}

impl FolderPanel {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>, host: FolderHost) -> Rc<FolderPanel> {
        let theme = shell.theme.clone();
        let home_items = shell.home_items.clone();
        let drag = shell.drag_controller.clone();
        let item = Item::new();
        let screen_name = profile.screen.name.clone();
        let folder_id = Prop::new(String::new());
        let anchor_rect = Prop::new(Rect::default());
        let area = {
            let (width, height) = (item.width.clone(), item.height.clone());
            Prop::bound(move || {
                Rect::new(0.0, 0.0, f64::from(width.get()), f64::from(height.get()))
            })
        };
        let icon_size = {
            let profile = profile.clone();
            Prop::bound(move || profile.dp(48.0))
        };
        let cell_width = {
            let (profile, icon_size) = (profile.clone(), icon_size.clone());
            Prop::bound(move || icon_size.get() + 2.0 * profile.dp(20.0))
        };
        let label_lines = Prop::new(1u32);
        let cell_height = {
            let (profile, icon_size, label_lines) =
                (profile.clone(), icon_size.clone(), label_lines.clone());
            Prop::bound(move || {
                profile.dp(12.0)
                    + icon_size.get()
                    + profile.dp(6.0)
                    + f64::from(label_lines.get()) * profile.dp(16.0)
                    + profile.dp(12.0)
            })
        };
        let max_columns = Prop::new(3);
        let max_rows = Prop::new(3);
        let hover_enabled = {
            let profile = profile.clone();
            Prop::bound(move || !profile.touch_first.get())
        };

        let folder = {
            let (folder_id, home_items) = (folder_id.clone(), home_items.clone());
            Memo::new(move || {
                let id = folder_id.get();
                if id.is_empty() {
                    None
                } else {
                    home_items.resolve(&id)
                }
            })
        };
        let open = {
            let folder = folder.clone();
            Memo::new(move || folder.with(|f| f.as_ref().is_some_and(|f| f.kind == Kind::Folder)))
        };
        let entries = {
            let (folder, home_items) = (folder.clone(), home_items.clone());
            Memo::new(move || {
                folder
                    .get()
                    .map(|folder| {
                        folder
                            .entries
                            .iter()
                            .map(|entry| {
                                let desktop = home_items.entry_of(&entry.app);
                                let name = desktop
                                    .as_ref()
                                    .map(|d| d.name().to_owned())
                                    .filter(|name| !name.is_empty())
                                    .unwrap_or_else(|| entry.app.clone());
                                FolderEntry {
                                    id: entry.id.clone(),
                                    app: entry.app.clone(),
                                    name,
                                    icon_name: desktop
                                        .as_ref()
                                        .map(|d| d.icon().to_owned())
                                        .unwrap_or_default(),
                                    entry: desktop,
                                }
                            })
                            .collect::<Vec<FolderEntry>>()
                    })
                    .unwrap_or_default()
            })
        };
        let shown = {
            let (entries, drag, screen) = (entries.clone(), drag.clone(), screen_name.clone());
            Memo::new(move || {
                let dragged =
                    if drag.phase.get() == DragPhase::Dragging && drag.screen.get() == screen {
                        drag.item
                            .with(|item| item.as_ref().map(|item| item.id.clone()))
                    } else {
                        None
                    };
                entries.with(|entries| {
                    entries
                        .iter()
                        .filter(|entry| dragged.as_deref() != Some(entry.id.as_str()))
                        .cloned()
                        .collect()
                })
            })
        };
        let drop_index = {
            let (drag, screen, folder_id) = (drag.clone(), screen_name.clone(), folder_id.clone());
            Memo::new(move || {
                if drag.phase.get() != DragPhase::Dragging || drag.screen.get() != screen {
                    return -1;
                }
                drag.target.with(|target| match target {
                    Target::FolderPanel {
                        folder_id: target_folder,
                        index,
                    } if folder_id.with(|id| id == target_folder) => *index as i32,
                    _ => -1,
                })
            })
        };
        // max(entries.length, shown.length + (dropIndex >= 0 ? 1 : 0))
        let count = {
            let (entries, shown, drop_index) = (entries.clone(), shown.clone(), drop_index.clone());
            Memo::new(move || {
                let extra = usize::from(drop_index.get() >= 0);
                entries.with(Vec::len).max(shown.with(Vec::len) + extra) as i32
            })
        };
        let grid = {
            let (count, max_columns, max_rows) =
                (count.clone(), max_columns.clone(), max_rows.clone());
            Memo::new(move || {
                folder_preview::panel_grid(count.get(), max_columns.get(), max_rows.get())
            })
        };
        let columns = {
            let grid = grid.clone();
            Memo::new(move || grid.get().columns)
        };
        let total_rows = {
            let (count, columns) = (count.clone(), columns.clone());
            Memo::new(move || {
                let columns = columns.get().max(1);
                1.max((f64::from(count.get()) / f64::from(columns)).ceil() as i32)
            })
        };
        let dp_memo = |value: f64| {
            let profile = profile.clone();
            Memo::new(move || profile.dp(value))
        };
        let padding_top = dp_memo(16.0);
        let padding_side = dp_memo(8.0);
        let footer_height = dp_memo(56.0);
        let cell_padding_x = dp_memo(9.0);
        let cell_padding_y = dp_memo(6.0);
        let slot_width = {
            let (cell_width, pad) = (cell_width.clone(), cell_padding_x.clone());
            Memo::new(move || cell_width.get() + 2.0 * pad.get())
        };
        let slot_height = {
            let (cell_height, pad) = (cell_height.clone(), cell_padding_y.clone());
            Memo::new(move || cell_height.get() + 2.0 * pad.get())
        };
        // Rows that fit in the area; more scroll.
        let visible_rows = {
            let (total_rows, area, padding_top, footer_height, slot_height) = (
                total_rows.clone(),
                area.clone(),
                padding_top.clone(),
                footer_height.clone(),
                slot_height.clone(),
            );
            Memo::new(move || {
                let fit = ((area.get().height - padding_top.get() - footer_height.get())
                    / slot_height.get())
                .floor();
                1.max(f64::from(total_rows.get()).min(fit) as i32)
            })
        };
        let panel_width = {
            let (columns, slot_width, padding_side) =
                (columns.clone(), slot_width.clone(), padding_side.clone());
            Memo::new(move || {
                f64::from(columns.get()) * slot_width.get() + 2.0 * padding_side.get()
            })
        };
        let panel_height = {
            let (padding_top, visible_rows, slot_height, footer_height) = (
                padding_top.clone(),
                visible_rows.clone(),
                slot_height.clone(),
                footer_height.clone(),
            );
            Memo::new(move || {
                padding_top.get()
                    + f64::from(visible_rows.get()) * slot_height.get()
                    + footer_height.get()
            })
        };
        // Centred over the folder's icon, inside the area (Launcher3 centres the folder on its icon in the drag
        // layer).
        let panel_rect = {
            let (open, area, anchor, panel_width, panel_height) = (
                open.clone(),
                area.clone(),
                anchor_rect.clone(),
                panel_width.clone(),
                panel_height.clone(),
            );
            Memo::new(move || {
                if !open.get() {
                    return Rect::default();
                }
                let area = area.get();
                let anchor = anchor.get();
                let (width, height) = (panel_width.get(), panel_height.get());
                Rect::new(
                    area.x.max(
                        (area.x + area.width - width)
                            .min(anchor.x + anchor.width / 2.0 - width / 2.0),
                    ),
                    area.y.max(
                        (area.y + area.height - height)
                            .min(anchor.y + anchor.height / 2.0 - height / 2.0),
                    ),
                    width,
                    height,
                )
            })
        };
        let max_scroll = {
            let (total_rows, visible_rows, slot_height) = (
                total_rows.clone(),
                visible_rows.clone(),
                slot_height.clone(),
            );
            Memo::new(move || {
                (f64::from(total_rows.get() - visible_rows.get()) * slot_height.get()).max(0.0)
            })
        };
        let scroll = Prop::new(0.0);
        {
            let open = open.clone();
            item.visible.bind(move || open.get());
        }

        let tracker = PressTracker::new();
        {
            let profile = profile.clone();
            tracker
                .slop
                .bind(move || profile.dp(drag_motion::TOUCH_SLOP_DP));
        }
        let gap_timer =
            Timer::with_interval(Duration::from_millis(drag_motion::FOLDER_REORDER_MS as u64));
        let touch_cooldown = Timer::with_interval(Duration::from_millis(1000));

        // The panel.
        let panel = Rectangle::new();
        item.add_child(&panel);
        {
            let rect = panel_rect.clone();
            panel.x.bind(move || rect.get().x as f32);
        }
        {
            let rect = panel_rect.clone();
            panel.y.bind(move || rect.get().y as f32);
        }
        {
            let rect = panel_rect.clone();
            panel.width.bind(move || rect.get().width as f32);
        }
        {
            let rect = panel_rect.clone();
            panel.height.bind(move || rect.get().height as f32);
        }
        // A mouse wheel or a touchpad scrolls a folder that has more apps than fit (a finger drags it,
        // pointerMove).
        let wheel = WheelHandler::new(&panel);
        wheel
            .accepted_devices
            .set(DeviceSet::of(DeviceClass::Mouse) | DeviceSet::of(DeviceClass::TouchPad));
        {
            let (open, max_scroll) = (open.clone(), max_scroll.clone());
            wheel
                .enabled
                .bind(move || open.get() && max_scroll.get() > 0.0);
        }
        {
            let (scroll, max_scroll, slot_height) =
                (scroll.clone(), max_scroll.clone(), slot_height.clone());
            wheel
                .wheel
                .connect(move |event| {
                    // Qt gives a wheel no pixel delta (only touchpads have one); HyperTK passes the compositor's.
                    let pixel_y = if event.device == DeviceClass::Mouse {
                        0.0
                    } else {
                        event.pixel_delta.y
                    };
                    let delta = if pixel_y != 0.0 {
                        f64::from(pixel_y)
                    } else {
                        f64::from(event.angle_delta.1) / 120.0 * slot_height.get_untracked()
                    };
                    scroll.set(
                        (scroll.get_untracked() - delta)
                            .clamp(0.0, max_scroll.get_untracked().max(0.0)),
                    );
                })
                .detach();
        }
        {
            let profile = profile.clone();
            panel
                .radius
                .bind(move || profile.surface_radius(26.0) as f32);
        }
        {
            let theme = theme.clone();
            panel.color.bind(move || theme.surface_container.get());
        }
        {
            let open = open.clone();
            panel
                .opacity
                .bind(move || if open.get() { 1.0 } else { 0.0 });
        }
        panel.opacity.behavior(Anim::duration_ms(150));
        {
            let open = open.clone();
            panel.scale.bind(move || if open.get() { 1.0 } else { 0.9 });
        }
        panel
            .scale
            .behavior(Anim::duration_ms(150).easing(Easing::OutCubic));

        let grid_item = Item::new();
        panel.add_child(&grid_item);
        {
            let padding_side = padding_side.clone();
            grid_item.x.bind(move || padding_side.get() as f32);
        }
        {
            let padding_top = padding_top.clone();
            grid_item.y.bind(move || padding_top.get() as f32);
        }
        {
            let (columns, slot_width) = (columns.clone(), slot_width.clone());
            grid_item
                .width
                .bind(move || (f64::from(columns.get()) * slot_width.get()) as f32);
        }
        {
            let (visible_rows, slot_height) = (visible_rows.clone(), slot_height.clone());
            grid_item
                .height
                .bind(move || (f64::from(visible_rows.get()) * slot_height.get()) as f32);
        }
        grid_item.clip.set(true);

        // The footer: the folder's name (folder_footer_height_default 56 dp, text × folder_label_text_scale 1.14, at
        // least 16 sp).
        let name_field = TextInput::new();
        panel.add_child(&name_field);
        {
            let (padding_side, pad) = (padding_side.clone(), cell_padding_x.clone());
            name_field
                .x
                .bind(move || (padding_side.get() + pad.get()) as f32);
        }
        {
            let (height, footer_height) = (panel.height.clone(), footer_height.clone());
            name_field
                .y
                .bind(move || height.get() - footer_height.get() as f32);
        }
        {
            let (width, x) = (panel.width.clone(), name_field.x.clone());
            name_field.width.bind(move || width.get() - 2.0 * x.get());
        }
        {
            let footer_height = footer_height.clone();
            name_field.height.bind(move || footer_height.get() as f32);
        }
        name_field.vertical_alignment.set(VAlign::Center);
        name_field.horizontal_alignment.set(HAlign::Center);
        {
            let theme = theme.clone();
            name_field.color.bind(move || theme.surface_text.get());
        }
        {
            let theme = theme.clone();
            name_field
                .selection_color
                .bind(move || theme.primary_container.get());
        }
        {
            let theme = theme.clone();
            name_field
                .selected_text_color
                .bind(move || theme.primary_container_text.get());
        }
        {
            let fonts = shell.fonts.clone();
            name_field
                .font_families
                .bind(move || icon::families(&fonts.text.get()));
        }
        let field_font_size = {
            let profile = profile.clone();
            Memo::new(move || icon::pixel_size(profile.dp(16.0).max(profile.dp(12.0) * 1.14)))
        };
        {
            let size = field_font_size.clone();
            name_field.font_size.bind(move || size.get());
        }
        name_field.clip.set(true);
        name_field.select_by_mouse.set(true);
        let field_tap = TapHandler::new(&name_field);

        let hint = icon::text(shell);
        name_field.add_child(&hint);
        hint.anchors().fill(Some(&name_field));
        {
            let (text, focus) = (name_field.text.clone(), name_field.active_focus());
            hint.visible
                .bind(move || text.with(String::is_empty) && !focus.get());
        }
        hint.vertical_alignment.set(VAlign::Center);
        hint.horizontal_alignment.set(HAlign::Center);
        hint.text.set("Edit Name".to_owned());
        {
            let theme = theme.clone();
            hint.color.bind(move || theme.surface_variant_text.get());
        }
        {
            let families = name_field.font_families.clone();
            hint.font_families.bind(move || families.get());
        }
        {
            let size = name_field.font_size.clone();
            hint.font_size.bind(move || size.get());
        }

        let host = Prop::new(host);
        let field_id = {
            let (screen_name, host) = (screen_name.clone(), host.clone());
            Memo::new(move || format!("folder-name:{}:{}", screen_name, host.get().name()))
        };
        let state = PanelState {
            screen_name,
            folder,
            gap_index: Prop::new(-1),
            columns,
            total_rows,
            padding_top,
            padding_side,
            footer_height,
            cell_padding_x,
            cell_padding_y,
            slot_width,
            slot_height,
            visible_rows,
            max_scroll,
            pressed_item: Prop::new(String::new()),
            current_index: Prop::new(-1),
            touch_recently: Prop::new(false),
            scroll_start: Cell::new(0.0),
            press_touch: Cell::new(false),
            tracker,
            gap_timer,
            touch_cooldown,
            panel,
            grid_item,
            cells: RefCell::new(Vec::new()),
            cell_hovers: RefCell::new(Vec::new()),
            publish_later: CallLater::new(),
            field_id,
            hint,
            _wheel: wheel,
            _field_tap: field_tap,
        };

        let panel = Rc::new_cyclic(|this: &Weak<FolderPanel>| {
            Self::connect(
                this,
                shell,
                &state,
                &folder_id,
                &panel_rect,
                &shown,
                &scroll,
                &item,
                &drop_index,
                &name_field,
            );
            FolderPanel {
                item,
                profile,
                host,
                folder_id,
                anchor_rect,
                area,
                icon_size,
                cell_width,
                cell_height,
                label_lines,
                max_columns,
                max_rows,
                hover_enabled,
                open,
                entries,
                shown,
                drop_index,
                grid,
                panel_rect,
                scroll,
                name_field,
                launch: Signal::new(),
                long_pressed: Signal::new(),
                close_requested: Signal::new(),
                state,
                shell: shell.clone(),
            }
        });
        panel.rebuild_cells();
        panel
    }

    /// The handlers (`onXChanged`, `Connections`, the tracker's and the timers').
    #[allow(clippy::too_many_arguments)]
    fn connect(
        this: &Weak<FolderPanel>,
        shell: &Shell,
        state: &PanelState,
        folder_id: &Prop<String>,
        panel_rect: &Memo<Rect>,
        shown: &Memo<Vec<FolderEntry>>,
        scroll: &Prop<f64>,
        item: &Item,
        drop_index: &Memo<i32>,
        name_field: &TextInput,
    ) {
        let with = |f: fn(&Rc<FolderPanel>)| {
            let weak = this.clone();
            move || {
                if let Some(panel) = weak.upgrade() {
                    f(&panel);
                }
            }
        };
        {
            let f = with(|panel| {
                panel.scroll.set(0.0);
                panel.state.current_index.set(-1);
                let name = panel.folder_name_of_model();
                panel.name_field.text.set(name);
            });
            folder_id.on_change(move |_| f()).detach();
        }
        {
            let f = with(|panel| panel.publish_later());
            panel_rect.on_change(move |_| f()).detach();
        }
        {
            let f = with(|panel| panel.publish_later());
            shown.on_change(move |_| f()).detach();
        }
        {
            let f = with(|panel| panel.publish_later());
            scroll.on_change(move |_| f()).detach();
        }
        {
            let f = with(|panel| panel.publish_later());
            item.visible.on_change(move |_| f()).detach();
        }
        {
            let f = with(|panel| panel.rebuild_cells());
            shown.on_change(move |_| f()).detach();
        }
        {
            let f = with(|panel| {
                if panel.drop_index.get_untracked() < 0 {
                    panel.state.gap_timer.stop();
                    panel.state.gap_index.set(-1);
                } else {
                    panel.state.gap_timer.restart();
                }
            });
            drop_index.on_change(move |_| f()).detach();
        }
        {
            let f = with(|panel| panel.state.gap_index.set(panel.drop_index.get_untracked()));
            state.gap_timer.triggered.connect(move |_| f()).detach();
        }
        {
            let f = with(|panel| panel.state.touch_recently.set(false));
            state
                .touch_cooldown
                .triggered
                .connect(move |_| f())
                .detach();
        }
        // The name from the model (read from HomeItems itself: `changed` comes before this item's bindings have
        // caught up).
        {
            let f = with(|panel| {
                if panel.folder_id.get_untracked().is_empty() {
                    return;
                }
                if !panel.name_field.active_focus().get_untracked() {
                    let name = panel.folder_name_of_model();
                    panel.name_field.text.set(name);
                }
            });
            // Held with the item: the connection goes with the panel, as the QML's Connections does.
            item.scope()
                .add(shell.home_items.changed.connect(move |_| f()));
        }
        {
            let f = with(|panel| {
                let pressed = panel.state.pressed_item.get_untracked();
                if !pressed.is_empty() {
                    panel.launch.emit(pressed);
                }
            });
            state.tracker.tap.connect(move |_| f()).detach();
        }
        {
            let weak = this.clone();
            state
                .tracker
                .long_press
                .connect(move |&(x, y)| {
                    let Some(panel) = weak.upgrade() else {
                        return;
                    };
                    let pressed = panel.state.pressed_item.get_untracked();
                    if pressed.is_empty() {
                        return;
                    }
                    let index = panel
                        .shown
                        .get_untracked()
                        .iter()
                        .position(|entry| entry.id == pressed)
                        .map_or(-1, |index| index as i32);
                    let icon = panel.to_screen(panel.icon_rect_of(index));
                    panel.long_pressed.emit((pressed, x, y, icon));
                })
                .detach();
        }
        {
            let f = with(|panel| panel.commit_name());
            name_field.accepted.connect(move |_| f()).detach();
        }
        {
            let weak = this.clone();
            name_field
                .active_focus()
                .on_change(move |&active| {
                    let Some(panel) = weak.upgrade() else {
                        return;
                    };
                    if active {
                        panel.announce();
                    } else {
                        panel
                            .shell
                            .keyboard_state
                            .blur_shell_field(&panel.state.field_id.get_untracked());
                    }
                    if !active
                        && let Some(folder) = panel.state.folder.get_untracked()
                        && panel.name_field.text.get_untracked() != folder.name
                    {
                        panel.shell.home_items.rename_folder(
                            &panel.folder_id.get_untracked(),
                            &panel.name_field.text.get_untracked(),
                        );
                    }
                })
                .detach();
        }
        {
            let f = with(|panel| {
                if panel.name_field.active_focus().get_untracked() {
                    panel.announce();
                }
            });
            state._field_tap.tapped.connect(move |_| f()).detach();
        }
    }

    /// `HomeItems.item(folderId)?.name ?? ""`.
    fn folder_name_of_model(&self) -> String {
        let id = self.folder_id.get_untracked();
        match hypertk::untracked(|| self.shell.home_items.item(&id)) {
            Some(ModelItem::Folder { name, .. }) => name,
            _ => String::new(),
        }
    }

    /// `nameField.announce()`: the on-screen keyboard types into the name while it is edited (Launcher3's
    /// FolderNameEditText shows the input method when the name is tapped); a tap into it brings a hidden keyboard
    /// back.
    fn announce(self: &Rc<Self>) {
        let field = self.name_field.clone();
        let insert = {
            let field = field.clone();
            Rc::new(move |text: &str| field.insert(field.cursor_position.get_untracked(), text))
                as Rc<dyn Fn(&str)>
        };
        let backspace = {
            let field = field.clone();
            Rc::new(move || {
                if !field.selected_text.get_untracked().is_empty() {
                    field.remove(
                        field.selection_start.get_untracked(),
                        field.selection_end.get_untracked(),
                    );
                } else {
                    let cursor = field.cursor_position.get_untracked();
                    if cursor > 0 {
                        let text = field.text.get_untracked();
                        field.remove(prev_grapheme(&text, cursor), cursor);
                    }
                }
            }) as Rc<dyn Fn()>
        };
        let enter = {
            let weak = Rc::downgrade(self);
            Rc::new(move || {
                if let Some(panel) = weak.upgrade() {
                    panel.commit_name();
                }
            }) as Rc<dyn Fn()>
        };
        let key = {
            let field = field.clone();
            Rc::new(move |name: &str| {
                let text = field.text.get_untracked();
                let cursor = field.cursor_position.get_untracked();
                match name {
                    "Left" => field.cursor_position.set(prev_grapheme(&text, cursor)),
                    "Right" => field.cursor_position.set(next_grapheme(&text, cursor)),
                    "Home" => field.cursor_position.set(0),
                    "End" => field.cursor_position.set(text.len()),
                    _ => {}
                }
            }) as Rc<dyn Fn(&str)>
        };
        self.shell.keyboard_state.focus_shell_field(
            &self.state.field_id.get_untracked(),
            "normal",
            &self.state.screen_name,
            ShellFieldCallbacks {
                insert,
                backspace,
                enter,
                key,
                auto_show: true,
            },
        );
    }

    /// The Repeater over `shown`: one `AppIcon` per app.
    fn rebuild_cells(self: &Rc<Self>) {
        for cell in self.state.cells.borrow_mut().drain(..) {
            cell.item.destroy();
        }
        self.state.cell_hovers.borrow_mut().clear();
        let shown = self.shown.get_untracked();
        let mut cells = Vec::with_capacity(shown.len());
        let mut hovers = Vec::with_capacity(shown.len());
        for (index, entry) in shown.into_iter().enumerate() {
            let (cell, hover) = self.make_cell(index as i32, entry);
            cells.push(cell);
            hovers.push(hover);
        }
        *self.state.cells.borrow_mut() = cells;
        *self.state.cell_hovers.borrow_mut() = hovers;
    }

    /// A cell of the grid (the Repeater's delegate).
    fn make_cell(self: &Rc<Self>, index: i32, entry: FolderEntry) -> (Rc<AppIcon>, HoverHandler) {
        let state = &self.state;
        let cell = AppIcon::new(&self.shell, self.profile.clone());
        state.grid_item.add_child(&cell.item);
        // Room for the drop: the places from the gap on move one on.
        let place = {
            let gap = state.gap_index.clone();
            Memo::new(move || {
                let gap = gap.get();
                if gap >= 0 && index >= gap {
                    index + 1
                } else {
                    index
                }
            })
        };
        {
            let (place, columns, slot_width, pad) = (
                place.clone(),
                state.columns.clone(),
                state.slot_width.clone(),
                state.cell_padding_x.clone(),
            );
            cell.item.x.bind(move || {
                let columns = columns.get().max(1);
                (f64::from(place.get() % columns) * slot_width.get() + pad.get()) as f32
            });
        }
        {
            let (place, columns, slot_height, pad, scroll) = (
                place.clone(),
                state.columns.clone(),
                state.slot_height.clone(),
                state.cell_padding_y.clone(),
                self.scroll.clone(),
            );
            cell.item.y.bind(move || {
                let columns = columns.get().max(1);
                (f64::from(place.get().div_euclid(columns)) * slot_height.get() + pad.get()
                    - scroll.get()) as f32
            });
        }
        {
            let width = self.cell_width.clone();
            cell.item.width.bind(move || width.get() as f32);
        }
        {
            let height = self.cell_height.clone();
            cell.item.height.bind(move || height.get() as f32);
        }
        cell.icon_name.set(entry.icon_name.clone());
        cell.label.set(entry.name.clone());
        {
            let size = self.icon_size.clone();
            cell.icon_size.bind(move || size.get());
        }
        {
            let lines = self.label_lines.clone();
            cell.label_lines.bind(move || lines.get());
        }
        cell.running_apps.set(vec![entry.app.clone()]);
        {
            let (drag, screen, id) = (
                self.shell.drag_controller.clone(),
                state.screen_name.clone(),
                entry.id.clone(),
            );
            cell.icon_visible
                .bind(move || !drag.hides_item(&screen, &id));
        }
        {
            let (tracker, pressed_item, id) = (
                state.tracker.clone(),
                state.pressed_item.clone(),
                entry.id.clone(),
            );
            cell.pressed.bind(move || {
                tracker.press_shown.get()
                    && pressed_item.with(|pressed| *pressed == id)
                    && !tracker.beyond_slop.get()
            });
        }
        let hover = HoverHandler::new(&cell.item);
        hover
            .accepted_devices
            .set(DeviceSet::of(DeviceClass::Mouse) | DeviceSet::of(DeviceClass::TouchPad));
        hover.cursor_shape.set(Some(CursorShape::Pointer));
        {
            let (enabled, recently, hovered, drag) = (
                self.hover_enabled.clone(),
                state.touch_recently.clone(),
                hover.hovered.clone(),
                self.shell.drag_controller.clone(),
            );
            cell.hovered.bind(move || {
                enabled.get() && !recently.get() && hovered.get() && !drag.active.get()
            });
        }
        {
            let current = state.current_index.clone();
            cell.focused.bind(move || current.get() == index);
        }
        let reorder = Anim::duration_ms(drag_motion::REORDER_ANIMATION_MS as u64);
        cell.item.x.behavior(reorder.clone());
        let behavior_y = cell.item.y.behavior(reorder);
        {
            let beyond = state.tracker.beyond_slop.clone();
            behavior_y.enabled.bind(move || !beyond.get());
        }
        (cell, hover)
    }

    /// `toScreen(rect)`: a rect of this item in the window's (the screen's) px.
    pub fn to_screen(&self, rect: Rect) -> Rect {
        let point = self
            .item
            .map_to_item(ItemPoint::new(rect.x as f32, rect.y as f32), None);
        Rect::new(
            f64::from(point.x),
            f64::from(point.y),
            rect.width,
            rect.height,
        )
    }

    /// `mapFromItem(null, x, y)`.
    fn screen_to_item(&self, x: f64, y: f64) -> Point {
        let point = self
            .item
            .map_from_item(ItemPoint::new(x as f32, y as f32), None);
        Point::new(f64::from(point.x), f64::from(point.y))
    }

    fn publish_later(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.state.publish_later.call(move || {
            if let Some(panel) = weak.upgrade() {
                panel.publish();
            }
        });
    }

    /// `slotRect(index)`: the slot's rect of the i-th place, in this item's coordinates, at rest (no scroll).
    pub fn slot_rect(&self, index: i32) -> Rect {
        hypertk::untracked(|| {
            let state = &self.state;
            let panel = self.panel_rect.get();
            let columns = state.columns.get().max(1);
            Rect::new(
                panel.x
                    + state.padding_side.get()
                    + f64::from(index.rem_euclid(columns)) * state.slot_width.get(),
                panel.y
                    + state.padding_top.get()
                    + f64::from(index.div_euclid(columns)) * state.slot_height.get()
                    - self.scroll.get(),
                state.slot_width.get(),
                state.slot_height.get(),
            )
        })
    }

    /// `iconRectOf(index)`.
    pub fn icon_rect_of(&self, index: i32) -> Rect {
        let slot = self.slot_rect(index);
        hypertk::untracked(|| {
            let size = self.icon_size.get();
            Rect::new(
                slot.x + (slot.width - size) / 2.0,
                slot.y + self.state.cell_padding_y.get() + self.profile.dp(12.0),
                size,
                size,
            )
        })
    }

    /// `cellAt(x, y)`: the item at a screen point, "" for none (the footer and the padding are none).
    pub fn cell_at(&self, x: f64, y: f64) -> String {
        hypertk::untracked(|| {
            if !self.open.get() {
                return String::new();
            }
            let state = &self.state;
            let point = self.screen_to_item(x, y);
            let panel = self.panel_rect.get();
            let columns = state.columns.get().max(1);
            let grid = Rect::new(
                panel.x + state.padding_side.get(),
                panel.y + state.padding_top.get(),
                f64::from(columns) * state.slot_width.get(),
                f64::from(state.visible_rows.get()) * state.slot_height.get(),
            );
            if point.x < grid.x
                || point.x >= grid.x + grid.width
                || point.y < grid.y
                || point.y >= grid.y + grid.height
            {
                return String::new();
            }
            let col = ((point.x - grid.x) / state.slot_width.get()).floor() as i64;
            let row =
                ((point.y - grid.y + self.scroll.get()) / state.slot_height.get()).floor() as i64;
            let index = row * i64::from(columns) + col;
            self.shown.with(|shown| {
                usize::try_from(index)
                    .ok()
                    .and_then(|index| shown.get(index))
                    .map(|entry| entry.id.clone())
                    .unwrap_or_default()
            })
        })
    }

    /// `insidePanel(x, y)`.
    pub fn inside_panel(&self, x: f64, y: f64) -> bool {
        hypertk::untracked(|| {
            let point = self.screen_to_item(x, y);
            let panel = self.panel_rect.get();
            self.open.get()
                && point.x >= panel.x
                && point.x < panel.x + panel.width
                && point.y >= panel.y
                && point.y < panel.y + panel.height
        })
    }

    /// `pointerPress(x, y, t, touch)`: whether the press is the panel's (outside it asks to close).
    pub fn pointer_press(&self, x: f64, y: f64, t: f64, touch: bool) -> bool {
        if !self.open.get_untracked() {
            return false;
        }
        let state = &self.state;
        if touch {
            state.touch_recently.set(true);
            state.touch_cooldown.restart();
        }
        state.press_touch.set(touch);
        if !self.inside_panel(x, y) {
            if self.name_field.active_focus().get_untracked() {
                self.commit_name();
            }
            self.close_requested.emit(());
            return false;
        }
        self.shell
            .services
            .hyperwm
            .dispatch(CANCEL_LONG_PRESS_DISPATCH);
        state.pressed_item.set(self.cell_at(x, y));
        state.scroll_start.set(self.scroll.get_untracked());
        state.tracker.press(x, y, t, touch);
        true
    }

    /// `pointerMove(x, y, t)`.
    pub fn pointer_move(&self, x: f64, y: f64, t: f64) {
        let state = &self.state;
        let tracker = &state.tracker;
        if !tracker.pressed.get_untracked() {
            return;
        }
        tracker.move_to(x, y, t);
        // Past the slop and before any long press a finger scrolls a folder that has more apps than fit (a mouse
        // wheels it).
        let max_scroll = state.max_scroll.get_untracked();
        if state.press_touch.get()
            && tracker.beyond_slop.get_untracked()
            && !tracker.long_pressed.get_untracked()
            && max_scroll > 0.0
        {
            let start = tracker.press_position.get_untracked();
            self.scroll
                .set((state.scroll_start.get() - (y - start.y)).clamp(0.0, max_scroll));
        }
    }

    /// `pointerRelease(x, y, t)`: `pressedItem` stays until the next press: a quick tap's press still shows for a
    /// moment (`PressTracker.pressShown`).
    pub fn pointer_release(&self, x: f64, y: f64, t: f64) {
        self.state.tracker.release(x, y, t);
    }

    /// `pointerCancel()`.
    pub fn pointer_cancel(&self) {
        self.state.tracker.cancel();
        self.state.pressed_item.set(String::new());
    }

    /// `commitName()`.
    pub fn commit_name(&self) {
        if self.state.folder.get_untracked().is_some() {
            self.shell.home_items.rename_folder(
                &self.folder_id.get_untracked(),
                &self.name_field.text.get_untracked(),
            );
        }
        self.name_field.focus().set(false);
    }

    /// `ensureVisible(index)`.
    pub fn ensure_visible(&self, index: i32) {
        let state = &self.state;
        let (columns, slot_height, visible_rows, max_scroll) = hypertk::untracked(|| {
            (
                state.columns.get().max(1),
                state.slot_height.get(),
                f64::from(state.visible_rows.get()),
                state.max_scroll.get(),
            )
        });
        let row = index.div_euclid(columns);
        let top = f64::from(row) * slot_height;
        let scroll = self.scroll.get_untracked();
        if top < scroll {
            self.scroll.set(top);
        } else if top + slot_height > scroll + visible_rows * slot_height {
            self.scroll
                .set(max_scroll.min(top + slot_height - visible_rows * slot_height));
        }
    }

    /// `handleKey(event)`: the arrows move among the apps, Enter starts the one the keyboard is on, Escape closes the
    /// folder (or takes the name back while editing it), Tab goes to the name. Whether the key was the panel's.
    pub fn handle_key(&self, event: &KeyEvent) -> bool {
        if !self.open.get_untracked() {
            return false;
        }
        let state = &self.state;
        if self.name_field.active_focus().get_untracked() {
            if event.keysym == Keysym::ESCAPE {
                let name = state
                    .folder
                    .get_untracked()
                    .map(|f| f.name)
                    .unwrap_or_default();
                self.name_field.text.set(name);
                self.name_field.focus().set(false);
                return true;
            }
            return false;
        }
        let shown = self.shown.get_untracked();
        let count = shown.len() as i32;
        let columns = state.columns.get_untracked().max(1);
        let current = state.current_index.get_untracked();
        match event.keysym {
            Keysym::ESCAPE => {
                self.close_requested.emit(());
                return true;
            }
            Keysym::TAB | Keysym::ISO_LEFT_TAB => {
                self.name_field.force_active_focus();
                return true;
            }
            Keysym::LEFT => state.current_index.set(0.max(current - 1)),
            Keysym::RIGHT => state.current_index.set((count - 1).min(current + 1)),
            Keysym::UP => state.current_index.set(if current - columns >= 0 {
                current - columns
            } else {
                0.max(current)
            }),
            Keysym::DOWN => state.current_index.set(if current < 0 {
                0
            } else {
                (count - 1).min(current + columns)
            }),
            Keysym::RETURN | Keysym::KP_ENTER => {
                if current >= 0 && current < count {
                    self.launch.emit(shown[current as usize].id.clone());
                }
                return true;
            }
            _ => return false,
        }
        let current = state.current_index.get_untracked();
        if current >= 0 {
            self.ensure_visible(current);
        }
        true
    }

    /// `publish()`.
    pub fn publish(&self) {
        let state = &self.state;
        let drag = &self.shell.drag_controller;
        let visible = hypertk::untracked(|| self.item.effective_visible());
        if !self.open.get_untracked() || !visible {
            drag.publish_zone(&state.screen_name, Zone::FolderPanel(None));
            return;
        }
        let (panel, padding_top, visible_rows, slot_width, slot_height, columns) =
            hypertk::untracked(|| {
                (
                    self.panel_rect.get(),
                    state.padding_top.get(),
                    f64::from(state.visible_rows.get()),
                    state.slot_width.get(),
                    state.slot_height.get(),
                    state.columns.get(),
                )
            });
        let shown = self.shown.get_untracked();
        let mut cells = Vec::new();
        for (index, entry) in shown.iter().enumerate() {
            let slot = self.slot_rect(index as i32);
            if slot.y + slot.height <= panel.y + padding_top
                || slot.y >= panel.y + padding_top + visible_rows * slot_height
            {
                continue;
            }
            cells.push(FolderCell {
                item_id: entry.id.clone(),
                rect: self.to_screen(slot),
                icon_rect: Some(self.to_screen(self.icon_rect_of(index as i32))),
            });
        }
        let origin = self.to_screen(self.slot_rect(0));
        drag.publish_zone(
            &state.screen_name,
            Zone::FolderPanel(Some(FolderPanelZone {
                folder_id: self.folder_id.get_untracked(),
                rect: self.to_screen(panel),
                columns: Some(columns),
                origin: Some(Point::new(origin.x, origin.y)),
                slot: Some(Slot {
                    w: slot_width,
                    h: slot_height,
                }),
                cells,
            })),
        );
    }
}

impl Drop for FolderPanel {
    fn drop(&mut self) {
        self.shell
            .drag_controller
            .publish_zone(&self.state.screen_name, Zone::FolderPanel(None));
        self.shell
            .keyboard_state
            .blur_shell_field(&self.state.field_id.get_untracked());
        self.item.destroy();
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use hyper_shell_logic::core::home_items::{self, Item as ModelItem};
    use hypertk::core::EventLoop;
    use hypertk::core::geom::Size;
    use hypertk::input::{KeyState, Scroll};
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    /// A model with a folder (id "100", named "Work") of `count` apps `app0` … in the dock.
    fn model_json(count: usize) -> String {
        let mut model = home_items::empty();
        let mut ids = Vec::new();
        for i in 0..count {
            let id = i as u64 + 1;
            model.items.insert(
                id,
                ModelItem::App {
                    app: format!("app{i}"),
                },
            );
            ids.push(id.to_string());
        }
        model.items.insert(
            100,
            ModelItem::Folder {
                name: "Work".into(),
                items: ids,
            },
        );
        model.next = 101;
        model.dock = vec!["100".into()];
        serde_json::to_string(&model).expect("the model's JSON")
    }

    struct Fixture {
        shell: Shell,
        profile: Rc<ScreenProfile>,
        window: HeadlessWindow,
        panel: Rc<FolderPanel>,
    }

    fn fixture(count: usize) -> Fixture {
        let shell = ShellContext::headless(HeadlessOptions {
            input: Some(r#"{"pointer": true, "keyboard": true}"#.into()),
            ..HeadlessOptions::default()
        });
        shell.settings.home_items.set(model_json(count));
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
        let window = HeadlessWindow::new(Size::new(1280.0, 720.0));
        let panel = FolderPanel::new(&shell, profile.clone(), FolderHost::Desktop);
        window.content_item().add_child(&panel.item);
        panel.item.width.set(1280.0);
        panel.item.height.set(720.0);
        window.frame(ms(1000));
        Fixture {
            shell,
            profile,
            window,
            panel,
        }
    }

    /// Runs the loop's pending idle callbacks (`Qt.callLater`).
    fn idle() {
        EventLoop::current()
            .expect("the window's loop")
            .dispatch(Some(Duration::ZERO))
            .expect("dispatch");
    }

    /// The QML's `panelRect` of a panel of `columns` x `rows` slots over `anchor` inside `area`.
    fn expected_rect(f: &Fixture, columns: i32, rows: i32, anchor: Rect, area: Rect) -> Rect {
        let dp = |v: f64| f.profile.dp(v);
        let cell_width = dp(48.0) + 2.0 * dp(20.0);
        let cell_height = dp(12.0) + dp(48.0) + dp(6.0) + dp(16.0) + dp(12.0);
        let slot_w = cell_width + 2.0 * dp(9.0);
        let slot_h = cell_height + 2.0 * dp(6.0);
        let width = f64::from(columns) * slot_w + 2.0 * dp(8.0);
        let height = dp(16.0) + f64::from(rows) * slot_h + dp(56.0);
        Rect::new(
            area.x.max(
                (area.x + area.width - width).min(anchor.x + anchor.width / 2.0 - width / 2.0),
            ),
            area.y.max(
                (area.y + area.height - height).min(anchor.y + anchor.height / 2.0 - height / 2.0),
            ),
            width,
            height,
        )
    }

    #[test]
    fn a_panel_leaves_no_connection_on_home_items_behind() {
        // FolderPanel.qml's Connections { target: HomeItems } goes with the panel: hosts make and destroy panels
        // (P2, P3), and a handler left on the shell-wide HomeItems.changed by each one would pile up.
        let shell = ShellContext::headless(HeadlessOptions::default());
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
        let before = shell.home_items.changed.handler_count();
        for _ in 0..3 {
            let panel = FolderPanel::new(&shell, profile.clone(), FolderHost::Desktop);
            assert_eq!(shell.home_items.changed.handler_count(), before + 1);
            panel.item.destroy();
            drop(panel);
            assert_eq!(shell.home_items.changed.handler_count(), before);
        }
    }

    #[test]
    fn panel_rect_is_centred_and_clamped() {
        let f = fixture(5);
        assert!(!f.panel.open.get());
        assert_eq!(f.panel.panel_rect.get(), Rect::default());
        f.panel.anchor_rect.set(Rect::new(600.0, 300.0, 80.0, 94.0));
        f.panel.folder_id.set("100".into());
        assert!(f.panel.open.get());
        assert_eq!(f.panel.entries.get().len(), 5);
        assert_eq!(
            f.panel.entries.get()[0].name,
            "app0",
            "no desktop entry: the app id"
        );
        let grid = folder_preview::panel_grid(5, 3, 3);
        assert_eq!(f.panel.grid.get(), grid);
        let rows = ((5.0 / f64::from(grid.columns)).ceil() as i32).max(1);
        let area = Rect::new(0.0, 0.0, 1280.0, 720.0);
        assert_eq!(
            f.panel.panel_rect.get(),
            expected_rect(&f, grid.columns, rows, f.panel.anchor_rect.get(), area)
        );
        // Near the right edge: kept inside the area.
        f.panel
            .anchor_rect
            .set(Rect::new(1240.0, 650.0, 40.0, 40.0));
        let rect = f.panel.panel_rect.get();
        assert_eq!(rect.x + rect.width, 1280.0);
        assert_eq!(rect.y + rect.height, 720.0);
        // The name field holds the folder's name.
        assert_eq!(f.panel.name_field.text.get(), "Work");
        assert!(f.panel.item.visible.get());
    }

    #[test]
    fn cells_taps_and_outside_presses() {
        let f = fixture(5);
        f.panel.anchor_rect.set(Rect::new(600.0, 300.0, 80.0, 94.0));
        f.panel.folder_id.set("100".into());
        f.window.frame(ms(1016));
        let slot = f.panel.slot_rect(0);
        let (cx, cy) = (slot.x + slot.width / 2.0, slot.y + slot.height / 2.0);
        assert_eq!(f.panel.cell_at(cx, cy), "1");
        let second = f.panel.slot_rect(1);
        assert_eq!(f.panel.cell_at(second.x + 2.0, second.y + 2.0), "2");
        // The footer and the padding are no cell.
        let rect = f.panel.panel_rect.get();
        assert_eq!(f.panel.cell_at(rect.x + 2.0, rect.y + 2.0), "");
        assert_eq!(f.panel.cell_at(cx, rect.y + rect.height - 5.0), "");
        assert!(f.panel.inside_panel(cx, cy));
        // The icon of a slot: centred, 12 dp + the cell's padding down.
        let icon = f.panel.icon_rect_of(0);
        assert_eq!(icon.width, f.profile.dp(48.0));
        assert_eq!(icon.x, slot.x + (slot.width - icon.width) / 2.0);
        assert_eq!(icon.y, slot.y + f.profile.dp(6.0) + f.profile.dp(12.0));

        let launched = Rc::new(RefCell::new(Vec::new()));
        {
            let launched = launched.clone();
            f.panel
                .launch
                .connect(move |id| launched.borrow_mut().push(id.clone()))
                .detach();
        }
        let closes = Rc::new(Cell::new(0));
        {
            let closes = closes.clone();
            f.panel
                .close_requested
                .connect(move |_| closes.set(closes.get() + 1))
                .detach();
        }
        assert!(f.panel.pointer_press(cx, cy, 0.0, false));
        // A pointer's press shows at once.
        assert!(f.panel.state.cells.borrow()[0].pressed.get());
        f.panel.pointer_release(cx, cy, 50.0);
        assert_eq!(*launched.borrow(), vec!["1".to_owned()]);
        // Outside: no press of the panel's, a close request.
        assert!(!f.panel.pointer_press(5.0, 5.0, 100.0, false));
        assert_eq!(closes.get(), 1);
        // Escape asks to close, the arrows and Enter launch.
        let key = |keysym| {
            f.window
                .key_event(keysym, 0, KeyState::Pressed, None, ms(2000))
        };
        assert!(f.panel.handle_key(&key(Keysym::RIGHT)));
        assert!(f.panel.handle_key(&key(Keysym::RIGHT)));
        assert_eq!(f.panel.state.current_index.get(), 1);
        assert!(f.panel.state.cells.borrow()[1].focused.get());
        assert!(f.panel.handle_key(&key(Keysym::RETURN)));
        assert_eq!(launched.borrow().last().unwrap(), "2");
        assert!(f.panel.handle_key(&key(Keysym::ESCAPE)));
        assert_eq!(closes.get(), 2);
    }

    #[test]
    fn finger_long_press_lifts_the_app() {
        let f = fixture(3);
        f.panel.anchor_rect.set(Rect::new(600.0, 300.0, 80.0, 94.0));
        f.panel.folder_id.set("100".into());
        let lifted = Rc::new(RefCell::new(Vec::new()));
        {
            let lifted = lifted.clone();
            f.panel
                .long_pressed
                .connect(move |event| lifted.borrow_mut().push(event.clone()))
                .detach();
        }
        let slot = f.panel.slot_rect(2);
        let (x, y) = (slot.x + slot.width / 2.0, slot.y + slot.height / 2.0);
        assert!(f.panel.pointer_press(x, y, 0.0, true));
        let event_loop = EventLoop::current().expect("the window's loop");
        let end = Instant::now() + ms(500);
        while Instant::now() < end && lifted.borrow().is_empty() {
            event_loop.dispatch(Some(ms(10))).expect("dispatch");
        }
        let lifted = lifted.borrow();
        assert_eq!(lifted.len(), 1);
        assert_eq!(lifted[0].0, "3");
        assert_eq!((lifted[0].1, lifted[0].2), (x, y));
        // The icon in screen px (the panel fills the window).
        assert_eq!(lifted[0].3, f.panel.icon_rect_of(2));
    }

    #[test]
    fn scrolling_a_folder_with_more_apps() {
        let f = fixture(14);
        // Room for two rows only.
        let dp = |v: f64| f.profile.dp(v);
        let slot_h = dp(12.0) + dp(48.0) + dp(6.0) + dp(16.0) + dp(12.0) + 2.0 * dp(6.0);
        let area_height = dp(16.0) + dp(56.0) + 2.5 * slot_h;
        f.panel.area.set(Rect::new(0.0, 0.0, 1280.0, area_height));
        f.panel.anchor_rect.set(Rect::new(600.0, 100.0, 80.0, 94.0));
        f.panel.folder_id.set("100".into());
        let grid = f.panel.grid.get();
        assert_eq!(grid, folder_preview::panel_grid(14, 3, 3));
        let total = (14.0 / f64::from(grid.columns)).ceil();
        assert_eq!(f.panel.state.visible_rows.get(), 2);
        let max_scroll = (total - 2.0) * slot_h;
        assert_eq!(f.panel.state.max_scroll.get(), max_scroll);
        // The keyboard on the last app scrolls it into view.
        f.panel.ensure_visible(13);
        let row = 13 / grid.columns;
        assert_eq!(
            f.panel.scroll.get(),
            max_scroll.min(f64::from(row + 1) * slot_h - 2.0 * slot_h)
        );
        f.panel.ensure_visible(0);
        assert_eq!(f.panel.scroll.get(), 0.0);
        // A finger past the slop drags it; a mouse does not.
        let slot = f.panel.slot_rect(0);
        let (x, y) = (slot.x + 10.0, slot.y + slot.height - 5.0);
        assert!(f.panel.pointer_press(x, y, 0.0, true));
        f.panel.pointer_move(x, y - 40.0, 16.0);
        assert_eq!(f.panel.scroll.get(), 40.0_f64.min(max_scroll));
        f.panel.pointer_release(x, y - 40.0, 32.0);
        f.panel.scroll.set(0.0);
        assert!(f.panel.pointer_press(x, y, 100.0, false));
        f.panel.pointer_move(x, y - 40.0, 116.0);
        assert_eq!(f.panel.scroll.get(), 0.0);
        f.panel.pointer_release(x, y - 40.0, 132.0);
        // A wheel notch scrolls one slot.
        f.window.frame(ms(1100));
        let at = hypertk::core::geom::Point::new((slot.x + 10.0) as f32, (slot.y + 10.0) as f32);
        f.window.scroll(
            DeviceClass::Mouse,
            at,
            Scroll {
                source: hypertk::input::ScrollSource::Wheel,
                delta: hypertk::core::geom::Point::new(0.0, 15.0),
                value120: (0, 120),
                stop: false,
                inverted: false,
            },
            ms(1200),
        );
        assert!(
            (f.panel.scroll.get() - slot_h.min(max_scroll)).abs() < 1e-3,
            "{}",
            f.panel.scroll.get()
        );
    }

    #[test]
    fn publishes_its_zone() {
        let f = fixture(4);
        f.panel.anchor_rect.set(Rect::new(600.0, 300.0, 80.0, 94.0));
        f.panel.folder_id.set("100".into());
        idle();
        let zone = f
            .shell
            .drag_controller
            .zones
            .get()
            .get("HEADLESS-1")
            .and_then(|zones| zones.folder_panel.clone())
            .expect("the folder panel's zone");
        assert_eq!(zone.folder_id, "100");
        assert_eq!(zone.rect, f.panel.panel_rect.get());
        assert_eq!(zone.columns, Some(f.panel.grid.get().columns));
        assert_eq!(zone.cells.len(), 4);
        assert_eq!(zone.cells[0].item_id, "1");
        assert_eq!(zone.cells[0].rect, f.panel.slot_rect(0));
        assert_eq!(zone.cells[0].icon_rect, Some(f.panel.icon_rect_of(0)));
        let first = f.panel.slot_rect(0);
        assert_eq!(zone.origin, Some(Point::new(first.x, first.y)));
        // Closed: the zone goes.
        f.panel.folder_id.set(String::new());
        idle();
        assert!(
            f.shell
                .drag_controller
                .zones
                .get()
                .get("HEADLESS-1")
                .is_none_or(|zones| zones.folder_panel.is_none())
        );
    }

    #[test]
    fn the_host_prop_rebinds_the_field_id_and_to_screen_maps_to_the_window() {
        let f = fixture(2);
        f.panel.anchor_rect.set(Rect::new(600.0, 300.0, 80.0, 94.0));
        f.panel.folder_id.set("100".into());
        f.window.frame(ms(1016));
        // The home overlay binds the host to FolderState.host: a dock folder's field is the dock's.
        f.panel.host.set(FolderHost::Dock);
        assert_eq!(f.panel.state.field_id.get(), "folder-name:HEADLESS-1:dock");
        let key = |keysym| {
            f.window
                .key_event(keysym, 0, KeyState::Pressed, None, ms(2000))
        };
        assert!(f.panel.handle_key(&key(Keysym::TAB)));
        f.window.frame(ms(1032));
        let field = f.shell.keyboard_state.shell_field.get().expect("announced");
        assert_eq!(field.id, "folder-name:HEADLESS-1:dock");
        f.panel.host.set(FolderHost::AllApps);
        assert_eq!(
            f.panel.state.field_id.get(),
            "folder-name:HEADLESS-1:allApps"
        );
        // toScreen: the panel's item at (30, 40) in the window: its rects move by that much.
        f.panel.item.x.set(30.0);
        f.panel.item.y.set(40.0);
        assert_eq!(
            f.panel.to_screen(Rect::new(10.0, 20.0, 48.0, 48.0)),
            Rect::new(40.0, 60.0, 48.0, 48.0)
        );
    }

    #[test]
    fn name_field_announces_itself_and_renames() {
        let f = fixture(2);
        f.panel.anchor_rect.set(Rect::new(600.0, 300.0, 80.0, 94.0));
        f.panel.folder_id.set("100".into());
        f.window.frame(ms(1016));
        let keyboard = &f.shell.keyboard_state;
        assert!(keyboard.shell_field.get().is_none());
        assert!(f.panel.state.hint.visible.get() == f.panel.name_field.text.get().is_empty());
        // Tab goes to the name: the field takes the keyboard.
        let key = |keysym| {
            f.window
                .key_event(keysym, 0, KeyState::Pressed, None, ms(2000))
        };
        assert!(f.panel.handle_key(&key(Keysym::TAB)));
        f.window.frame(ms(1032));
        let field = keyboard.shell_field.get().expect("the field is announced");
        assert_eq!(field.id, "folder-name:HEADLESS-1:desktop");
        assert_eq!(field.purpose, "normal");
        assert_eq!(field.screen, "HEADLESS-1");
        // The on-screen keyboard types through the callbacks.
        (field.callbacks.key)("End");
        (field.callbacks.insert)("s");
        assert_eq!(f.panel.name_field.text.get(), "Works");
        (field.callbacks.backspace)();
        (field.callbacks.backspace)();
        assert_eq!(f.panel.name_field.text.get(), "Wor");
        (field.callbacks.key)("Home");
        (field.callbacks.insert)("A ");
        assert_eq!(f.panel.name_field.text.get(), "A Wor");
        // Enter keeps it: renamed in the model, the field loses the keyboard.
        (field.callbacks.enter)();
        f.window.frame(ms(1048));
        assert!(keyboard.shell_field.get().is_none());
        match f.shell.home_items.item("100") {
            Some(ModelItem::Folder { name, .. }) => assert_eq!(name, "A Wor"),
            other => panic!("not a folder: {other:?}"),
        }
        // Escape while editing takes the name back.
        f.panel.name_field.force_active_focus();
        f.window.frame(ms(1064));
        f.panel.name_field.text.set("Other".into());
        assert!(f.panel.handle_key(&key(Keysym::ESCAPE)));
        assert_eq!(f.panel.name_field.text.get(), "A Wor");
    }
}
