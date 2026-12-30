// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/Widgets/SettingsPage.qml, SettingsCard.qml, SettingsGroup.qml,
//   SettingsSectionLabel.qml, SettingsRow.qml, SettingsDivider.qml, SettingsNoteRow.qml, SettingsLinkRow.qml,
//   SettingsControlledBy.qml, SettingsSearchRegistration.qml (the search highlight), SettingsButtonGroupRow.qml (where
//   a button group sits)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: a designed page (`page::PageSpec`) drawn as DMS draws its pages: a scrolling column, at most 920 dp wide, of
// section labels over groups of rows (each row in a `chipSurface` slot, 2 dp apart, the group's ends rounded), a note
// under a group; a row's title and hint, its control trailing or below (a button group at the row's end while the
// row leaves 200 dp beside it, else under the title: SettingsButtonGroupRow's `compact`), the read-only reason as
// DMS's "controlled by" banner with an Open button, a search hit's highlight (`primary` at 20 %, held, then faded).
// The rows come from the page's data (keys, compositor options, a page's own values, custom widgets) instead of DMS's
// settings.json.
//
// Owner: settings-core.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use hypertk::a11y::Role;
use hypertk::core::geom::Rect;
use hypertk::dconf::Variant;
use hypertk::text::{Elide, Wrap};
use hypertk::{
    Anim, Animation, BoundsBehavior, Flickable, FlickableDirection, HAlign, Item, Memo,
    PauseAnimation, Prop, PropertyAnimation, Rectangle, SequentialAnimation,
};
use serde_json::{Value, json};

use crate::controls::parts::{ButtonKind, Parts, clickable};
use crate::controls::{self, Control, ControlContext, Placement, group_of};
use crate::data::{BoundValue, KeyInfo, KeyRef, StoreError, ValueSource};
use crate::page::{
    Availability, Binding, PageContext, PageSpec, RowKind, RowSpec, SectionSpec, holds, row_builds,
};
use crate::style;
use crate::theme::{Theme, roles};

/// The text a secret row reports.
const SECRET: &str = "••••";

/// A row's bound value that is a secret (a password): never shown in the layout report or logs.
struct Secret {
    inner: BoundValue,
}

impl ValueSource for Secret {
    fn info(&self) -> &KeyInfo {
        self.inner.info()
    }

    fn value(&self) -> Memo<Variant> {
        self.inner.value()
    }

    fn is_set(&self) -> Memo<bool> {
        self.inner.is_set()
    }

    fn writable(&self) -> Memo<bool> {
        self.inner.writable()
    }

    fn set(&self, value: Variant) -> Result<(), StoreError> {
        self.inner.set(value)
    }

    fn reset(&self) -> Result<(), StoreError> {
        self.inner.reset()
    }

    fn secret(&self) -> bool {
        true
    }

    fn lock_reason(&self) -> Memo<Option<String>> {
        self.inner.lock_reason()
    }

    fn badge(&self) -> Memo<Option<String>> {
        self.inner.badge()
    }
}

/// The bound value of a value row (`None`: the row is not built: its key is missing or its source gave none).
pub fn bind_row(page: &Rc<PageContext>, row: &RowSpec) -> Option<BoundValue> {
    let value = match &row.binding {
        Binding::Key(path) => BoundValue::key(page.store.value(path)?),
        Binding::Compositor(option) => page.compositor.bind(&page.store, option),
        Binding::Source(make) => make(page)?,
        Binding::None => return None,
    };
    if !row.secret {
        return Some(value);
    }
    Some(BoundValue::new(Rc::new(Secret { inner: value })))
}

