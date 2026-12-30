// hyper-shell, no QML counterpart: the description of a designed page (docs/SETTINGS.md sections 4 and 5): sections of
// rows, each row a binding (a settings key, a compositor option or a page's own source) with its title, summary,
// control, conditions and read-only reason, written by the page modules as data and drawn by the frame.
//
// Owner: settings-core (the shared API every page builder codes against).

use std::rc::Rc;

use hypertk::{App, Memo};

use crate::compositor::{CompositorOption, CompositorSync};
use crate::controls::{Control, ControlKind, Unit};
use crate::data::{BoundValue, KeyRef, SchemaModel, Store};
use crate::frame::overlay::Overlay;
use crate::host::LocalDateTime;
use crate::services::Services;
use crate::style::Style;
use crate::theme::Theme;

/// Opens another page from a page (link rows, "Open" buttons of read-only reasons).
#[derive(Clone)]
pub struct Navigator {
    open: Rc<dyn Fn(&str)>,
}

impl Navigator {
    /// On the window's navigation.
    pub fn new(open: Rc<dyn Fn(&str)>) -> Navigator {
        Navigator { open }
    }

    /// Goes nowhere (tests without a window).
    pub fn inert() -> Navigator {
        Navigator {
            open: Rc::new(|_| {}),
        }
    }

    /// Opens a target (a category, page or row id, or a key path), pushing the current page on the history.
    pub fn open(&self, target: &str) {
        (self.open)(target);
    }
}

/// What pages, rows and controls are built with.
pub struct PageContext {
    /// The values of every key.
    pub store: Rc<Store>,
    /// The compositor helper (options, monitors, devices, requests).
    pub compositor: Rc<CompositorSync>,
    /// The buses, the executor, programs and files.
    pub services: Rc<Services>,
    /// The colours.
    pub theme: Rc<Theme>,
    /// DMS's sizes, the fonts, dp.
    pub style: Rc<Style>,
    /// Dialogs, menus, the snackbar.
    pub overlay: Rc<Overlay>,
    /// Other pages.
    pub navigator: Navigator,
    /// The shell's application (`None` in headless tests).
    pub app: Option<App>,
    /// The shell's clock.
    pub clock: Memo<LocalDateTime>,
}

/// Whether a page or row can work now, and why not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Availability {
    /// It works.
    Available,
    /// It cannot: the reason in plain words ("No Wi-Fi adapter was found").
    Unavailable(String),
}

/// A page's or a row's availability, followed (a service appearing makes it available).
pub type AvailabilityFn = fn(&Rc<PageContext>) -> Memo<Availability>;

/// Where a page is listed on its category's hub (docs/SETTINGS.md section 4.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HubGroup {
    /// The hub's first group.
    Main,
    /// A card of its own with this title (Desktop's "Session").
    Named(&'static str),
    /// The card "More".
    More,
}

