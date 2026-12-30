// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/KeyboardTab.qml (the keyboard page: layouts, repeat) and
//   quickshell/Modules/Settings/Widgets/SettingsReorderList.qml (the list of input sources with its row actions)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: DMS's keyboard tab edits its own settings; here the layouts, the switch and compose keys and the repeat
// rate are HyperWM options stored in dconf at their HyperWM keys (docs/SETTINGS.md section 5.6). The registry of
// layouts is XKB's `evdev.xml` (`xkb.rs`).
//
// Owner: settings-devices.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use hypertk::dconf::Variant;
use hypertk::{Item, Memo};

use super::derived::{Shape, View, derive};
use super::options::{
    INPUT_KB_LAYOUT, INPUT_KB_OPTIONS, INPUT_KB_VARIANT, INPUT_NUMLOCK_BY_DEFAULT,
    INPUT_REPEAT_DELAY, INPUT_REPEAT_RATE,
};
use super::ui;
use super::xkb::{self, Registry};
use crate::controls::{
    self, ButtonStyle, ChoiceOption, Control, ControlContext, ControlKind, Kit, ListRowSpec,
    Placement, Unit,
};
use crate::data::BoundValue;
use crate::page::{Binding, PageContext, PageSpec, RowSpec, SectionSpec};

/// The page's id.
pub const PAGE_ID: &str = "input/keyboard";

/// What writes a list of input sources.
type WriteSources = Rc<dyn Fn(Vec<(String, String)>)>;

/// The rate Repeat keys restores when none was set before (HyperWM's default).
pub const DEFAULT_REPEAT_RATE: i64 = 25;

/// The input sources of the two lists with one source moved by `delta` places (ignored at the ends).
pub fn moved(sources: &[(String, String)], index: usize, delta: isize) -> Vec<(String, String)> {
    let mut next = sources.to_vec();
    let target = index as isize + delta;
    if index < next.len() && target >= 0 && (target as usize) < next.len() {
        next.swap(index, target as usize);
    }
    next
}

/// The sources without the one at `index`; the last source stays (a keyboard needs a layout).
pub fn removed(sources: &[(String, String)], index: usize) -> Vec<(String, String)> {
    let mut next = sources.to_vec();
    if next.len() > 1 && index < next.len() {
        next.remove(index);
    }
    next
}

/// The sources with `(layout, variant)` appended; one that is there already is not added twice.
pub fn added(sources: &[(String, String)], layout: &str, variant: &str) -> Vec<(String, String)> {
    let mut next = sources.to_vec();
    let entry = (layout.to_owned(), variant.to_owned());
    if !next.contains(&entry) {
        next.push(entry);
    }
    next
}

/// One choice of the picker: a layout, or a layout's variant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    /// The layout's name.
    pub layout: String,
    /// The variant's name (empty for the layout itself).
    pub variant: String,
    /// The text shown (`English (Dvorak)`).
    pub text: String,
}

/// The most choices the picker lists at once.
pub const PICKER_LIMIT: usize = 60;

/// The picker's choices for a query: without one the layouts; with one the layouts and variants whose description or
/// name contains every word of it (case-insensitive), layouts first, at most [`PICKER_LIMIT`].
pub fn picker_choices(registry: &Registry, query: &str) -> Vec<Choice> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let matches = |text: &str, name: &str| {
        let text = text.to_lowercase();
        let name = name.to_lowercase();
        words
            .iter()
            .all(|word| text.contains(word.as_str()) || name.contains(word.as_str()))
    };
    let mut layouts: Vec<Choice> = Vec::new();
    let mut variants: Vec<Choice> = Vec::new();
    for layout in &registry.layouts {
        if matches(&layout.description, &layout.name) {
            layouts.push(Choice {
                layout: layout.name.clone(),
                variant: String::new(),
                text: layout.description.clone(),
            });
        }
        if words.is_empty() {
            continue;
        }
        for variant in &layout.variants {
            if matches(&variant.description, &variant.name) {
                variants.push(Choice {
                    layout: layout.name.clone(),
                    variant: variant.name.clone(),
                    text: variant.description.clone(),
                });
            }
        }
    }
    layouts.sort_by_key(|choice| choice.text.to_lowercase());
    layouts.extend(variants);
    layouts.truncate(PICKER_LIMIT);
    layouts
}