/// One drawn row.
pub struct RowView {
    /// The row's id.
    pub id: String,
    /// The bound key (its path), when the row has one.
    pub key: Option<KeyRef>,
    /// Every key the row places.
    pub keys: Vec<KeyRef>,
    /// The title.
    pub title: String,
    item: Item,
    control: Option<Rc<dyn Control>>,
    value: Option<BoundValue>,
    shown: Memo<bool>,
    enabled: Memo<bool>,
    reason: Memo<Option<String>>,
    badge: Memo<Option<String>>,
    read_only: bool,
    secret: bool,
    kind: &'static str,
    highlight: Rectangle,
    animation: RefCell<Option<SequentialAnimation>>,
    extra_parts: Vec<(&'static str, Item)>,
    /// A toggle row's state (its value, inverted for an inverted toggle).
    checked: Option<Memo<bool>>,
    /// Its leading icon.
    icon: Option<&'static str>,
}

impl RowView {
    /// Builds a row (`None` when it is not built with this model, docs/SETTINGS.md section 4.5).
    pub fn new(page: &Rc<PageContext>, row: &RowSpec) -> Option<Rc<RowView>> {
        if !row_builds(row, page.store.model()) {
            return None;
        }
        let parts = Parts::new(page.theme.clone(), page.style.clone());
        let store = page.store.clone();
        let shown = match (
            row.visible_when.clone(),
            row.shown_if.map(|shown| shown(page)),
        ) {
            (None, None) => Prop::new(true).read_only(),
            (condition, service) => Memo::new(move || {
                condition
                    .as_ref()
                    .is_none_or(|condition| holds(condition, &store))
                    && service.as_ref().is_none_or(Memo::get)
            }),
        };
        let availability: Memo<Availability> = match row.available {
            Some(available) => available(page),
            None => Prop::new(Availability::Available).read_only(),
        };
        let value = match &row.kind {
            RowKind::Value => Some(bind_row(page, row)?),
            _ => None,
        };
        // A locked value (set by code in a file, a file that cannot be edited, HyperWM not running, safe mode)
        // disables the row; it says why, with the file and line that set it, instead of drawing a dead control
        // (the settings specification's section 6.2). A page's own source decides its writability itself (a service
        // not ready yet) and gives its reason through the row's availability; a row's further keys (a list row's)
        // lock it the same way.
        let lock: Memo<Option<String>> = match &value {
            Some(value) => value.lock_reason(),
            None => {
                let locks: Vec<Memo<Option<String>>> = row
                    .placed_keys()
                    .iter()
                    .filter_map(|key| page.store.value(key))
                    .map(|value| value.lock_reason())
                    .collect();
                Memo::new(move || locks.iter().find_map(Memo::get))
            }
        };
        let reason = {
            let (availability, fixed) = (availability.clone(), row.read_only);
            Memo::new(move || match (fixed, availability.get()) {
                (Some(reason), _) => Some(reason.to_owned()),
                (None, Availability::Unavailable(reason)) => Some(reason),
                (None, Availability::Available) => lock.get(),
            })
        };
        // What the row's note under it says: the reason it is read-only, else when its value applies (a value
        // changed at run time, saved for the next reload, applied at the next login).
        let badge: Memo<Option<String>> = value
            .as_ref()
            .map_or_else(|| Prop::new(None).read_only(), BoundValue::badge);
        let note = {
            let (reason, badge) = (reason.clone(), badge.clone());
            Memo::new(move || reason.get().or_else(|| badge.get()))
        };
        let condition = {
            let store = page.store.clone();
            let condition = row.enabled_when.clone();
            Memo::new(move || {
                condition
                    .as_ref()
                    .is_none_or(|condition| holds(condition, &store))
            })
        };
        let writable = value
            .as_ref()
            .map_or_else(|| Prop::new(true).read_only(), BoundValue::writable);
        let enabled = {
            let (reason, condition) = (reason.clone(), condition.clone());
            Memo::new(move || writable.get() && condition.get() && reason.get().is_none())
        };
        let item = Item::new();
        item.set_debug_name(&row.id);
        type Built = (
            Option<Rc<dyn Control>>,
            &'static str,
            Vec<(&'static str, Item)>,
        );
        let mut checked: Option<Memo<bool>> = None;
        let (control, kind, extra_parts): Built = match &row.kind {
            RowKind::Value => {
                let value = value.clone()?;
                let kind = controls::resolve(row, value.info());
                if let controls::ControlKind::Toggle { inverted } = kind {
                    let current = value.value();
                    checked = Some(Memo::new(move || {
                        current.get().as_bool().unwrap_or(false) != inverted
                    }));
                }
                let context = ControlContext {
                    value,
                    label: row.title.to_owned(),
                    enabled: enabled.clone(),
                    page: page.clone(),
                };
                let name = kind_name(&kind);
                (Some(controls::build(&kind, &context)), name, Vec::new())
            }
            RowKind::Custom(build) => (Some(build(page, row)), "custom", Vec::new()),
            RowKind::Link(_) => (None, "link", Vec::new()),
            RowKind::Info(text) => (
                Some(InfoControl::new(&parts, text(page))),
                "info",
                Vec::new(),
            ),
            RowKind::Note(_) => (None, "note", Vec::new()),
            RowKind::Action { label, .. } => {
                let button = parts.button(label, ButtonKind::Tonal, Some(enabled.clone()));
                {
                    let (page, row) = (Rc::downgrade(page), row.clone());
                    button
                        .interaction
                        .clicked
                        .connect(move |()| {
                            if let Some(page) = page.upgrade() {
                                run_action(&page, &row);
                            }
                        })
                        .detach();
                }
                let item = button.item.clone();
                (
                    Some(Rc::new(StaticControl {
                        item: item.clone(),
                        text: Prop::new((*label).to_owned()).read_only(),
                        placement: Placement::Trailing,
                    })),
                    "action",
                    vec![("button", item)],
                )
            }
        };
        let highlight = layout_row(page, &parts, row, &item, control.as_ref(), &enabled, &note);
        {
            let shown = shown.clone();
            item.visible.bind(move || shown.get());
        }
        let key = match &row.binding {
            Binding::Key(key) => Some(key.clone()),
            Binding::Compositor(option) => Some(option.key_ref()),
            _ => None,
        };
        Some(Rc::new(RowView {
            id: row.id.clone(),
            key,
            keys: row.placed_keys(),
            // A note's title is its text (what the row draws; the layout report names it).
            title: match &row.kind {
                RowKind::Note(text) => (*text).to_owned(),
                _ => row.title.to_owned(),
            },
            item,
            control,
            value,
            shown,
            enabled,
            reason,
            badge,
            read_only: row.read_only.is_some(),
            secret: row.secret,
            kind,
            highlight,
            animation: RefCell::new(None),
            extra_parts,
            checked,
            icon: row.icon,
        }))
    }

    /// A toggle row's state (`None` for other rows).
    pub fn checked(&self) -> Option<Memo<bool>> {
        self.checked.clone()
    }

    /// The row's item (in its group slot).
    pub fn item(&self) -> &Item {
        &self.item
    }

    /// Whether it shows (its condition).
    pub fn shown(&self) -> Memo<bool> {
        self.shown.clone()
    }

    /// Its control.
    pub fn control(&self) -> Option<&Rc<dyn Control>> {
        self.control.as_ref()
    }

    /// Its bound value.
    pub fn value(&self) -> Option<&BoundValue> {
        self.value.as_ref()
    }

    /// Whether it is enabled.
    pub fn enabled(&self) -> bool {
        self.enabled.get_untracked()
    }

    /// The read-only reason shown under it now (`None` while it may be changed).
    pub fn reason(&self) -> Option<String> {
        self.reason.get_untracked()
    }

    /// When the row's value applies, when the row says so (its note while it is not read-only): "changed at run time
    /// (hyperctl keyword); ...", "saved; applies at the next reload", "applies at the next login".
    pub fn badge(&self) -> Option<String> {
        self.badge.get_untracked()
    }

    /// The search highlight: `primary` at 20 % held 1.5 s, then faded (immediate without animations).
    pub fn highlight(&self, animations: bool) {
        if let Some(old) = self.animation.borrow_mut().take() {
            old.stop();
        }
        self.highlight.opacity.set(1.0);
        let sequence = SequentialAnimation::new();
        sequence.add(PauseAnimation::new(Duration::from_millis(
            style::HIGHLIGHT_HOLD_MS,
        )));
        let fade = PropertyAnimation::new(
            &self.highlight.opacity,
            Anim::duration_ms(if animations {
                style::HIGHLIGHT_FADE_MS
            } else {
                0
            }),
        );
        fade.set_to(0.0);
        sequence.add(fade);
        sequence.start();
        *self.animation.borrow_mut() = Some(sequence);
    }

    /// Whether its highlight shows now (tests).
    pub fn highlighted(&self) -> bool {
        self.highlight.opacity.get_untracked() > 0.0
    }

    /// The layout report's entry (docs/SETTINGS.md section 12.3).
    pub fn report(&self) -> Value {
        let rect = rect_json(self.item.window_bounds());
        let secret = self.secret || self.value.as_ref().is_some_and(BoundValue::secret);
        let value = self.value.as_ref().map(|value| {
            if secret {
                SECRET.to_owned()
            } else {
                value.get().print(false)
            }
        });
        let text = self.control.as_ref().map(|control| {
            if secret {
                SECRET.to_owned()
            } else {
                control.value_text().get_untracked()
            }
        });
        let mut parts: Vec<(&'static str, Item)> = self
            .control
            .as_ref()
            .map(|control| control.parts())
            .unwrap_or_default();
        parts.extend(self.extra_parts.iter().cloned());
        let parts: serde_json::Map<String, Value> = parts
            .into_iter()
            .map(|(name, item)| (name.to_owned(), rect_json(item.window_bounds())))
            .collect();
        json!({
            "id": self.id,
            "key": self.key.as_ref().map(|key| key.path().to_owned()),
            "title": self.title,
            "rect": rect,
            "control": self.kind,
            "value": value,
            "text": text,
            "enabled": self.enabled.get_untracked(),
            "read_only": self.read_only || self.reason.get_untracked().is_some(),
            "badge": self.badge.get_untracked(),
            "reason": self.reason.get_untracked(),
            "highlighted": self.highlight.opacity.get_untracked() > 0.0,
            "parts": parts,
        })
    }
}

/// The name a control kind reports.
fn kind_name(kind: &controls::ControlKind) -> &'static str {
    use controls::ControlKind as K;
    match kind {
        K::Toggle { .. } => "toggle",
        K::Slider(_) => "slider",
        K::LogSlider { .. } => "log-slider",
        K::Stepper(_) => "stepper",
        K::Dropdown { .. } => "dropdown",
        K::ButtonGroup { .. } => "button-group",
        K::Checklist { .. } => "checklist",
        K::Text { .. } => "text",
        K::Password { .. } => "password",
        K::Time => "time",
        K::Color { .. } => "color",
        K::Swatches { .. } => "swatches",
        K::Font => "font",
        K::File { .. } => "file",
        K::OutputPicker => "output-picker",
        K::StringList => "string-list",
        K::Reorder => "reorder",
        K::DictList { .. } => "dict-list",
        K::Gradient => "gradient",
        K::Tuple { .. } => "tuple",
        K::VariantText => "variant-text",
        K::ResetAction { .. } => "reset",
    }
}

/// Runs an action row (after its confirmation).
fn run_action(page: &Rc<PageContext>, row: &RowSpec) {
    let RowKind::Action {
        label,
        confirm,
        run,
    } = &row.kind
    else {
        return;
    };
    match confirm {
        Some(text) => {
            let (weak, run) = (Rc::downgrade(page), *run);
            page.overlay.confirm(
                row.title,
                text,
                label,
                false,
                Box::new(move || {
                    if let Some(page) = weak.upgrade() {
                        run(&page);
                    }
                }),
            );
        }
        None => run(page),
    }
}

/// A rectangle as the report writes it.
pub fn rect_json(rect: Rect) -> Value {
    json!({
        "x": rect.x,
        "y": rect.y,
        "width": rect.width,
        "height": rect.height,
    })
}

/// An info row's trailing text.
struct InfoControl {
    item: Item,
    text: Memo<String>,
}

impl InfoControl {
    fn new(parts: &Parts, text: Memo<String>) -> Rc<InfoControl> {
        let label = parts.text(style::BODY_MEDIUM, roles::ON_SURFACE_VARIANT, "");
        {
            let text = text.clone();
            label.text.bind(move || text.get());
        }
        label.horizontal_alignment.set(HAlign::Right);
        label.elide.set(Elide::Middle);
        {
            let (natural, max) = (label.implicit_width.clone(), parts.px(360.0));
            label.width.bind(move || natural.get().min(max.get()));
        }
        Rc::new(InfoControl {
            item: label.item.clone(),
            text,
        })
    }
}

impl Control for InfoControl {
    fn item(&self) -> &Item {
        &self.item
    }

