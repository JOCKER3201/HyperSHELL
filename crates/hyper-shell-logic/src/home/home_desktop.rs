// Ported from hyper-shell (Apache-2.0):
//   Modules/Home/homeDesktop.js
// See LICENSES/Apache-2.0.txt.
//
// PORT: the `input` objects are structs (`IconMetricsInput`, `GridInput`); `dp` is `Dp`; the surfaces, drop animations
// and easings are `&'static str`s as in the JS; a rect that may be missing is an `Option<Rect>`.

use crate::app_drawer::all_apps_layout::{self, DockEdge};
use crate::core::home_grid::{self, Layout, Placement};
use crate::core::home_items::{Container, Kind, Resolved};
use crate::geometry::Rect;

pub use crate::core::home_grid::Dp;

// The desktop's own arithmetic (Modules/Home/, Modules/Wallpaper/Wallpaper.qml): the size of its icons (all apps'),
// its grid in the work area (Launcher3's workspace, Core/js/homeGrid.js), what a point is on, the way the dragged icon
// lands (DragLayer.animateViewIntoPosition, ButtonDropTarget.onDrop, FolderIcon's drop-in), the drop target bar's row
// (DropTargetBar, ButtonDropTarget) and the AppImage removal's command (Core/js/uninstall.js). AOSP
// android17-qpr2-release, Launcher3. Lengths are the screen's logical px unless a name says dp.

// ButtonDropTarget: the area that takes a drop reaches this far beyond the button (dimens drop_target_drag_padding).
pub const DROP_TARGET_DRAG_PADDING_DP: f64 = 14.0;
// DropTargetBar: the buttons stand drop_target_top_margin below the work area's top, in a band of
// dynamic_grid_drop_target_size, drop_target_button_gap apart (the grid keeps below: HomeGrid.DROP_BAR_BAND_DP).
pub const DROP_TARGET_TOP_MARGIN_DP: f64 = 16.0;
pub const DROP_TARGET_BAR_SIZE_DP: f64 = 56.0;
pub const DROP_TARGET_BUTTON_GAP_DP: f64 = 28.0;

// All apps' icon and label sizes on a screen, which the desktop shares (Launcher3's workspace and all apps take one
// icon size from the device profile). input: as DrawerContent's (Modules/AppDrawer/allAppsLayout.js layout):
// { largeScreen, touchFirst, areaWidth, areaHeight, screenWidth, screenHeight, pxPerDp, dp, dockEdge }.
#[derive(Clone, Copy)]
pub struct IconMetricsInput<'a> {
    pub large_screen: bool,
    pub touch_first: bool,
    pub area_width: f64,
    pub area_height: f64,
    pub screen_width: f64,
    pub screen_height: f64,
    pub px_per_dp: Option<f64>,
    pub dp: Option<Dp<'a>>,
    pub dock_edge: DockEdge,
}

/// The icon and label sizes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IconMetrics {
    pub icon_size: f64,
    pub label_size: f64,
    pub label_line_height: f64,
}

pub fn icon_metrics(input: &IconMetricsInput) -> IconMetrics {
    let all = all_apps_layout::layout(&all_apps_layout::Input {
        mode: all_apps_layout::mode(input.large_screen, input.touch_first),
        area_width: input.area_width,
        area_height: input.area_height,
        screen_width: input.screen_width,
        screen_height: input.screen_height,
        px_per_dp: input.px_per_dp,
        dp: input.dp,
        touch_first: input.touch_first,
        dock_edge: input.dock_edge,
    });
    IconMetrics {
        icon_size: all.icon_size,
        label_size: all.label_size,
        label_line_height: all.label_line_height,
    }
}

