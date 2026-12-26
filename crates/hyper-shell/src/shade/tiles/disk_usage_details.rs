// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/DiskUsageDetails.qml
// See LICENSES/Apache-2.0.txt.
//
// Disk usage's details, after DMS's DiskUsageDetail: every disk with a ring gauge of how full it is, its mount point
// and "used / size"; a tap makes it the one the tile shows (`disk-usage-mount`). Refreshed while it shows.
//
// PORT: the gauge's two `ShapePath`s (QtQuick.Shapes, which HyperTK has not) are a rectangle with the stroke as its
// border (the full ring: `PathAngleArc` of radius (width − stroke) / 2, 360°) and the arc as short rectangles along it,
// one per 6° of the sweep, rotated to the arc's direction, with round dots of the stroke's width at both ends (the
// `RoundCap`); an empty disk (sweep 0) shows no arc. The list is rows.rs' (screen_record_details.rs).
//
// Owner: p2-tiles-tools.

use std::rc::Rc;

use hyper_shell_logic::core::disk_usage::{self, Mount};
use hyper_shell_logic::js;
use hypertk::a11y::{Role, States};
use hypertk::core::geom::Color;
use hypertk::focus::is_press;
use hypertk::input::{CursorShape, DeviceSet, Keysym};
use hypertk::model::model_from_prop;
use hypertk::text::Elide;
use hypertk::{
    Column, Delegate, HAlign, HoverHandler, Item, ListView, Memo, Prop, Rectangle, TapHandler,
    Text, VAlign,
};

use crate::context::Shell;
use crate::core::disk_usage::DiskUsage;
use crate::core::screen_profile::ScreenProfile;
use crate::shade::tiles::qs_tile_def::{DetailsArgs, DetailsFactory, TileDetailsView};
use crate::shade::tiles::screen_record_details::rows::{details_list, dp_of, with_alpha};
use crate::widgets::icon::{self, Icon};

/// The arc's pieces: one per this many degrees of the sweep.
const ARC_STEP: f32 = 6.0;

/// The gauge's arc: sweep (degrees clockwise from the top) of a disk `percent` full.
pub fn sweep_of(percent: f64) -> f32 {
    360.0 * (percent / 100.0).clamp(0.0, 1.0) as f32
}

/// One piece of the arc: the chord from `from` to `to` degrees (clockwise from the top) of a circle of `radius` around
/// `(center, center)`, as (centre x, centre y, length, rotation in degrees).
pub fn arc_piece(center: f32, radius: f32, from: f32, to: f32) -> (f32, f32, f32, f32) {
    let middle = (from + to) / 2.0;
    let (sin, cos) = middle.to_radians().sin_cos();
    let length = 2.0 * radius * ((to - from) / 2.0).to_radians().sin();
    (center + radius * sin, center - radius * cos, length, middle)
}

/// The ring gauge of one disk.
#[allow(
    dead_code,
    reason = "the fields keep the elements and handlers alive with the item; the callers and the tests read some of them"
)]
struct Gauge {
    item: Item,
    _track: Rectangle,
    _pieces: Vec<Rectangle>,
    _caps: [Rectangle; 2],
    label: Text,
}

