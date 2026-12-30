// hyper-shell, no QML counterpart: the embedded catalogues of the data programs (docs/SETTINGS.md section 7; the
// settings specification's sections 4.2 and 6.1): `hyper-shell.lua` from hyper-shell-logic's catalogue and
// `hyperde.lua` behind [`CatalogueSource`], turned into the schema model's keys. A key's `KeyRef` id stays logical:
// the shell's and GNOME's keys keep their legacy ids (`/org/hyperde/shell/dark-mode`,
// `/org/gnome/desktop/interface/gtk-theme`), which the catalogue maps to Lua key paths.
//
// Owner: settings-core.

use std::rc::Rc;
use std::sync::Arc;

use hyper_shell_logic::catalogue as shell;
use hypertk::dconf::{Variant, VariantType};
use hypertk::luaconf::catalogue::{Apply, Catalogue, KeyDesc, Storage, ValueType};
use hypertk::luaconf::data::DataApi;
use hypertk::luaconf::paths::{Program, SessionMode};
use hypertk::luaconf::value::{KeyPath, Value};
use hypertk::settings::coerce_variant;

use crate::data::hyperwm_writer::EditableList;
use crate::data::schema::{
    ColorEncoding, KeyInfo, KeyKind, KeyRef, integer_bounds, integer_of, is_hex_color,
};

/// The family of the shell's own keys.
pub const SHELL_FAMILY: &str = "org.hyperde.shell";
/// The family of GNOME's desktop keys (now keys of `hyper-shell.lua`).
pub const GNOME_DESKTOP_FAMILY: &str = "org.gnome.desktop";
/// The family of GNOME's system keys (now keys of `hyper-shell.lua`; the proxy password stays in dconf).
pub const GNOME_SYSTEM_FAMILY: &str = "org.gnome.system";
/// The family of HyperDE's keys (`hyperde.lua`).
pub const HYPERDE_FAMILY: &str = "org.hyperde.session";
/// The relocatable schema of one application's notification settings (`notifications.apps.<id>.*`).
pub const NOTIFICATION_APP_SCHEMA: &str = "org.gnome.desktop.notifications.application";

/// The catalogue of a data program as the settings app shows it: the program's data API, the row ids of its keys,
/// how they are grouped, with which GVariant types the controls edit them, and the checks and lists the catalogue's
/// types cannot express. The shell's is [`ShellCatalogue`]; HyperDE's is `data::hyperde::HyperdeCatalogue`.
pub trait CatalogueSource {
    /// The program, its catalogue and its lists.
    fn data_api(&self) -> DataApi;

    /// The `KeyRef` id of a catalogue key; `None` for keys the model does not list on their own (keys with a map
    /// position, which pages bind at a concrete id). The default is `<api global>:<dotted path>` (`hyperde:dev.enabled`).
    fn key_id(&self, desc: &KeyDesc) -> Option<String> {
        if desc.path.0.iter().any(|segment| segment == "*") {
            return None;
        }
        Some(format!(
            "{}:{}",
            self.data_api().program.api_global(),
            desc.path
        ))
    }

    /// The catalogue key a `KeyRef` id names (a concrete key for a map position); `None` when it is not this
    /// program's.
    fn resolve(&self, id: &str) -> Option<KeyPath> {
        let prefix = format!("{}:", self.data_api().program.api_global());
        let path = KeyPath::parse_dotted(id.strip_prefix(&prefix)?);
        self.data_api().catalogue.get(&path).map(|_| path)
    }

    /// The schema id and the family a key is grouped under (the Advanced page's sections).
    fn group(&self, desc: &KeyDesc) -> (String, String) {
        let mut schema = HYPERDE_FAMILY.to_owned();
        for section in &desc.path.0[..desc.path.0.len().saturating_sub(1)] {
            schema.push('.');
            schema.push_str(&section.replace('_', "-"));
        }
        (schema, HYPERDE_FAMILY.to_owned())
    }

    /// The GVariant type the controls edit a key with; by default the catalogue type's natural one.
    fn variant_type(&self, desc: &KeyDesc) -> VariantType {
        natural_type(desc)
    }