// The desktop's grid on a screen: Launcher3's grid option for its size (HomeGrid.gridOption) laid out in the work
// area below the drop target bar's band (HomeGrid.layout), one line of label (BubbleTextView on the workspace).
// input: { workArea, widthDp, heightDp, largeScreen, touchFirst, iconSize, labelLineHeight, dp }.
#[derive(Clone, Copy)]
pub struct GridInput<'a> {
    pub work_area: Rect,
    pub width_dp: f64,
    pub height_dp: f64,
    pub large_screen: bool,
    pub touch_first: bool,
    pub icon_size: f64,
    pub label_line_height: Option<f64>,
    pub dp: Option<Dp<'a>>,
}

pub fn grid(input: &GridInput) -> Layout {
    let option = home_grid::grid_option(
        input.width_dp,
        input.height_dp,
        input.large_screen,
        input.touch_first,
    );
    home_grid::layout(&home_grid::LayoutInput {
        area: input.work_area,
        columns: option.columns,
        rows: option.rows,
        icon_size: input.icon_size,
        label_lines: Some(1.0),
        label_line_height: input.label_line_height,
        dp: input.dp,
        top_inset: None,
    })
}

pub fn contains(rect: Option<&Rect>, x: f64, y: f64) -> bool {
    rect.is_some_and(|rect| rect.contains(x, y))
}

// The placements with a pending reorder's cells (DragController.reorderPreview), for drawing the occupant where it
// goes; the placements themselves without one.
pub fn with_preview(placements: &[Placement], preview: Option<&[Placement]>) -> Vec<Placement> {
    let Some(preview) = preview else {
        return placements.to_vec();
    };
    placements
        .iter()
        .map(|placement| {
            match preview
                .iter()
                .rev()
                .find(|moved| moved.item == placement.item)
            {
                Some(to) => Placement {
                    col: to.col,
                    row: to.row,
                    ..placement.clone()
                },
                None => placement.clone(),
            }
        })
        .collect()
}

// The item a point is on: the placement whose icon with its label (HomeGrid.contentRect, a BubbleTextView's bounds)
// holds it; null on the empty desktop.
pub fn item_at<'a>(
    layout: Option<&Layout>,
    placements: &'a [Placement],
    x: f64,
    y: f64,
) -> Option<&'a Placement> {
    let layout = layout?;
    placements.iter().find(|placement| {
        if placement.col < 0
            || placement.col >= layout.columns
            || placement.row < 0
            || placement.row >= layout.rows
        {
            return false;
        }
        home_grid::content_rect(layout, placement.col, placement.row).contains(x, y)
    })
}

// The desktop zone's placements (Core/js/dragTargets.js), from the resolved items of HomeItems.desktop(output).
pub fn zone_placements(items: &[Resolved]) -> Vec<Placement> {
    items
        .iter()
        .map(|entry| {
            Placement::new(&entry.id, entry.col.unwrap_or(0), entry.row.unwrap_or(0))
                .with_app(entry.kind, &entry.app)
        })
        .collect()
}

/// The surfaces of a screen: `geometry` as `ScreenProfile.drawerGeometry` gives it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Geometry {
    pub dock: Rect,
    pub drawer: Rect,
    pub windows: Rect,
}

// Which surface a finger played at (x, y) goes down on (the dev player, Modules/Home/Home.qml), as the compositor would
// pick the window: "home" where the home overlay takes input (homeInput: its input rect, or null), else the dock, all
// apps' cutout and the desktop where no window is (geometry: ScreenProfile.drawerGeometry now); "" on the frame's band.
pub fn surface_at(geometry: &Geometry, home_input: Option<&Rect>, x: f64, y: f64) -> &'static str {
    if contains(home_input, x, y) {
        return "home";
    }
    if geometry.dock.contains(x, y) {
        return "dock";
    }
    if geometry.drawer.contains(x, y) {
        return "drawer";
    }
    if geometry.windows.contains(x, y) {
        return "desktop";
    }
    ""
}

