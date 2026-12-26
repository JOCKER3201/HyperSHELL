// hyper-shell, no QML counterpart: a designed page drawn from its description (docs/SETTINGS.md section 8.4): the
// scrolling column of sections, rows with their controls, conditions, revealing and highlighting a row.
//
// Owner: settings-core.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use hypertk::a11y::Role;
use hypertk::anim::Easing;
use hypertk::core::geom::{Color, Point, Rect};
use hypertk::text::{Elide, Wrap};
use hypertk::{
    Anim, Animation, BoundsBehavior, Flickable, FlickableDirection, Item, Memo, PauseAnimation,
    Prop, PropertyAnimation, Rectangle, SequentialAnimation, TapHandler, Text,
};

use crate::advanced;
use crate::controls::kit::Kit;
use crate::controls::{self, ChoiceStyle, Control, ControlContext, ControlKind, Placement};
use crate::page::{ControlSpec, PageContext, PageSpec, RowSpec, holds, row_builds};
use crate::schema::KeyRef;
use crate::store::KeyValue;
use crate::style;
use crate::theme::{Theme, roles};

/// A row on screen, for the layout report and tests.
#[derive(Clone, Debug, PartialEq)]
pub struct RowGeometry {
    /// The row's id.
    pub id: String,
    /// Its key (`None` for a custom row without one).
    pub key: Option<KeyRef>,
    /// The title.
    pub title: String,
    /// The row's rectangle in window coordinates.
    pub rect: Rect,
    /// The control's rectangle in window coordinates.
    pub control: Rect,
    /// The key's value as GVariant text (`KeyInfo::print`, as `gsettings get` prints it); `None` without a key.
    pub value: Option<String>,
    /// The control's `value_text`.
    pub text: String,
    /// Whether it is enabled.
    pub enabled: bool,
    /// Named parts in window coordinates: the control's `Control::parts`, and on the Advanced page the row's
    /// `reset` (while the key is set) and `expand` buttons.
    pub parts: Vec<(String, Rect)>,
}

thread_local! {
    /// Rows whose missing key was logged (section 4.5: once each).
    static LOGGED: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
}

/// One drawn row: the texts, the control, the state layer and the highlight.
pub struct RowView {
    root: Item,
    /// The row's id and its keys.
    id: String,
    key: Option<KeyRef>,
    keys: Vec<KeyRef>,
    title: String,
    /// The group background (its corners are set by the page: outer radius at the group's ends).
    background: Rectangle,
    highlight_layer: Rectangle,
    highlight_animation: RefCell<Option<SequentialAnimation>>,
    control: Rc<dyn Control>,
    value: Option<KeyValue>,
    shown: Memo<bool>,
    enabled: Memo<bool>,
    /// The Advanced page's reset and expand buttons, and whether the details show.
    reset: Option<Item>,
    expand: Option<Item>,
    expanded: Prop<bool>,
}

/// What the row layout gets.
struct RowParts {
    title: String,
    summary: Option<String>,
    /// The Advanced page: one line of summary, the extra buttons, the details.
    advanced: bool,
    control: Rc<dyn Control>,
    /// Whether a tap on the row does something (state layer).
    activates: bool,
    enabled: Memo<bool>,
    extras: Vec<Item>,
    details: Option<Text>,
}

/// The items of a laid-out row.
struct RowItems {
    root: Item,
    background: Rectangle,
    highlight: Rectangle,
}

