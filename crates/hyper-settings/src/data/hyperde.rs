// hyper-shell, no QML counterpart: HyperDE's embedded catalogue (the settings specification's sections 3.7, 4.3 and
// 6; the API contracts' section D.2): the keys of `hyperde.lua` from hyperde-config as keys of the schema model, with
// `hyperde:<dotted path>` ids (`hyperde:background.freeze`), and its `services` list (`hyperde.service{}`) as the list
// key `hyperde:services`:
// - the keys of the older session script that moved elsewhere (`MOVED_KEYS`) and the open `apps.*` map are not rows;
// - the compositor commands accept a bare string in the file (one word) and are edited as string lists;
// - `autostart`, `portals` and `accessibility` have no fixed default: unset, the session mode decides;
// - values are checked as the session manager checks them before they are written (commands, services), with its
//   messages;
// - services are written by the list writer (`hyperwm_writer`, the same rules as HyperWM's lists): a literal entry is
//   edited or removed in place, a new one is added after the last `hyperde.service{}` of the main file, and an entry
//   from the defaults or from code is removed with `hyperde.remove("services", { name = ... })`.
//
// Owner: settings-core.

use std::collections::BTreeMap;

use hypertk::dconf::{Variant, VariantType};
use hypertk::luaconf::catalogue::{Apply, KeyDesc, ValueType};
use hypertk::luaconf::data::DataApi;
use hypertk::luaconf::paths::{Program, SessionMode};
use hypertk::luaconf::value::{KeyPath, Value};

use crate::data::catalogue::{self, CatalogueSource, HYPERDE_FAMILY};
use crate::data::hyperwm::{entry_fields, field_variant};
use crate::data::hyperwm_writer::EditableList;
use crate::data::schema::{FieldInfo, KeyInfo, KeyKind, KeyRef};

/// What every HyperDE id starts with.
pub const ID_PREFIX: &str = "hyperde:";
/// The services list's Lua name.
pub const SERVICES: &str = "services";
/// The services list's id.
pub const SERVICES_ID: &str = "hyperde:services";
/// The schema id the services list is grouped under.
pub const SERVICES_SCHEMA: &str = "org.hyperde.session.services";
/// The keys whose value is a command (a list of words, or one string in the file).
pub const COMMAND_KEYS: [&str; 2] = ["compositor", "standalone_compositor"];

/// A field of a service entry: name, GVariant type, default (`None`: required), description.
const SERVICE_FIELDS: [(&str, &str, Option<&str>, &str); 6] = [
    ("name", "s", None, "The service's name: plain and unique."),
    (
        "command",
        "as",
        None,
        "The program and its arguments, looked up in the session's PATH.",
    ),
    (
        "optional",
        "b",
        Some("false"),
        "An optional service whose program is not installed is left out instead of failing the session.",
    ),
    (
        "restart_delay",
        "d",
        Some("2.0"),
        "Seconds after a crash before the service starts again.",
    ),
    (
        "max_restarts",
        "u",
        Some("uint32 5"),
        "Crashes within the restart window after which the service stays stopped.",
    ),
    (
        "restart_window",
        "d",
        Some("60.0"),
        "The window in seconds the crashes are counted in.",
    ),
];

/// HyperDE's catalogue (hyperde-config) as the settings app shows it.
#[derive(Clone, Copy, Debug, Default)]
pub struct HyperdeCatalogue;

impl HyperdeCatalogue {
    /// HyperDE's data API: the strict catalogue and the services list (what `hyperde_config::data_api` gives, built
    /// from the crate's pure parts).
    pub fn api() -> DataApi {
        DataApi {
            program: Program::HyperDe,
            catalogue: hyperde_config::catalogue(),
            lists: hyperde_config::list_specs(),
        }
    }
}

/// Whether a catalogue key is one of the older script's moved keys (accepted, without effect: no row).
fn is_moved(path: &KeyPath) -> bool {
    path.0.len() == 1
        && hyperde_config::MOVED_KEYS
            .iter()
            .any(|(name, _)| path.0[0] == *name)
}

/// Whether a catalogue key holds a command.
fn is_command(path: &KeyPath) -> bool {
    path.0.len() == 1 && COMMAND_KEYS.contains(&path.0[0].as_str())
}

/// A list of strings as `as`.
fn string_array(words: Vec<String>) -> Variant {
    Variant::Array(
        VariantType::new("s").expect("s is a type"),
        words.into_iter().map(Variant::String).collect(),
    )
}

impl CatalogueSource for HyperdeCatalogue {
    fn data_api(&self) -> DataApi {
        HyperdeCatalogue::api()
    }

    fn key_id(&self, desc: &KeyDesc) -> Option<String> {
        if is_moved(&desc.path) || desc.path.0.iter().any(|segment| segment == "*") {
            return None;
        }
        Some(format!("{ID_PREFIX}{}", desc.path))
    }