impl Gauge {
    fn new(
        shell: &Shell,
        profile: &Rc<ScreenProfile>,
        percent: Memo<f64>,
        selected: Memo<bool>,
        text_color: Memo<Color>,
    ) -> Gauge {
        let theme = shell.theme.clone();
        let dp = dp_of(profile);
        let item = Item::new();
        {
            let dp = dp.clone();
            item.width.bind(move || dp(48.0) as f32);
        }
        {
            let width = item.width.clone();
            item.height.bind(move || width.get());
        }
        let stroke = {
            let dp = dp.clone();
            Memo::new(move || dp(5.0) as f32)
        };
        let track = Rectangle::new();
        item.add_child(&track);
        track.anchors().fill(Some(&item));
        {
            let width = item.width.clone();
            track.radius.bind(move || width.get() / 2.0);
        }
        track.color.set(Color::TRANSPARENT);
        {
            let stroke = stroke.clone();
            track.border_width.bind(move || stroke.get());
        }
        {
            let (theme, selected) = (theme.clone(), selected.clone());
            track.border_color.bind(move || {
                if selected.get() {
                    with_alpha(theme.primary_container_text.get(), 0.2)
                } else {
                    theme.surface_container_high.get()
                }
            });
        }
        let sweep = {
            let percent = percent.clone();
            Memo::new(move || sweep_of(percent.get()))
        };
        let arc_color = {
            let (theme, percent) = (theme.clone(), percent.clone());
            Memo::new(move || {
                if percent.get() >= 90.0 {
                    theme.error.get()
                } else {
                    theme.primary.get()
                }
            })
        };
        // The circle the stroke follows: centre and radius.
        let circle = {
            let (width, stroke) = (item.width.clone(), stroke.clone());
            Memo::new(move || (width.get() / 2.0, (width.get() - stroke.get()) / 2.0))
        };
        let steps = (360.0 / ARC_STEP) as usize;
        let pieces: Vec<Rectangle> = (0..steps)
            .map(|index| {
                let from = index as f32 * ARC_STEP;
                let piece = Rectangle::new();
                item.add_child(&piece);
                let geometry = {
                    let (sweep, circle) = (sweep.clone(), circle.clone());
                    Memo::new(move || {
                        let to = (from + ARC_STEP).min(sweep.get());
                        let (center, radius) = circle.get();
                        arc_piece(center, radius, from, to.max(from))
                    })
                };
                {
                    let sweep = sweep.clone();
                    piece.visible.bind(move || sweep.get() > from);
                }
                {
                    // Half a pixel longer at each end: the pieces meet without a seam.
                    let length = geometry.clone();
                    piece.width.bind(move || length.get().2 + 1.0);
                    let (centre, width) = (geometry.clone(), piece.width.clone());
                    piece.x.bind(move || centre.get().0 - width.get() / 2.0);
                    let (centre, thickness) = (geometry.clone(), stroke.clone());
                    piece.y.bind(move || centre.get().1 - thickness.get() / 2.0);
                    let thickness = stroke.clone();
                    piece.height.bind(move || thickness.get());
                    piece.rotation.bind(move || geometry.get().3);
                }
                {
                    let arc_color = arc_color.clone();
                    piece.color.bind(move || arc_color.get());
                }
                piece
            })
            .collect();
        let cap = |at_end: bool| {
            let cap = Rectangle::new();
            item.add_child(&cap);
            {
                let thickness = stroke.clone();
                cap.width.bind(move || thickness.get());
                let thickness = stroke.clone();
                cap.height.bind(move || thickness.get());
                let thickness = stroke.clone();
                cap.radius.bind(move || thickness.get() / 2.0);
            }
            let point = {
                let (sweep, circle) = (sweep.clone(), circle.clone());
                Memo::new(move || {
                    let angle = if at_end { sweep.get() } else { 0.0 };
                    let (center, radius) = circle.get();
                    let (sin, cos) = angle.to_radians().sin_cos();
                    (center + radius * sin, center - radius * cos)
                })
            };
            {
                let (centre, thickness) = (point.clone(), stroke.clone());
                cap.x.bind(move || centre.get().0 - thickness.get() / 2.0);
                let thickness = stroke.clone();
                cap.y.bind(move || point.get().1 - thickness.get() / 2.0);
            }
            {
                let sweep = sweep.clone();
                cap.visible.bind(move || sweep.get() > 0.0);
            }
            {
                let arc_color = arc_color.clone();
                cap.color.bind(move || arc_color.get());
            }
            cap
        };
        let caps = [cap(false), cap(true)];

        let label = icon::text(shell);
        item.add_child(&label);
        label.anchors().center_in(Some(&item));
        {
            let percent = percent.clone();
            label
                .text
                .bind(move || format!("{}%", js::number_to_string(percent.get())));
        }
        label.color.bind(move || text_color.get());
        label.font_size.bind(move || icon::pixel_size(dp(12.0)));
        label.font_weight.set(icon::MEDIUM);
        Gauge {
            item,
            _track: track,
            _pieces: pieces,
            _caps: caps,
            label,
        }
    }
}