/// The page.
pub fn page() -> PageSpec {
    PageSpec::new(PAGE_ID, "input", "Keyboard", "keyboard")
        .hint("Layouts, repeat")
        .keywords(&[
            "keyboard",
            "layout",
            "input source",
            "language",
            "repeat",
            "compose",
            "altgr",
            "num lock",
            "xkb",
        ])
        .section(SectionSpec::new(
            "Layouts",
            vec![
                sources_row(),
                switch_row(),
                compose_row(),
                alternate_row(),
                RowSpec::note("input/keyboard/per-window", PER_WINDOW_NOTE),
            ],
        ))
        .section(SectionSpec::new(
            "Typing",
            vec![
                RowSpec::source("input/keyboard/repeat", "Repeat keys", repeat_keys_source)
                    .summary("Hold a key to type it again and again.")
                    .icon("keyboard_return")
                    .control(ControlKind::TOGGLE),
                RowSpec::source("input/keyboard/repeat-delay", "Repeat delay", repeat_delay_source)
                    .summary("How long a key is held before it repeats.")
                    .icon("timer")
                    .control(ControlKind::slider(100.0, 2000.0, 50.0, Unit::Ms))
                    .also_places(&[INPUT_REPEAT_DELAY.key]),
                RowSpec::source("input/keyboard/repeat-speed", "Repeat speed", repeat_speed_source)
                    .summary("How many characters a held key types per second.")
                    .icon("speed")
                    .control(ControlKind::slider(1.0, 100.0, 1.0, Unit::Suffix("per second")))
                    .also_places(&[INPUT_REPEAT_RATE.key]),
                RowSpec::compositor(&INPUT_NUMLOCK_BY_DEFAULT, "Num Lock on at start")
                    .summary("Turns Num Lock on when a keyboard appears and at the start of the session.")
                    .icon("dialpad")
                    .control(ControlKind::TOGGLE),
            ],
        ))
}

/// The row of the input sources: it edits `kb_layout` and `kb_variant` together.
fn sources_row() -> RowSpec {
    let mut row = RowSpec::custom(
        "input/keyboard/sources",
        "Input sources",
        &[],
        build_sources,
    )
    .summary("The layouts of the keyboard; the first one is used at the start.")
    .icon("language")
    .keywords(&[
        "layout", "language", "variant", "dvorak", "colemak", "qwerty",
    ])
    .also_places(&[INPUT_KB_VARIANT.key]);
    row.binding = Binding::Compositor(&INPUT_KB_LAYOUT);
    row
}

/// The row of the layout switch: the `grp:` part of `kb_options`.
fn switch_row() -> RowSpec {
    let mut row = RowSpec::custom(
        "input/keyboard/switch",
        "Switch layouts with",
        &[],
        build_switch,
    )
    .summary("The shortcut that goes to the next input source.")
    .icon("swap_horiz")
    .keywords(&["grp", "alt shift", "switch", "toggle", "layout"]);
    row.binding = Binding::Compositor(&INPUT_KB_OPTIONS);
    row
}

/// The row of the compose key: the `compose:` part of `kb_options`.
fn compose_row() -> RowSpec {
    RowSpec::custom("input/keyboard/compose", "Compose key", &[], build_compose)
        .summary("A key that, pressed before others, types accented and special characters.")
        .icon("keyboard_option_key")
        .keywords(&["compose", "multi key", "accents", "special characters"])
}

/// Why there is no input source per window.
pub const PER_WINDOW_NOTE: &str = "Every window uses the keyboard's active input source: the compositor keeps one active layout for all windows and does not remember one per window.";

/// The row of the alternate characters key: the `lv3:` part of `kb_options`.
fn alternate_row() -> RowSpec {
    RowSpec::custom(
        "input/keyboard/alternate",
        "Alternate characters key",
        &[],
        build_alternate,
    )
    .summary("A key that, held with another, types the third level of characters on the keys (such as € or ł).")
    .icon("keyboard_alt")
    .keywords(&["lv3", "altgr", "third level", "alternate characters", "level three"])
}