    fn resolve(&self, id: &str) -> Option<KeyPath> {
        let path = KeyPath::parse_dotted(id.strip_prefix(ID_PREFIX)?);
        (!is_moved(&path) && hyperde_config::catalogue().get(&path).is_some()).then_some(path)
    }

    fn variant_type(&self, desc: &KeyDesc) -> VariantType {
        if is_command(&desc.path) {
            return VariantType::new("as").expect("as is a type");
        }
        catalogue::natural_type(desc)
    }

    fn value_variant(&self, desc: &KeyDesc, value: &Value, ty: &VariantType) -> Option<Variant> {
        if is_command(&desc.path) {
            let key = desc.path.to_string();
            return hyperde_config::command_words(&key, value)
                .ok()
                .map(string_array);
        }
        catalogue::variant_of(value, desc, ty)
    }

    fn check(&self, desc: &KeyDesc, value: &Value) -> Result<(), String> {
        let key = desc.path.to_string();
        let issues = hyperde_config::validate_values(&|name| (name == key).then(|| value.clone()));
        match issues.into_iter().next() {
            Some(issue) => Err(issue.message),
            None => Ok(()),
        }
    }

    fn unset_value(&self, desc: &KeyDesc, mode: SessionMode) -> Option<Value> {
        hyperde_config::mode_default(&desc.path.to_string(), mode).map(Value::Bool)
    }

    fn list_keys(&self) -> Vec<(String, String, KeyInfo)> {
        let order = hyperde_config::catalogue().keys().count();
        vec![(
            SERVICES_SCHEMA.to_owned(),
            HYPERDE_FAMILY.to_owned(),
            services_info(order),
        )]
    }

    fn list(&self, id: &str) -> Option<std::rc::Rc<dyn EditableList>> {
        (id == SERVICES_ID).then(|| std::rc::Rc::new(ServicesList) as std::rc::Rc<dyn EditableList>)
    }

    fn list_apply(&self, list: &str, field: &str) -> Option<Apply> {
        hyperde_config::list_field_apply(list, field)
    }

    fn check_entries(&self, list: &str, entries: &[Variant]) -> Result<(), String> {
        if list != SERVICES {
            return Ok(());
        }
        let mut names: Vec<String> = Vec::new();
        for entry in entries {
            let service = hyperde_config::service_def(&service_fields(entry))?;
            if names.contains(&service.name) {
                return Err(format!(
                    "service '{}': a service of that name exists already",
                    service.name
                ));
            }
            names.push(service.name);
        }
        Ok(())
    }
}

/// The fields of a service entry (`a{sv}`) as the values `hyperde_config::service_def` checks.
pub fn service_fields(entry: &Variant) -> Vec<(String, Value)> {
    entry_fields(entry)
        .into_iter()
        .filter_map(|(name, value)| {
            let value = Value::from_variant(&value, &ValueType::Any).ok()?;
            Some((name, value))
        })
        .collect()
}

/// The model's key of the services list: `aa{sv}`, one dictionary per service.
pub fn services_info(order: usize) -> KeyInfo {
    let fields: Vec<FieldInfo> = SERVICE_FIELDS
        .iter()
        .map(|(name, ty, default, description)| {
            let value_type = VariantType::new(ty).expect("a field type");
            FieldInfo {
                name: (*name).to_owned(),
                default: default
                    .map(|text| Variant::parse(text, Some(&value_type)).expect("a field default")),
                value_type,
                description: (*description).to_owned(),
            }
        })
        .collect();
    let mut description = vec![
        "HyperDE list: services (hyperde.service{ ... })".to_owned(),
        "Entries: supervised by the session; a file of higher priority replaces the entry of the same name, the same name twice in one file is an error".to_owned(),
    ];
    for (name, ty, default, text) in SERVICE_FIELDS {
        let default = default.map_or("required".to_owned(), |d| format!("default {d}"));
        description.push(format!("Field {name} ({ty}, {default}): {text}"));
    }
    let entry_type = VariantType::new("a{sv}").expect("a{sv} is a type");
    KeyInfo {
        key: KeyRef::new(SERVICES_ID),
        schema_id: SERVICES_SCHEMA.to_owned(),
        name: SERVICES.to_owned(),
        value_type: VariantType::new("aa{sv}").expect("aa{sv} is a type"),
        default: Variant::Array(entry_type, Vec::new()),
        summary: "Services".to_owned(),
        description: description.join("\n"),
        range: None,
        choices: Vec::new(),
        kind: KeyKind::DictList { fields },
        order,
    }
}