    /// A key's effective value as a GVariant of `ty` (`None`: it does not convert, the default shows); by default the
    /// catalogue type's conversion.
    fn value_variant(&self, desc: &KeyDesc, value: &Value, ty: &VariantType) -> Option<Variant> {
        variant_of(value, desc, ty)
    }

    /// The checks a key's type cannot express, made before a value is written (`Err`: the sentence why not).
    fn check(&self, _desc: &KeyDesc, _value: &Value) -> Result<(), String> {
        Ok(())
    }

    /// What a key that no file sets means in the session `mode`, when its catalogue default is only shown (`None`: the
    /// default applies).
    fn unset_value(&self, _desc: &KeyDesc, _mode: SessionMode) -> Option<Value> {
        None
    }

    /// The model's keys of the program's entry lists, as (schema id, family, key); none by default.
    fn list_keys(&self) -> Vec<(String, String, KeyInfo)> {
        Vec::new()
    }

    /// The entry list a `KeyRef` id names, for the list writer; `None` when it is none of this program's.
    fn list(&self, _id: &str) -> Option<Rc<dyn EditableList>> {
        None
    }

    /// When a change to a field of a list's entries applies (`None`: no apply time is known).
    fn list_apply(&self, _list: &str, _field: &str) -> Option<Apply> {
        None
    }

    /// The checks of a list's wanted entries (by its Lua name) before they are written (`Err`: the sentence why not).
    fn check_entries(&self, _list: &str, _entries: &[Variant]) -> Result<(), String> {
        Ok(())
    }
}

/// The natural GVariant type of a catalogue key (its default converted with its type).
pub fn natural_type(desc: &KeyDesc) -> VariantType {
    desc.default
        .to_variant(&desc.ty)
        .map(|variant| variant.variant_type())
        .unwrap_or_else(|_| VariantType::new("v").expect("v is a type"))
}

/// The shell's catalogue (hyper-shell-logic): its keys keep their legacy ids, the dconf paths the settings app used.
pub struct ShellCatalogue;

impl ShellCatalogue {
    /// The shell's data API (the shell has no lists).
    pub fn api() -> DataApi {
        DataApi {
            program: Program::HyperShell,
            catalogue: shell::catalogue(),
            lists: shell::list_specs(),
        }
    }
}

impl CatalogueSource for ShellCatalogue {
    fn data_api(&self) -> DataApi {
        ShellCatalogue::api()
    }

    fn key_id(&self, desc: &KeyDesc) -> Option<String> {
        desc.legacy_id.clone().filter(|id| !id.contains('*'))
    }

    fn resolve(&self, id: &str) -> Option<KeyPath> {
        shell::resolve_legacy_id(id).map(|legacy| legacy.path)
    }

    fn group(&self, desc: &KeyDesc) -> (String, String) {
        let id = desc.legacy_id.as_deref().unwrap_or_default();
        let dir = KeyRef::owned(id.to_owned()).dir().to_owned();
        group_of_dir(&dir)
    }

    fn variant_type(&self, desc: &KeyDesc) -> VariantType {
        shell::dconf_location(&desc.path)
            .and_then(|location| VariantType::new(location.gvariant_type).ok())
            .unwrap_or_else(|| natural_type(desc))
    }
}

/// The schema id and family of a dconf directory: `/org/hyperde/shell/idle/` is `org.hyperde.shell.idle` of
/// `org.hyperde.shell`, `/system/proxy/http/` is `org.gnome.system.proxy.http` of `org.gnome.system`.
pub fn group_of_dir(dir: &str) -> (String, String) {
    let dotted = dir.trim_matches('/').replace('/', ".");
    if let Some(rest) = dotted.strip_prefix("system") {
        return (
            format!("{GNOME_SYSTEM_FAMILY}{rest}"),
            GNOME_SYSTEM_FAMILY.to_owned(),
        );
    }
    let family = [SHELL_FAMILY, GNOME_DESKTOP_FAMILY]
        .into_iter()
        .find(|family| dotted == *family || dotted.starts_with(&format!("{family}.")))
        .unwrap_or(SHELL_FAMILY);
    (dotted.clone(), family.to_owned())
}

