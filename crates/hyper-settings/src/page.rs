// hyper-shell, no QML counterpart: the description of a designed page (docs/SETTINGS.md section 4): sections of rows,
// each row a key with its title, summary and control, written by the page modules as data and drawn by page_view.
//
// Owner: settings-core.

use std::rc::Rc;

use hypertk::App;
use hypertk::dconf::Variant;

use crate::controls::{Control, ControlKind, Unit};
use crate::overlay::Overlay;
use crate::schema::{KeyRef, SchemaModel};
use crate::store::Store;
use crate::style::Style;
use crate::theme::Theme;

/// The navigation group of a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PageGroup {
    /// The shell's settings (org.hyperde.shell): navigation header "Shell".
    Shell,
    /// The compositor's settings (org.hyperde.hyperwm): navigation header "Compositor".
    Compositor,
    /// The generated page with every key.
    Advanced,
}

/// What pages, rows and controls are built with.
pub struct PageContext {
    /// The values.
    pub store: Rc<Store>,
    /// The colours.
    pub theme: Rc<Theme>,
    /// Sizes, dp and fonts.
    pub style: Rc<Style>,
    /// Menus, dialogs, the snackbar.
    pub overlay: Rc<Overlay>,
    /// The application (`None` in headless tests): Hyprland's monitors, screens, desktop entries.
    pub app: Option<App>,
}

/// A condition on other keys (rows shown or enabled only when it holds; section 4.3).
#[allow(
    dead_code,
    reason = "contract API of docs/SETTINGS.md (the page modules may use it)"
)]
#[derive(Clone, Debug, PartialEq)]
pub enum Condition {
    /// The `b` key is true.
    True(KeyRef),
    /// The `b` key is false.
    False(KeyRef),
    /// The key's value is a string equal to the text, or its GVariant text (`KeyInfo::print`) equals it.
    Equals(KeyRef, &'static str),
    /// The negation of [`Condition::Equals`].
    NotEquals(KeyRef, &'static str),
    /// Every condition holds.
    All(Vec<Condition>),
    /// Any condition holds.
    Any(Vec<Condition>),
}

/// A custom control's builder (a page's own widget, in that page's module directory).
pub type CustomBuild = fn(&Rc<PageContext>, &RowSpec) -> Rc<dyn Control>;

/// How a row's control is chosen.
#[derive(Clone, Debug)]
pub enum ControlSpec {
    /// `controls::control_for(key)` with the row's unit and labels.
    Auto,
    /// This kind.
    Kind(ControlKind),
    /// A page's own control.
    Custom(CustomBuild),
}

/// One row (section 4.2).
#[derive(Clone, Debug)]
pub struct RowSpec {
    /// The row's id: its key's path, or for a custom row without a key its own id (`shell/display/screens`).
    pub id: String,
    /// The key it edits (`None`: a custom row that reads the store itself).
    pub key: Option<KeyRef>,
    /// Further keys the row edits (a custom row over several keys): counted as placed, searched by.
    pub extra_keys: Vec<KeyRef>,
    /// The title (body large).
    pub title: &'static str,
    /// The summary under it (body medium); `None`: none.
    pub summary: Option<&'static str>,
    /// The control.
    pub control: ControlSpec,
    /// The unit of an automatic number control.
    pub unit: Unit,
    /// Labels of an automatic choice or checklist: (nick, label); nicks not listed show the nick.
    pub labels: Vec<(&'static str, &'static str)>,
    /// Shown only while this holds.
    pub visible_when: Option<Condition>,
    /// Enabled only while this holds (else drawn disabled).
    pub enabled_when: Option<Condition>,
    /// Further search words (synonyms: "dpi" for display size).
    pub keywords: &'static [&'static str],
}

impl RowSpec {
    /// A row of the key at `path` with an automatic control.
    pub fn new(path: &'static str, title: &'static str) -> RowSpec {
        RowSpec {
            id: path.to_owned(),
            key: Some(KeyRef::new(path)),
            extra_keys: Vec::new(),
            title,
            summary: None,
            control: ControlSpec::Auto,
            unit: Unit::None,
            labels: Vec::new(),
            visible_when: None,
            enabled_when: None,
            keywords: &[],
        }
    }