/// Lays out a row (section 8.4).
fn layout_row(context: &Rc<PageContext>, parts: &RowParts) -> RowItems {
    let kit = Kit::new(context.theme.clone(), context.style.clone());
    let root = Item::new();
    let background = Rectangle::new();
    root.add_child(&background);
    background.anchors().fill(Some(&root));
    background.color.set(Color::TRANSPARENT);
    let highlight = Rectangle::new();
    root.add_child(&highlight);
    highlight.anchors().fill(Some(&root));
    kit.bind_color(&highlight.color, roles::SECONDARY_CONTAINER, None);
    highlight.opacity.set(0.0);
    for corner in [
        (&highlight.top_left_radius, &background.top_left_radius),
        (&highlight.top_right_radius, &background.top_right_radius),
        (
            &highlight.bottom_left_radius,
            &background.bottom_left_radius,
        ),
        (
            &highlight.bottom_right_radius,
            &background.bottom_right_radius,
        ),
    ] {
        let source = corner.1.clone();
        corner.0.bind(move || source.get());
    }
    // The tap on the row and its state layer (only for controls a tap on the row activates).
    let tap = TapHandler::new(&root);
    let hover = hypertk::HoverHandler::new(&root);
    hover
        .accepted_devices
        .set(hypertk::input::DeviceSet::POINTER);
    if parts.activates {
        hover
            .cursor_shape
            .set(Some(hypertk::input::CursorShape::Pointer));
        let layer = Rectangle::new();
        root.add_child(&layer);
        layer.anchors().fill(Some(&root));
        for (target, source) in [
            (&layer.top_left_radius, &background.top_left_radius),
            (&layer.top_right_radius, &background.top_right_radius),
            (&layer.bottom_left_radius, &background.bottom_left_radius),
            (&layer.bottom_right_radius, &background.bottom_right_radius),
        ] {
            let source = source.clone();
            target.bind(move || source.get());
        }
        let (color, hovered, pressed, enabled) = (
            context.theme.color(roles::ON_SURFACE),
            hover.hovered.clone(),
            tap.pressed.clone(),
            parts.enabled.clone(),
        );
        layer.color.bind(move || {
            let opacity = if !enabled.get() {
                0.0
            } else if pressed.get() {
                style::STATE_PRESS
            } else if hovered.get() {
                style::STATE_HOVER
            } else {
                0.0
            };
            Theme::with_alpha(color.get(), opacity)
        });
    }
    let content = Item::new();
    root.add_child(&content);
    content.anchors().fill(Some(&root));
    {
        let enabled = parts.enabled.clone();
        content.enabled.bind(move || enabled.get());
        let enabled = parts.enabled.clone();
        content.opacity.bind(move || {
            if enabled.get() {
                1.0
            } else {
                style::DISABLED_CONTENT
            }
        });
    }
    let pad_h = kit.px(style::ROW_PADDING_H);
    let pad_v = kit.px(style::ROW_PADDING_V);
    let title = kit.text(style::BODY_LARGE, roles::ON_SURFACE, &parts.title);
    title.wrap_mode.set(Wrap::Word);
    content.add_child(&title);
    let summary = parts
        .summary
        .as_ref()
        .filter(|s| !s.is_empty())
        .map(|text| {
            let summary = kit.text(style::BODY_MEDIUM, roles::ON_SURFACE_VARIANT, text);
            if parts.advanced {
                summary.elide.set(Elide::End);
                summary.maximum_line_count.set(Some(1));
            } else {
                summary.wrap_mode.set(Wrap::Word);
            }
            content.add_child(&summary);
            summary
        });
    let control = parts.control.item().clone();
    content.add_child(&control);
    let trailing = parts.control.placement() == Placement::Trailing;
    // The extras (reset, expand) at the row's end, on the title's line.
    let extras_width = {
        let widths: Vec<Prop<f32>> = parts.extras.iter().map(|e| e.width.clone()).collect();
        Memo::new(move || widths.iter().map(Prop::get).sum::<f32>())
    };
    let mut right = {
        let (width, pad) = (root.width.clone(), pad_h.clone());
        Memo::new(move || width.get() - pad.get())
    };
    for extra in parts.extras.iter().rev() {
        content.add_child(extra);
        {
            let (right, own) = (right.clone(), extra.width.clone());
            extra.x.bind(move || right.get() - own.get());
        }
        {
            let pad = kit.px(4.0);
            extra.y.bind(move || pad.get());
        }
        let (x, visible) = (extra.x.clone(), extra.visible.clone());
        let previous = right.clone();
        right = Memo::new(move || {
            if visible.get() {
                x.get()
            } else {
                previous.get()
            }
        });
    }
    let _ = extras_width;
    let gap = kit.px(style::ROW_TRAILING_GAP);
    let texts_width = {
        let (width, pad, right, control_width, gap) = (
            root.width.clone(),
            pad_h.clone(),
            right.clone(),
            control.width.clone(),
            gap.clone(),
        );
        Memo::new(move || {
            let end = if trailing {
                right.get() - control_width.get() - gap.get()
            } else {
                right.get()
            };
            let _ = width.get();
            (end - pad.get()).max(0.0)
        })
    };
    {
        let pad = pad_h.clone();
        title.x.bind(move || pad.get());
        let pad = pad_v.clone();
        title.y.bind(move || pad.get());
        let width = texts_width.clone();
        title.width.bind(move || width.get());
    }
    let texts_bottom = match &summary {
        Some(summary) => {
            let pad = pad_h.clone();
            summary.x.bind(move || pad.get());
            let (y, height) = (title.y.clone(), title.height.clone());
            summary.y.bind(move || y.get() + height.get());
            let width = texts_width.clone();
            summary.width.bind(move || width.get());
            let (y, height) = (summary.y.clone(), summary.height.clone());
            Memo::new(move || y.get() + height.get())
        }
        None => {
            let (y, height) = (title.y.clone(), title.height.clone());
            Memo::new(move || y.get() + height.get())
        }
    };
    let lines = {
        let title_lines = title.line_count.clone();
        let summary_lines = summary.as_ref().map(|s| s.line_count.clone());
        Memo::new(move || {
            title_lines.get().max(1) + summary_lines.as_ref().map_or(0, |lines| lines.get().max(1))
        })
    };
    let min_height = {
        let (lines, one, two, three) = (
            lines.clone(),
            kit.px(style::ROW_HEIGHT_ONE_LINE),
            kit.px(style::ROW_HEIGHT_TWO_LINES),
            kit.px(style::ROW_HEIGHT_THREE_LINES),
        );
        Memo::new(move || match lines.get() {
            0 | 1 => one.get(),
            2 => two.get(),
            _ => three.get(),
        })
    };
    let body_bottom = if trailing {
        {
            let (right, own, gap_px) = (right.clone(), control.width.clone(), kit.px(0.0));
            control
                .x
                .bind(move || right.get() - own.get() - gap_px.get());
        }
        // Vertically centred in the row's text block (at least the minimum height).
        {
            let (texts_bottom, pad, own, min_height) = (
                texts_bottom.clone(),
                pad_v.clone(),
                control.height.clone(),
                min_height.clone(),
            );
            control.y.bind(move || {
                let block = (texts_bottom.get() + pad.get())
                    .max(min_height.get())
                    .max(own.get() + 2.0 * pad.get());
                ((block - own.get()) / 2.0).round()
            });
        }
        let (texts_bottom, pad, own, min_height) = (
            texts_bottom.clone(),
            pad_v.clone(),
            control.height.clone(),
            min_height.clone(),
        );
        Memo::new(move || {
            (texts_bottom.get() + pad.get())
                .max(min_height.get())
                .max(own.get() + 2.0 * pad.get())
        })
    } else {
        {
            let pad = pad_h.clone();
            control.x.bind(move || pad.get());
            let (width, pad) = (root.width.clone(), pad_h.clone());
            control
                .width
                .bind(move || (width.get() - 2.0 * pad.get()).max(0.0));
            let (texts_bottom, gap) = (texts_bottom.clone(), kit.px(style::ROW_BELOW_GAP));
            control.y.bind(move || texts_bottom.get() + gap.get());
        }
        let (y, height, pad, min_height) = (
            control.y.clone(),
            control.height.clone(),
            pad_v.clone(),
            min_height.clone(),
        );
        Memo::new(move || (y.get() + height.get() + pad.get()).max(min_height.get()))
    };
    let bottom = match &parts.details {
        Some(details) => {
            content.add_child(details);
            let pad = pad_h.clone();
            details.x.bind(move || pad.get());
            let (width, pad) = (root.width.clone(), pad_h.clone());
            details
                .width
                .bind(move || (width.get() - 2.0 * pad.get()).max(0.0));
            let body = body_bottom.clone();
            details.y.bind(move || body.get());
            let (visible, y, height, pad, body) = (
                details.visible.clone(),
                details.y.clone(),
                details.height.clone(),
                pad_v.clone(),
                body_bottom.clone(),
            );
            Memo::new(move || {
                if visible.get() {
                    y.get() + height.get() + pad.get()
                } else {
                    body.get()
                }
            })
        }
        None => body_bottom,
    };
    root.implicit_height.bind(move || bottom.get().ceil());
    // A tap outside the control activates it.
    {
        let (control, item, root_weak) = (parts.control.clone(), control.clone(), root.downgrade());
        let enabled = parts.enabled.clone();
        tap.tapped
            .connect(move |event| {
                let Some(root) = root_weak.upgrade() else {
                    return;
                };
                if !enabled.get_untracked() {
                    return;
                }
                let local = root.map_to_item(event.position, Some(&item));
                let inside = local.x >= 0.0
                    && local.y >= 0.0
                    && local.x <= item.width.get_untracked()
                    && local.y <= item.height.get_untracked();
                if !inside {
                    control.activate();
                }
            })
            .detach();
    }
    RowItems {
        root,
        background,
        highlight,
    }
}