/// A condition on keys the store knows (rows shown or enabled only while it holds), as the earlier build's.
#[derive(Clone, Debug, PartialEq)]
pub enum Condition {
    /// The `b` key is true.
    True(KeyRef),
    /// The `b` key is false.
    False(KeyRef),
    /// The key's value is a string equal to the text, or its GVariant text equals it.
    Equals(KeyRef, &'static str),
    /// The negation of [`Condition::Equals`].
    NotEquals(KeyRef, &'static str),
    /// Every condition holds.
    All(Vec<Condition>),
    /// Any condition holds.
    Any(Vec<Condition>),
}

/// A page's own value for a row (a service property, a file): made when the row is built; `None` hides the row.
pub type SourceFn = fn(&Rc<PageContext>) -> Option<BoundValue>;
/// A page's own control (a custom widget in the page builder's directory).
pub type CustomBuild = fn(&Rc<PageContext>, &RowSpec) -> Rc<dyn Control>;
/// What an action row does when its button is pressed (after the confirmation, when it has one).
pub type ActionFn = fn(&Rc<PageContext>);
/// The text of an info row, followed.
pub type InfoFn = fn(&Rc<PageContext>) -> Memo<String>;
/// Whether a row or a section shows, followed: a condition of a service or the hardware (a battery, a touchpad, a
/// stereo output) that a store key cannot express. Made when the row or section is built.
pub type ShownFn = fn(&Rc<PageContext>) -> Memo<bool>;

/// What a row's control edits.
#[derive(Clone, Debug)]
pub enum Binding {
    /// A key of the model (a setting of `hyper-shell.lua`, `hyperwm.lua` or `hyperde.lua`, or a state key).
    Key(KeyRef),
    /// A compositor option (docs/SETTINGS.md section 8.1).
    Compositor(&'static CompositorOption),
    /// A page's own value.
    Source(SourceFn),
    /// Nothing (links, notes, info, actions, custom rows that read the store themselves).
    None,
}

/// What a row is.
#[derive(Clone, Debug)]
pub enum RowKind {
    /// A control on the binding (automatic or given).
    Value,
    /// A page's own control.
    Custom(CustomBuild),
    /// A navigation row (DMS `SettingsNavRow` / `SettingsLinkRow`) to a category, page or row id.
    Link(&'static str),
    /// A read-only value (DMS row with a trailing text).
    Info(InfoFn),
    /// A static note (DMS `SettingsNoteRow`).
    Note(&'static str),
    /// A button that runs `run`, after a confirmation dialog when `confirm` is given (its text).
    Action {
        label: &'static str,
        confirm: Option<&'static str>,
        run: ActionFn,
    },
}

/// How a value row's control is chosen.
#[derive(Clone, Debug, PartialEq)]
pub enum ControlSpec {
    /// `controls::control_for(info)` with the row's unit and labels.
    Auto,
    /// This kind.
    Kind(ControlKind),
}

/// One row (docs/SETTINGS.md section 5).
#[derive(Clone, Debug)]
pub struct RowSpec {
    /// The id: the bound key's path, else the row's own id (`network/wifi/networks`). Unique within the page; the
    /// search and the IPC name rows by it.
    pub id: String,
    /// The title (sentence case, our own words).
    pub title: &'static str,
    /// The hint under the title.
    pub summary: Option<&'static str>,
    /// A leading icon (Material Symbols name).
    pub icon: Option<&'static str>,
    /// What the control edits.
    pub binding: Binding,
    /// What the row is.
    pub kind: RowKind,
    /// Further keys the row places (a custom row's keys); counted by the placement and searched by.
    pub keys: Vec<KeyRef>,
    /// The control of a value row.
    pub control: ControlSpec,
    /// The unit of an automatic number control.
    pub unit: Unit,
    /// Labels of an automatic choice: (nick, label).
    pub labels: Vec<(&'static str, &'static str)>,
    /// Shown only while this holds.
    pub visible_when: Option<Condition>,
    /// Shown only while this service condition holds (besides `visible_when`).
    pub shown_if: Option<ShownFn>,
    /// Enabled only while this holds.
    pub enabled_when: Option<Condition>,
    /// Always read-only, with this reason shown under the row (DMS `SettingsControlledBy`).
    pub read_only: Option<&'static str>,
    /// Read-only while unavailable, with the availability's reason.
    pub available: Option<AvailabilityFn>,
    /// A page the read-only reason's button opens.
    pub opens: Option<&'static str>,
    /// Further search words.
    pub keywords: &'static [&'static str],
    /// A secret (passwords): never in the layout report or logs.
    pub secret: bool,
}

impl RowSpec {
    fn base(id: String, title: &'static str, binding: Binding, kind: RowKind) -> RowSpec {
        RowSpec {
            id,
            title,
            summary: None,
            icon: None,
            binding,
            kind,
            keys: Vec::new(),
            control: ControlSpec::Auto,
            unit: Unit::None,
            labels: Vec::new(),
            visible_when: None,
            shown_if: None,
            enabled_when: None,
            read_only: None,
            available: None,
            opens: None,
            keywords: &[],
            secret: false,
        }
    }

    /// A row of the key `path` of the model with an automatic control.
    pub fn key(path: &'static str, title: &'static str) -> RowSpec {
        RowSpec::base(
            path.to_owned(),
            title,
            Binding::Key(KeyRef::new(path)),
            RowKind::Value,
        )
    }

    /// A row of a compositor option (id: its key's id) with an automatic control.
    pub fn compositor(option: &'static CompositorOption, title: &'static str) -> RowSpec {
        RowSpec::base(
            option.key.to_owned(),
            title,
            Binding::Compositor(option),
            RowKind::Value,
        )
    }

    /// A row of a page's own value.
    pub fn source(id: &'static str, title: &'static str, make: SourceFn) -> RowSpec {
        RowSpec::base(id.to_owned(), title, Binding::Source(make), RowKind::Value)
    }

    /// A custom row: its id, title, the keys it edits (placed and searched by; possibly none) and its builder.
    pub fn custom(
        id: &'static str,
        title: &'static str,
        keys: &[&'static str],
        build: CustomBuild,
    ) -> RowSpec {
        let mut row = RowSpec::base(id.to_owned(), title, Binding::None, RowKind::Custom(build));
        row.keys = keys.iter().map(|path| KeyRef::new(path)).collect();
        row
    }

    /// A navigation row to a category, page or row id.
    pub fn link(id: &'static str, title: &'static str, target: &'static str) -> RowSpec {
        RowSpec::base(id.to_owned(), title, Binding::None, RowKind::Link(target))
    }

    /// A read-only value row.
    pub fn info(id: &'static str, title: &'static str, value: InfoFn) -> RowSpec {
        RowSpec::base(id.to_owned(), title, Binding::None, RowKind::Info(value))
    }

    /// A static note.
    pub fn note(id: &'static str, text: &'static str) -> RowSpec {
        RowSpec::base(id.to_owned(), "", Binding::None, RowKind::Note(text))
    }

    /// An action row: a button with `label` that runs `run`.
    pub fn action(
        id: &'static str,
        title: &'static str,
        label: &'static str,
        run: ActionFn,
    ) -> RowSpec {
        RowSpec::base(
            id.to_owned(),
            title,
            Binding::None,
            RowKind::Action {
                label,
                confirm: None,
                run,
            },
        )
    }

    /// The hint under the title.
    pub fn summary(mut self, summary: &'static str) -> RowSpec {
        self.summary = Some(summary);
        self
    }

    /// A leading icon.
    pub fn icon(mut self, icon: &'static str) -> RowSpec {
        self.icon = Some(icon);
        self
    }

    /// An explicit control.
    pub fn control(mut self, kind: ControlKind) -> RowSpec {
        self.control = ControlSpec::Kind(kind);
        self
    }

    /// The unit of an automatic number control.
    pub fn unit(mut self, unit: Unit) -> RowSpec {
        self.unit = unit;
        self
    }

    /// Labels of an automatic choice.
    pub fn labels(mut self, labels: &[(&'static str, &'static str)]) -> RowSpec {
        self.labels = labels.to_vec();
        self
    }

    /// Shown only while the condition holds.
    pub fn visible_when(mut self, condition: Condition) -> RowSpec {
        self.visible_when = Some(condition);
        self
    }

    /// Shown only while the service condition `shown` gives holds (a battery, a touchpad, a stereo output).
    pub fn shown_if(mut self, shown: ShownFn) -> RowSpec {
        self.shown_if = Some(shown);
        self
    }

    /// Enabled only while the condition holds.
    pub fn enabled_when(mut self, condition: Condition) -> RowSpec {
        self.enabled_when = Some(condition);
        self
    }

    /// Always read-only, with the reason (in plain words: what is missing and why).
    pub fn read_only(mut self, reason: &'static str) -> RowSpec {
        self.read_only = Some(reason);
        self
    }

    /// Read-only while unavailable.
    pub fn available(mut self, available: AvailabilityFn) -> RowSpec {
        self.available = Some(available);
        self
    }

    /// The page the read-only reason's button opens.
    pub fn opens(mut self, target: &'static str) -> RowSpec {
        self.opens = Some(target);
        self
    }

    /// Further search words.
    pub fn keywords(mut self, keywords: &'static [&'static str]) -> RowSpec {
        self.keywords = keywords;
        self
    }

    /// Further keys the row places.
    pub fn also_places(mut self, keys: &[&'static str]) -> RowSpec {
        self.keys.extend(keys.iter().map(|path| KeyRef::new(path)));
        self
    }

    /// An action row's confirmation text.
    pub fn confirm(mut self, text: &'static str) -> RowSpec {
        if let RowKind::Action { confirm, .. } = &mut self.kind {
            *confirm = Some(text);
        }
        self
    }

    /// A secret.
    pub fn secret(mut self) -> RowSpec {
        self.secret = true;
        self
    }

    /// Every key the row places: its binding's key (a compositor option's key too) and [`RowSpec::keys`]
    /// (docs/SETTINGS.md section 7.5).
    pub fn placed_keys(&self) -> Vec<KeyRef> {
        let mut keys = Vec::new();
        match &self.binding {
            Binding::Key(key) => keys.push(key.clone()),
            Binding::Compositor(option) => keys.push(option.key_ref()),
            Binding::Source(_) | Binding::None => {}
        }
        keys.extend(self.keys.iter().cloned());
        keys
    }

    /// The compositor options the row edits (its binding, and the options among the keys it places).
    pub fn compositor_options(&self) -> Vec<&'static CompositorOption> {
        let mut options = Vec::new();
        if let Binding::Compositor(option) = &self.binding {
            options.push(*option);
        }
        for key in &self.keys {
            if let Some(option) = crate::pages::devices::options::ALL
                .iter()
                .find(|option| option.key == key.path())
            {
                options.push(*option);
            }
        }
        options
    }
}

/// A group of rows under an optional title (DMS `SettingsCard`).
#[derive(Clone, Debug)]
pub struct SectionSpec {
    /// The card's title (DMS `SettingsSectionLabel`).
    pub title: Option<&'static str>,
    /// The rows, drawn as one group.
    pub rows: Vec<RowSpec>,
    /// A note under the group.
    pub footer: Option<&'static str>,
    /// Whether the card collapses (DMS's collapsible cards).
    pub collapsible: bool,
    /// DMS's `SettingsToggleCard`: the first row (a toggle) is the card's header and the other rows show under it
    /// only while it is on.
    pub toggle_card: bool,
    /// Shown only while this holds.
    pub visible_when: Option<Condition>,
    /// Shown only while this service condition holds (besides `visible_when`).
    pub shown_if: Option<ShownFn>,
}

impl SectionSpec {
    /// A titled section.
    pub fn new(title: &'static str, rows: Vec<RowSpec>) -> SectionSpec {
        SectionSpec {
            title: Some(title),
            rows,
            footer: None,
            collapsible: false,
            toggle_card: false,
            visible_when: None,
            shown_if: None,
        }
    }

    /// A section without a title.
    pub fn untitled(rows: Vec<RowSpec>) -> SectionSpec {
        SectionSpec {
            title: None,
            ..SectionSpec::new("", rows)
        }
    }

    /// A note under the group.
    pub fn footer(mut self, footer: &'static str) -> SectionSpec {
        self.footer = Some(footer);
        self
    }

    /// A collapsible card.
    pub fn collapsible(mut self) -> SectionSpec {
        self.collapsible = true;
        self
    }

    /// A toggle card (DMS `SettingsToggleCard`, docs/SETTINGS.md section 6.1): the first row, a toggle, heads the
    /// card; the other rows are its expanding content, indented under the header's icon and shown only while the
    /// toggle is on (the card grows and shrinks over 350 ms).
    pub fn toggle_card(mut self) -> SectionSpec {
        self.toggle_card = true;
        self
    }

    /// Shown only while the condition holds.
    pub fn visible_when(mut self, condition: Condition) -> SectionSpec {
        self.visible_when = Some(condition);
        self
    }

    /// Shown only while the service condition `shown` gives holds (a battery, a touchpad).
    pub fn shown_if(mut self, shown: ShownFn) -> SectionSpec {
        self.shown_if = Some(shown);
        self
    }
}

/// A designed page (docs/SETTINGS.md section 4).
#[derive(Clone, Debug)]
pub struct PageSpec {
    /// The id (`network/wifi`; a single-page category's page has the category's id).
    pub id: &'static str,
    /// The category id (`registry::CATEGORIES`).
    pub category: &'static str,
    /// The title (the page header, the hub's row).
    pub title: &'static str,
    /// The icon (Material Symbols name).
    pub icon: &'static str,
    /// The hub row's hint ("Networks, saved networks").
    pub hint: &'static str,
    /// Further search words.
    pub keywords: &'static [&'static str],
    /// Where the hub lists it.
    pub hub_group: HubGroup,
    /// The sections in order.
    pub sections: Vec<SectionSpec>,
    /// The page's availability (unavailable: DMS's empty state with the reason).
    pub available: Option<AvailabilityFn>,
}

impl PageSpec {
    /// A page without sections, in the hub's main group.
    pub fn new(
        id: &'static str,
        category: &'static str,
        title: &'static str,
        icon: &'static str,
    ) -> PageSpec {
        PageSpec {
            id,
            category,
            title,
            icon,
            hint: "",
            keywords: &[],
            hub_group: HubGroup::Main,
            sections: Vec::new(),
            available: None,
        }
    }

    /// The hub row's hint.
    pub fn hint(mut self, hint: &'static str) -> PageSpec {
        self.hint = hint;
        self
    }

    /// Further search words.
    pub fn keywords(mut self, keywords: &'static [&'static str]) -> PageSpec {
        self.keywords = keywords;
        self
    }

    /// Where the hub lists it.
    pub fn hub_group(mut self, group: HubGroup) -> PageSpec {
        self.hub_group = group;
        self
    }

    /// Appends a section.
    pub fn section(mut self, section: SectionSpec) -> PageSpec {
        self.sections.push(section);
        self
    }

    /// The page's availability.
    pub fn available(mut self, available: AvailabilityFn) -> PageSpec {
        self.available = Some(available);
        self
    }

    /// Every row in order.
    pub fn rows(&self) -> impl Iterator<Item = &RowSpec> + '_ {
        self.sections.iter().flat_map(|section| section.rows.iter())
    }

    /// A row by id.
    pub fn row(&self, id: &str) -> Option<&RowSpec> {
        self.rows().find(|row| row.id == id)
    }

    /// Every key its rows place.
    pub fn placed_keys(&self) -> Vec<KeyRef> {
        self.rows().flat_map(RowSpec::placed_keys).collect()
    }

    /// Every compositor option its rows edit.
    pub fn compositor_options(&self) -> Vec<&'static CompositorOption> {
        self.rows().flat_map(RowSpec::compositor_options).collect()
    }