/// How the dragged icon lands, from the drop's result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropAnimationKind {
    /// Its centre onto the rect's, its size the rect's (DragLayer.animateViewIntoPosition, decelerate 1.5).
    Fly,
    FlyBack,
    /// Into the rect at half its size, fading out (ButtonDropTarget.onDrop into the button's icon; an icon dropped on
    /// a folder shrinks into its preview, ClippedFolderIconLayoutRule's ~0.5 scale).
    Shrink,
    /// Where it is, fading out.
    Fade,
}

/// The drop's result (Core/DragController.qml lastResult): the animation and a rect in the screen's px.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DropResult {
    pub animation: DropAnimationKind,
    pub to: Option<Rect>,
}

/// Where the icon is now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IconState {
    pub x: f64,
    pub y: f64,
    pub scale: f64,
}

/// Where the icon goes: its top-left (it is iconSize square, scaled about its centre).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DropAnimation {
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    pub opacity: f64,
    /// "decelerate1.5" | "decelerate2" | "linear"
    pub easing: &'static str,
}

// Where the dragged icon goes when it is let go: { x, y, scale, opacity, easing } for the icon's top-left (it is
// iconSize square, scaled about its centre), from the drop's result (Core/DragController.qml lastResult: animation,
// to, a rect in the screen's px):
//   fly, flyBack  its centre onto the rect's, its size the rect's (DragLayer.animateViewIntoPosition, decelerate 1.5)
//   shrink        into the rect at half its size, fading out (ButtonDropTarget.onDrop into the button's icon; an icon
//                 dropped on a folder shrinks into its preview, ClippedFolderIconLayoutRule's ~0.5 scale)
//   fade          where it is, fading out
// from: { x, y, scale } now. easing: "decelerate1.5" | "decelerate2" | "linear".
pub fn drop_animation(
    result: Option<&DropResult>,
    icon_size: f64,
    from: IconState,
) -> DropAnimation {
    let size = icon_size.max(1.0);
    let animation = result.map_or(DropAnimationKind::Fade, |result| result.animation);
    let to = result.and_then(|result| result.to);
    let Some(to) = to.filter(|_| animation != DropAnimationKind::Fade) else {
        return DropAnimation {
            x: from.x,
            y: from.y,
            scale: from.scale,
            opacity: 0.0,
            easing: "linear",
        };
    };
    let cx = to.x + to.width / 2.0;
    let cy = to.y + to.height / 2.0;
    if animation == DropAnimationKind::Shrink {
        return DropAnimation {
            x: cx - size / 2.0,
            y: cy - size / 2.0,
            scale: to.width / size * 0.5,
            opacity: 0.0,
            easing: "decelerate2",
        };
    }
    DropAnimation {
        x: cx - size / 2.0,
        y: cy - size / 2.0,
        scale: to.width / size,
        opacity: 1.0,
        easing: "decelerate1.5",
    }
}

/// A drop target bar button as it measures itself.
#[derive(Debug, Clone, PartialEq)]
pub struct ButtonSize {
    pub name: String,
    pub width: f64,
    pub height: f64,
}

/// A button of the bar placed: its rect and the rect where a drop lands on it.
#[derive(Debug, Clone, PartialEq)]
pub struct BarButton {
    pub name: String,
    pub rect: Rect,
    pub hit_rect: Rect,
}

fn buttons_length(sizes: &[ButtonSize], gap: f64) -> f64 {
    sizes.iter().map(|size| size.width).sum::<f64>() + gap * sizes.len().saturating_sub(1) as f64
}

// Whether the buttons fit across the work area with their text: Launcher3's DropTargetBar hides the buttons' text
// when it would be cut (ButtonDropTarget.isTextTruncated), and they show their icons alone. sizes as dropBarButtons'.
pub fn drop_bar_fits(sizes: &[ButtonSize], area: &Rect, dp: Dp) -> bool {
    buttons_length(sizes, dp(DROP_TARGET_BUTTON_GAP_DP)) <= area.width
}