/// The key's last name as the model names it: the last part of its id (`dark-mode`, `gtk-theme`, `dev.enabled`'s
/// `enabled`).
fn name_of(id: &str) -> String {
    let after_slash = id.rsplit('/').next().unwrap_or(id);
    after_slash
        .rsplit(['.', ':'])
        .next()
        .unwrap_or(after_slash)
        .to_owned()
}

/// A catalogue value as a GVariant of `ty` (the catalogue's type first, then the number types adjusted).
pub fn variant_of(value: &Value, desc: &KeyDesc, ty: &VariantType) -> Option<Variant> {
    let natural = value.to_variant(&desc.ty).ok()?;
    coerce_variant(&natural, ty)
}

/// The range of a number key as GVariants of `ty`, when it is narrower than the type's own.
fn range_of(ty: &ValueType, value_type: &VariantType) -> Option<(Variant, Variant)> {
    match ty {
        ValueType::Int { min, max } => {
            let (lo, hi) = integer_bounds(value_type.as_str());
            if lo == 0 && hi == 0 {
                return None;
            }
            if i128::from(*min) <= lo && i128::from(*max) >= hi {
                return None;
            }
            Some((
                coerce_variant(&Variant::Int64(*min), value_type)?,
                coerce_variant(&Variant::Int64(*max), value_type)?,
            ))
        }
        ValueType::Double { min, max } => {
            if *min <= f64::MIN && *max >= f64::MAX || !min.is_finite() || !max.is_finite() {
                return None;
            }
            Some((Variant::Double(*min), Variant::Double(*max)))
        }
        _ => None,
    }
}

/// The kind of a key from its type, range, choices and default (docs/SETTINGS.md section 5.3): what the
/// automatic control edits it with.
pub fn kind_for(
    value_type: &VariantType,
    range: Option<&(Variant, Variant)>,
    choices: &[String],
    default: &Variant,
) -> KeyKind {
    if !choices.is_empty() && value_type.as_str() == "s" {
        return KeyKind::Enum {
            nicks: choices.to_vec(),
        };
    }
    match value_type.as_str() {
        "b" => KeyKind::Bool,
        "y" | "n" | "q" | "i" | "u" | "x" | "t" => {
            match range.and_then(|(min, max)| Some((integer_of(min)?, integer_of(max)?))) {
                Some((min, max)) => KeyKind::Integer {
                    min,
                    max,
                    ranged: true,
                },
                None => {
                    let (min, max) = integer_bounds(value_type.as_str());
                    KeyKind::Integer {
                        min,
                        max,
                        ranged: false,
                    }
                }
            }
        }
        "d" => match range.and_then(|(min, max)| Some((min.as_f64()?, max.as_f64()?))) {
            Some((min, max)) => KeyKind::Double {
                min,
                max,
                ranged: true,
            },
            None => KeyKind::Double {
                min: f64::MIN,
                max: f64::MAX,
                ranged: false,
            },
        },
        "s" if default.as_str().is_some_and(is_hex_color) => KeyKind::Color(ColorEncoding::Hex),
        "s" | "o" | "g" => KeyKind::String,
        "as" => KeyKind::StringList,
        _ => KeyKind::Other,
    }
}

/// The model's key of a catalogue key at `id`, grouped under `schema_id`, at position `order`.
pub fn key_info(
    source: &dyn CatalogueSource,
    desc: &KeyDesc,
    id: String,
    schema_id: String,
    order: usize,
) -> KeyInfo {
    let value_type = source.variant_type(desc);
    let default =
        variant_of(&desc.default, desc, &value_type).unwrap_or_else(|| empty_of(&value_type));
    let range = range_of(&desc.ty, &value_type);
    let choices: Vec<String> = match &desc.ty {
        ValueType::Enum(choices) => choices.clone(),
        _ => Vec::new(),
    };
    let kind = kind_for(&value_type, range.as_ref(), &choices, &default);
    let mut description = desc.description.clone();
    if desc.storage == Storage::State {
        if !description.is_empty() {
            description.push('\n');
        }
        description.push_str(STATE_NOTE);
    }
    KeyInfo {
        name: name_of(&id),
        key: KeyRef::owned(id),
        schema_id,
        value_type,
        default,
        summary: desc.summary.clone(),
        description,
        range,
        choices,
        kind,
        order,
    }
}

