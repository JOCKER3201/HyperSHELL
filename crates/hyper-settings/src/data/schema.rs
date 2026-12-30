// hyper-shell, no QML counterpart: the schema model (docs/SETTINGS.md section 7): every key the application shows,
// built from the embedded catalogues (the settings specification's section 6.6): the shell's and GNOME's keys of
// `hyper-shell.lua` (hyper-shell-logic's catalogue), HyperWM's options and lists (hyperwm-config) and HyperDE's keys of
// `hyperde.lua` (a `CatalogueSource`), with key kinds and validation. Nothing is read from installed schemas.
//
// Owner: settings-core.

use std::borrow::Cow;
use std::collections::HashMap;

use hypertk::dconf::{Variant, VariantType};

use crate::data::catalogue::{self, CatalogueSource};
use crate::data::hyperwm;

/// The shell's family (its own keys of `hyper-shell.lua`, ids `/org/hyperde/shell/...`).
pub const SHELL_SCHEMA: &str = catalogue::SHELL_FAMILY;
/// HyperWM's family (`hyperwm.lua`, option-name ids).
pub const COMPOSITOR_SCHEMA: &str = hyperwm::HYPERWM_FAMILY;
/// GNOME's desktop keys, now keys of `hyper-shell.lua` (ids `/org/gnome/desktop/...`).
pub const GNOME_DESKTOP: &str = catalogue::GNOME_DESKTOP_FAMILY;
/// GNOME's system keys, now keys of `hyper-shell.lua` (ids `/system/...`).
pub const GNOME_SYSTEM: &str = catalogue::GNOME_SYSTEM_FAMILY;
/// HyperDE's keys (`hyperde.lua`).
pub const HYPERDE_SCHEMA: &str = catalogue::HYPERDE_FAMILY;
/// The families in the model's order.
pub const FAMILIES: [&str; 5] = [
    SHELL_SCHEMA,
    COMPOSITOR_SCHEMA,
    GNOME_DESKTOP,
    GNOME_SYSTEM,
    HYPERDE_SCHEMA,
];

/// A key by its id: unique across the model, and what the search, the IPC and the rows name it by. The shell's and
/// GNOME's keys keep their logical dconf-path ids (`/org/hyperde/shell/dark-mode`,
/// `/org/gnome/desktop/interface/gtk-theme`), which the shell's catalogue maps to `hyper-shell.lua` key paths;
/// HyperWM's are option names (`general.border_size`, `lists.monitors`); HyperDE's `hyperde:<path>`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct KeyRef(pub Cow<'static, str>);

impl KeyRef {
    /// A key path known at compile time (the designed pages).
    pub const fn new(path: &'static str) -> KeyRef {
        KeyRef(Cow::Borrowed(path))
    }

    /// A key path made at run time (the Advanced page, the IPC).
    pub fn owned(path: String) -> KeyRef {
        KeyRef(Cow::Owned(path))
    }

    /// The full path.
    pub fn path(&self) -> &str {
        &self.0
    }

    /// The directory (the schema's path, ending in `/`).
    pub fn dir(&self) -> &str {
        let path = self.path();
        match path.rfind('/') {
            Some(at) => &path[..=at],
            None => "",
        }
    }

    /// The key name (after the last `/`).
    pub fn name(&self) -> &str {
        let path = self.path();
        match path.rfind('/') {
            Some(at) => &path[at + 1..],
            None => path,
        }
    }
}

/// How a colour is stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorEncoding {
    /// An integer `0xAARRGGBB` (HyperWM's `Type: color`, type `x`; `-1` means unset where the key allows it).
    Argb,
    /// A string `#rrggbb` (the shell's `seed-color`).
    Hex,
}

/// A field of a HyperWM list entry (an `aa{sv}` key's `Field <name> (<type>, default <value> | required): <text>`
/// description lines).
#[derive(Clone, Debug, PartialEq)]
pub struct FieldInfo {
    /// The field name (the dictionary key HyperWM reads).
    pub name: String,
    /// Its GVariant type.
    pub value_type: VariantType,
    /// The default (parsed with the type); `None` for a required field.
    pub default: Option<Variant>,
    /// The text after the colon.
    pub description: String,
}