// The drop target bar's buttons in a row centred on the area's width, drop_target_top_margin below its top and
// centred in the bar's band, drop_target_button_gap apart: [{ name, rect, hitRect }] (hitRect: the rect grown by
// drop_target_drag_padding, where a drop lands on the button, ButtonDropTarget.getHitRectRelativeToDragLayer).
// sizes: [{ name, width, height }] as the buttons measure themselves; dp: dp to px.
pub fn drop_bar_buttons(sizes: &[ButtonSize], area: &Rect, dp: Dp) -> Vec<BarButton> {
    let gap = dp(DROP_TARGET_BUTTON_GAP_DP);
    let padding = dp(DROP_TARGET_DRAG_PADDING_DP);
    let total = buttons_length(sizes, gap);
    let band_top = area.y + dp(DROP_TARGET_TOP_MARGIN_DP);
    let band_height = dp(DROP_TARGET_BAR_SIZE_DP);
    let mut x = area.x + (area.width - total) / 2.0;
    let mut result = Vec::new();
    for size in sizes {
        let rect = Rect {
            x,
            y: band_top + (band_height - size.height) / 2.0,
            width: size.width,
            height: size.height,
        };
        result.push(BarButton {
            name: size.name.clone(),
            rect,
            hit_rect: Rect {
                x: rect.x - padding,
                y: rect.y - padding,
                width: rect.width + 2.0 * padding,
                height: rect.height + 2.0 * padding,
            },
        });
        x += size.width + gap;
    }
    result
}

// A desktop entry id as the removal script takes it: without the ".desktop" suffix.
pub fn entry_id(id: &str) -> String {
    id.strip_suffix(".desktop").unwrap_or(id).to_string()
}

// The command that removes an AppImage and its entry (Uninstall.appImageRemovalScript's arguments in order).
pub fn app_image_command(
    script: &str,
    app_image_path: &str,
    desktop_dir: &str,
    id: &str,
) -> Vec<String> {
    [
        "sh",
        "-c",
        script,
        "sh",
        app_image_path,
        desktop_dir,
        &entry_id(id),
    ]
    .iter()
    .map(ToString::to_string)
    .collect()
}

// What an item's popup offers, in order (PopupContainerWithArrow's system shortcuts; the drop target bar does the
// removing in Launcher3, the popup does it here for a pointer and a keyboard): ids the overlay turns into labelled
// actions. container: "desktop" | "folder" | "dock"; kind: "app" | "folder".
//   remove          out of the desktop or the folder
//   dock            keep in the dock / remove from the dock (apps)
//   rename          open the folder with its name to edit (folders)
//   entry           the desktop entry's own actions follow (apps)
// The dock's items (Launcher3 draws the taskbar's popups in its drag layer too, TaskbarPopupController):
//   newWindow       start the app again
//   closeWindows    close the app's windows
//   removeFromDock  take the folder out of the dock
pub fn menu_actions(kind: Kind, container: Container) -> Vec<&'static str> {
    if container == Container::Dock {
        return if kind == Kind::Folder {
            vec!["rename", "removeFromDock"]
        } else {
            vec!["newWindow", "dock", "closeWindows"]
        };
    }
    if kind == Kind::Folder {
        return vec!["rename", "remove"];
    }
    vec!["remove", "dock", "entry"]
}

#[cfg(test)]
mod tests {
    use super as desktop;
    use super::{
        ButtonSize, DropAnimationKind, DropResult, Geometry, GridInput, IconMetricsInput, IconState,
    };
    use crate::app_drawer::all_apps_layout::DockEdge;
    use crate::core::home_grid::{self, Layout, Placement};
    use crate::core::home_items::{Container, Kind, Resolved};
    use crate::core::uninstall;
    use crate::geometry::Rect;
    use crate::test_util::assert_close;

    fn area() -> Rect {
        Rect::new(10.0, 40.0, 1200.0, 700.0)
    }

    fn dp(value: f64) -> f64 {
        value
    }