/// Whether a tap on the row does something for this control kind (section 8.4).
fn activates(kind: &ControlKind) -> bool {
    matches!(
        kind,
        ControlKind::Switch
            | ControlKind::Color { .. }
            | ControlKind::ResetAction { .. }
            | ControlKind::Choice {
                style: ChoiceStyle::Menu,
                ..
            }
    )
}

impl RowView {
    /// A designed row (its control from `controls::resolve` or its custom builder); `None` when its key is not in
    /// the model (section 4.5).
    pub fn new(context: &Rc<PageContext>, row: &RowSpec) -> Option<Rc<RowView>> {
        let model = context.store.model();
        if !row_builds(row, model) {
            LOGGED.with(|logged| {
                if logged.borrow_mut().insert(row.id.clone()) {
                    log::debug!(
                        "settings: the row {} is not built: a key is not installed",
                        row.id
                    );
                }
            });
            return None;
        }
        let value = row.key.as_ref().and_then(|key| context.store.value(key));
        let writable = row.keys().iter().all(|key| {
            context
                .store
                .value(key)
                .is_none_or(|value| value.writable())
        });
        let enabled = {
            let (condition, store) = (row.enabled_when.clone(), context.store.clone());
            Memo::new(move || writable && condition.as_ref().is_none_or(|c| holds(c, &store)))
        };
        let shown = {
            let (condition, store) = (row.visible_when.clone(), context.store.clone());
            Memo::new(move || condition.as_ref().is_none_or(|c| holds(c, &store)))
        };
        let (control, interactive) = match (&row.control, &value) {
            (ControlSpec::Custom(build), _) => (build(context, row), false),
            (_, Some(value)) => {
                let kind = controls::resolve(row, value.info());
                let control_context = ControlContext {
                    value: value.clone(),
                    label: row.title.to_owned(),
                    enabled: enabled.clone(),
                    page: context.clone(),
                };
                (controls::build(&kind, &control_context), activates(&kind))
            }
            (_, None) => return None,
        };
        let items = layout_row(
            context,
            &RowParts {
                title: row.title.to_owned(),
                summary: row.summary.map(str::to_owned),
                advanced: false,
                control: control.clone(),
                activates: interactive,
                enabled: enabled.clone(),
                extras: Vec::new(),
                details: None,
            },
        );
        {
            let shown = shown.clone();
            items.root.visible.bind(move || shown.get());
        }
        items.root.set_debug_name(&row.id);
        Some(Rc::new(RowView {
            root: items.root,
            id: row.id.clone(),
            key: row.key.clone(),
            keys: row.keys(),
            title: row.title.to_owned(),
            background: items.background,
            highlight_layer: items.highlight,
            highlight_animation: RefCell::new(None),
            control,
            value,
            shown,
            enabled,
            reset: None,
            expand: None,
            expanded: Prop::new(false),
        }))
    }