/// What a key holds, as the controls see it (section 5.3).
#[derive(Clone, Debug, PartialEq)]
pub enum KeyKind {
    /// `b`.
    Bool,
    /// `y n q i u x t`: the range's bounds, else the type's.
    Integer { min: i128, max: i128, ranged: bool },
    /// `d`: the range's bounds, else `f64::MIN`/`f64::MAX`.
    Double { min: f64, max: f64, ranged: bool },
    /// An enum key, or `s` with `<choices>`: the nicks in definition order.
    Enum { nicks: Vec<String> },
    /// A flags key (`as`): the nicks in definition order.
    Flags { nicks: Vec<String> },
    /// `s` (also `o`, `g`).
    String,
    /// `as` without flags.
    StringList,
    /// A colour (section 5.3).
    Color(ColorEncoding),
    /// HyperWM's `(axd)` `Type: gradient`: colours `0xAARRGGBB` and an angle in degrees.
    Gradient,
    /// HyperWM's `(xxxx)` `Type: css-gap`: top, right, bottom, left.
    Gaps,
    /// HyperWM's `(dd)` `Type: vec2`, with its `Vector range` when given.
    Vec2 {
        min: Option<(f64, f64)>,
        max: Option<(f64, f64)>,
    },
    /// HyperWM's lists: `aa{sv}` with `Field` lines.
    DictList { fields: Vec<FieldInfo> },
    /// Anything else: edited as GVariant text.
    Other,
}

/// One key of the model.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyInfo {
    /// The full path.
    pub key: KeyRef,
    /// The schema id.
    pub schema_id: String,
    /// The key name.
    pub name: String,
    /// The type (enum keys: `s`, flags keys: `as`).
    pub value_type: VariantType,
    /// The default.
    pub default: Variant,
    /// The summary from the XML ('' when no XML text was found).
    pub summary: String,
    /// The description from the XML ('' when none).
    pub description: String,
    /// `<range>`.
    pub range: Option<(Variant, Variant)>,
    /// `<choices>` or the enum's / flags' nicks.
    pub choices: Vec<String>,
    /// The kind (from the type, range, choices and the description's hints).
    pub kind: KeyKind,
    /// The key's position in its schema's XML (keys without XML text: after those, by name).
    pub order: usize,
}

/// The bounds of an integer type.
pub(crate) fn integer_bounds(value_type: &str) -> (i128, i128) {
    match value_type {
        "y" => (0, i128::from(u8::MAX)),
        "n" => (i128::from(i16::MIN), i128::from(i16::MAX)),
        "q" => (0, i128::from(u16::MAX)),
        "i" | "h" => (i128::from(i32::MIN), i128::from(i32::MAX)),
        "u" => (0, i128::from(u32::MAX)),
        "x" => (i128::from(i64::MIN), i128::from(i64::MAX)),
        "t" => (0, i128::from(u64::MAX)),
        _ => (0, 0),
    }
}

/// An integer value as `i128` (any integer type).
pub(crate) fn integer_of(value: &Variant) -> Option<i128> {
    match *value {
        Variant::Byte(x) => Some(x.into()),
        Variant::Int16(x) => Some(x.into()),
        Variant::Uint16(x) => Some(x.into()),
        Variant::Int32(x) | Variant::Handle(x) => Some(x.into()),
        Variant::Uint32(x) => Some(x.into()),
        Variant::Int64(x) => Some(x.into()),
        Variant::Uint64(x) => Some(x.into()),
        _ => None,
    }
}