/// Whether a `KeyRef` id names a state key of the shell (kept in its state file, never in `hyper-shell.lua`).
pub fn is_state_id(id: &str) -> bool {
    shell::resolve_legacy_id(id).is_some_and(|legacy| legacy.desc.storage == Storage::State)
}

/// The line the details of a state key end with.
pub const STATE_NOTE: &str =
    "Runtime state: the shell keeps it in its state file, not in hyper-shell.lua.";

/// An empty value of a type (the default of a key whose default does not convert, which a consistent catalogue never
/// has).
fn empty_of(ty: &VariantType) -> Variant {
    match ty.as_str() {
        "b" => Variant::Boolean(false),
        "d" => Variant::Double(0.0),
        "s" => Variant::String(String::new()),
        other => coerce_variant(&Variant::Int64(0), ty).unwrap_or_else(|| {
            Variant::Array(
                VariantType::new(other.strip_prefix('a').unwrap_or("v"))
                    .unwrap_or_else(|_| VariantType::new("v").expect("v is a type")),
                Vec::new(),
            )
        }),
    }
}

/// Every key of `source` the model lists (in catalogue order, then its lists) as (schema id, family, key).
pub fn keys_of(source: &dyn CatalogueSource) -> Vec<(String, String, KeyInfo)> {
    let api = source.data_api();
    let mut keys: Vec<(String, String, KeyInfo)> = api
        .catalogue
        .keys()
        .enumerate()
        .filter_map(|(order, desc)| {
            let id = source.key_id(desc)?;
            let (schema, family) = source.group(desc);
            Some((
                schema.clone(),
                family,
                key_info(source, desc, id, schema, order),
            ))
        })
        .collect();
    keys.extend(source.list_keys());
    keys
}