    /// A row of the Advanced page: title the key name, summary the key's summary, the control of `control_for`, a
    /// reset icon button while the key is set, and a chevron that expands the details (section 8.5).
    pub fn advanced(context: &Rc<PageContext>, key: &KeyRef) -> Option<Rc<RowView>> {
        let value = context.store.value(key)?;
        let info = value.info().clone();
        let writable = value.writable();
        let enabled = Memo::new(move || writable);
        let kind = controls::control_for(&info);
        let control = controls::build(
            &kind,
            &ControlContext {
                value: value.clone(),
                label: info.name.clone(),
                enabled: enabled.clone(),
                page: context.clone(),
            },
        );
        let kit = Kit::new(context.theme.clone(), context.style.clone());
        let (reset, _, reset_click) = kit.icon_button(
            "restart_alt",
            "Reset to default",
            roles::ON_SURFACE_VARIANT,
            Some(enabled.clone()),
        );
        {
            let set = value.is_set();
            reset.visible.bind(move || set.get());
        }
        {
            let value = value.clone();
            reset_click
                .clicked
                .connect(move |()| {
                    if let Err(error) = value.reset() {
                        log::debug!("settings: {}: {error}", value.info().key.path());
                    }
                })
                .detach();
        }
        let expanded = Prop::new(false);
        let (expand, chevron, expand_click) =
            kit.icon_button("expand_more", "Details", roles::ON_SURFACE_VARIANT, None);
        {
            let expanded = expanded.clone();
            chevron.source.bind(move || {
                hypertk::IconSource::Symbol(
                    if expanded.get() {
                        "expand_less"
                    } else {
                        "expand_more"
                    }
                    .to_owned(),
                )
            });
        }
        {
            let expanded = expanded.clone();
            expand_click
                .clicked
                .connect(move |()| expanded.update(|on| *on = !*on))
                .detach();
        }
        let mut lines = advanced::details(&info);
        if !writable {
            lines.push(("Locked", "The system's settings lock this key".to_owned()));
        }
        let text = lines
            .iter()
            .map(|(label, text)| format!("{label}: {text}"))
            .collect::<Vec<_>>()
            .join("\n");
        let details = kit.wrapped(style::BODY_SMALL, roles::ON_SURFACE_VARIANT, &text);
        {
            let expanded = expanded.clone();
            details.visible.bind(move || expanded.get());
        }
        let items = layout_row(
            context,
            &RowParts {
                title: info.name.clone(),
                summary: Some(info.summary.clone()),
                advanced: true,
                control: control.clone(),
                activates: activates(&kind),
                enabled: enabled.clone(),
                extras: vec![reset.clone(), expand.clone()],
                details: Some(details),
            },
        );
        items.root.set_debug_name(key.path());
        Some(Rc::new(RowView {
            root: items.root,
            id: key.path().to_owned(),
            key: Some(key.clone()),
            keys: vec![key.clone()],
            title: info.name.clone(),
            background: items.background,
            highlight_layer: items.highlight,
            highlight_animation: RefCell::new(None),
            control,
            value: Some(value),
            shown: Memo::new(|| true),
            enabled,
            reset: Some(reset),
            expand: Some(expand),
            expanded,
        }))
    }