/// The value of an option.
fn option_value(
    context: &Rc<PageContext>,
    option: &'static crate::compositor::CompositorOption,
) -> BoundValue {
    context.compositor.bind(&context.store, option)
}

/// The text of a string value.
fn text_of(value: &Variant) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// Repeat keys: on while the rate is above zero; on restores the last rate, off writes zero.
fn repeat_keys_source(context: &Rc<PageContext>) -> Option<BoundValue> {
    let rate = option_value(context, &INPUT_REPEAT_RATE);
    let last = Rc::new(Cell::new(DEFAULT_REPEAT_RATE));
    let seen = last.clone();
    Some(derive(
        &rate,
        Shape::boolean(),
        View::new(
            move |inner| {
                let value = inner.as_i64().unwrap_or(0);
                if value > 0 {
                    seen.set(value);
                }
                Variant::Boolean(value > 0)
            },
            move |view, current| {
                if view.as_bool() == Some(true) {
                    Some(Variant::Int64(last.get().max(1)))
                } else {
                    // Remember the rate that is being turned off.
                    let value = current.as_i64().unwrap_or(0);
                    if value > 0 {
                        last.set(value);
                    }
                    Some(Variant::Int64(0))
                }
            },
        ),
    ))
}

/// Repeat delay: the delay itself, writable while keys repeat (the rate is above zero).
fn repeat_delay_source(context: &Rc<PageContext>) -> Option<BoundValue> {
    let delay = option_value(context, &INPUT_REPEAT_DELAY);
    let rate = option_value(context, &INPUT_REPEAT_RATE).value();
    let repeating = Memo::new(move || rate.get().as_i64().unwrap_or(0) > 0);
    Some(derive(
        &delay,
        Shape::same_as(&delay),
        View::new(|inner| inner.clone(), |view, _| Some(view.clone())).enabled_by(repeating),
    ))
}

/// Repeat speed: the rate itself, writable while it is above zero.
fn repeat_speed_source(context: &Rc<PageContext>) -> Option<BoundValue> {
    let rate = option_value(context, &INPUT_REPEAT_RATE);
    Some(derive(
        &rate,
        Shape::same_as(&rate),
        View::new(|inner| inner.clone(), |view, _| Some(view.clone()))
            .writable_when(|inner| inner.as_i64().unwrap_or(0) > 0),
    ))
}

/// The options of a group that people choose most, in the order the dropdown lists them first; the rest follow in
/// the registry's order.
pub fn usual_options(prefix: &str) -> &'static [&'static str] {
    match prefix {
        "grp" => &[
            "grp:alt_shift_toggle",
            "grp:win_space_toggle",
            "grp:ctrl_shift_toggle",
            "grp:ctrl_alt_toggle",
            "grp:alt_space_toggle",
            "grp:caps_toggle",
            "grp:shifts_toggle",
        ],
        "lv3" => &[
            "lv3:ralt_switch",
            "lv3:caps_switch",
            "lv3:menu_switch",
            "lv3:rwin_switch",
            "lv3:lwin_switch",
            "lv3:enter_switch",
            "lv3:switch",
        ],
        "compose" => &[
            "compose:ralt",
            "compose:caps",
            "compose:menu",
            "compose:rwin",
            "compose:lwin",
            "compose:rctrl",
            "compose:prsc",
        ],
        _ => &[],
    }
}

/// The value and the choices of one group of `kb_options`: "None" and the registry's options of the group, as the
/// dropdown of the switch and the compose key show them.
pub(super) fn option_group_value(
    context: &Rc<PageContext>,
    prefix: &'static str,
    registry: &Registry,
) -> (BoundValue, Vec<ChoiceOption>) {
    let mut options = vec![ChoiceOption {
        value: Variant::String(String::new()),
        label: "None".to_owned(),
    }];
    let mut listed = registry.options_of(prefix);
    // The registry lists dozens; the usual ones come first (a menu taller than the window cannot be reached).
    let usual = usual_options(prefix);
    listed.sort_by_key(|option| {
        usual
            .iter()
            .position(|name| *name == option.name)
            .unwrap_or(usual.len())
    });
    options.extend(listed.into_iter().map(|option| ChoiceOption {
        value: Variant::String(option.name.clone()),
        label: option.description.clone(),
    }));
    let nicks: Vec<String> = options
        .iter()
        .filter_map(|option| option.value.as_str().map(str::to_owned))
        .collect();
    let all: Vec<&str> = nicks.iter().map(String::as_str).collect();
    let inner = option_value(context, &INPUT_KB_OPTIONS);
    let known = nicks.clone();
    let value = derive(
        &inner,
        Shape::choice(&all),
        View::new(
            move |inner| {
                // An option the registry does not know shows as None (it stays in the list until replaced).
                let current = xkb::option_of_group(&text_of(inner), prefix).unwrap_or_default();
                Variant::String(if known.contains(&current) {
                    current
                } else {
                    String::new()
                })
            },
            move |view, current| {
                let chosen = text_of(view);
                let next = xkb::options_with_group(
                    &text_of(current),
                    prefix,
                    (!chosen.is_empty()).then_some(chosen.as_str()),
                );
                Some(Variant::String(next))
            },
        ),
    );
    (value, options)
}