    fn grid_of(large_screen: bool) -> Layout {
        desktop::grid(&GridInput {
            work_area: area(),
            width_dp: 1920.0,
            height_dp: 1080.0,
            large_screen,
            touch_first: true,
            icon_size: 48.0,
            label_line_height: Some(16.0),
            dp: Some(&dp),
        })
    }

    #[test]
    fn icon_metrics_are_all_apps() {
        let metrics = desktop::icon_metrics(&IconMetricsInput {
            large_screen: true,
            touch_first: false,
            area_width: 1200.0,
            area_height: 700.0,
            screen_width: 1920.0,
            screen_height: 1080.0,
            px_per_dp: Some(1.0),
            dp: Some(&dp),
            dock_edge: DockEdge::Right,
        });
        assert_close(metrics.icon_size, 48.0);
        assert_close(metrics.label_line_height, 16.0);
    }

    #[test]
    fn grid_fills_the_work_area_below_the_bar() {
        let layout = grid_of(true);
        assert_eq!(layout.columns, 6);
        assert_eq!(layout.rows, 5);
        assert_close(layout.origin_x, 10.0);
        assert_close(layout.origin_y, 40.0 + home_grid::DROP_BAR_BAND_DP);
        assert_close(layout.cell_width, 200.0);
        assert_close(
            layout.cell_height,
            (700.0 - home_grid::DROP_BAR_BAND_DP) / 5.0,
        );
        assert_close(layout.label_lines, 1.0);
    }

    #[test]
    fn phone_grid_by_its_size() {
        let layout = desktop::grid(&GridInput {
            work_area: area(),
            width_dp: 420.0,
            height_dp: 280.0,
            large_screen: false,
            touch_first: true,
            icon_size: 48.0,
            label_line_height: Some(16.0),
            dp: Some(&dp),
        });
        assert_eq!(
            layout.columns, 4,
            "the 4_by_4 option nearest to 280 x 420 dp"
        );
        assert_eq!(layout.rows, 4);
    }

    #[test]
    fn item_at_hits_the_icon_and_label() {
        let layout = grid_of(true);
        let placements = [Placement::new("1", 0, 0), Placement::new("2", 2, 1)];
        let icon = home_grid::icon_rect(&layout, 2, 1);
        assert_eq!(
            desktop::item_at(Some(&layout), &placements, icon.x + 1.0, icon.y + 1.0)
                .map(|found| found.item.as_str()),
            Some("2")
        );
        let content = home_grid::content_rect(&layout, 0, 0);
        let corner = desktop::item_at(
            Some(&layout),
            &placements,
            content.x + content.width - 1.0,
            content.y + content.height - 1.0,
        );
        assert_eq!(corner.map(|found| found.item.as_str()), Some("1"));
        assert_eq!(
            desktop::item_at(Some(&layout), &placements, content.x + 1.0, content.y - 1.0),
            None,
            "above the content is the empty cell"
        );
        let center = home_grid::icon_center(&layout, 3, 3);
        assert_eq!(
            desktop::item_at(Some(&layout), &placements, center.x, center.y),
            None
        );
        assert_eq!(desktop::item_at(None, &placements, 0.0, 0.0), None);
    }

    #[test]
    fn item_at_skips_items_beyond_the_grid() {
        let layout = grid_of(true);
        let placements = [Placement::new("9", 7, 0)];
        assert_eq!(
            desktop::item_at(
                Some(&layout),
                &placements,
                layout.origin_x + 7.5 * layout.cell_width,
                layout.origin_y + 10.0
            ),
            None
        );
    }

    #[test]
    fn with_preview_moves_only_the_occupant() {
        let placements = [
            Placement::new("1", 0, 0).with_app(Kind::App, ""),
            Placement::new("2", 1, 0),
        ];
        let preview = [Placement::new("1", 0, 1), Placement::new("2", 1, 0)];
        let moved = desktop::with_preview(&placements, Some(&preview));
        assert_eq!(moved[0].row, 1);
        assert_eq!(moved[0].kind, Some(Kind::App), "the other fields stay");
        assert_eq!(moved[1].col, 1);
        assert_eq!(placements[0].row, 0, "the argument is not changed");
        assert_eq!(desktop::with_preview(&placements, None), placements);
    }