    /// Its item.
    pub fn item(&self) -> &Item {
        &self.root
    }

    /// Its control.
    #[allow(
        dead_code,
        reason = "contract API of docs/SETTINGS.md (the page modules may use it)"
    )]
    pub fn control(&self) -> Rc<dyn Control> {
        self.control.clone()
    }

    /// Whether it is shown (its `visible_when`).
    pub fn shown(&self) -> Memo<bool> {
        self.shown.clone()
    }

    /// Fills it with `secondaryContainer`, held then faded (`HIGHLIGHT_HOLD_MS`, `HIGHLIGHT_FADE_MS`).
    pub fn highlight(&self) {
        if let Some(animation) = self.highlight_animation.borrow_mut().take() {
            animation.stop();
        }
        self.highlight_layer.opacity.set(1.0);
        let animation = SequentialAnimation::new();
        animation.add(PauseAnimation::new(Duration::from_millis(
            style::HIGHLIGHT_HOLD_MS,
        )));
        let fade = PropertyAnimation::new(
            &self.highlight_layer.opacity,
            Anim::duration_ms(style::HIGHLIGHT_FADE_MS).easing(Easing::Linear),
        );
        fade.set_from(Some(1.0));
        fade.set_to(0.0);
        animation.add(fade);
        if let Some(window) = self.root.window() {
            animation.set_clock(window.clock());
        }
        animation.start();
        *self.highlight_animation.borrow_mut() = Some(animation);
    }

    /// The highlight's opacity now (tests).
    #[cfg(test)]
    pub(crate) fn highlight_opacity(&self) -> f32 {
        self.highlight_layer.opacity.get_untracked()
    }

    /// Its geometry now (window coordinates).
    pub fn geometry(&self) -> RowGeometry {
        let mut parts: Vec<(String, Rect)> = self
            .control
            .parts()
            .into_iter()
            .map(|(name, item)| (name.to_owned(), item.window_bounds()))
            .collect();
        if let Some(reset) = &self.reset
            && reset.visible.get_untracked()
        {
            parts.push(("reset".to_owned(), reset.window_bounds()));
        }
        if let Some(expand) = &self.expand {
            parts.push(("expand".to_owned(), expand.window_bounds()));
        }
        RowGeometry {
            id: self.id.clone(),
            key: self.key.clone(),
            title: self.title.clone(),
            rect: self.root.window_bounds(),
            control: self.control.item().window_bounds(),
            value: self
                .value
                .as_ref()
                .map(|value| value.info().print(&value.value().get_untracked())),
            text: self.control.value_text().get_untracked(),
            enabled: self.enabled.get_untracked(),
            parts,
        }
    }

    /// Whether the row has this id or edits the key at this path.
    pub(crate) fn answers(&self, id: &str) -> bool {
        self.id == id || self.keys.iter().any(|key| key.path() == id)
    }

    /// The group background (the page sets its corners).
    pub(crate) fn background(&self) -> &Rectangle {
        &self.background
    }

    /// Whether the details show (Advanced page).
    pub(crate) fn expanded(&self) -> Prop<bool> {
        self.expanded.clone()
    }
}

/// A shown section on screen.
struct SectionView {
    item: Item,
    rows: Vec<Rc<RowView>>,
}

/// A designed page on screen.
pub struct PageView {
    root: Item,
    flickable: Flickable,
    #[cfg_attr(not(test), allow(dead_code, reason = "read by the tests"))]
    column: Item,
    sections: Vec<SectionView>,
    margin: Memo<f32>,
    revealed: Cell<bool>,
    /// Whether the window shows the compact layout (the groups' colour).
    compact: Prop<bool>,
}