/// One disk's row (the ListView's delegate).
#[allow(
    dead_code,
    reason = "the fields keep the elements and handlers alive with the item; the callers and the tests read some of them"
)]
struct DiskRow {
    rectangle: Rectangle,
    _state_layer: Rectangle,
    _ring: Rectangle,
    _gauge: Gauge,
    _mount_text: Text,
    _usage_text: Text,
    _check: Rc<Icon>,
    _hover: HoverHandler,
    _tap: TapHandler,
}

fn disk_row(
    shell: &Shell,
    profile: &Rc<ScreenProfile>,
    disks: &Rc<DiskUsage>,
    mounts: &Prop<Vec<Mount>>,
    delegate: &Delegate<Mount>,
) -> DiskRow {
    let theme = shell.theme.clone();
    let dp = dp_of(profile);
    let data = delegate.data.clone();
    let selected = {
        let (selected, data) = (disks.selected.clone(), data.clone());
        Memo::new(move || {
            selected.with(|chosen| chosen.as_ref().map(|m| m.mount.clone()))
                == Some(data.with(|m| m.mount.clone()))
        })
    };
    let text_color = {
        let (theme, selected) = (theme.clone(), selected.clone());
        Memo::new(move || {
            if selected.get() {
                theme.primary_container_text.get()
            } else {
                theme.surface_text.get()
            }
        })
    };
    let rectangle = Rectangle::new();
    let item = rectangle.item.clone();
    {
        let dp = dp.clone();
        item.height.bind(move || dp(72.0) as f32);
    }
    let top = {
        let (index, dp) = (delegate.index.clone(), dp.clone());
        Memo::new(move || dp(if index.get() == 0 { 20.0 } else { 4.0 }) as f32)
    };
    let bottom = {
        let (index, mounts, dp) = (delegate.index.clone(), mounts.clone(), dp.clone());
        Memo::new(move || {
            dp(if index.get() + 1 == mounts.with(Vec::len) {
                20.0
            } else {
                4.0
            }) as f32
        })
    };
    let round = |r: &Rectangle| {
        let value = top.clone();
        r.top_left_radius.bind(move || value.get());
        let value = top.clone();
        r.top_right_radius.bind(move || value.get());
        let value = bottom.clone();
        r.bottom_left_radius.bind(move || value.get());
        let value = bottom.clone();
        r.bottom_right_radius.bind(move || value.get());
    };
    round(&rectangle);
    {
        let (theme, selected) = (theme.clone(), selected.clone());
        rectangle.color.bind(move || {
            if selected.get() {
                theme.primary_container.get()
            } else {
                theme.surface_container_highest.get()
            }
        });
    }
    item.active_focus_on_tab().set(true);
    let accessible = item.accessible();
    accessible.role.set(Role::RadioButton);
    {
        let data = data.clone();
        accessible.name.bind(move || {
            data.with(|m| {
                format!(
                    "{}, {}",
                    m.mount,
                    disk_usage::usage_label(m.used, m.size, Some(m.percent))
                )
            })
        });
    }
    {
        let selected = selected.clone();
        accessible.states.bind(move || {
            if selected.get() {
                States(States::CHECKABLE.0 | States::CHECKED.0)
            } else {
                States::CHECKABLE
            }
        });
    }
    let choose = {
        let (disks, data) = (Rc::downgrade(disks), data.clone());
        Rc::new(move || {
            if let Some(disks) = disks.upgrade() {
                disks.choose(&data.with(|m| m.mount.clone()));
            }
        })
    };
    {
        let choose = choose.clone();
        item.on_key(move |event| {
            if is_press(event) && (event.keysym == Keysym::RETURN || event.keysym == Keysym::SPACE)
            {
                choose();
                return true;
            }
            false
        })
        .detach();
    }

    let state_layer = Rectangle::new();
    item.add_child(&state_layer);
    state_layer.anchors().fill(Some(&item));
    round(&state_layer);
    {
        let text_color = text_color.clone();
        state_layer.color.bind(move || text_color.get());
    }
    let ring = Rectangle::new();
    item.add_child(&ring);
    ring.anchors().fill(Some(&item));
    {
        let dp = dp.clone();
        ring.radius.bind(move || dp(8.0) as f32);
    }
    ring.color.set(Color::TRANSPARENT);
    {
        let dp = dp.clone();
        ring.border_width.bind(move || dp(2.0) as f32);
    }
    {
        let theme = theme.clone();
        ring.border_color.bind(move || theme.secondary.get());
    }
    {
        let focus = item.active_focus();
        ring.visible.bind(move || focus.get());
    }

    let percent = {
        let data = data.clone();
        Memo::new(move || data.with(|m| m.percent))
    };
    let gauge = Gauge::new(
        shell,
        profile,
        percent,
        selected.clone(),
        text_color.clone(),
    );
    item.add_child(&gauge.item);
    {
        let dp = dp.clone();
        gauge.item.x.bind(move || dp(12.0) as f32);
    }
    gauge
        .item
        .anchors()
        .vertical_center(Some(item.vertical_center()));

    let check = Icon::new(shell);
    item.add_child(&check.item);
    check.item.anchors().right(Some(item.right()));
    {
        let dp = dp.clone();
        check
            .item
            .anchors()
            .right_margin
            .bind(move || dp(16.0) as f32);
    }
    check
        .item
        .anchors()
        .vertical_center(Some(item.vertical_center()));
    check.name.set("check".to_owned());
    {
        let dp = dp.clone();
        check.size.bind(move || dp(20.0));
    }
    {
        let text_color = text_color.clone();
        check.color.bind(move || text_color.get());
    }
    {
        let selected = selected.clone();
        check.item.visible.bind(move || selected.get());
    }

    let column = Column::new();
    item.add_child(&column);
    column.anchors().left(Some(gauge.item.right()));
    {
        let dp = dp.clone();
        column.anchors().left_margin.bind(move || dp(16.0) as f32);
    }
    column.anchors().right(Some(check.item.left()));
    {
        let dp = dp.clone();
        column.anchors().right_margin.bind(move || dp(8.0) as f32);
    }
    column
        .anchors()
        .vertical_center(Some(item.vertical_center()));
    let line = |size: f64, elide: Elide| {
        let label = icon::text(shell);
        column.add_child(&label);
        {
            let width = column.width.clone();
            label.width.bind(move || width.get());
        }
        {
            let text_color = text_color.clone();
            label.color.bind(move || text_color.get());
        }
        label.elide.set(elide);
        {
            let dp = dp.clone();
            label.font_size.bind(move || icon::pixel_size(dp(size)));
        }
        label
    };
    let mount_text = line(15.0, Elide::Middle);
    {
        let data = data.clone();
        mount_text.text.bind(move || data.with(|m| m.mount.clone()));
    }
    let usage_text = line(13.0, Elide::End);
    {
        let data = data.clone();
        usage_text
            .text
            .bind(move || data.with(|m| disk_usage::usage_label(m.used, m.size, Some(m.percent))));
    }
    usage_text.opacity.set(0.75);

    let hover = HoverHandler::new(&item);
    hover.accepted_devices.set(DeviceSet::POINTER);
    hover.cursor_shape.set(Some(CursorShape::Pointer));
    let tap = TapHandler::new(&item);
    tap.tapped.connect(move |_| choose()).detach();
    {
        let (pressed, hovered) = (tap.pressed.clone(), hover.hovered.clone());
        state_layer.opacity.bind(move || {
            if pressed.get() {
                0.12
            } else if hovered.get() {
                0.08
            } else {
                0.0
            }
        });
    }
    DiskRow {
        rectangle,
        _state_layer: state_layer,
        _ring: ring,
        _gauge: gauge,
        _mount_text: mount_text,
        _usage_text: usage_text,
        _check: check,
        _hover: hover,
        _tap: tap,
    }
}