    #[test]
    fn zone_placements() {
        let folder = Resolved {
            id: "3".to_string(),
            kind: Kind::Folder,
            col: Some(1),
            row: Some(2),
            ..Resolved::default()
        };
        let app = Resolved {
            id: "4".to_string(),
            kind: Kind::App,
            app: "firefox".to_string(),
            col: Some(0),
            row: Some(0),
            ..Resolved::default()
        };
        let zone = desktop::zone_placements(&[folder, app]);
        assert_eq!(
            zone,
            [
                Placement::new("3", 1, 2).with_app(Kind::Folder, ""),
                Placement::new("4", 0, 0).with_app(Kind::App, "firefox")
            ]
        );
    }

    #[test]
    fn surface_at() {
        let geometry = Geometry {
            dock: Rect::new(1854.0, 0.0, 66.0, 1080.0),
            drawer: Rect::new(1920.0, 30.0, 0.0, 1040.0),
            windows: Rect::new(10.0, 30.0, 1844.0, 1040.0),
        };
        let home = Rect::new(400.0, 200.0, 300.0, 300.0);
        assert_eq!(desktop::surface_at(&geometry, None, 1880.0, 300.0), "dock");
        assert_eq!(
            desktop::surface_at(&geometry, None, 500.0, 300.0),
            "desktop"
        );
        assert_eq!(
            desktop::surface_at(&geometry, None, 5.0, 300.0),
            "",
            "the frame's band"
        );
        assert_eq!(
            desktop::surface_at(&geometry, Some(&home), 500.0, 300.0),
            "home"
        );
        assert_eq!(
            desktop::surface_at(&geometry, Some(&home), 1880.0, 300.0),
            "dock"
        );
    }

    #[test]
    fn drop_animation_flies_onto_the_target() {
        let from = IconState {
            x: 0.0,
            y: 0.0,
            scale: 1.0,
        };
        let fly = desktop::drop_animation(
            Some(&DropResult {
                animation: DropAnimationKind::Fly,
                to: Some(Rect::new(100.0, 200.0, 48.0, 48.0)),
            }),
            48.0,
            from,
        );
        assert_close(fly.x, 100.0);
        assert_close(fly.y, 200.0);
        assert_close(fly.scale, 1.0);
        assert_close(fly.opacity, 1.0);
        assert_eq!(fly.easing, "decelerate1.5");
        let dock = desktop::drop_animation(
            Some(&DropResult {
                animation: DropAnimationKind::FlyBack,
                to: Some(Rect::new(100.0, 200.0, 24.0, 24.0)),
            }),
            48.0,
            from,
        );
        assert_close(dock.scale, 0.5);
        assert_close(dock.x, 112.0 - 24.0);
    }

    #[test]
    fn drop_animation_shrinks_and_fades() {
        let slot = Some(Rect::new(100.0, 100.0, 24.0, 24.0));
        let shrink = desktop::drop_animation(
            Some(&DropResult {
                animation: DropAnimationKind::Shrink,
                to: slot,
            }),
            48.0,
            IconState {
                x: 0.0,
                y: 0.0,
                scale: 1.0,
            },
        );
        assert_close(shrink.scale, 0.25);
        assert_close(shrink.opacity, 0.0);
        assert_close(shrink.x, 112.0 - 24.0);
        let fade = desktop::drop_animation(
            Some(&DropResult {
                animation: DropAnimationKind::Fade,
                to: slot,
            }),
            48.0,
            IconState {
                x: 5.0,
                y: 6.0,
                scale: 1.2,
            },
        );
        assert_close(fade.x, 5.0);
        assert_close(fade.scale, 1.2);
        assert_close(fade.opacity, 0.0);
        assert_close(
            desktop::drop_animation(
                None,
                48.0,
                IconState {
                    x: 1.0,
                    y: 2.0,
                    scale: 1.0,
                },
            )
            .opacity,
            0.0,
        );
    }