    /// A custom row: its id, title, the keys it edits (the first is its `key`, the rest `extra_keys`; none allowed)
    /// and its builder.
    pub fn custom(
        id: &'static str,
        title: &'static str,
        keys: &[&'static str],
        build: CustomBuild,
    ) -> RowSpec {
        RowSpec {
            id: id.to_owned(),
            key: keys.first().map(|path| KeyRef::new(path)),
            extra_keys: keys.iter().skip(1).map(|path| KeyRef::new(path)).collect(),
            title,
            summary: None,
            control: ControlSpec::Custom(build),
            unit: Unit::None,
            labels: Vec::new(),
            visible_when: None,
            enabled_when: None,
            keywords: &[],
        }
    }

    /// With a summary.
    pub fn summary(mut self, summary: &'static str) -> RowSpec {
        self.summary = Some(summary);
        self
    }

    /// With an explicit control kind.
    pub fn control(mut self, kind: ControlKind) -> RowSpec {
        self.control = ControlSpec::Kind(kind);
        self
    }

    /// With a unit for the automatic number control.
    pub fn unit(mut self, unit: Unit) -> RowSpec {
        self.unit = unit;
        self
    }

    /// With labels for the automatic choice: (nick, label).
    pub fn labels(mut self, labels: &[(&'static str, &'static str)]) -> RowSpec {
        self.labels = labels.to_vec();
        self
    }

    /// Shown only while `condition` holds.
    pub fn visible_when(mut self, condition: Condition) -> RowSpec {
        self.visible_when = Some(condition);
        self
    }

    /// Enabled only while `condition` holds.
    pub fn enabled_when(mut self, condition: Condition) -> RowSpec {
        self.enabled_when = Some(condition);
        self
    }

    /// With search words.
    pub fn keywords(mut self, keywords: &'static [&'static str]) -> RowSpec {
        self.keywords = keywords;
        self
    }

    /// Every key of the row: `key`, then `extra_keys`.
    pub fn keys(&self) -> Vec<KeyRef> {
        self.key
            .iter()
            .chain(self.extra_keys.iter())
            .cloned()
            .collect()
    }
}

/// A section: a header and its rows in one group (section 4.2).
#[derive(Clone, Debug)]
pub struct SectionSpec {
    /// The header (`None`: the page's first section may go without).
    pub title: Option<&'static str>,
    /// A footer text under the group (body small, `onSurfaceVariant`).
    pub footer: Option<&'static str>,
    /// The rows in order.
    pub rows: Vec<RowSpec>,
}

impl SectionSpec {
    /// A section with a header.
    pub fn new(title: &'static str, rows: Vec<RowSpec>) -> SectionSpec {
        SectionSpec {
            title: Some(title),
            footer: None,
            rows,
        }
    }

    /// A section without a header.
    pub fn untitled(rows: Vec<RowSpec>) -> SectionSpec {
        SectionSpec {
            title: None,
            footer: None,
            rows,
        }
    }

    /// With a footer.
    pub fn footer(mut self, footer: &'static str) -> SectionSpec {
        self.footer = Some(footer);
        self
    }
}

/// A designed page (section 4.1).
#[derive(Clone, Debug)]
pub struct PageSpec {
    /// The id: `shell/<name>` or `compositor/<name>` (section 4.4), used by the command line and the IPC.
    pub id: &'static str,
    /// The navigation group.
    pub group: PageGroup,
    /// The title (navigation item and top app bar).
    pub title: &'static str,
    /// The navigation item's second line (what is on the page: "Blur, shadows, opacity").
    pub summary: &'static str,
    /// The icon: a Material Symbols Rounded name (`wallpaper`, `keyboard`, `mouse`).
    pub icon: &'static str,
    /// Further search words of the page.
    pub keywords: &'static [&'static str],
    /// The sections.
    pub sections: Vec<SectionSpec>,
}

impl PageSpec {
    /// Every key the page places (rows' `keys`), in page order.
    pub fn keys(&self) -> Vec<KeyRef> {
        self.sections
            .iter()
            .flat_map(|section| section.rows.iter())
            .flat_map(RowSpec::keys)
            .collect()
    }

    /// The row with this id.
    #[allow(
        dead_code,
        reason = "contract API of docs/SETTINGS.md (the page modules may use it)"
    )]
    pub fn row(&self, id: &str) -> Option<&RowSpec> {
        self.sections
            .iter()
            .flat_map(|section| section.rows.iter())
            .find(|row| row.id == id)
    }

    /// Whether the page shows with this model: at least one row whose key (or, for a custom row, any of its keys, or
    /// none) is in the model (section 4.5).
    pub fn shows_in(&self, model: &SchemaModel) -> bool {
        self.sections
            .iter()
            .flat_map(|section| section.rows.iter())
            .any(|row| row_builds(row, model))
    }
}

