// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/Widgets/SettingsButtonGroupRow.qml (and DCommon/Widgets/DButtonGroup.qml)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: the style row of Appearance (docs/SETTINGS.md section 5.1) is DMS's button group (the core's segmented
// control, written with the mirror to GNOME's `color-scheme`), and under it a preview of each mode: two tiles, Light
// and Dark, each a small window in the colours the shell has in that mode now, the chosen one ringed in the shell's
// primary colour. A tap on a tile is a tap on its segment: the same write and the same mirror.
//
// The tiles wear the window's theme (the host's theme, which holds both modes of every role: the application's live
// theme of crate::app::theme, made from the shell's keys as the shell makes its own) rather than one made here: that
// theme takes an image's colours on a worker thread, so a change of the source or the palette type never decodes the
// theme's image (a photograph of several megabytes) on the window's thread; the tiles follow its result like the rest
// of the window.
//
// Owner: settings-system.

use std::cell::RefCell;
use std::rc::Rc;

use hypertk::core::geom::Color;
use hypertk::dconf::Variant;
use hypertk::{Item, Memo, Rectangle, Row, TapHandler};
use hypertk_color::dynamiccolor::{OnContainerTones, SpecVersion, Variant as Palette};
use hypertk_color::theme::role_table_with;

use crate::controls::{Control, Kit, Placement, TextRole};
use crate::data::BoundValue;
use crate::frame::page_view::bind_row;
use crate::host::RoleTable;
use crate::page::{PageContext, RowSpec};
use crate::pages::system::support::{constant, state_of};
use crate::theme::{Theme, roles};

use super::style_row;

/// The source colour of `#rrggbb`.
pub fn source_of_seed(seed: &str) -> Option<u32> {
    let hex = seed.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16)
        .ok()
        .map(|rgb| 0xff00_0000 | rgb)
}

/// Every role of the shell's scheme for a source colour and a palette type (`"scheme-tonal-spot"`; an unknown name is
/// tonal spot): role (camel case) → `[dark, light]`, as the shell makes it (the 2021 spec, contrast 0): the
/// application's live theme (crate::app::theme) computes its scheme with it.
pub fn role_table_for(source: u32, palette: &str) -> RoleTable {
    let variant = Palette::from_name(palette).unwrap_or(Palette::TonalSpot);
    role_table_with(
        source,
        variant,
        0.0,
        SpecVersion::Spec2021,
        OnContainerTones::Original2021,
    )
    .into_iter()
    .map(|colors| {
        let color =
            |argb: u32| Color::from_rgba8((argb >> 16) as u8, (argb >> 8) as u8, argb as u8, 255);
        (
            colors.role.camel_name().to_owned(),
            [color(colors.dark), color(colors.light)],
        )
    })
    .collect()
}

/// A role in a mode from a table (magenta for one it lacks, as the shell's theme draws a missing role).
pub fn role_in(table: &RoleTable, role: &str, dark: bool) -> Color {
    table
        .get(role)
        .map_or(crate::theme::MISSING_ROLE, |pair| pair[usize::from(!dark)])
}

/// The scheme now, followed: the host's theme (both modes of every role), made from the colour source (the theme's
/// image, or the accent colour) and the palette type by crate::app::theme. Nothing is decoded or computed here.
pub(crate) fn shell_scheme(context: &Rc<PageContext>) -> Memo<Rc<RoleTable>> {
    context.theme.scheme()
}

/// A preview tile's size in dp.
pub const TILE_WIDTH: f32 = 148.0;
pub const TILE_HEIGHT: f32 = 92.0;
/// The gap between a tile's window and its label.
const LABEL_GAP: f32 = 8.0;

/// What the style row shows: the tiles.
struct StyleControl {
    item: Item,
    text: Memo<String>,
    parts: Vec<(&'static str, Item)>,
}

impl Control for StyleControl {
    fn item(&self) -> &Item {
        &self.item
    }

    fn placement(&self) -> Placement {
        Placement::Below
    }

    fn value_text(&self) -> Memo<String> {
        self.text.clone()
    }