    fn size(name: &str, width: f64) -> ButtonSize {
        ButtonSize {
            name: name.to_string(),
            width,
            height: 40.0,
        }
    }

    #[test]
    fn drop_bar_buttons_centred_in_the_band() {
        let buttons = desktop::drop_bar_buttons(
            &[size("remove", 100.0), size("uninstall", 120.0)],
            &Rect::new(0.0, 30.0, 1000.0, 700.0),
            &dp,
        );
        assert_eq!(buttons.len(), 2);
        assert_eq!(buttons[0].name, "remove");
        assert_close(buttons[0].rect.x, (1000.0 - 248.0) / 2.0);
        assert_close(buttons[1].rect.x, buttons[0].rect.x + 100.0 + 28.0);
        assert_close(buttons[0].rect.y, 30.0 + 16.0 + 8.0);
        assert_close(buttons[0].hit_rect.x, buttons[0].rect.x - 14.0);
        assert_close(buttons[0].hit_rect.height, 40.0 + 28.0);
        let single = desktop::drop_bar_buttons(
            &[size("cancel", 100.0)],
            &Rect::new(0.0, 0.0, 300.0, 700.0),
            &dp,
        );
        assert_close(single[0].rect.x, 100.0);
    }

    // Without room for the buttons with their text across the work area, they show their icons alone.
    #[test]
    fn drop_bar_fits_with_text() {
        let sizes = [
            size("cancel", 120.0),
            size("desktop", 180.0),
            size("uninstall", 140.0),
        ];
        assert!(desktop::drop_bar_fits(
            &sizes,
            &Rect::new(0.0, 0.0, 1300.0, 700.0),
            &dp
        ));
        assert!(!desktop::drop_bar_fits(
            &sizes,
            &Rect::new(0.0, 0.0, 360.0, 700.0),
            &dp
        ));
        assert!(desktop::drop_bar_fits(
            &[size("cancel", 120.0)],
            &Rect::new(0.0, 0.0, 120.0, 700.0),
            &dp
        ));
    }

    #[test]
    fn app_image_command_order() {
        let script = uninstall::app_image_removal_script();
        let command = desktop::app_image_command(
            &script,
            "/users/u/Apps/Tool.AppImage",
            "/users/u/.local/share/applications",
            "tool.desktop",
        );
        let expected: Vec<String> = [
            "sh",
            "-c",
            &script,
            "sh",
            "/users/u/Apps/Tool.AppImage",
            "/users/u/.local/share/applications",
            "tool",
        ]
        .iter()
        .map(ToString::to_string)
        .collect();
        assert_eq!(command, expected);
        assert_eq!(desktop::entry_id("appimagekit-tool"), "appimagekit-tool");
    }

    #[test]
    fn menu_actions() {
        assert_eq!(
            desktop::menu_actions(Kind::App, Container::Desktop),
            ["remove", "dock", "entry"]
        );
        assert_eq!(
            desktop::menu_actions(Kind::Folder, Container::Desktop),
            ["rename", "remove"]
        );
        assert_eq!(
            desktop::menu_actions(Kind::App, Container::Folder),
            ["remove", "dock", "entry"]
        );
    }

    // The dock's menus, drawn in the home overlay without a grab (the on-screen keyboard can be touched beside them).
    #[test]
    fn dock_menu_actions() {
        assert_eq!(
            desktop::menu_actions(Kind::App, Container::Dock),
            ["newWindow", "dock", "closeWindows"]
        );
        assert_eq!(
            desktop::menu_actions(Kind::Folder, Container::Dock),
            ["rename", "removeFromDock"]
        );
    }
}