/// DiskUsageDetails.qml: the tile's details under QsDetailsHost's title row.
#[allow(
    dead_code,
    reason = "the struct keeps the view's elements alive while it shows; `item` is read through `TileDetailsView`, the other members by the tests"
)]
pub struct DiskUsageDetails {
    pub item: Item,
    /// `tile`, `profile`, `maxListHeight`.
    pub args: DetailsArgs,
    /// `mounts`.
    pub mounts: Prop<Vec<Mount>>,
    empty: Text,
    list: ListView<Mount>,
    _column: Column,
}

impl DiskUsageDetails {
    pub fn new(args: &DetailsArgs) -> Rc<DiskUsageDetails> {
        let shell = &args.shell;
        let profile = &args.profile;
        let dp = dp_of(profile);
        let disks = shell.disk_usage();
        let mounts = disks.mounts.clone();
        let item = Item::new();
        let column = Column::new();
        item.add_child(&column);
        {
            let width = item.width.clone();
            column.width.bind(move || width.get());
        }
        {
            let dp = dp.clone();
            column.spacing.bind(move || dp(2.0) as f32);
        }
        {
            let height = column.implicit_height.clone();
            item.implicit_height.bind(move || height.get());
        }

        let empty = icon::text(shell);
        column.add_child(&empty);
        {
            let width = column.width.clone();
            empty.width.bind(move || width.get());
        }
        {
            let dp = dp.clone();
            empty.height.bind(move || dp(48.0) as f32);
        }
        {
            let mounts = mounts.clone();
            empty.visible.bind(move || mounts.with(Vec::is_empty));
        }
        empty.vertical_alignment.set(VAlign::Center);
        empty.horizontal_alignment.set(HAlign::Center);
        empty.text.set("No disks found".to_owned());
        {
            let theme = shell.theme.clone();
            empty.color.bind(move || theme.surface_variant_text.get());
        }
        empty.font_size.bind(move || icon::pixel_size(dp(14.0)));

        let list = {
            let max = args.max_list_height.clone();
            let (shell, profile, disks, mounts) = (
                shell.clone(),
                profile.clone(),
                disks.clone(),
                mounts.clone(),
            );
            details_list(
                &args.profile,
                move || max.get(),
                move |delegate| {
                    let row = disk_row(&shell, &profile, &disks, &mounts, delegate);
                    let item = row.rectangle.item.clone();
                    item.scope().on_drop(move || drop(row));
                    item
                },
            )
        };
        column.add_child(&list.item);
        {
            let width = column.width.clone();
            list.item.width.bind(move || width.get());
        }
        list.model
            .set(Some(model_from_prop(&mounts, |mount: &Mount| {
                mount.mount.clone()
            })));

        // `Component.onCompleted: DiskUsage.refresh()`.
        disks.refresh();
        Rc::new(DiskUsageDetails {
            item,
            args: args.clone(),
            mounts,
            empty,
            list,
            _column: column,
        })
    }
}

