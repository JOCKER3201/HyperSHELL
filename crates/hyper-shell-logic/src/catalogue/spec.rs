// hyper-shell, no QML counterpart.
//
// The descriptor builder of the settings catalogue: one `Spec` per key, made by a constructor per value type and
// refined by chained calls, then turned into a `KeyDesc` by `mod.rs`. Private to the catalogue.

use hypertk_luaconf::catalogue::{Storage, ValueType};
use hypertk_luaconf::value::Value;

/// One key of the catalogue before it becomes a `KeyDesc`.
#[derive(Clone, Debug)]
pub(super) struct Spec {
    /// The Lua path, dotted; a `*` segment is a map position (`notifications.apps.*.enable`).
    pub path: &'static str,
    pub ty: ValueType,
    /// The GVariant type the key has in dconf (`b`, `i`, `u`, `s`, `as`, `a{sx}`, ...); enums are `s`.
    pub gvariant: &'static str,
    pub default: Value,
    pub summary: &'static str,
    pub description: &'static str,
    pub storage: Storage,
    /// The settings app's key id and the key's dconf path; the shell keys derive it, the others name it.
    pub legacy_id: Option<String>,
    pub secret: bool,
    /// The dconf key the bridge writes this key's value to.
    pub bridge: Option<&'static str>,
}

impl Spec {
    fn new(
        path: &'static str,
        ty: ValueType,
        gvariant: &'static str,
        default: Value,
        summary: &'static str,
    ) -> Spec {
        Spec {
            path,
            ty,
            gvariant,
            default,
            summary,
            description: "",
            storage: Storage::Setting,
            legacy_id: None,
            secret: false,
            bridge: None,
        }
    }

    /// Longer explanation, for the generated key reference and the settings app's tooltips.
    pub fn describe(mut self, description: &'static str) -> Spec {
        self.description = description;
        self
    }

    /// The key is machine-written runtime state (the state file), not a setting.
    pub fn state(mut self) -> Spec {
        self.storage = Storage::State;
        self
    }

    /// The key is a secret: never stored in Lua.
    pub fn secret(mut self) -> Spec {
        self.secret = true;
        self
    }

    /// The key's id in the settings app and its dconf path (`/org/gnome/desktop/interface/gtk-theme`).
    pub fn legacy(mut self, id: &str) -> Spec {
        self.legacy_id = Some(id.to_owned());
        self
    }

    /// The key is a GNOME key: its legacy id is its dconf path, and the bridge writes it there.
    pub fn gnome(self, dconf_path: &'static str) -> Spec {
        let mut spec = self.legacy(dconf_path);
        spec.bridge = Some(dconf_path);
        spec
    }

    /// The bridge writes this key's value (or, for a derived target, a value made from it) to this dconf key.
    pub fn bridged(mut self, dconf_path: &'static str) -> Spec {
        self.bridge = Some(dconf_path);
        self
    }

    /// The bridge leaves this GNOME key alone.
    pub fn unbridged(mut self) -> Spec {
        self.bridge = None;
        self
    }
}

pub(super) fn boolean(path: &'static str, default: bool, summary: &'static str) -> Spec {
    Spec::new(path, ValueType::Bool, "b", Value::Bool(default), summary)
}

pub(super) fn string(path: &'static str, default: &str, summary: &'static str) -> Spec {
    Spec::new(
        path,
        ValueType::Str,
        "s",
        Value::Str(default.to_owned()),
        summary,
    )
}

pub(super) fn strings(path: &'static str, default: &[&str], summary: &'static str) -> Spec {
    Spec::new(
        path,
        ValueType::Array(Box::new(ValueType::Str)),
        "as",
        Value::List(
            default
                .iter()
                .map(|s| Value::Str((*s).to_owned()))
                .collect(),
        ),
        summary,
    )
}

/// A double without a range.
pub(super) fn double(path: &'static str, default: f64, summary: &'static str) -> Spec {
    double_in(path, default, f64::MIN, f64::MAX, summary)
}

pub(super) fn double_in(
    path: &'static str,
    default: f64,
    min: f64,
    max: f64,
    summary: &'static str,
) -> Spec {
    Spec::new(
        path,
        ValueType::Double { min, max },
        "d",
        Value::Float(default),
        summary,
    )
}

/// A signed 32-bit integer (`i`) without a range.
pub(super) fn int32(path: &'static str, default: i64, summary: &'static str) -> Spec {
    int32_in(
        path,
        default,
        i64::from(i32::MIN),
        i64::from(i32::MAX),
        summary,
    )
}

pub(super) fn int32_in(
    path: &'static str,
    default: i64,
    min: i64,
    max: i64,
    summary: &'static str,
) -> Spec {
    Spec::new(
        path,
        ValueType::Int { min, max },
        "i",
        Value::Int(default),
        summary,
    )
}

/// An unsigned 32-bit integer (`u`) without a range.
pub(super) fn uint32(path: &'static str, default: i64, summary: &'static str) -> Spec {
    uint32_in(path, default, 0, i64::from(u32::MAX), summary)
}

pub(super) fn uint32_in(
    path: &'static str,
    default: i64,
    min: i64,
    max: i64,
    summary: &'static str,
) -> Spec {
    Spec::new(
        path,
        ValueType::Int { min, max },
        "u",
        Value::Int(default),
        summary,
    )
}

/// A signed 64-bit integer (`x`).
pub(super) fn int64(path: &'static str, default: i64, summary: &'static str) -> Spec {
    Spec::new(
        path,
        ValueType::Int {
            min: i64::MIN,
            max: i64::MAX,
        },
        "x",
        Value::Int(default),
        summary,
    )
}

/// A string with a fixed set of choices (a GVariant enum, stored as its nick).
pub(super) fn choice(
    path: &'static str,
    choices: &[&str],
    default: &str,
    summary: &'static str,
) -> Spec {
    Spec::new(
        path,
        ValueType::Enum(choices.iter().map(|s| (*s).to_owned()).collect()),
        "s",
        Value::Str(default.to_owned()),
        summary,
    )
}

/// Any other type, with its GVariant signature.
pub(super) fn typed(
    path: &'static str,
    ty: ValueType,
    gvariant: &'static str,
    default: Value,
    summary: &'static str,
) -> Spec {
    Spec::new(path, ty, gvariant, default, summary)
}