/// Whether a row is built with this model (section 4.5): every key of the row is in the model (a custom row without
/// keys always is).
pub fn row_builds(row: &RowSpec, model: &SchemaModel) -> bool {
    row.keys().iter().all(|key| model.key(key).is_some())
}

/// Evaluates a condition on the store (tracked: a binding that calls it follows the keys). A key missing from the
/// model makes `True`, `False` and `Equals` false and `NotEquals` true.
pub fn holds(condition: &Condition, store: &Store) -> bool {
    match condition {
        Condition::True(key) => store
            .value(key)
            .is_some_and(|value| value.get().as_bool() == Some(true)),
        Condition::False(key) => store
            .value(key)
            .is_some_and(|value| value.get().as_bool() == Some(false)),
        Condition::Equals(key, text) => store
            .value(key)
            .is_some_and(|value| equals(&value.get(), text)),
        Condition::NotEquals(key, text) => !store
            .value(key)
            .is_some_and(|value| equals(&value.get(), text)),
        Condition::All(conditions) => conditions.iter().all(|c| holds(c, store)),
        Condition::Any(conditions) => conditions.iter().any(|c| holds(c, store)),
    }
}

/// A value equal to a condition's text: a string equal to it, or its GVariant text.
fn equals(value: &Variant, text: &str) -> bool {
    value.as_str() == Some(text) || value.print(false) == text
}

/// A string value as a `Variant` (for `ChoiceOption` values and conditions).
#[allow(
    dead_code,
    reason = "contract API of docs/SETTINGS.md (the page modules may use it)"
)]
pub fn string(value: &str) -> Variant {
    Variant::String(value.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    const BLUR: KeyRef = KeyRef::new("/org/hyperde/hyperwm/decoration/blur/enabled");
    const VARIANT: KeyRef = KeyRef::new("/org/hyperde/hyperwm/decoration/blur/variant");

    #[test]
    fn conditions_follow_the_store() {
        let store = testing::store();
        // decoration:blur:enabled defaults to true, the variant to kawase (the schema's defaults).
        assert!(holds(&Condition::True(BLUR), &store));
        assert!(!holds(&Condition::False(BLUR), &store));
        assert!(holds(&Condition::Equals(VARIANT, "kawase"), &store));
        assert!(holds(&Condition::Equals(VARIANT, "'kawase'"), &store));
        assert!(holds(&Condition::NotEquals(VARIANT, "frost"), &store));
        store.value(&VARIANT).unwrap().set(string("frost")).unwrap();
        assert!(holds(
            &Condition::Any(vec![
                Condition::Equals(VARIANT, "kawase"),
                Condition::Equals(VARIANT, "frost")
            ]),
            &store
        ));
        assert!(!holds(
            &Condition::All(vec![
                Condition::Equals(VARIANT, "frost"),
                Condition::False(BLUR)
            ]),
            &store
        ));
        // A key missing from the model.
        let missing = KeyRef::new("/org/hyperde/hyperwm/nope");
        assert!(!holds(&Condition::True(missing.clone()), &store));
        assert!(!holds(&Condition::Equals(missing.clone(), "x"), &store));
        assert!(holds(&Condition::NotEquals(missing, "x"), &store));
        assert!(holds(&Condition::All(Vec::new()), &store));
        assert!(!holds(&Condition::Any(Vec::new()), &store));
    }

    #[test]
    fn a_page_shows_while_one_of_its_rows_builds() {
        let model = testing::model();
        let page = |rows: Vec<RowSpec>| PageSpec {
            id: "compositor/test",
            group: PageGroup::Compositor,
            title: "Test",
            summary: "",
            icon: "settings",
            keywords: &[],
            sections: vec![SectionSpec::untitled(rows)],
        };
        assert!(
            page(vec![RowSpec::new(
                "/org/hyperde/hyperwm/decoration/blur/enabled",
                "Blur"
            )])
            .shows_in(&model)
        );
        assert!(!page(vec![RowSpec::new("/org/hyperde/hyperwm/nope", "No")]).shows_in(&model));
        assert!(!page(Vec::new()).shows_in(&model));
        let build: CustomBuild = |_, _| unreachable!();
        assert!(page(vec![RowSpec::custom("t/custom", "Custom", &[], build)]).shows_in(&model));
        assert!(
            !page(vec![RowSpec::custom(
                "t/custom",
                "Custom",
                &[
                    "/org/hyperde/hyperwm/decoration/blur/enabled",
                    "/org/hyperde/hyperwm/nope"
                ],
                build
            )])
            .shows_in(&model)
        );
    }
}