    fn parts(&self) -> Vec<(&'static str, Item)> {
        self.parts.clone()
    }
}

/// The windows of the tiles of a page context, Light then Dark (what a test reads their colours from).
#[derive(Default)]
pub struct TileWindows(pub RefCell<Vec<Rectangle>>);

/// The windows of the tiles in a page context, Light then Dark (what the tests read their colours from).
#[cfg(test)]
pub(crate) fn state_windows(context: &Rc<PageContext>) -> Vec<Rectangle> {
    state_of(context, TileWindows::default).0.borrow().clone()
}

/// One tile: a window in the mode's colours of the shell's scheme, its label under it, the ring when `selected`; with
/// its window.
fn tile(
    context: &Rc<PageContext>,
    kit: &Kit,
    dark: bool,
    label: &'static str,
    scheme: Memo<Rc<RoleTable>>,
    selected: Memo<bool>,
    on_tap: Rc<dyn Fn()>,
) -> (Item, Rectangle) {
    let px = |dp: f32| context.style.px(dp);
    let root = Item::new();
    root.accessible().name.set(label.to_owned());
    {
        let (width, height) = (px(TILE_WIDTH), px(LABEL_GAP + TILE_HEIGHT + 28.0));
        root.implicit_width.bind(move || width.get());
        root.implicit_height.bind(move || height.get());
    }
    let role = {
        let scheme = scheme.clone();
        move |name: &'static str| {
            let scheme = scheme.clone();
            Memo::new(move || scheme.with(|table| role_in(table, name, dark)))
        }
    };
    // The window.
    let window = Rectangle::new();
    root.add_child(&window);
    {
        let (width, height, radius) = (px(TILE_WIDTH), px(TILE_HEIGHT), px(12.0));
        {
            let (width, height) = (width.clone(), height.clone());
            window.item.width.bind(move || width.get());
            window.item.height.bind(move || height.get());
        }
        context.theme.shape().bind_radius(
            &window.radius,
            move || radius.get(),
            move || width.get().min(height.get()),
        );
        let surface = role(roles::SURFACE);
        window.color.bind(move || surface.get());
        let (selected, primary, outline, ring) = (
            selected.clone(),
            context.theme.color(roles::PRIMARY),
            context.theme.color(roles::OUTLINE_VARIANT),
            px(2.0),
        );
        window.border_width.bind(move || ring.get());
        window.border_color.bind(move || {
            if selected.get() {
                primary.get()
            } else {
                outline.get()
            }
        });
    }
    // Its title strip, two lines of text and a button, in the mode's colours.
    let part = |x: f32, y: f32, width: f32, height: f32, radius: f32, color: Memo<Color>| {
        let rectangle = Rectangle::new();
        window.add_child(&rectangle);
        let (x, y, width, height, radius) = (px(x), px(y), px(width), px(height), px(radius));
        let (width2, height2) = (width.clone(), height.clone());
        rectangle.item.x.bind(move || x.get());
        rectangle.item.y.bind(move || y.get());
        rectangle.item.width.bind(move || width.get());
        rectangle.item.height.bind(move || height.get());
        context.theme.shape().bind_radius(
            &rectangle.radius,
            move || radius.get(),
            move || width2.get().min(height2.get()),
        );
        rectangle.color.bind(move || color.get());
    };
    let faint = {
        let on_surface = role(roles::ON_SURFACE);
        Memo::new(move || Theme::with_alpha(on_surface.get(), 0.45))
    };
    part(
        10.0,
        10.0,
        TILE_WIDTH - 20.0,
        16.0,
        6.0,
        role(roles::SURFACE_CONTAINER_HIGHEST),
    );
    part(10.0, 36.0, 84.0, 6.0, 3.0, faint.clone());
    part(10.0, 48.0, 60.0, 6.0, 3.0, faint);
    part(
        TILE_WIDTH - 62.0,
        TILE_HEIGHT - 28.0,
        52.0,
        18.0,
        9.0,
        role(roles::PRIMARY),
    );
    // The label under it.
    let name = kit.text(constant(label.to_owned()), TextRole::Body, false);
    root.add_child(&name);
    {
        let (gap, window_height) = (px(LABEL_GAP), px(TILE_HEIGHT));
        name.y.bind(move || window_height.get() + gap.get());
    }
    // The tap.
    let tap = TapHandler::new(&root);
    tap.tapped.connect(move |_| on_tap()).detach();
    (root, window)
}

/// The builder of the preview row: the two tiles, following the style key and the shell's scheme.
pub fn build_previews(context: &Rc<PageContext>, _: &RowSpec) -> Rc<dyn Control> {
    let kit = Kit::new(context);
    // The same binding as the segmented control's, with its mirror: a tap on a tile is a tap on its segment.
    let bound: Option<BoundValue> = bind_row(context, &style_row());
    let dark = {
        let value = bound.as_ref().map(BoundValue::value);
        // The schema's default is dark.
        Memo::new(move || {
            value
                .as_ref()
                .is_none_or(|value| value.get().as_bool().unwrap_or(true))
        })
    };
    let choose = |wanted: bool| -> Rc<dyn Fn()> {
        let (bound, overlay) = (bound.clone(), context.overlay.clone());
        Rc::new(move || {
            if let Some(bound) = &bound
                && let Err(error) = bound.set(Variant::Boolean(wanted))
            {
                overlay.snackbar(&format!("Could not change the style: {error}"));
            }
        })
    };
    let scheme = shell_scheme(context);
    let row = Row::new();
    row.spacing.set(context.style.px_now(16.0));
    let selected_light = {
        let dark = dark.clone();
        Memo::new(move || !dark.get())
    };
    let windows = state_of(context, TileWindows::default);
    windows.0.borrow_mut().clear();
    let (light, light_window) = tile(
        context,
        &kit,
        false,
        "Light",
        scheme.clone(),
        selected_light,
        choose(false),
    );
    let (dark_tile, dark_window) = tile(
        context,
        &kit,
        true,
        "Dark",
        scheme,
        dark.clone(),
        choose(true),
    );
    windows.0.borrow_mut().extend([light_window, dark_window]);
    row.add_child(&light);
    row.add_child(&dark_tile);
    let text = Memo::new(move || if dark.get() { "Dark" } else { "Light" }.to_owned());
    Rc::new(StyleControl {
        item: row.item.clone(),
        text,
        parts: vec![("tile0", light), ("tile1", dark_tile)],
    })
}