/// A dropdown over one group of `kb_options`.
fn build_option_group(
    context: &Rc<PageContext>,
    row: &RowSpec,
    prefix: &'static str,
) -> Rc<dyn Control> {
    let (value, options) = option_group_value(context, prefix, &xkb::load(&context.services));
    let enabled = value.writable();
    controls::build(
        &ControlKind::Dropdown { options },
        &ControlContext {
            value,
            label: row.title.to_owned(),
            enabled,
            page: context.clone(),
        },
    )
}

/// The layout switch.
fn build_switch(context: &Rc<PageContext>, row: &RowSpec) -> Rc<dyn Control> {
    build_option_group(context, row, "grp")
}

/// The alternate characters key.
fn build_alternate(context: &Rc<PageContext>, row: &RowSpec) -> Rc<dyn Control> {
    build_option_group(context, row, "lv3")
}

/// The compose key.
fn build_compose(context: &Rc<PageContext>, row: &RowSpec) -> Rc<dyn Control> {
    build_option_group(context, row, "compose")
}

/// The control of the input sources.
struct Sources {
    item: Item,
    text: Memo<String>,
    parts: Vec<(&'static str, Item)>,
}

impl Control for Sources {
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

/// Builds the list of input sources with its add button.
fn build_sources(context: &Rc<PageContext>, _row: &RowSpec) -> Rc<dyn Control> {
    let kit = Kit::new(context);
    let registry = Rc::new(xkb::load(&context.services));
    let (layout, variant) = source_values(context);
    let sources: Memo<Vec<(String, String)>> = {
        let (layout, variant) = (layout.value(), variant.value());
        Memo::new(move || xkb::input_sources(&text_of(&layout.get()), &text_of(&variant.get())))
    };
    let writable = {
        let (a, b) = (layout.writable(), variant.writable());
        Memo::new(move || a.get() && b.get())
    };
    let write: WriteSources = {
        let (layout, variant, context) = (layout.clone(), variant.clone(), context.clone());
        Rc::new(move |next| {
            if let Err(error) = write_sources(&layout, &variant, &next) {
                context.overlay.snackbar(&error.to_string());
            }
        })
    };
    let root = ui::stack(context, crate::style::SPACING_M);
    let list_slot = Item::new();
    root.add_child(&list_slot);
    ui::fill_width(&root, &list_slot);
    {
        let (height, root_item) = (list_slot.implicit_height.clone(), list_slot.clone());
        let _ = (height, root_item);
    }
    // The rows follow the sources.
    {
        let (kit, registry, sources, write, writable, slot) = (
            Kit::new(context),
            registry.clone(),
            sources.clone(),
            write.clone(),
            writable.clone(),
            list_slot.clone(),
        );
        let built: RefCell<Option<Item>> = RefCell::new(None);
        list_slot.scope().effect(move || {
            let current = sources.get();
            hypertk::untracked(|| {
                if let Some(old) = built.borrow_mut().take() {
                    old.destroy();
                }
                let count = current.len();
                let rows: Vec<Item> = current
                    .iter()
                    .enumerate()
                    .map(|(index, (layout, variant))| {
                        source_row(
                            &kit, &registry, &current, index, count, layout, variant, &write,
                            &writable,
                        )
                    })
                    .collect();
                let group = kit.group(ui::constant(rows));
                slot.add_child(&group);
                ui::fill_width(&slot, &group);
                let height = group.implicit_height.clone();
                slot.implicit_height.bind(move || height.get());
                let height = group.implicit_height.clone();
                slot.height.bind(move || height.get());
                *built.borrow_mut() = Some(group);
            });
        });
    }
    let add = {
        let (context, registry, sources, write) = (
            context.clone(),
            registry.clone(),
            sources.clone(),
            write.clone(),
        );
        kit.button(
            ui::constant("Add input source".to_owned()),
            Some("add"),
            ButtonStyle::Tonal,
            writable.clone(),
            Rc::new(move || {
                let (write, sources) = (write.clone(), sources.clone());
                open_picker(
                    &context,
                    &registry,
                    Rc::new(move |layout, variant| {
                        write(added(&sources.get_untracked(), &layout, &variant));
                    }),
                );
            }),
        )
    };
    root.add_child(&add);
    let text = {
        let (sources, registry) = (sources.clone(), registry.clone());
        Memo::new(move || {
            sources
                .get()
                .iter()
                .map(|(layout, variant)| registry.describe(layout, variant))
                .collect::<Vec<_>>()
                .join(", ")
        })
    };
    root.accessible().name.set("Input sources".to_owned());
    Rc::new(Sources {
        item: root.item.clone(),
        text,
        parts: vec![("add", add)],
    })
}

/// Writes the input sources: the layouts first, then their variants (the compositor refuses neither).
pub(super) fn write_sources(
    layout: &BoundValue,
    variant: &BoundValue,
    sources: &[(String, String)],
) -> Result<(), crate::data::StoreError> {
    let (layouts, variants) = xkb::source_lists(sources);
    layout.set(Variant::String(layouts))?;
    variant.set(Variant::String(variants))
}

/// The two values the input sources are made of.
pub(super) fn source_values(context: &Rc<PageContext>) -> (BoundValue, BoundValue) {
    (
        option_value(context, &INPUT_KB_LAYOUT),
        option_value(context, &INPUT_KB_VARIANT),
    )
}

/// One input source as a list row with its move and remove buttons.
#[allow(clippy::too_many_arguments)]
fn source_row(
    kit: &Kit,
    registry: &Registry,
    sources: &[(String, String)],
    index: usize,
    count: usize,
    layout: &str,
    variant: &str,
    write: &WriteSources,
    writable: &Memo<bool>,
) -> Item {
    let enabled_when = |allowed: bool| {
        let writable = writable.clone();
        Memo::new(move || allowed && writable.get())
    };
    let action = |icon: &str, name: &str, allowed: bool, next: Vec<(String, String)>| {
        let write = write.clone();
        kit.icon_button(
            ui::constant(icon.to_owned()),
            name,
            enabled_when(allowed),
            Rc::new(move || write(next.clone())),
        )
    };
    let up = action(
        "arrow_upward",
        "Move up",
        index > 0,
        moved(sources, index, -1),
    );
    let down = action(
        "arrow_downward",
        "Move down",
        index + 1 < count,
        moved(sources, index, 1),
    );
    let remove = action("delete", "Remove", count > 1, removed(sources, index));
    let code = if variant.is_empty() {
        layout.to_owned()
    } else {
        format!("{layout} ({variant})")
    };
    kit.list_row(ListRowSpec {
        icon: Some(ui::constant("keyboard".to_owned())),
        title: ui::constant(registry.describe(layout, variant)),
        hint: ui::constant(code),
        trailing: vec![up, down, remove],
        on_click: None,
        selected: ui::constant(index == 0),
        enabled: ui::constant(true),
    })
}

/// Opens the dialog that adds an input source: a search field over the registry's layouts and variants.
fn open_picker(
    context: &Rc<PageContext>,
    registry: &Rc<Registry>,
    on_pick: Rc<dyn Fn(String, String)>,
) {
    let kit = Kit::new(context);
    let content = ui::stack(context, crate::style::SPACING_S);
    let width = context.style.px(crate::style::FORM_DIALOG_WIDTH * 0.75);
    content.width.bind(move || width.get());
    let field = ui::search_field(context, "Search layouts", "Search layouts");
    content.add_child(&field.item);
    ui::fill_width(&content, &field.item);
    // Return picks the first choice (the one at the top of the list).
    {
        let (registry, text, on_pick, overlay) = (
            registry.clone(),
            field.text(),
            on_pick.clone(),
            context.overlay.clone(),
        );
        field
            .input
            .accepted
            .connect(move |_| {
                if let Some(choice) = picker_choices(&registry, &text.get_untracked()).first() {
                    on_pick(choice.layout.clone(), choice.variant.clone());
                    overlay.close();
                }
            })
            .detach();
    }
    let scroll = hypertk::Flickable::new();
    content.add_child(&scroll);
    scroll.clip.set(true);
    scroll
        .flickable_direction
        .set(hypertk::FlickableDirection::Vertical);
    {
        let height = context.style.px(300.0);
        scroll.height.bind(move || height.get());
        ui::fill_width(&content, &scroll);
    }
    let list = Item::new();
    scroll.add_content(&list);
    {
        let width = scroll.width.clone();
        list.width.bind(move || width.get());
    }
    let built: RefCell<Option<Item>> = RefCell::new(None);
    {
        let (kit, registry, text, list, context) = (
            kit,
            registry.clone(),
            field.text(),
            list.clone(),
            context.clone(),
        );
        let on_pick = on_pick.clone();
        list.clone().scope().effect(move || {
            let query = text.get();
            hypertk::untracked(|| {
                if let Some(old) = built.borrow_mut().take() {
                    old.destroy();
                }
                let choices = picker_choices(&registry, &query);
                let rows: Vec<Item> = choices
                    .iter()
                    .map(|choice| {
                        let (on_pick, overlay, layout, variant) = (
                            on_pick.clone(),
                            context.overlay.clone(),
                            choice.layout.clone(),
                            choice.variant.clone(),
                        );
                        kit.list_row(ListRowSpec {
                            icon: None,
                            title: ui::constant(choice.text.clone()),
                            hint: ui::constant(if choice.variant.is_empty() {
                                choice.layout.clone()
                            } else {
                                format!("{} ({})", choice.layout, choice.variant)
                            }),
                            trailing: Vec::new(),
                            on_click: Some(Rc::new(move || {
                                on_pick(layout.clone(), variant.clone());
                                overlay.close();
                            })),
                            selected: ui::constant(false),
                            enabled: ui::constant(true),
                        })
                    })
                    .collect();
                let body = if rows.is_empty() {
                    kit.empty_state("search_off", ui::constant("No layouts found".to_owned()))
                } else {
                    kit.group(ui::constant(rows))
                };
                list.add_child(&body);
                {
                    let width = list.width.clone();
                    body.width.bind(move || width.get());
                    let height = body.implicit_height.clone();
                    list.implicit_height.bind(move || height.get());
                    let height = body.implicit_height.clone();
                    list.height.bind(move || height.get());
                }
                *built.borrow_mut() = Some(body);
            });
        });
    }
    let close = {
        let overlay = context.overlay.clone();
        Rc::new(move || overlay.close()) as Rc<dyn Fn()>
    };
    context.overlay.dialog(
        "Add input source",
        content.item.clone(),
        vec![crate::frame::overlay::DialogButton {
            label: "Cancel".to_owned(),
            style: ButtonStyle::Text,
            on_click: close,
        }],
    );
    field.input.force_active_focus();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(layout: &str, variant: &str) -> (String, String) {
        (layout.to_owned(), variant.to_owned())
    }

    #[test]
    fn sources_move_within_the_list_and_stay_put_at_the_ends() {
        let sources = vec![pair("us", ""), pair("pl", ""), pair("de", "nodeadkeys")];
        assert_eq!(moved(&sources, 1, -1)[0], pair("pl", ""));
        assert_eq!(moved(&sources, 1, 1)[2], pair("pl", ""));
        assert_eq!(moved(&sources, 0, -1), sources);
        assert_eq!(moved(&sources, 2, 1), sources);
        assert_eq!(moved(&sources, 9, 1), sources);
    }

    #[test]
    fn the_last_source_cannot_be_removed() {
        let two = vec![pair("us", ""), pair("pl", "")];
        assert_eq!(removed(&two, 0), vec![pair("pl", "")]);
        assert_eq!(removed(&[pair("us", "")], 0), vec![pair("us", "")]);
        assert_eq!(removed(&two, 5), two);
    }

    #[test]
    fn a_source_is_added_once() {
        let one = vec![pair("us", "")];
        assert_eq!(added(&one, "pl", "").len(), 2);
        assert_eq!(added(&one, "us", ""), one);
        assert_eq!(added(&one, "us", "dvorak").len(), 2);
    }

    fn registry() -> Registry {
        xkb::parse(
            r#"<xkbConfigRegistry><layoutList>
            <layout><configItem><name>us</name><description>English (US)</description></configItem>
              <variantList>
                <variant><configItem><name>dvorak</name><description>English (Dvorak)</description></configItem></variant>
              </variantList></layout>
            <layout><configItem><name>pl</name><description>Polish</description></configItem>
              <variantList>
                <variant><configItem><name>dvorak</name><description>Polish (Dvorak)</description></configItem></variant>
              </variantList></layout>
            <layout><configItem><name>de</name><description>German</description></configItem></layout>
            </layoutList></xkbConfigRegistry>"#,
        )
    }

    #[test]
    fn the_picker_lists_layouts_alphabetically_and_variants_only_for_a_query() {
        let registry = registry();
        let all = picker_choices(&registry, "");
        let texts: Vec<&str> = all.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, ["English (US)", "German", "Polish"]);
        let dvorak = picker_choices(&registry, "dvorak");
        let pairs: Vec<(&str, &str)> = dvorak
            .iter()
            .map(|c| (c.layout.as_str(), c.variant.as_str()))
            .collect();
        assert_eq!(pairs, [("us", "dvorak"), ("pl", "dvorak")]);
        // Words in any order, by description or by name.
        assert_eq!(picker_choices(&registry, "polish dv").len(), 1);
        assert_eq!(
            picker_choices(&registry, "DE")
                .first()
                .map(|c| c.layout.as_str()),
            Some("de")
        );
        assert!(picker_choices(&registry, "klingon").is_empty());
    }