/// The GVariant type of a service field (`None`: not a field).
fn service_field_type(name: &str) -> Option<&'static str> {
    SERVICE_FIELDS
        .iter()
        .find(|(field, ..)| *field == name)
        .map(|(_, ty, ..)| *ty)
}

/// HyperDE's services list for the list writer.
#[derive(Clone, Copy, Debug, Default)]
pub struct ServicesList;

impl EditableList for ServicesList {
    fn id(&self) -> String {
        SERVICES_ID.to_owned()
    }

    fn lua_name(&self) -> String {
        SERVICES.to_owned()
    }

    fn function(&self) -> String {
        "hyperde.service".to_owned()
    }

    fn remove_function(&self) -> &'static str {
        "hyperde.remove"
    }

    fn file_name(&self) -> &'static str {
        Program::HyperDe.file_name()
    }

    fn identity_fields(&self) -> &'static [&'static str] {
        &["name"]
    }

    fn field_names(&self) -> Vec<&'static str> {
        SERVICE_FIELDS.iter().map(|(name, ..)| *name).collect()
    }

    fn entry_variant(&self, fields: &BTreeMap<String, Value>) -> Variant {
        let entries: Vec<Variant> = fields
            .iter()
            .filter_map(|(name, value)| {
                let field = field_variant(service_field_type(name), value)?;
                Some(Variant::DictEntry(
                    Box::new(Variant::String(name.clone())),
                    Box::new(Variant::Variant(Box::new(field))),
                ))
            })
            .collect();
        Variant::Array(VariantType::new("{sv}").expect("{sv} is a type"), entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::schema::SchemaModel;

    fn info(model: &SchemaModel, id: &str) -> KeyInfo {
        model
            .key(&KeyRef::owned(id.to_owned()))
            .cloned()
            .unwrap_or_else(|| panic!("{id} is a key of the model"))
    }

    #[test]
    fn hyperde_keys_carry_hyperde_ids_types_and_ranges() {
        let model = SchemaModel::embedded(Some(&HyperdeCatalogue));
        let freeze = info(&model, "hyperde:background.freeze");
        assert_eq!(freeze.kind, KeyKind::Bool);
        assert_eq!(freeze.schema_id, "org.hyperde.session.background");
        assert_eq!(freeze.summary, "Freeze background apps");
        let delay = info(&model, "hyperde:background.freeze_delay");
        assert_eq!(
            delay.kind,
            KeyKind::Integer {
                min: 1,
                max: 3600,
                ranged: true
            }
        );
        let never = info(&model, "hyperde:background.never_stop");
        assert_eq!(never.kind, KeyKind::StringList);
        let compositor = info(&model, "hyperde:compositor");
        assert_eq!(compositor.value_type.as_str(), "as");
        assert_eq!(compositor.kind, KeyKind::StringList);
        assert_eq!(
            compositor.default,
            string_array(vec![
                "start-hyperwm".into(),
                "--path".into(),
                "hyper-shell".into()
            ])
        );
        let tablet = info(&model, "hyperde:dev.tablet_mode");
        assert_eq!(
            tablet.kind,
            KeyKind::Enum {
                nicks: vec!["auto".into(), "on".into(), "off".into()]
            }
        );
        // The moved keys and the open `apps` map are not rows.
        for moved in ["hyperde:shell", "hyperde:tablet_mode", "hyperde:sensor"] {
            assert!(
                model.key(&KeyRef::owned(moved.to_owned())).is_none(),
                "{moved}"
            );
            assert_eq!(HyperdeCatalogue.resolve(moved), None, "{moved}");
        }
        assert!(model.keys().all(|key| !key.key.path().contains('*')));
    }

    /// The portal's integers take any i64 (as its old reader did): they are steppers over the whole range, never a
    /// slider with a made-up range.
    #[test]
    fn the_portals_integers_keep_their_whole_range() {
        let model = SchemaModel::embedded(Some(&HyperdeCatalogue));
        for id in [
            "hyperde:portal.screencopy.max_fps",
            "hyperde:portal.screencopy.cursor_mode",
        ] {
            let key = info(&model, id);
            assert_eq!(key.value_type.as_str(), "x", "{id}");
            assert_eq!(key.range, None, "{id}");
            assert_eq!(
                key.kind,
                KeyKind::Integer {
                    min: i128::from(i64::MIN),
                    max: i128::from(i64::MAX),
                    ranged: false
                },
                "{id}"
            );
            assert!(
                matches!(
                    crate::controls::control_for(&key),
                    crate::controls::ControlKind::Stepper(_)
                ),
                "{id}"
            );
            assert!(key.validate(&Variant::Int64(-1)).is_ok());
            assert!(key.validate(&Variant::Int64(100_000)).is_ok());
        }
    }

    #[test]
    fn the_services_list_is_a_dictionary_list_named_by_its_name_field() {
        let model = SchemaModel::embedded(Some(&HyperdeCatalogue));
        let services = info(&model, SERVICES_ID);
        let KeyKind::DictList { fields } = &services.kind else {
            panic!("services is {:?}", services.kind);
        };
        let names: Vec<&str> = fields.iter().map(|field| field.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "name",
                "command",
                "optional",
                "restart_delay",
                "max_restarts",
                "restart_window"
            ]
        );
        assert_eq!(fields[0].default, None);
        assert_eq!(fields[1].default, None);
        assert_eq!(fields[4].default, Some(Variant::Uint32(5)));
        match crate::controls::control_for(&services) {
            crate::controls::ControlKind::DictList { summary_field, .. } => {
                assert_eq!(summary_field.as_deref(), Some("name"));
            }
            other => panic!("services' control is {other:?}"),
        }
        assert!(HyperdeCatalogue.list(SERVICES_ID).is_some());
        assert!(HyperdeCatalogue.list("hyperde:dev.enabled").is_none());
    }

    #[test]
    fn values_are_checked_as_the_session_manager_checks_them() {
        let catalogue = hyperde_config::catalogue();
        let bus = catalogue
            .get(&KeyPath::parse_dotted("session_bus"))
            .unwrap();
        assert_eq!(
            HyperdeCatalogue.check(bus, &Value::List(Vec::new())),
            Err("'session_bus' must be a non-empty list of strings".to_owned())
        );
        assert!(
            HyperdeCatalogue
                .check(bus, &Value::List(vec![Value::Str("dbus-broker".into())]))
                .is_ok()
        );
        let compositor = catalogue.get(&KeyPath::parse_dotted("compositor")).unwrap();
        let ty = VariantType::new("as").unwrap();
        assert_eq!(
            HyperdeCatalogue.value_variant(compositor, &Value::Str("hyperwm".into()), &ty),
            Some(string_array(vec!["hyperwm".into()])),
            "a bare string is a one-word command"
        );
        let entry = |name: &str, command: &[&str]| {
            ServicesList.entry_variant(&BTreeMap::from([
                ("name".to_owned(), Value::Str(name.into())),
                (
                    "command".to_owned(),
                    Value::List(command.iter().map(|w| Value::Str((*w).into())).collect()),
                ),
            ]))
        };
        assert!(
            HyperdeCatalogue
                .check_entries(SERVICES, &[entry("a", &["a"]), entry("b", &["b", "-x"])])
                .is_ok()
        );
        assert_eq!(
            HyperdeCatalogue.check_entries(SERVICES, &[entry("a", &["a"]), entry("a", &["b"])]),
            Err("service 'a': a service of that name exists already".to_owned())
        );
        assert_eq!(
            HyperdeCatalogue.check_entries(SERVICES, &[entry("a", &[])]),
            Err("service 'a': 'command' must be a non-empty list of strings".to_owned())
        );
        assert_eq!(
            HyperdeCatalogue.check_entries(SERVICES, &[entry("a/b", &["x"])]),
            Err("service: 'name' must be a plain non-empty name".to_owned())
        );
    }

    #[test]
    fn mode_dependent_keys_follow_the_session_mode_while_unset() {
        let catalogue = hyperde_config::catalogue();
        let autostart = catalogue.get(&KeyPath::parse_dotted("autostart")).unwrap();
        assert_eq!(
            HyperdeCatalogue.unset_value(autostart, SessionMode::HyperDe),
            Some(Value::Bool(true))
        );
        assert_eq!(
            HyperdeCatalogue.unset_value(autostart, SessionMode::Standalone),
            Some(Value::Bool(false))
        );
        let freeze = catalogue
            .get(&KeyPath::parse_dotted("background.freeze"))
            .unwrap();
        assert_eq!(
            HyperdeCatalogue.unset_value(freeze, SessionMode::HyperDe),
            None
        );
    }

    #[test]
    fn service_entries_keep_their_field_types() {
        let entry = ServicesList.entry_variant(&BTreeMap::from([
            ("name".to_owned(), Value::Str("x".into())),
            ("restart_delay".to_owned(), Value::Int(3)),
            ("max_restarts".to_owned(), Value::Int(2)),
            ("optional".to_owned(), Value::Bool(true)),
        ]));
        let fields: BTreeMap<String, Variant> = entry_fields(&entry).into_iter().collect();
        assert_eq!(fields["restart_delay"], Variant::Double(3.0));
        assert_eq!(fields["max_restarts"], Variant::Uint32(2));
        assert_eq!(fields["optional"], Variant::Boolean(true));
        let values: BTreeMap<String, Value> = service_fields(&entry).into_iter().collect();
        assert_eq!(values["max_restarts"], Value::Int(2));
        assert_eq!(values["restart_delay"], Value::Float(3.0));
    }
}