    /// Whether the page shows with this model (docs/SETTINGS.md section 4.5: at least one row builds).
    pub fn shows_in(&self, model: &SchemaModel) -> bool {
        self.rows().any(|row| row_builds(row, model))
    }
}

/// Whether a row is built with this model: a key row when its key is in the model, every other kind always
/// (compositor rows have built-in descriptors; custom rows need every key they place).
pub fn row_builds(row: &RowSpec, model: &SchemaModel) -> bool {
    match (&row.binding, &row.kind) {
        (Binding::Key(key), _) => model.key(key).is_some(),
        (_, RowKind::Custom(_)) => row.keys.iter().all(|key| key_known(key, model)),
        _ => true,
    }
}

/// Whether a key is in the model or has a built-in description (the compositor options of docs/SETTINGS.md section
/// 8.2 and HyperWM's list of monitor rules).
pub fn key_known(key: &KeyRef, model: &SchemaModel) -> bool {
    model.key(key).is_some()
        || key.path() == crate::compositor::MONITORS_KEY
        || crate::pages::devices::options::ALL
            .iter()
            .any(|option| option.key == key.path())
}

/// Whether a condition holds now (tracked: read inside a binding, it follows the keys).
pub fn holds(condition: &Condition, store: &Store) -> bool {
    let value = |key: &KeyRef| store.value(key).map(|value| value.get());
    let equals = |key: &KeyRef, text: &str| {
        value(key).is_some_and(|value| value.as_str() == Some(text) || value.print(false) == text)
    };
    match condition {
        Condition::True(key) => value(key).and_then(|v| v.as_bool()) == Some(true),
        Condition::False(key) => value(key).and_then(|v| v.as_bool()) == Some(false),
        Condition::Equals(key, text) => equals(key, text),
        Condition::NotEquals(key, text) => !equals(key, text),
        Condition::All(conditions) => conditions.iter().all(|c| holds(c, store)),
        Condition::Any(conditions) => conditions.iter().any(|c| holds(c, store)),
    }
}