    #[test]
    fn the_usual_options_come_first_in_the_dropdown() {
        let registry = xkb::parse(
            r#"<xkbConfigRegistry><optionList><group><configItem><name>grp</name></configItem>
            <option><configItem><name>grp:switch</name><description>Right Alt (while pressed)</description></configItem></option>
            <option><configItem><name>grp:win_space_toggle</name><description>Win+Space</description></configItem></option>
            <option><configItem><name>grp:alt_shift_toggle</name><description>Alt+Shift</description></configItem></option>
            </group></optionList></xkbConfigRegistry>"#,
        );
        let (context_window, context) = crate::testing::context(800.0, 600.0);
        let (_, options) = option_group_value(&context, "grp", &registry);
        drop(context_window);
        let labels: Vec<&str> = options.iter().map(|option| option.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "None",
                "Alt+Shift",
                "Win+Space",
                "Right Alt (while pressed)"
            ]
        );
    }

    #[test]
    fn the_picker_is_limited() {
        let mut text = String::from("<xkbConfigRegistry><layoutList>");
        for n in 0..100 {
            text.push_str(&format!(
                "<layout><configItem><name>l{n}</name><description>Layout {n}</description></configItem></layout>"
            ));
        }
        text.push_str("</layoutList></xkbConfigRegistry>");
        assert_eq!(picker_choices(&xkb::parse(&text), "").len(), PICKER_LIMIT);
    }

    #[test]
    fn the_page_places_the_keyboard_options_once_each() {
        let page = page();
        assert_eq!(page.id, "input/keyboard");
        let keys: Vec<String> = page
            .placed_keys()
            .iter()
            .map(|key| key.path().to_owned())
            .collect();
        for expected in [
            "input.kb_layout",
            "input.kb_variant",
            "input.kb_options",
            "input.repeat_delay",
            "input.repeat_rate",
            "input.numlock_by_default",
        ] {
            assert_eq!(
                keys.iter().filter(|key| key.as_str() == expected).count(),
                1,
                "{expected}: {keys:?}"
            );
        }
        // Every compositor option the page edits is declared by a binding or a mirror.
        assert_eq!(page.compositor_options().len(), 6);
    }
}