impl PageView {
    /// Builds the page: a `Flickable` column (at most `PAGE_MAX_WIDTH` wide, centred) of the sections that have a
    /// shown row; the page's "Reset to defaults" lives in the window's top app bar (section 8.3).
    pub fn new(context: &Rc<PageContext>, page: &PageSpec) -> Rc<PageView> {
        let kit = Kit::new(context.theme.clone(), context.style.clone());
        let root = Item::new();
        root.set_debug_name(page.id);
        let flickable = Flickable::new();
        root.add_child(&flickable);
        flickable.anchors().fill(Some(&root));
        flickable.clip.set(true);
        flickable
            .flickable_direction
            .set(FlickableDirection::Vertical);
        flickable
            .bounds_behavior
            .set(BoundsBehavior::DragAndOvershootBounds);
        let column = Item::new();
        flickable.add_content(&column);
        let margin = kit.px(16.0);
        {
            let (width, max, margin) = (
                flickable.width.clone(),
                kit.px(style::PAGE_MAX_WIDTH),
                margin.clone(),
            );
            column
                .width
                .bind(move || (width.get() - 2.0 * margin.get()).min(max.get()).max(0.0));
        }
        {
            let (width, own) = (flickable.width.clone(), column.width.clone());
            column
                .x
                .bind(move || ((width.get() - own.get()) / 2.0).round());
        }
        let compact = Prop::new(false);
        let mut sections: Vec<SectionView> = Vec::new();
        let mut previous: Option<(Item, Memo<bool>)> = None;
        for section in &page.sections {
            let rows: Vec<Rc<RowView>> = section
                .rows
                .iter()
                .filter_map(|row| RowView::new(context, row))
                .collect();
            if rows.is_empty() {
                continue;
            }
            let item = Item::new();
            column.add_child(&item);
            {
                let width = column.width.clone();
                item.width.bind(move || width.get());
            }
            let shown = {
                let shown: Vec<Memo<bool>> = rows.iter().map(|row| row.shown()).collect();
                Memo::new(move || shown.iter().any(Memo::get))
            };
            {
                let shown = shown.clone();
                item.visible.bind(move || shown.get());
            }
            let mut top: Memo<f32> = Memo::new(|| 0.0);
            if let Some(title) = section.title {
                let header = kit.text(style::TITLE_SMALL, roles::PRIMARY, title);
                item.add_child(&header);
                header.vertical_alignment.set(hypertk::VAlign::Center);
                {
                    let pad = kit.px(16.0);
                    header.x.bind(move || pad.get());
                }
                kit.bind_px(&header.height, style::SECTION_HEADER_HEIGHT);
                header.accessible().role.set(Role::Heading);
                header.accessible().name.set(title.to_owned());
                let height = header.height.clone();
                top = Memo::new(move || height.get());
            }
            let group = Item::new();
            item.add_child(&group);
            {
                let top = top.clone();
                group.y.bind(move || top.get());
                let width = item.width.clone();
                group.width.bind(move || width.get());
            }
            let gap = kit.px(style::GROUP_GAP);
            let outer = kit.px(style::GROUP_RADIUS);
            let inner = kit.px(style::GROUP_INNER_RADIUS);
            let shown_rows: Vec<(Memo<bool>, Prop<f32>)> = rows
                .iter()
                .map(|row| (row.shown(), row.item().height.clone()))
                .collect();
            for (index, row) in rows.iter().enumerate() {
                group.add_child(row.item());
                {
                    let width = group.width.clone();
                    row.item().width.bind(move || width.get());
                }
                {
                    let (shown_rows, gap) = (shown_rows.clone(), gap.clone());
                    row.item().y.bind(move || {
                        shown_rows[..index]
                            .iter()
                            .filter(|(shown, _)| shown.get())
                            .map(|(_, height)| height.get() + gap.get())
                            .sum()
                    });
                }
                let first = {
                    let shown_rows = shown_rows.clone();
                    Memo::new(move || !shown_rows[..index].iter().any(|(shown, _)| shown.get()))
                };
                let last = {
                    let shown_rows = shown_rows.clone();
                    Memo::new(move || !shown_rows[index + 1..].iter().any(|(shown, _)| shown.get()))
                };
                let background = row.background();
                let (color, low, compact_layout) = (
                    context.theme.color(roles::SURFACE_CONTAINER),
                    context.theme.color(roles::SURFACE_CONTAINER_LOW),
                    compact.clone(),
                );
                // surfaceContainer on the expanded page pane, surfaceContainerLow on the compact window (7.1).
                background.color.bind(move || {
                    if compact_layout.get() {
                        low.get()
                    } else {
                        color.get()
                    }
                });
                for (prop, end) in [
                    (&background.top_left_radius, first.clone()),
                    (&background.top_right_radius, first.clone()),
                    (&background.bottom_left_radius, last.clone()),
                    (&background.bottom_right_radius, last.clone()),
                ] {
                    let (outer, inner) = (outer.clone(), inner.clone());
                    prop.bind(move || if end.get() { outer.get() } else { inner.get() });
                }
            }
            {
                let (shown_rows, gap) = (shown_rows.clone(), gap.clone());
                group.height.bind(move || {
                    let heights: Vec<f32> = shown_rows
                        .iter()
                        .filter(|(shown, _)| shown.get())
                        .map(|(_, height)| height.get())
                        .collect();
                    heights.iter().sum::<f32>() + gap.get() * heights.len().saturating_sub(1) as f32
                });
            }
            let mut bottom = {
                let (y, height) = (group.y.clone(), group.height.clone());
                Memo::new(move || y.get() + height.get())
            };
            if let Some(text) = section.footer {
                let footer = kit.wrapped(style::BODY_SMALL, roles::ON_SURFACE_VARIANT, text);
                item.add_child(&footer);
                {
                    let pad = kit.px(16.0);
                    footer.x.bind(move || pad.get());
                    let (width, pad) = (item.width.clone(), kit.px(16.0));
                    footer
                        .width
                        .bind(move || (width.get() - 2.0 * pad.get()).max(0.0));
                    let (bottom, gap) = (bottom.clone(), kit.px(8.0));
                    footer.y.bind(move || bottom.get() + gap.get());
                }
                let (y, height) = (footer.y.clone(), footer.height.clone());
                bottom = Memo::new(move || y.get() + height.get());
            }
            item.height.bind(move || bottom.get());
            // Under the previous shown section.
            if let Some((above, above_shown)) = &previous {
                let (y, height, gap, above_shown) = (
                    above.y.clone(),
                    above.height.clone(),
                    kit.px(style::SECTION_GAP),
                    above_shown.clone(),
                );
                item.y.bind(move || {
                    if above_shown.get() {
                        y.get() + height.get() + gap.get()
                    } else {
                        y.get()
                    }
                });
            }
            previous = Some((item.clone(), shown.clone()));
            sections.push(SectionView { item, rows });
        }
        {
            let ends: Vec<(Prop<f32>, Prop<f32>, Memo<bool>)> = sections
                .iter()
                .map(|section| {
                    (
                        section.item.y.clone(),
                        section.item.height.clone(),
                        Memo::new({
                            let visible = section.item.visible.clone();
                            move || visible.get()
                        }),
                    )
                })
                .collect();
            let padding = kit.px(24.0);
            column.height.bind(move || {
                ends.iter()
                    .filter(|(_, _, visible)| visible.get())
                    .map(|(y, height, _)| y.get() + height.get())
                    .fold(0.0f32, f32::max)
                    + padding.get()
            });
        }
        {
            let height = column.height.clone();
            flickable.content_height.bind(move || height.get());
        }
        Rc::new(PageView {
            root,
            flickable,
            column,
            sections,
            margin,
            revealed: Cell::new(false),
            compact,
        })
    }