/// The keys of one application's notification settings (the shell catalogue's `notifications.apps.*.<field>`), with
/// relative names (`enable`, `show-banners`): the relocatable schema pages bind at an application's id.
pub fn notification_app_keys() -> Vec<KeyInfo> {
    let source = ShellCatalogue;
    let catalogue: Arc<Catalogue> = shell::catalogue();
    catalogue
        .keys()
        .filter(|desc| {
            desc.legacy_id
                .as_deref()
                .is_some_and(|id| id.starts_with(shell::APPLICATION_DIR_PATTERN))
        })
        .enumerate()
        .map(|(order, desc)| {
            let id = desc.legacy_id.clone().unwrap_or_default();
            let name = name_of(&id);
            let mut info = key_info(
                &source,
                desc,
                name,
                NOTIFICATION_APP_SCHEMA.to_owned(),
                order,
            );
            info.name = info.key.path().to_owned();
            info
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directories_group_into_schemas_and_families() {
        assert_eq!(
            group_of_dir("/org/hyperde/shell/idle/"),
            ("org.hyperde.shell.idle".to_owned(), SHELL_FAMILY.to_owned())
        );
        assert_eq!(
            group_of_dir("/org/gnome/desktop/interface/"),
            (
                "org.gnome.desktop.interface".to_owned(),
                GNOME_DESKTOP_FAMILY.to_owned()
            )
        );
        assert_eq!(
            group_of_dir("/system/proxy/http/"),
            (
                "org.gnome.system.proxy.http".to_owned(),
                GNOME_SYSTEM_FAMILY.to_owned()
            )
        );
    }

    #[test]
    fn shell_keys_keep_their_dconf_types_and_defaults() {
        let keys = keys_of(&ShellCatalogue);
        let find = |id: &str| {
            keys.iter()
                .find(|(_, _, info)| info.key.path() == id)
                .map(|(_, _, info)| info.clone())
                .unwrap_or_else(|| panic!("{id} is listed"))
        };
        let dim = find("/org/hyperde/shell/idle/dim-ac");
        assert_eq!(dim.value_type.as_str(), "u");
        assert_eq!(dim.name, "dim-ac");
        assert_eq!(dim.schema_id, "org.hyperde.shell.idle");
        let seed = find("/org/hyperde/shell/seed-color");
        assert_eq!(seed.kind, KeyKind::Color(ColorEncoding::Hex));
        let theme = find("/org/gnome/desktop/interface/gtk-theme");
        assert_eq!(theme.default, Variant::String("Adwaita".to_owned()));
        assert_eq!(theme.kind, KeyKind::String);
        // The per-application keys are a relocatable schema, not keys of their own.
        assert!(
            keys.iter()
                .all(|(_, _, info)| !info.key.path().contains('*'))
        );
        let app = notification_app_keys();
        assert!(app.iter().any(|info| info.name == "show-banners"));
    }

    /// SPEC 4.2: every GNOME row of the designed pages maps to exactly one path of the shell's catalogue (no two rows'
    /// keys to the same path), and every bridged key has its mapping: a key of the model the settings app shows, and
    /// the bridge target it names.
    #[test]
    fn every_gnome_row_maps_to_exactly_one_catalogue_path_and_every_bridged_key_has_a_mapping() {
        use std::collections::BTreeMap;
        let model = crate::testing::model();
        let mut paths: BTreeMap<KeyPath, String> = BTreeMap::new();
        let mut rows = 0;
        for page in crate::registry::designed_pages() {
            for key in page.placed_keys() {
                let id = key.path();
                if !(id.starts_with("/org/gnome/") || id.starts_with("/system/")) {
                    continue;
                }
                rows += 1;
                let legacy = shell::resolve_legacy_id(id)
                    .unwrap_or_else(|| panic!("{id} (on {}) maps to no catalogue path", page.id));
                assert!(model.key(&key).is_some(), "{id} is not a key of the model");
                if let Some(other) = paths.insert(legacy.path.clone(), id.to_owned()) {
                    assert_eq!(
                        other, id,
                        "{other} and {id} map to the same path {}",
                        legacy.path
                    );
                }
            }
        }
        assert!(rows > 40, "the pages show GNOME's keys ({rows})");
        for desc in shell::catalogue().keys() {
            let Some(target) = &desc.bridge else {
                continue;
            };
            let bridge = shell::by_bridge_target(target).unwrap_or_else(|| {
                panic!("{}: its bridge target {target} is not a target", desc.path)
            });
            assert!(
                bridge.sources.contains(&desc.path),
                "{}: {target}",
                desc.path
            );
            let id = desc.legacy_id.as_deref().expect("a legacy id");
            assert!(
                model.key(&KeyRef::owned(id.to_owned())).is_some(),
                "{}: the bridged key {id} is not shown",
                desc.path
            );
        }
        for target in shell::bridge_targets() {
            for source in &target.sources {
                assert!(
                    shell::catalogue().get(source).is_some(),
                    "{}: {source} is no catalogue key",
                    target.dconf.path()
                );
            }
        }
    }

    #[test]
    fn the_default_ids_name_the_program() {
        struct Fake(DataApi);
        impl CatalogueSource for Fake {
            fn data_api(&self) -> DataApi {
                self.0.clone()
            }
        }
        let api = DataApi {
            program: Program::HyperDe,
            catalogue: shell::catalogue(),
            lists: Vec::new(),
        };
        let fake = Fake(api);
        let desc = fake
            .data_api()
            .catalogue
            .get(&KeyPath::parse_dotted("idle.dim_ac"))
            .cloned()
            .expect("idle.dim_ac");
        assert_eq!(fake.key_id(&desc).as_deref(), Some("hyperde:idle.dim_ac"));
        assert_eq!(
            fake.resolve("hyperde:idle.dim_ac"),
            Some(KeyPath::parse_dotted("idle.dim_ac"))
        );
        assert_eq!(fake.resolve("hyperde:idle.nope"), None);
        assert_eq!(fake.group(&desc).0, "org.hyperde.session.idle");
    }
}