impl KeyInfo {
    /// Whether `value` may be written: its type is the key's, inside the range, a choice (enum, `<choices>`), every
    /// flag a nick. The error is a sentence for the snackbar (`"5000 is above the maximum 1000"`).
    pub fn validate(&self, value: &Variant) -> Result<(), String> {
        if value.variant_type() != self.value_type {
            return Err(format!("expected a value of type {}", self.value_type));
        }
        if let Some((min, max)) = &self.range {
            let printed = || self.print(value);
            if let (Some(v), Some(lo), Some(hi)) =
                (integer_of(value), integer_of(min), integer_of(max))
            {
                if v < lo {
                    return Err(format!(
                        "{} is below the minimum {}",
                        printed(),
                        self.print(min)
                    ));
                }
                if v > hi {
                    return Err(format!(
                        "{} is above the maximum {}",
                        printed(),
                        self.print(max)
                    ));
                }
            } else if let (Some(v), Some(lo), Some(hi)) =
                (value.as_f64(), min.as_f64(), max.as_f64())
            {
                if v < lo {
                    return Err(format!(
                        "{} is below the minimum {}",
                        printed(),
                        self.print(min)
                    ));
                }
                if v > hi {
                    return Err(format!(
                        "{} is above the maximum {}",
                        printed(),
                        self.print(max)
                    ));
                }
            }
        }
        if !self.choices.is_empty() {
            match &self.kind {
                KeyKind::Flags { nicks } => {
                    let flags = value.as_strv().unwrap_or_default();
                    if flags
                        .iter()
                        .any(|flag| !nicks.iter().any(|nick| nick == flag))
                    {
                        return Err(format!("{} is not one of the choices", self.print(value)));
                    }
                }
                _ => {
                    if let Some(text) = value.as_str()
                        && !self.choices.iter().any(|choice| choice == text)
                    {
                        return Err(format!("{} is not one of the choices", self.print(value)));
                    }
                }
            }
        }
        Ok(())
    }

    /// GVariant text → value of the key's type (`Variant::parse` with the type), then [`KeyInfo::validate`].
    pub fn parse_text(&self, text: &str) -> Result<Variant, String> {
        let value =
            Variant::parse(text, Some(&self.value_type)).map_err(|error| error.message.clone())?;
        self.validate(&value)?;
        Ok(value)
    }

    /// A value's GVariant text (`Variant::print(false)`), as `gsettings get` prints it.
    pub fn print(&self, value: &Variant) -> String {
        value.print(false)
    }
}