    fn placement(&self) -> Placement {
        Placement::Trailing
    }

    fn value_text(&self) -> Memo<String> {
        self.text.clone()
    }
}

/// A control that is only an item (action buttons).
struct StaticControl {
    item: Item,
    text: Memo<String>,
    placement: Placement,
}

impl Control for StaticControl {
    fn item(&self) -> &Item {
        &self.item
    }

    fn placement(&self) -> Placement {
        self.placement
    }

    fn value_text(&self) -> Memo<String> {
        self.text.clone()
    }
}

/// Lays out a row's content in `item` (DMS `SettingsRow`): padding 20 × 16, an optional leading icon, the title and
/// hint, the control trailing or below, the read-only reason under it; returns the highlight layer.
fn layout_row(
    page: &Rc<PageContext>,
    parts: &Parts,
    row: &RowSpec,
    item: &Item,
    control: Option<&Rc<dyn Control>>,
    enabled: &Memo<bool>,
    reason: &Memo<Option<String>>,
) -> Rectangle {
    let highlight = Rectangle::new();
    item.add_child(&highlight);
    highlight.anchors().fill(Some(item));
    {
        let primary = page.theme.color(roles::PRIMARY);
        highlight
            .color
            .bind(move || Theme::with_alpha(primary.get(), style::HIGHLIGHT_BLEND));
    }
    highlight.opacity.set(0.0);
    let pad_h = parts.px(style::ROW_PADDING_H);
    let pad_v = parts.px(style::ROW_PADDING_V);
    let gap = parts.px(style::ROW_CONTENT_SPACING);
    // A tap on the row: links navigate, toggles and dropdowns activate.
    let activates = matches!(row.kind, RowKind::Link(_))
        || control.is_some_and(|control| control.placement() == Placement::Trailing);
    if activates {
        let interaction = clickable(item, Some(enabled.clone()));
        parts.state_layer_rect(item, roles::ON_SURFACE, &interaction);
        match &row.kind {
            RowKind::Link(target) => {
                let (navigator, target) = (page.navigator.clone(), *target);
                interaction
                    .clicked
                    .connect(move |()| navigator.open(target))
                    .detach();
            }
            _ => {
                if let Some(control) = control {
                    let control = Rc::downgrade(control);
                    interaction
                        .clicked
                        .connect(move |()| {
                            if let Some(control) = control.upgrade() {
                                control.activate();
                            }
                        })
                        .detach();
                }
            }
        }
    }
    let mut left = pad_h.clone();
    let icon_name = match &row.kind {
        RowKind::Note(_) => Some("info"),
        _ => row.icon,
    };
    if let Some(icon) = icon_name {
        let glyph = parts.style.icon(icon, style::ICON_SIZE);
        item.add_child(&glyph);
        parts.bind_color(
            &glyph.color,
            roles::ON_SURFACE_VARIANT,
            Some(enabled.clone()),
        );
        {
            let pad = pad_h.clone();
            glyph.x.bind(move || pad.get());
        }
        {
            let pad = pad_v.clone();
            glyph.y.bind(move || pad.get());
        }
        let (pad, width, gap) = (pad_h.clone(), glyph.width.clone(), gap.clone());
        left = Memo::new(move || pad.get() + width.get() + gap.get());
    }
    // The trailing control (and a link's chevron).
    let trailing: Option<Item> = match (&row.kind, control) {
        (RowKind::Link(_), _) => {
            let chevron = parts.style.icon("chevron_right", style::ICON_SIZE);
            parts.bind_color(&chevron.color, roles::ON_SURFACE_VARIANT, None);
            Some(chevron.item.clone())
        }
        (_, Some(control)) if control.placement() == Placement::Trailing => {
            Some(control.item().clone())
        }
        _ => None,
    };
    let below: Option<Item> = control
        .filter(|control| control.placement() == Placement::Below)
        .map(|control| control.item().clone());
    // DMS `SettingsButtonGroupRow`: at the end while the row leaves `buttonGroupCompactThreshold` beside the control's
    // natural width, else under the texts (compact).
    let adaptive: Option<(Item, Memo<bool>)> = control
        .filter(|control| control.placement() == Placement::Adaptive)
        .map(|control| {
            let own = control.item().clone();
            let compact = {
                let (width, natural, pad, gap, threshold) = (
                    item.width.clone(),
                    own.implicit_width.clone(),
                    pad_h.clone(),
                    gap.clone(),
                    parts.px(style::BUTTON_GROUP_COMPACT_THRESHOLD),
                );
                Memo::new(move || {
                    width.get() - natural.get() - 2.0 * pad.get() - gap.get() < threshold.get()
                })
            };
            control.set_compact(compact.clone());
            item.add_child(&own);
            (own, compact)
        });
    let right: Memo<f32> = match &trailing {
        Some(trailing) => {
            item.add_child(trailing);
            {
                let (width, own, pad) = (item.width.clone(), trailing.width.clone(), pad_h.clone());
                trailing.x.bind(move || width.get() - own.get() - pad.get());
            }
            let (own, pad, gap) = (trailing.width.clone(), pad_h.clone(), gap.clone());
            Memo::new(move || own.get() + pad.get() + gap.get())
        }
        None => match &adaptive {
            Some((own, compact)) => {
                {
                    let (compact, natural, width, left_now, pad) = (
                        compact.clone(),
                        own.implicit_width.clone(),
                        item.width.clone(),
                        left.clone(),
                        pad_h.clone(),
                    );
                    own.width.bind(move || {
                        if compact.get() {
                            (width.get() - left_now.get() - pad.get()).max(0.0)
                        } else {
                            natural.get()
                        }
                    });
                }
                {
                    let (compact, width, own_width, left_now, pad) = (
                        compact.clone(),
                        item.width.clone(),
                        own.width.clone(),
                        left.clone(),
                        pad_h.clone(),
                    );
                    own.x.bind(move || {
                        if compact.get() {
                            left_now.get()
                        } else {
                            width.get() - own_width.get() - pad.get()
                        }
                    });
                }
                let (compact, own, pad, gap) = (
                    compact.clone(),
                    own.width.clone(),
                    pad_h.clone(),
                    gap.clone(),
                );
                Memo::new(move || {
                    if compact.get() {
                        pad.get()
                    } else {
                        own.get() + pad.get() + gap.get()
                    }
                })
            }
            None => pad_h.clone(),
        },
    };
    let title_text = match &row.kind {
        RowKind::Note(text) => *text,
        _ => row.title,
    };
    let title = parts.text(
        style::BODY_MEDIUM,
        if matches!(row.kind, RowKind::Note(_)) {
            roles::ON_SURFACE_VARIANT
        } else {
            roles::ON_SURFACE
        },
        title_text,
    );
    title.wrap_mode.set(Wrap::Word);
    item.add_child(&title);
    parts.bind_color(
        &title.color,
        if matches!(row.kind, RowKind::Note(_)) {
            roles::ON_SURFACE_VARIANT
        } else {
            roles::ON_SURFACE
        },
        Some(enabled.clone()),
    );
    let summary = parts.text(
        style::BODY_SMALL,
        roles::ON_SURFACE_VARIANT,
        row.summary.unwrap_or_default(),
    );
    summary.wrap_mode.set(Wrap::Word);
    summary.visible.set(row.summary.is_some());
    item.add_child(&summary);
    for text in [&title, &summary] {
        let left_now = left.clone();
        text.x.bind(move || left_now.get());
        let (width, left_now, right) = (item.width.clone(), left.clone(), right.clone());
        text.width
            .bind(move || (width.get() - left_now.get() - right.get()).max(0.0));
    }
    let texts_height = {
        let (title_height, summary_height, has_summary) = (
            title.height.clone(),
            summary.height.clone(),
            row.summary.is_some(),
        );
        Memo::new(move || {
            title_height.get()
                + if has_summary {
                    summary_height.get()
                } else {
                    0.0
                }
        })
    };
    let top_block = {
        let (texts, trailing_height) = (
            texts_height.clone(),
            trailing.as_ref().map(|item| item.height.clone()),
        );
        let beside = adaptive
            .as_ref()
            .map(|(own, compact)| (own.height.clone(), compact.clone()));
        Memo::new(move || {
            let beside =
                beside.as_ref().map_or(
                    0.0,
                    |(height, compact)| if compact.get() { 0.0 } else { height.get() },
                );
            texts
                .get()
                .max(trailing_height.as_ref().map_or(0.0, Prop::get))
                .max(beside)
        })
    };
    {
        let (pad, block, texts) = (pad_v.clone(), top_block.clone(), texts_height.clone());
        title
            .y
            .bind(move || pad.get() + ((block.get() - texts.get()) / 2.0).max(0.0).round());
    }
    {
        let (y, height) = (title.y.clone(), title.height.clone());
        summary.y.bind(move || y.get() + height.get());
    }
    if let Some(trailing) = &trailing {
        let (pad, block, own) = (pad_v.clone(), top_block.clone(), trailing.height.clone());
        trailing
            .y
            .bind(move || pad.get() + ((block.get() - own.get()) / 2.0).max(0.0).round());
    }
    let mut bottom: Memo<f32> = {
        let (pad, block) = (pad_v.clone(), top_block.clone());
        Memo::new(move || pad.get() + block.get())
    };
    if let Some((own, compact)) = &adaptive {
        {
            let (compact, pad, block, own_height, gap) = (
                compact.clone(),
                pad_v.clone(),
                top_block.clone(),
                own.height.clone(),
                parts.px(style::SPACING_M),
            );
            own.y.bind(move || {
                if compact.get() {
                    pad.get() + block.get() + gap.get()
                } else {
                    pad.get() + ((block.get() - own_height.get()) / 2.0).max(0.0).round()
                }
            });
        }
        let (compact, y, height, previous) = (
            compact.clone(),
            own.y.clone(),
            own.height.clone(),
            bottom.clone(),
        );
        bottom = Memo::new(move || {
            if compact.get() {
                y.get() + height.get()
            } else {
                previous.get()
            }
        });
    }
    if let Some(below) = &below {
        item.add_child(below);
        {
            let left_now = left.clone();
            below.x.bind(move || left_now.get());
        }
        {
            let (width, left_now, pad) = (item.width.clone(), left.clone(), pad_h.clone());
            below
                .width
                .bind(move || (width.get() - left_now.get() - pad.get()).max(0.0));
        }
        {
            let (bottom, gap) = (bottom.clone(), parts.px(style::SPACING_M));
            below.y.bind(move || bottom.get() + gap.get());
        }
        let (y, height) = (below.y.clone(), below.height.clone());
        bottom = Memo::new(move || y.get() + height.get());
    }
    // The read-only reason (DMS `SettingsControlledBy`): an icon, the sentence and an Open button when the row
    // names a page.
    let banner = Item::new();
    item.add_child(&banner);
    {
        let reason = reason.clone();
        banner.visible.bind(move || reason.get().is_some());
    }
    let lock = parts.style.icon("info", style::ICON_SIZE_SMALL);
    banner.add_child(&lock);
    parts.bind_color(&lock.color, roles::ON_SURFACE_VARIANT, None);
    let sentence = parts.text(style::BODY_SMALL, roles::ON_SURFACE_VARIANT, "");
    sentence.wrap_mode.set(Wrap::Word);
    banner.add_child(&sentence);
    {
        let reason = reason.clone();
        sentence.text.bind(move || reason.get().unwrap_or_default());
    }
    {
        let x = parts.px(style::ICON_SIZE_SMALL + style::SPACING_S);
        sentence.x.bind(move || x.get());
    }
    let mut open_width: Memo<f32> = Prop::new(0.0).read_only();
    if let Some(target) = row.opens {
        let open = parts.button("Open", ButtonKind::Text, None);
        banner.add_child(&open.item);
        {
            let (width, own) = (banner.width.clone(), open.item.width.clone());
            open.item.x.bind(move || width.get() - own.get());
        }
        let navigator = page.navigator.clone();
        open.interaction
            .clicked
            .connect(move |()| navigator.open(target))
            .detach();
        let own = open.item.width.clone();
        open_width = Memo::new(move || own.get());
    }
    {
        let (width, x, open) = (banner.width.clone(), sentence.x.clone(), open_width.clone());
        sentence
            .width
            .bind(move || (width.get() - x.get() - open.get()).max(0.0));
    }
    {
        let left_now = left.clone();
        banner.x.bind(move || left_now.get());
    }
    {
        let (width, left_now, pad) = (item.width.clone(), left.clone(), pad_h.clone());
        banner
            .width
            .bind(move || (width.get() - left_now.get() - pad.get()).max(0.0));
    }
    {
        let (bottom, gap) = (bottom.clone(), parts.px(style::SPACING_S));
        banner.y.bind(move || bottom.get() + gap.get());
    }
    {
        let (height, min) = (sentence.height.clone(), parts.px(style::BUTTON_HEIGHT_XS));
        banner
            .implicit_height
            .bind(move || height.get().max(min.get()));
    }
    {
        let (height, sentence_height) = (lock.height.clone(), sentence.height.clone());
        let _ = height;
        lock.y
            .bind(move || ((sentence_height.get() - 16.0).max(0.0) / 2.0).floor());
    }
    {
        let (bottom, banner_y, banner_height, shown, pad, one, two, two_lines) = (
            bottom.clone(),
            banner.y.clone(),
            banner.height.clone(),
            banner.visible.clone(),
            pad_v.clone(),
            parts.px(style::ROW_MIN_HEIGHT),
            parts.px(style::ROW_MIN_HEIGHT_TWO_LINE),
            row.summary.is_some(),
        );
        item.implicit_height.bind(move || {
            let content = if shown.get() {
                banner_y.get() + banner_height.get()
            } else {
                bottom.get()
            };
            let min = if two_lines { two.get() } else { one.get() };
            (content + pad.get()).max(min)
        });
    }
    let accessible = item.accessible();
    accessible
        .role
        .set(if matches!(row.kind, RowKind::Link(_)) {
            Role::Link
        } else {
            Role::Group
        });
    accessible.name.set(title_text.to_owned());
    if let Some(summary) = row.summary {
        accessible.description.set(summary.to_owned());
    }
    highlight
}

/// A drawn section (DMS `SettingsCard`: the label, the group, the note).
struct SectionView {
    item: Item,
    rows: Vec<Rc<RowView>>,
}

/// A designed page on screen.
pub struct PageView {
    root: Item,
    flickable: Flickable,
    column: Item,
    sections: Vec<SectionView>,
    /// The empty state of an unavailable page.
    empty: Item,
    available: Memo<Availability>,
    compact: Prop<bool>,
}

impl PageView {
    /// Builds a page: a vertical `Flickable` with the column of its sections (at most 920 dp wide, centred), or
    /// DMS's empty state with the reason while the page is unavailable.
    pub fn new(page: &Rc<PageContext>, spec: &PageSpec) -> Rc<PageView> {
        let parts = Parts::new(page.theme.clone(), page.style.clone());
        let root = Item::new();
        root.set_debug_name(spec.id);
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
        let compact = Prop::new(false);
        let margin = {
            let (compact, wide, narrow) = (
                compact.clone(),
                parts.px(style::PAGE_PADDING_H),
                parts.px(style::MARGIN_COMPACT),
            );
            Memo::new(move || {
                if compact.get() {
                    narrow.get()
                } else {
                    wide.get()
                }
            })
        };
        {
            let (width, max, margin) = (
                flickable.width.clone(),
                parts.px(style::CONTENT_MAX_WIDTH),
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
        let mut sections = Vec::new();
        let mut previous: Option<Item> = None;
        for section in &spec.sections {
            let Some(view) = SectionView::new(page, &parts, section) else {
                continue;
            };
            column.add_child(&view.item);
            {
                let width = column.width.clone();
                view.item.width.bind(move || width.get());
            }
            match &previous {
                Some(above) => {
                    let (y, height, visible, gap) = (
                        above.y.clone(),
                        above.height.clone(),
                        above.visible.clone(),
                        parts.px(style::CARD_GAP + style::SPACING_S),
                    );
                    view.item.y.bind(move || {
                        y.get()
                            + if visible.get() {
                                height.get() + gap.get()
                            } else {
                                0.0
                            }
                    });
                }
                None => view.item.y.set(0.0),
            }
            previous = Some(view.item.clone());
            sections.push(view);
        }
        match &previous {
            Some(last) => {
                let (y, height, visible, bottom) = (
                    last.y.clone(),
                    last.height.clone(),
                    last.visible.clone(),
                    parts.px(style::PAGE_PADDING_V),
                );
                column.implicit_height.bind(move || {
                    y.get() + if visible.get() { height.get() } else { 0.0 } + bottom.get()
                });
            }
            None => column.implicit_height.set(0.0),
        }
        {
            let height = column.height.clone();
            flickable.content_height.bind(move || height.get());
        }
        let available: Memo<Availability> = match spec.available {
            Some(available) => available(page),
            None => Prop::new(Availability::Available).read_only(),
        };
        let reason = {
            let available = available.clone();
            Memo::new(move || match available.get() {
                Availability::Available => String::new(),
                Availability::Unavailable(reason) => reason,
            })
        };
        let empty = controls::empty_state_of(page, spec.icon, reason);
        root.add_child(&empty);
        {
            let width = root.width.clone();
            empty.width.bind(move || width.get());
        }
        {
            let available = available.clone();
            empty
                .visible
                .bind(move || available.get() != Availability::Available);
        }
        {
            let available = available.clone();
            flickable
                .visible
                .bind(move || available.get() == Availability::Available);
        }
        Rc::new(PageView {
            root,
            flickable,
            column,
            sections,
            empty,
            available,
            compact,
        })
    }

    /// The page's item.
    pub fn item(&self) -> &Item {
        &self.root
    }

    /// The page's flickable (the window scrolls it).
    pub fn flickable(&self) -> &Flickable {
        &self.flickable
    }

    /// Whether the window is compact (narrower margins).
    pub fn compact(&self) -> Prop<bool> {
        self.compact.clone()
    }

    /// Every built row in order.
    pub fn rows(&self) -> Vec<Rc<RowView>> {
        self.sections
            .iter()
            .flat_map(|section| section.rows.iter().cloned())
            .collect()
    }

    /// A row by id or by a key it places.
    pub fn row(&self, target: &str) -> Option<Rc<RowView>> {
        self.rows()
            .into_iter()
            .find(|row| row.id == target || row.keys.iter().any(|key| key.path() == target))
    }

    /// Whether the page is available.
    pub fn available(&self) -> bool {
        self.available.get_untracked() == Availability::Available
    }

    /// The reason shown while the page is unavailable (DMS's empty state).
    pub fn unavailable_reason(&self) -> Option<String> {
        match self.available.get_untracked() {
            Availability::Available => None,
            Availability::Unavailable(reason) => Some(reason),
        }
    }

    /// Scrolls a row into view and highlights it; false when the page has no such row.
    pub fn reveal(&self, target: &str, animations: bool) -> bool {
        let Some(row) = self.row(target) else {
            return false;
        };
        hypertk::settle();
        let top = row
            .item
            .map_to_item(
                hypertk::core::geom::Point::new(0.0, 0.0),
                Some(&self.column),
            )
            .y;
        let view = self.flickable.height.get_untracked();
        let content = self.flickable.content_height.get_untracked();
        let target_y = (top - view / 3.0).clamp(0.0, (content - view).max(0.0));
        self.flickable.content_y.set(target_y);
        row.highlight(animations);
        true
    }

    /// The rows inside the visible part of the page (the layout report).
    pub fn visible_rows(&self) -> Vec<Rc<RowView>> {
        if !self.available() {
            return Vec::new();
        }
        let view = self.root.window_bounds();
        self.rows()
            .into_iter()
            .filter(|row| {
                if !row.item.effective_visible() {
                    return false;
                }
                let rect = row.item.window_bounds();
                rect.y + rect.height > view.y && rect.y < view.y + view.height
            })
            .collect()
    }

    /// The empty state's item (tests).
    pub fn empty_state(&self) -> &Item {
        &self.empty
    }
}

impl SectionView {
    /// A section's label, group and note (`None` without built rows): a collapsible card collapses over 350 ms
    /// from a tap anywhere on its label line (or Return and space on it); a toggle card's content follows its
    /// header's toggle.
    fn new(page: &Rc<PageContext>, parts: &Parts, section: &SectionSpec) -> Option<SectionView> {
        let rows: Vec<Rc<RowView>> = section
            .rows
            .iter()
            .filter_map(|row| RowView::new(page, row))
            .collect();
        if rows.is_empty() {
            return None;
        }
        let animations = page.style.animations.get_untracked();
        let spatial = || {
            Anim::duration_ms(style::DURATION_DEFAULT_SPATIAL_MS * 7 / 10).easing(
                hypertk::anim::Interpolator::cubic(
                    style::CURVE_DEFAULT_SPATIAL[0],
                    style::CURVE_DEFAULT_SPATIAL[1],
                    style::CURVE_DEFAULT_SPATIAL[2],
                    style::CURVE_DEFAULT_SPATIAL[3],
                ),
            )
        };
        let item = Item::new();
        let shown = {
            let shown: Vec<Memo<bool>> = rows.iter().map(|row| row.shown()).collect();
            let store = page.store.clone();
            let condition = section.visible_when.clone();
            let service = section.shown_if.map(|shown| shown(page));
            Memo::new(move || {
                shown.iter().any(Memo::get)
                    && condition
                        .as_ref()
                        .is_none_or(|condition| holds(condition, &store))
                    && service.as_ref().is_none_or(Memo::get)
            })
        };
        {
            let shown = shown.clone();
            item.visible.bind(move || shown.get());
        }
        let collapsed = Prop::new(false);
        let mut top: Memo<f32> = Prop::new(0.0).read_only();
        if let Some(title) = section.title.filter(|title| !title.is_empty()) {
            let label = parts.text(style::LABEL_LARGE, roles::PRIMARY, title);
            item.add_child(&label);
            {
                let pad = parts.px(style::SECTION_LABEL_TOP_GAP);
                label.y.bind(move || pad.get());
            }
            {
                let pad = parts.px(style::SPACING_XS);
                label.x.bind(move || pad.get());
            }
            let accessible = label.accessible();
            accessible.role.set(Role::Heading);
            accessible.name.set(title.to_owned());
            if section.collapsible {
                // The whole label line is the target (DMS's `SettingsSectionLabel` with its chevron).
                let header = Item::new();
                item.add_child(&header);
                header.set_debug_name("collapse");
                {
                    let width = item.width.clone();
                    header.width.bind(move || width.get());
                }
                {
                    let (y, height, pad) = (
                        label.y.clone(),
                        label.height.clone(),
                        parts.px(style::SPACING_XS),
                    );
                    header.y.bind(move || (y.get() - pad.get()).max(0.0));
                    let pad2 = parts.px(style::SPACING_XS);
                    let height2 = height.clone();
                    header.height.bind(move || height2.get() + pad2.get() * 2.0);
                }
                let arrow = parts.style.icon("expand_less", style::ICON_SIZE_MEDIUM);
                item.add_child(&arrow);
                parts.bind_color(&arrow.color, roles::ON_SURFACE_VARIANT, None);
                {
                    let collapsed = collapsed.clone();
                    arrow
                        .rotation
                        .bind(move || if collapsed.get() { 180.0 } else { 0.0 });
                }
                if animations {
                    arrow.rotation.behavior(spatial());
                }
                {
                    let (width, own) = (item.width.clone(), arrow.width.clone());
                    arrow.x.bind(move || width.get() - own.get());
                }
                {
                    let y = label.y.clone();
                    arrow.y.bind(move || y.get());
                }
                let interaction = clickable(&header, None);
                parts.state_layer_rect(&header, roles::ON_SURFACE, &interaction);
                let collapsed_now = collapsed.clone();
                interaction
                    .clicked
                    .connect(move |()| collapsed_now.set(!collapsed_now.get_untracked()))
                    .detach();
                let accessible = header.accessible();
                accessible.role.set(Role::Button);
                accessible.name.set(title.to_owned());
                {
                    let collapsed = collapsed.clone();
                    accessible.states.bind(move || {
                        if collapsed.get() {
                            hypertk::a11y::States::EXPANDABLE
                        } else {
                            hypertk::a11y::States(
                                hypertk::a11y::States::EXPANDABLE.0
                                    | hypertk::a11y::States::EXPANDED.0,
                            )
                        }
                    });
                }
            }
            let (y, height, gap) = (
                label.y.clone(),
                label.height.clone(),
                parts.px(style::SECTION_LABEL_BOTTOM_GAP),
            );
            top = Memo::new(move || y.get() + height.get() + gap.get());
        }
        // The rows: one group, or a toggle card's header with its expanding content.
        let toggle = section
            .toggle_card
            .then(|| rows.first().and_then(|row| row.checked()))
            .flatten();
        let body = Item::new();
        item.add_child(&body);
        {
            let width = item.width.clone();
            body.width.bind(move || width.get());
        }
        match toggle {
            Some(checked) => {
                let header_row = rows[0].clone();
                let header = Self::toggle_header(page, parts, &header_row, &checked, &rows[1..]);
                body.add_child(&header.0);
                let (header_item, content_box) = header;
                {
                    let width = body.width.clone();
                    header_item.width.bind(move || width.get());
                }
                {
                    let (y, height) = (header_item.y.clone(), header_item.height.clone());
                    let (box_y, box_height) = (content_box.y.clone(), content_box.height.clone());
                    body.implicit_height.bind(move || {
                        let header = y.get() + height.get();
                        if box_height.get() > 0.5 {
                            (box_y.get() + box_height.get()).max(header)
                        } else {
                            header
                        }
                    });
                }
                body.add_child(&content_box);
                if animations {
                    content_box.height.behavior(spatial());
                }
            }
            None => {
                let items: Vec<Item> = rows.iter().map(|row| row.item.clone()).collect();
                let group = group_of(page, Prop::new(items).read_only());
                body.add_child(&group);
                {
                    let width = body.width.clone();
                    group.width.bind(move || width.get());
                }
                let (height,) = (group.height.clone(),);
                body.implicit_height.bind(move || height.get());
            }
        }
        // The collapsible card's body: clipped, its height animated to 0 and back.
        let clip = Item::new();
        item.add_child(&clip);
        clip.clip.set(true);
        body.set_parent(Some(&clip));
        {
            let width = item.width.clone();
            clip.width.bind(move || width.get());
        }
        {
            let top = top.clone();
            clip.y.bind(move || top.get());
        }
        {
            let (collapsed, height) = (collapsed.clone(), body.height.clone());
            clip.height
                .bind(move || if collapsed.get() { 0.0 } else { height.get() });
        }
        if animations {
            clip.height.behavior(spatial());
        }
        {
            let height = clip.height.clone();
            body.visible.bind(move || height.get() > 0.5);
        }
        let mut bottom: Memo<f32> = {
            let (y, height) = (clip.y.clone(), clip.height.clone());
            Memo::new(move || y.get() + height.get())
        };
        if let Some(footer) = section.footer {
            let note = parts.text(style::BODY_SMALL, roles::ON_SURFACE_VARIANT, footer);
            note.wrap_mode.set(Wrap::Word);
            item.add_child(&note);
            {
                let pad = parts.px(style::SPACING_S);
                note.x.bind(move || pad.get());
            }
            {
                let (width, pad) = (item.width.clone(), parts.px(style::SPACING_S));
                note.width
                    .bind(move || (width.get() - 2.0 * pad.get()).max(0.0));
            }
            {
                let (bottom, gap) = (bottom.clone(), parts.px(style::SPACING_S));
                note.y.bind(move || bottom.get() + gap.get());
            }
            let (y, height) = (note.y.clone(), note.height.clone());
            bottom = Memo::new(move || y.get() + height.get());
        }
        item.implicit_height.bind(move || bottom.get());
        Some(SectionView { item, rows })
    }

    /// A toggle card (DMS `SettingsToggleCard`): the header row in its slot (its bottom corners inner while
    /// expanded) and a clipped box under it, indented by the header's icon, holding the other rows; the box is the
    /// rows' height while the toggle is on, else 0. Returns (the header's slot, the box).
    fn toggle_header(
        page: &Rc<PageContext>,
        parts: &Parts,
        header: &Rc<RowView>,
        checked: &Memo<bool>,
        content: &[Rc<RowView>],
    ) -> (Item, Item) {
        let slot = hypertk::ClippingRectangle::new();
        slot.set_debug_name("toggle-card");
        {
            let color = page.theme.surface(crate::theme::Surface::Row);
            slot.color.bind(move || color.get());
        }
        let (outer, inner) = (
            parts.group_outer(&slot.width, &slot.height),
            parts.group_inner(&slot.width, &slot.height),
        );
        let expanded = {
            let checked = checked.clone();
            let has_content = !content.is_empty();
            Memo::new(move || has_content && checked.get())
        };
        for (corner, top) in [
            (&slot.top_left_radius, true),
            (&slot.top_right_radius, true),
            (&slot.bottom_left_radius, false),
            (&slot.bottom_right_radius, false),
        ] {
            let (outer, inner, expanded) = (outer.clone(), inner.clone(), expanded.clone());
            corner.bind(move || {
                if top || !expanded.get() {
                    outer.get()
                } else {
                    inner.get()
                }
            });
        }
        slot.add_child(&header.item);
        header.item.x.set(0.0);
        header.item.y.set(0.0);
        {
            let width = slot.width.clone();
            header.item.width.bind(move || width.get());
        }
        {
            let height = header.item.implicit_height.clone();
            slot.height.bind(move || height.get());
        }
        {
            let height = slot.height.clone();
            header.item.height.bind(move || height.get());
        }
        let content_box = Item::new();
        content_box.set_debug_name("toggle-card-content");
        content_box.clip.set(true);
        let indent = parts.px(if header.icon.is_some() {
            style::ICON_SIZE + style::SPACING_L
        } else {
            0.0
        });
        let group = crate::controls::group_with_edges(
            page,
            Prop::new(content.iter().map(|row| row.item.clone()).collect()).read_only(),
            false,
            true,
        );
        content_box.add_child(&group);
        {
            let width = content_box.width.clone();
            group.width.bind(move || width.get());
        }
        {
            let indent = indent.clone();
            content_box.x.bind(move || indent.get());
        }
        {
            let (width, indent) = (slot.width.clone(), indent.clone());
            content_box
                .width
                .bind(move || (width.get() - indent.get()).max(0.0));
        }
        {
            let (y, height, gap) = (
                slot.y.clone(),
                slot.height.clone(),
                parts.px(style::GROUP_GAP),
            );
            content_box
                .y
                .bind(move || y.get() + height.get() + gap.get());
        }
        {
            let (expanded, height) = (expanded.clone(), group.height.clone());
            content_box
                .height
                .bind(move || if expanded.get() { height.get() } else { 0.0 });
        }
        {
            let height = content_box.height.clone();
            group.visible.bind(move || height.get() > 0.5);
        }
        // DMS disables the content while the toggle is off.
        {
            let checked = checked.clone();
            group.enabled.bind(move || checked.get());
        }
        (slot.item.clone(), content_box)
    }
}