impl TileDetailsView for DiskUsageDetails {
    fn item(&self) -> &Item {
        &self.item
    }
}

/// The tile's `details` factory.
pub fn factory() -> DetailsFactory {
    Rc::new(|args: &DetailsArgs| DiskUsageDetails::new(args) as Rc<dyn TileDetailsView>)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hypertk::core::geom::{Point, Size};
    use hypertk::input::{DeviceClass, MotionAction};
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::DevHooks;
    use crate::core::printers::test_support::{details_args, shell_with};
    use crate::shade::tiles::disk_usage_tile;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn the_arc_by_hand() {
        assert_eq!(sweep_of(0.0), 0.0);
        assert_eq!(sweep_of(50.0), 180.0);
        assert_eq!(sweep_of(120.0), 360.0);
        // The first piece of a 48 px gauge with a 5 px stroke: around (24, 24), radius 21.5, 0° to 6°: its middle at
        // 3° (x = 24 + 21.5 sin 3°, y = 24 − 21.5 cos 3°), chord 2 × 21.5 × sin 3°.
        let (x, y, length, rotation) = arc_piece(24.0, 21.5, 0.0, 6.0);
        assert!(close(x, 24.0 + 21.5 * 0.052_335_96));
        assert!(close(y, 24.0 - 21.5 * 0.998_629_5));
        assert!(close(length, 2.0 * 21.5 * 0.052_335_96));
        assert!(close(rotation, 3.0));
        // The piece at 90° stands upright on the right.
        let (x, y, _, rotation) = arc_piece(24.0, 21.5, 87.0, 93.0);
        assert!(close(x, 24.0 + 21.5) && close(y, 24.0) && close(rotation, 90.0));
    }

    fn mount(at: &str, percent: f64) -> Mount {
        Mount {
            filesystem: format!("/dev/{}", if at == "/" { "sda2" } else { "sdb1" }),
            size: 500_000_000.0 * 1024.0,
            used: percent * 5_000_000.0 * 1024.0,
            available: (100.0 - percent) * 5_000_000.0 * 1024.0,
            percent,
            mount: at.into(),
        }
    }

    #[test]
    fn rows_gauges_and_choosing() {
        let shell = shell_with(DevHooks::default());
        let tile = disk_usage_tile::new(&shell, "disk-usage");
        let disks = shell.disk_usage();
        let details = DiskUsageDetails::new(&details_args(&shell, &tile));
        let window = HeadlessWindow::new(Size::new(400.0, 600.0));
        window.content_item().add_child(&details.item);
        details.item.width.set(400.0);
        disks.mounts.set(Vec::new());
        window.frame(Duration::from_millis(1000));
        assert!(details.empty.visible.get());
        assert_eq!(details.empty.text.get(), "No disks found");
        disks
            .mounts
            .set(vec![mount("/", 22.0), mount("/mnt/data", 93.0)]);
        window.frame(Duration::from_millis(1016));
        assert!(!details.empty.visible.get());
        assert_eq!(details.list.count.get(), 2);
        let profile = &details.args.profile;
        let rows: Vec<Item> = (0..2)
            .map(|i| details.list.item_at_index(i).unwrap())
            .collect();
        assert_eq!(rows[0].height.get() as f64, profile.dp(72.0));
        // The chosen disk ("/", the default) is lit and checked.
        assert_eq!(
            rows[0].accessible().name.get(),
            format!(
                "/, {}",
                disk_usage::usage_label(
                    22.0 * 5_000_000.0 * 1024.0,
                    500_000_000.0 * 1024.0,
                    Some(22.0)
                )
            )
        );
        assert_eq!(
            rows[0].accessible().states.get(),
            States(States::CHECKABLE.0 | States::CHECKED.0)
        );
        assert_eq!(rows[1].accessible().states.get(), States::CHECKABLE);
        // A tap on the second disk chooses it.
        let at = rows[1].map_to_item(Point::new(100.0, 20.0), None);
        window.motion(
            MotionAction::Down,
            DeviceClass::TouchScreen,
            at,
            Duration::from_millis(1100),
        );
        window.motion(
            MotionAction::Up,
            DeviceClass::TouchScreen,
            at,
            Duration::from_millis(1150),
        );
        assert_eq!(shell.settings.disk_usage_mount.get(), "/mnt/data");
        assert_eq!(
            rows[1].accessible().states.get(),
            States(States::CHECKABLE.0 | States::CHECKED.0)
        );
        assert_eq!(tile.label.get(), "/mnt/data");
    }

    #[test]
    fn the_gauge_follows_the_percent() {
        let shell = shell_with(DevHooks::default());
        let profile = crate::core::printers::test_support::profile(&shell);
        let percent = Prop::new(22.0);
        let selected = Prop::new(false);
        let color = Prop::new(Color::BLACK);
        let gauge = Gauge::new(
            &shell,
            &profile,
            percent.read_only(),
            selected.read_only(),
            color.read_only(),
        );
        let visible = |gauge: &Gauge| gauge._pieces.iter().filter(|p| p.visible.get()).count();
        // 22 % = 79.2°: 14 pieces of 6° (the last one shorter), both caps.
        assert_eq!(visible(&gauge), 14);
        assert!(gauge._caps.iter().all(|cap| cap.visible.get()));
        assert_eq!(gauge._pieces[0].color.get(), shell.theme.primary.get());
        assert_eq!(gauge.label.text.get(), "22%");
        assert_eq!(gauge.item.width.get() as f64, profile.dp(48.0));
        percent.set(90.0);
        // Nearly full: the error colour.
        assert_eq!(gauge._pieces[0].color.get(), shell.theme.error.get());
        assert_eq!(visible(&gauge), 54);
        percent.set(0.0);
        assert_eq!(visible(&gauge), 0);
        assert!(gauge._caps.iter().all(|cap| !cap.visible.get()));
        percent.set(100.0);
        assert_eq!(visible(&gauge), 60);
        // The track: the stroke as the ring's border.
        assert_eq!(gauge._track.border_width.get() as f64, profile.dp(5.0));
        assert_eq!(
            gauge._track.border_color.get(),
            shell.theme.surface_container_high.get()
        );
        selected.set(true);
        assert_eq!(
            gauge._track.border_color.get(),
            with_alpha(shell.theme.primary_container_text.get(), 0.2)
        );
    }
}