/// Whether a text is `#rrggbb`.
pub(crate) fn is_hex_color(text: &str) -> bool {
    text.len() == 7
        && text.starts_with('#')
        && text[1..].bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// A schema of the model: a group of keys (a dconf directory of the shell's and GNOME's keys, a section of HyperWM's
/// options, HyperWM's lists, a section of HyperDE's keys).
#[derive(Clone, Debug, PartialEq)]
pub struct SchemaInfo {
    /// The id (`org.hyperde.shell.idle`, `org.hyperde.hyperwm.decoration.blur`).
    pub id: String,
    /// What the keys' ids start with (`/org/hyperde/shell/idle/`, `decoration.blur.`), the Advanced page's hint.
    pub path: String,
    /// The family it belongs to ([`FAMILIES`]).
    pub root: String,
    /// Its keys in catalogue order.
    pub keys: Vec<KeyInfo>,
}

/// A relocatable schema: keys bound at a path a page gives (`Store::value_at`), one application's notification
/// settings.
#[derive(Clone, Debug, PartialEq)]
pub struct RelocatableInfo {
    /// The id (`org.gnome.desktop.notifications.application`).
    pub id: String,
    /// The family it belongs to ([`FAMILIES`]).
    pub family: String,
    /// Its keys; their `KeyInfo::key` ids are relative (the key name only).
    pub keys: Vec<KeyInfo>,
}

/// The keys the application shows (section 5), from the embedded catalogues.
#[derive(Debug, Default)]
pub struct SchemaModel {
    /// The schemas: family by family in [`FAMILIES`] order, each in the order its first key has in its catalogue.
    schemas: Vec<SchemaInfo>,
    /// Key id → (schema index, key index).
    by_path: HashMap<String, (usize, usize)>,
    /// The relocatable schemas, by id.
    relocatable: Vec<RelocatableInfo>,
}

impl SchemaModel {
    /// The model of the data programs' catalogues and, when `with_hyperwm`, HyperWM's options and lists.
    pub fn from_catalogues(sources: &[&dyn CatalogueSource], with_hyperwm: bool) -> SchemaModel {
        let mut grouped: Vec<(String, String, KeyInfo)> = Vec::new();
        for source in sources {
            grouped.extend(catalogue::keys_of(*source));
        }
        if with_hyperwm {
            grouped.extend(
                hyperwm::key_infos()
                    .into_iter()
                    .map(|(schema, info)| (schema, COMPOSITOR_SCHEMA.to_owned(), info)),
            );
        }
        let mut model = SchemaModel::default();
        for family in FAMILIES {
            for (schema, key_family, info) in &grouped {
                if key_family != family {
                    continue;
                }
                let index = match model.schemas.iter().position(|s| &s.id == schema) {
                    Some(index) => index,
                    None => {
                        model.schemas.push(SchemaInfo {
                            id: schema.clone(),
                            path: prefix_of(info),
                            root: family.to_owned(),
                            keys: Vec::new(),
                        });
                        model.schemas.len() - 1
                    }
                };
                let keys = &mut model.schemas[index].keys;
                model
                    .by_path
                    .insert(info.key.path().to_owned(), (index, keys.len()));
                keys.push(info.clone());
            }
        }
        if sources
            .iter()
            .any(|source| source.data_api().program == hypertk::luaconf::paths::Program::HyperShell)
        {
            model.relocatable.push(RelocatableInfo {
                id: catalogue::NOTIFICATION_APP_SCHEMA.to_owned(),
                family: GNOME_DESKTOP.to_owned(),
                keys: catalogue::notification_app_keys(),
            });
        }
        model
    }

    /// The application's model: the shell's catalogue (with GNOME's keys), HyperWM's options and lists, and HyperDE's
    /// catalogue when one is given.
    pub fn embedded(hyperde: Option<&dyn CatalogueSource>) -> SchemaModel {
        let shell = catalogue::ShellCatalogue;
        let mut sources: Vec<&dyn CatalogueSource> = vec![&shell];
        sources.extend(hyperde);
        SchemaModel::from_catalogues(&sources, true)
    }

    /// The application's model with every catalogue: the shell's (with GNOME's keys), HyperWM's and HyperDE's.
    pub fn application() -> SchemaModel {
        SchemaModel::embedded(Some(&crate::data::hyperde::HyperdeCatalogue))
    }

    /// No keys.
    pub fn empty() -> SchemaModel {
        SchemaModel::default()
    }

    /// Every schema, in the model's order.
    pub fn schemas(&self) -> &[SchemaInfo] {
        &self.schemas
    }

    /// A schema by id.
    pub fn schema(&self, id: &str) -> Option<&SchemaInfo> {
        self.schemas.iter().find(|schema| schema.id == id)
    }

    /// A key by id.
    pub fn key(&self, key: &KeyRef) -> Option<&KeyInfo> {
        let (schema, index) = *self.by_path.get(key.path())?;
        self.schemas.get(schema)?.keys.get(index)
    }

    /// Every key, schema by schema in the model's order.
    pub fn keys(&self) -> impl Iterator<Item = &KeyInfo> + '_ {
        self.schemas.iter().flat_map(|schema| schema.keys.iter())
    }

    /// Whether the model has keys of a family (or a schema of that id).
    pub fn has_root(&self, root: &str) -> bool {
        self.schemas
            .iter()
            .any(|schema| schema.root == root || schema.id == root)
    }

    /// The schema of a key.
    pub fn schema_of(&self, key: &KeyRef) -> Option<&SchemaInfo> {
        let (schema, _) = *self.by_path.get(key.path())?;
        self.schemas.get(schema)
    }

    /// A relocatable schema by id.
    pub fn relocatable(&self, id: &str) -> Option<&RelocatableInfo> {
        self.relocatable.iter().find(|schema| schema.id == id)
    }

    /// Every relocatable schema, in model order.
    pub fn relocatable_schemas(&self) -> &[RelocatableInfo] {
        &self.relocatable
    }

    /// The family of a key ([`FAMILIES`]); `None` when the key is not in the model.
    pub fn family_of(&self, key: &KeyRef) -> Option<&str> {
        self.schema_of(key).map(|schema| schema.root.as_str())
    }
}