    /// Its item.
    pub fn item(&self) -> &Item {
        &self.root
    }

    /// The scrolling column.
    #[allow(
        dead_code,
        reason = "contract API of docs/SETTINGS.md (the page modules may use it)"
    )]
    pub fn flickable(&self) -> &Flickable {
        &self.flickable
    }

    /// Scrolls the row with this id (a row id or a key path of one of its keys) into view (its top 24 dp under the
    /// top) and highlights it; whether the page has it.
    pub fn reveal(&self, row_id: &str) -> bool {
        let Some(row) = self
            .rows()
            .into_iter()
            .find(|row| row.answers(row_id) && row.shown().get_untracked())
        else {
            return false;
        };
        hypertk::settle();
        let top = row
            .item()
            .map_to_item(Point::ZERO, Some(&self.flickable.content_item))
            .y;
        let dp = self.margin.get_untracked() / 16.0;
        let max = (self.flickable.content_height.get_untracked()
            - self.flickable.height.get_untracked())
        .max(0.0);
        self.flickable
            .content_y
            .set((top - 24.0 * dp).clamp(0.0, max));
        row.highlight();
        self.revealed.set(true);
        true
    }

    /// The rows, in page order (shown or not).
    pub fn rows(&self) -> Vec<Rc<RowView>> {
        self.sections
            .iter()
            .flat_map(|section| section.rows.iter().cloned())
            .collect()
    }

    /// The shown rows that intersect the viewport, for the layout report.
    pub fn visible_rows(&self) -> Vec<RowGeometry> {
        hypertk::settle();
        if !self.root.effective_visible() {
            return Vec::new();
        }
        let viewport = self.flickable.window_bounds();
        self.rows()
            .into_iter()
            .filter(|row| row.item().effective_visible())
            .map(|row| row.geometry())
            .filter(|geometry| geometry.rect.intersects(viewport))
            .collect()
    }

    /// Whether the window shows the compact layout (the window binds it).
    pub(crate) fn compact(&self) -> Prop<bool> {
        self.compact.clone()
    }

    /// The column of sections (tests).
    #[cfg(test)]
    pub(crate) fn column(&self) -> &Item {
        &self.column
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hypertk::dconf::Variant;

    use super::*;
    use crate::page::{CustomBuild, PageGroup, SectionSpec};
    use crate::testing;

    fn page(sections: Vec<SectionSpec>) -> PageSpec {
        PageSpec {
            id: "compositor/test",
            group: PageGroup::Compositor,
            title: "Test",
            summary: "",
            icon: "settings",
            keywords: &[],
            sections,
        }
    }

    #[test]
    fn rows_group_with_outer_corners_and_missing_keys_are_left_out() {
        let (window, context) = testing::context(1000.0, 800.0);
        let spec = page(vec![
            SectionSpec::new(
                "Blur",
                vec![
                    RowSpec::new("/org/hyperde/hyperwm/decoration/blur/enabled", "Blur"),
                    RowSpec::new("/org/hyperde/hyperwm/decoration/blur/nope", "Missing"),
                    RowSpec::new("/org/hyperde/hyperwm/decoration/blur/passes", "Passes"),
                    RowSpec::new("/org/hyperde/hyperwm/decoration/blur/size", "Size"),
                ],
            )
            .footer("A footer"),
            SectionSpec::new(
                "Only missing",
                vec![RowSpec::new(
                    "/org/hyperde/hyperwm/decoration/blur/nope",
                    "Missing",
                )],
            ),
        ]);
        let view = PageView::new(&context, &spec);
        window.content_item().add_child(view.item());
        view.item().anchors().fill(Some(&window.content_item()));
        window.frame(Duration::from_millis(16));
        let rows = view.rows();
        assert_eq!(rows.len(), 3, "the missing key's row is not built");
        let radii = |row: &RowView| {
            let background = row.background();
            (
                background.top_left_radius.get(),
                background.bottom_left_radius.get(),
            )
        };
        assert_eq!(radii(&rows[0]), (24.0, 4.0));
        assert_eq!(radii(&rows[1]), (4.0, 4.0));
        assert_eq!(radii(&rows[2]), (4.0, 24.0));
        // Rows 2 dp apart under a 48 dp header; one-line rows at least 56 dp.
        let first = rows[0].geometry().rect;
        let second = rows[1].geometry().rect;
        assert_eq!(second.y - first.bottom(), 2.0);
        assert!(first.height >= 56.0);
        // The column: at most 840 dp, centred.
        let column = view.column().window_bounds();
        assert_eq!(column.width, 840.0);
        assert_eq!(column.x, 80.0);
        // A section with no built row is not shown: only one header.
        assert_eq!(view.visible_rows().len(), 3);
    }

    #[test]
    fn a_tap_on_the_row_activates_a_switch() {
        let (window, context) = testing::context(1000.0, 800.0);
        let spec = page(vec![SectionSpec::untitled(vec![
            RowSpec::new("/org/hyperde/hyperwm/decoration/blur/enabled", "Blur")
                .summary("Blurs what is behind windows"),
        ])]);
        let view = PageView::new(&context, &spec);
        window.content_item().add_child(view.item());
        view.item().anchors().fill(Some(&window.content_item()));
        window.frame(Duration::from_millis(16));
        let geometry = view.rows()[0].geometry();
        // Two lines: at least 72 dp.
        assert!(geometry.rect.height >= 72.0);
        let at = hypertk::core::geom::Point::new(geometry.rect.x + 30.0, geometry.rect.center().y);
        use hypertk::input::{DeviceClass, MotionAction};
        window.motion(
            MotionAction::Down,
            DeviceClass::Mouse,
            at,
            Duration::from_millis(100),
        );
        window.motion(
            MotionAction::Up,
            DeviceClass::Mouse,
            at,
            Duration::from_millis(150),
        );
        let value = context
            .store
            .value(&KeyRef::new("/org/hyperde/hyperwm/decoration/blur/enabled"))
            .unwrap();
        assert_eq!(value.get(), Variant::Boolean(false));
    }

    #[test]
    fn a_custom_row_without_keys_builds() {
        let (window, context) = testing::context(1000.0, 800.0);
        let build: CustomBuild = |context, row| {
            let value = context
                .store
                .value(&KeyRef::new("/org/hyperde/shell/dark-mode"))
                .unwrap();
            controls::build(
                &ControlKind::Switch,
                &ControlContext {
                    value,
                    label: row.title.to_owned(),
                    enabled: Memo::new(|| true),
                    page: context.clone(),
                },
            )
        };
        let spec = page(vec![SectionSpec::untitled(vec![RowSpec::custom(
            "shell/test/custom",
            "Custom",
            &[],
            build,
        )])]);
        let view = PageView::new(&context, &spec);
        window.content_item().add_child(view.item());
        window.frame(Duration::from_millis(16));
        let rows = view.rows();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].geometry().id, "shell/test/custom");
        assert_eq!(rows[0].geometry().key, None);
        assert!(view.reveal("shell/test/custom"));
        assert!(!view.reveal("nope"));
    }
}