/// What the ids of a key's schema start with: the directory of a dconf-path id, else the id up to its last `.`
/// (with the `.`).
fn prefix_of(info: &KeyInfo) -> String {
    let id = info.key.path();
    if id.starts_with('/') {
        return info.key.dir().to_owned();
    }
    match id.rfind(['.', ':']) {
        Some(at) => id[..=at].to_owned(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    fn key<'a>(model: &'a SchemaModel, path: &str) -> &'a KeyInfo {
        model
            .key(&KeyRef::owned(path.to_owned()))
            .unwrap_or_else(|| panic!("{path} is in the model"))
    }

    #[test]
    fn key_refs_split_into_directory_and_name() {
        let key = KeyRef::new("/org/hyperde/shell/idle/dim-ac");
        assert_eq!(key.dir(), "/org/hyperde/shell/idle/");
        assert_eq!(key.name(), "dim-ac");
        assert_eq!(key.path(), "/org/hyperde/shell/idle/dim-ac");
    }

    #[test]
    fn the_embedded_catalogues_build_the_model_family_by_family() {
        let model = testing::model();
        let families: Vec<&str> = {
            let mut seen: Vec<&str> = Vec::new();
            for schema in model.schemas() {
                if seen.last() != Some(&schema.root.as_str()) {
                    seen.push(&schema.root);
                }
            }
            seen
        };
        assert_eq!(
            families,
            [
                SHELL_SCHEMA,
                COMPOSITOR_SCHEMA,
                GNOME_DESKTOP,
                GNOME_SYSTEM,
                HYPERDE_SCHEMA
            ]
        );
        // Every key of the shell's catalogue but the per-application ones, every option and every list of HyperWM.
        let shell_keys = hyper_shell_logic::catalogue::catalogue()
            .keys()
            .filter(|desc| !desc.path.0.iter().any(|s| s == "*"))
            .count();
        let shown_shell = model
            .keys()
            .filter(|key| key.key.path().starts_with('/'))
            .count();
        assert_eq!(shown_shell, shell_keys);
        let hyperwm_keys = model
            .keys()
            .filter(|key| model.family_of(&key.key) == Some(COMPOSITOR_SCHEMA))
            .count();
        assert_eq!(
            hyperwm_keys,
            hyperwm::options().len() + hyperwm::lists().len()
        );
        // HyperDE's keys but the moved ones and the open `apps` map, and its services list.
        let hyperde_keys = hyperde_config::catalogue()
            .keys()
            .filter(|desc| {
                !desc.path.0.iter().any(|s| s == "*")
                    && !hyperde_config::MOVED_KEYS
                        .iter()
                        .any(|(name, _)| desc.path.to_string() == *name)
            })
            .count();
        let shown_hyperde = model
            .keys()
            .filter(|key| model.family_of(&key.key) == Some(HYPERDE_SCHEMA))
            .count();
        assert_eq!(shown_hyperde, hyperde_keys + 1);
        assert_eq!(model.schemas()[0].id, SHELL_SCHEMA);
        assert_eq!(model.schemas()[0].keys[0].name, "wallpaper");
        let general = model
            .schema("org.hyperde.hyperwm.general")
            .expect("general");
        assert_eq!(general.keys[0].name, "border_size");
        assert_eq!(general.path, "general.");
        assert!(model.has_root(SHELL_SCHEMA) && model.has_root(COMPOSITOR_SCHEMA));
        let border = KeyRef::new("general.border_size");
        assert_eq!(model.schema_of(&border).unwrap().id, general.id);
        assert!(
            model.keys().all(|key| !key.summary.is_empty()),
            "every key has a summary"
        );
        assert!(
            model
                .relocatable(catalogue::NOTIFICATION_APP_SCHEMA)
                .is_some()
        );
    }

    #[test]
    fn kinds_per_row_of_the_table() {
        let model = testing::model();
        assert_eq!(
            key(&model, "general.border_size").kind,
            KeyKind::Integer {
                min: 0,
                max: 20,
                ranged: true
            }
        );
        assert!(matches!(
            key(&model, "decoration.rounding_power").kind,
            KeyKind::Double { .. }
        ));
        assert_eq!(
            key(&model, "cursor.no_hardware_cursors").kind,
            KeyKind::Enum {
                nicks: vec!["Disabled".into(), "Enabled".into(), "Auto".into()]
            }
        );
        assert_eq!(
            key(&model, "general.col.active_border").kind,
            KeyKind::Gradient
        );
        assert_eq!(key(&model, "general.gaps_in").kind, KeyKind::Gaps);
        assert_eq!(
            key(&model, "decoration.shadow.offset").kind,
            KeyKind::Vec2 {
                min: Some((-250.0, -250.0)),
                max: Some((250.0, 250.0))
            }
        );
        match &key(&model, "lists.monitors").kind {
            KeyKind::DictList { fields } => {
                assert_eq!(fields[0].name, "output");
                assert_eq!(fields[0].default, None);
                let mode = fields.iter().find(|f| f.name == "mode").expect("mode");
                assert_eq!(mode.default, Some(Variant::String("preferred".into())));
            }
            other => panic!("monitors is {other:?}"),
        }
        assert_eq!(
            key(&model, "/org/hyperde/shell/seed-color").kind,
            KeyKind::Color(ColorEncoding::Hex)
        );
        assert_eq!(
            key(&model, "decoration.blur.acrylic.tint").kind,
            KeyKind::Color(ColorEncoding::Argb)
        );
        assert_eq!(
            key(&model, "/org/hyperde/shell/displays").kind,
            KeyKind::Other
        );
        assert_eq!(
            key(&model, "/org/hyperde/shell/dark-mode").kind,
            KeyKind::Bool
        );
        assert_eq!(
            key(&model, "/org/hyperde/shell/wallpaper").kind,
            KeyKind::String
        );
        assert_eq!(
            key(&model, "/org/hyperde/shell/pinned-apps").kind,
            KeyKind::StringList
        );
        // An unranged integer: the type's bounds.
        let unranged = model
            .keys()
            .find(|key| matches!(key.kind, KeyKind::Integer { ranged: false, .. }))
            .expect("an unranged integer key");
        let (min, max) = integer_bounds(unranged.value_type.as_str());
        assert_eq!(
            unranged.kind,
            KeyKind::Integer {
                min,
                max,
                ranged: false
            }
        );
    }

    #[test]
    fn validation_sentences() {
        let model = testing::model();
        let border = key(&model, "general.border_size");
        assert_eq!(border.validate(&Variant::Int64(5)), Ok(()));
        assert_eq!(
            border.validate(&Variant::Int64(25)),
            Err("25 is above the maximum 20".to_owned())
        );
        assert_eq!(
            border.validate(&Variant::Int64(-1)),
            Err("-1 is below the minimum 0".to_owned())
        );
        assert_eq!(
            border.validate(&Variant::Int32(5)),
            Err("expected a value of type x".to_owned())
        );
        let cursors = key(&model, "cursor.no_hardware_cursors");
        assert_eq!(cursors.validate(&Variant::String("Auto".into())), Ok(()));
        assert_eq!(
            cursors.validate(&Variant::String("maybe".into())),
            Err("'maybe' is not one of the choices".to_owned())
        );
        assert_eq!(border.parse_text("7"), Ok(Variant::Int64(7)));
        assert!(border.parse_text("seven").is_err());
        assert_eq!(border.print(&Variant::Int64(7)), "7");
    }
}
