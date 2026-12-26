// hyper-shell, no QML counterpart: the schema model (docs/SETTINGS.md section 5): the compiled schemas found where
// GLib finds them, with the summaries, descriptions and key order of the schema XML files beside them, as GLib's
// documentation describes `g_settings_schema_key_get_summary` (the texts are not in gschemas.compiled).
//
// Owner: settings-core.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use hypertk::dconf::schema::{SchemaError, SchemaFile, compile, parse_schema_xml};
use hypertk::dconf::{CompiledSchemas, Schema, SchemaKey, Variant, VariantType};

/// The shell's schema (data/org.hyperde.shell.gschema.xml).
pub const SHELL_SCHEMA: &str = "org.hyperde.shell";
/// The compositor's schema (HyperWM's crates/config/data/org.hyperde.hyperwm.gschema.xml).
pub const COMPOSITOR_SCHEMA: &str = "org.hyperde.hyperwm";
/// The roots the application shows, in this order.
pub const ROOTS: [&str; 2] = [SHELL_SCHEMA, COMPOSITOR_SCHEMA];

/// A key by its full dconf path (`/org/hyperde/hyperwm/general/border-size`): unique across both schemas, and what
/// dconf, the search and the IPC name it by.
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

/// GLib's schema search path: every directory of `$GSETTINGS_SCHEMA_DIR` (colon-separated, empty parts skipped),
/// then `<dir>/glib-2.0/schemas` for `$XDG_DATA_HOME` (else `$HOME/.local/share`) and each of `$XDG_DATA_DIRS`
/// (absolute entries only; unset or empty: `/usr/local/share`, `/usr/share`); first wins. The same order as
/// `hypertk::dconf::SchemaSource::from_env`, with the directories kept (the XML texts are read beside the compiled
/// file a schema came from).
pub fn search_path(lookup: &dyn Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = lookup("GSETTINGS_SCHEMA_DIR")
        .map(|value| {
            std::env::split_paths(&value)
                .filter(|path| !path.as_os_str().is_empty())
                .collect()
        })
        .unwrap_or_default();
    let data_home = lookup("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            lookup("HOME")
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .map(|home| home.join(".local/share"))
        });
    let data_dirs: Vec<PathBuf> = lookup("XDG_DATA_DIRS")
        .map(|value| {
            std::env::split_paths(&value)
                .filter(|path| path.is_absolute())
                .collect()
        })
        .filter(|dirs: &Vec<PathBuf>| !dirs.is_empty())
        .unwrap_or_else(|| {
            vec![
                PathBuf::from("/usr/local/share"),
                PathBuf::from("/usr/share"),
            ]
        });
    dirs.extend(
        data_home
            .into_iter()
            .chain(data_dirs)
            .map(|dir| dir.join("glib-2.0").join("schemas")),
    );
    dirs
}

/// [`search_path`] of the process environment.
pub fn search_path_from_env() -> Vec<PathBuf> {
    search_path(&|name| std::env::var_os(name))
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
    /// The field name (the Lua call's table field).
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

/// The integer type strings.
fn is_integer_type(value_type: &str) -> bool {
    matches!(value_type, "y" | "n" | "q" | "i" | "u" | "x" | "t" | "h")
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
    /// A key of a compiled schema at `dir` (the schema's path) with the XML texts (summary, description, order).
    pub fn from_schema_key(
        schema_id: &str,
        dir: &str,
        key: &SchemaKey,
        summary: &str,
        description: &str,
        order: usize,
    ) -> KeyInfo {
        KeyInfo {
            key: KeyRef::owned(format!("{dir}{}", key.name)),
            schema_id: schema_id.to_owned(),
            name: key.name.clone(),
            value_type: key.value_type.clone(),
            default: key.default.clone(),
            summary: summary.to_owned(),
            description: description.to_owned(),
            range: key.range.clone(),
            choices: key.choices.clone(),
            kind: kind_of(key, description),
            order,
        }
    }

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

/// The kind of a key (section 5.3): the type first, then the range, the choices and the description's hints.
pub fn kind_of(key: &SchemaKey, description: &str) -> KeyKind {
    let value_type = key.value_type.as_str();
    let hint = description_type(description);
    let nicks = || -> Vec<String> {
        if key.enum_values.is_empty() {
            key.choices.clone()
        } else {
            key.enum_values
                .iter()
                .map(|(nick, _)| nick.clone())
                .collect()
        }
    };
    if key.flags_id.is_some() {
        return KeyKind::Flags { nicks: nicks() };
    }
    if key.enum_id.is_some() || (value_type == "s" && !key.choices.is_empty()) {
        return KeyKind::Enum { nicks: nicks() };
    }
    match value_type {
        "b" => KeyKind::Bool,
        t if is_integer_type(t) && hint == Some("color") => KeyKind::Color(ColorEncoding::Argb),
        t if is_integer_type(t) => {
            let range = key
                .range
                .as_ref()
                .and_then(|(min, max)| Some((integer_of(min)?, integer_of(max)?)));
            match range {
                Some((min, max)) => KeyKind::Integer {
                    min,
                    max,
                    ranged: true,
                },
                None => {
                    let (min, max) = integer_bounds(t);
                    KeyKind::Integer {
                        min,
                        max,
                        ranged: false,
                    }
                }
            }
        }
        "d" => {
            let range = key
                .range
                .as_ref()
                .and_then(|(min, max)| Some((min.as_f64()?, max.as_f64()?)));
            match range {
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
            }
        }
        "s" if key.default.as_str().is_some_and(is_hex_color) => KeyKind::Color(ColorEncoding::Hex),
        "s" | "o" | "g" => KeyKind::String,
        "as" => KeyKind::StringList,
        "(axd)" if hint == Some("gradient") => KeyKind::Gradient,
        "(xxxx)" if hint == Some("css-gap") => KeyKind::Gaps,
        "(dd)" if hint == Some("vec2") => {
            let range = parse_vector_range(description);
            KeyKind::Vec2 {
                min: range.map(|(min, _)| min),
                max: range.map(|(_, max)| max),
            }
        }
        "aa{sv}" => {
            let fields = parse_fields(description);
            if fields.is_empty() {
                KeyKind::Other
            } else {
                KeyKind::DictList { fields }
            }
        }
        _ => KeyKind::Other,
    }
}

/// Whether a text is `#rrggbb`.
pub(crate) fn is_hex_color(text: &str) -> bool {
    text.len() == 7
        && text.starts_with('#')
        && text[1..].bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The value of a description's `Type: ` line (HyperWM's convention: `int`, `float`, `color`, `gradient`, ...).
pub fn description_type(description: &str) -> Option<&str> {
    description
        .lines()
        .find_map(|line| line.trim().strip_prefix("Type: "))
        .map(str::trim)
}

/// The `Field` lines of a description (HyperWM's lists), in order; lines that do not parse are skipped (logged at
/// debug).
pub fn parse_fields(description: &str) -> Vec<FieldInfo> {
    description
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            let rest = line.strip_prefix("Field ")?;
            let field = parse_field(rest);
            if field.is_none() {
                log::debug!("settings: a field line that does not parse: {line:?}");
            }
            field
        })
        .collect()
}

/// One `Field` line after `Field `: `<name> (<type>, default <value> | required): <text>`.
fn parse_field(rest: &str) -> Option<FieldInfo> {
    let (name, spec) = rest.split_once(" (")?;
    if name.is_empty() || name.contains(char::is_whitespace) {
        return None;
    }
    // The type: up to the first ", " outside brackets.
    let type_end = top_level_find(spec, ", ")?;
    let type_text = &spec[..type_end];
    let value_type = VariantType::new(type_text).ok()?;
    let after = &spec[type_end + 2..];
    let (default, text) = if let Some(text) = after.strip_prefix("required): ") {
        (None, text)
    } else {
        let value_text = after.strip_prefix("default ")?;
        // The default ends at the `)` that closes the spec, outside brackets and quotes, followed by `: `.
        let end = top_level_find(value_text, "): ")?;
        let default = Variant::parse(&value_text[..end], Some(&value_type)).ok()?;
        if default.variant_type() != value_type {
            return None;
        }
        (Some(default), &value_text[end + 3..])
    };
    Some(FieldInfo {
        name: name.to_owned(),
        value_type,
        default,
        description: text.to_owned(),
    })
}

/// The byte offset of the first `needle` at bracket depth 0 and outside quotes.
fn top_level_find(text: &str, needle: &str) -> Option<usize> {
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (at, c) in text.char_indices() {
        if let Some(open) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == open {
                quote = None;
            }
            continue;
        }
        if depth == 0 && text[at..].starts_with(needle) {
            return Some(at);
        }
        match c {
            '\'' | '"' => quote = Some(c),
            '(' | '[' | '{' | '<' => depth += 1,
            ')' | ']' | '}' | '>' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// The `Vector range` line of a `vec2` key: `(min, max)` corners.
pub fn parse_vector_range(description: &str) -> Option<((f64, f64), (f64, f64))> {
    let line = description
        .lines()
        .find_map(|line| line.trim().strip_prefix("Vector range: "))?;
    let (min, max) = line.split_once(" to ")?;
    let corner = |text: &str| -> Option<(f64, f64)> {
        let inner = text.trim().strip_prefix('[')?.strip_suffix(']')?;
        let (x, y) = inner.split_once(',')?;
        Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
    };
    Some((corner(min)?, corner(max)?))
}

/// A schema of the model.
#[derive(Clone, Debug, PartialEq)]
pub struct SchemaInfo {
    /// The id.
    pub id: String,
    /// The path (relocatable schemas are not shown).
    pub path: String,
    /// The root it belongs to ([`ROOTS`]).
    pub root: String,
    /// The compiled schema (for `hypertk::dconf::Settings`).
    pub schema: Schema,
    /// Its keys in XML order.
    pub keys: Vec<KeyInfo>,
    /// The directory of the compiled file it came from (`None` for [`SchemaModel::from_xml`]).
    pub dir: Option<PathBuf>,
}

/// The schemas the application shows (section 5).
#[derive(Debug, Default)]
pub struct SchemaModel {
    /// The schemas: each root, then its children depth first in `<child>` order, then the other schemas whose id
    /// starts with `<root>.` and that have a path (by id).
    schemas: Vec<SchemaInfo>,
    /// Key path → (schema index, key index).
    by_path: HashMap<String, (usize, usize)>,
}

/// What the XML files of a directory tell beyond the compiled file.
#[derive(Default)]
struct XmlInfo {
    /// (schema id, key name) → (summary, description, order).
    texts: HashMap<(String, String), (String, String, usize)>,
    /// Schema id → its children (name, schema id) in `<child>` order.
    children: HashMap<String, Vec<(String, String)>>,
}

impl XmlInfo {
    /// The texts and child orders of parsed schema files.
    fn of_files(files: &[SchemaFile]) -> XmlInfo {
        let mut info = XmlInfo::default();
        for file in files {
            for schema in &file.schemas {
                for (order, key) in schema.keys.iter().enumerate() {
                    info.texts.insert(
                        (schema.id.clone(), key.name.clone()),
                        (
                            key.summary.clone().unwrap_or_default(),
                            key.description.clone().unwrap_or_default(),
                            order,
                        ),
                    );
                }
                if !schema.children.is_empty() {
                    info.children
                        .insert(schema.id.clone(), schema.children.clone());
                }
            }
        }
        info
    }

    /// The parsed `*.gschema.xml` files of a directory (files that do not parse are skipped, logged).
    fn of_dir(dir: &Path) -> XmlInfo {
        XmlInfo::of_files(&parse_dir(dir))
    }
}

/// Every `*.gschema.xml` of `dir` that parses, by file name.
fn parse_dir(dir: &Path) -> Vec<SchemaFile> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(".gschema.xml"))
        })
        .collect();
    paths.sort();
    paths
        .iter()
        .filter_map(|path| {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let text = match std::fs::read_to_string(path) {
                Ok(text) => text,
                Err(error) => {
                    log::warn!("settings: {}: {error}", path.display());
                    return None;
                }
            };
            match parse_schema_xml(&text, &name) {
                Ok(file) => Some(file),
                Err(error) => {
                    log::warn!("settings: {error}");
                    None
                }
            }
        })
        .collect()
}

#[allow(
    dead_code,
    reason = "contract API of docs/SETTINGS.md (the page modules may use it)"
)]
impl SchemaModel {
    /// The roots looked up in `dirs` (first directory holding the schema wins, as GLib); a root that is found in none
    /// is left out (logged once as a warning).
    pub fn load(dirs: &[PathBuf], roots: &[&str]) -> SchemaModel {
        let compiled: Vec<(PathBuf, CompiledSchemas)> = dirs
            .iter()
            .filter_map(|dir| {
                let path = dir.join("gschemas.compiled");
                match CompiledSchemas::open(&path) {
                    Ok(compiled) => Some((dir.clone(), compiled)),
                    Err(error) => {
                        if error.kind() != std::io::ErrorKind::NotFound {
                            log::warn!("settings: cannot read {}: {error}", path.display());
                        }
                        None
                    }
                }
            })
            .collect();
        let mut model = SchemaModel::default();
        let mut xml: HashMap<PathBuf, XmlInfo> = HashMap::new();
        for root in roots {
            let Some((dir, source)) = compiled
                .iter()
                .find(|(_, compiled)| compiled.schema(root).is_some())
            else {
                log::warn!("settings: the schema {root} is not installed");
                continue;
            };
            let info = xml
                .entry(dir.clone())
                .or_insert_with(|| XmlInfo::of_dir(dir));
            model.add_root(root, source, info, Some(dir));
        }
        model
    }

    /// [`SchemaModel::load`] with [`search_path_from_env`] and [`ROOTS`].
    pub fn from_env() -> SchemaModel {
        SchemaModel::load(&search_path_from_env(), &ROOTS)
    }

    /// The roots compiled in memory from schema XML texts `(file name, text)` with hypertk-dconf's `parse_schema_xml`
    /// and `compile` (the unit tests' model).
    pub fn from_xml(files: &[(&str, &str)], roots: &[&str]) -> Result<SchemaModel, SchemaError> {
        let parsed = files
            .iter()
            .map(|(name, text)| parse_schema_xml(text, name))
            .collect::<Result<Vec<_>, _>>()?;
        let bytes = compile(&parsed)?;
        let compiled = CompiledSchemas::from_bytes(bytes).map_err(|error| SchemaError {
            file: "gschemas.compiled".to_owned(),
            message: error.to_string(),
        })?;
        let info = XmlInfo::of_files(&parsed);
        let mut model = SchemaModel::default();
        for root in roots {
            if compiled.schema(root).is_none() {
                log::warn!("settings: the schema {root} is not in the files");
                continue;
            }
            model.add_root(root, &compiled, &info, None);
        }
        Ok(model)
    }

    /// Adds a root, its children depth first and the other schemas of its id prefix that have a path.
    fn add_root(
        &mut self,
        root: &str,
        compiled: &CompiledSchemas,
        info: &XmlInfo,
        dir: Option<&PathBuf>,
    ) {
        let mut seen: HashSet<String> = self.schemas.iter().map(|s| s.id.clone()).collect();
        let mut order: Vec<Schema> = Vec::new();
        // Depth first in `<child>` order (the XML's; the compiled file lists children by name).
        let mut stack = vec![root.to_owned()];
        while let Some(id) = stack.pop() {
            if !seen.insert(id.clone()) {
                continue;
            }
            let Some(schema) = compiled.schema(&id) else {
                continue;
            };
            let children: Vec<String> = info
                .children
                .get(&id)
                .map(|children| children.iter().map(|(_, child)| child.clone()).collect())
                .unwrap_or_else(|| {
                    schema
                        .children
                        .iter()
                        .map(|(_, child)| child.clone())
                        .collect()
                });
            for child in children.into_iter().rev() {
                stack.push(child);
            }
            order.push(schema);
        }
        let prefix = format!("{root}.");
        for id in compiled.list() {
            if id.starts_with(&prefix)
                && !seen.contains(&id)
                && let Some(schema) = compiled.schema(&id)
            {
                seen.insert(id);
                order.push(schema);
            }
        }
        for schema in order {
            let Some(path) = schema.path.clone() else {
                continue;
            };
            let mut keys: Vec<KeyInfo> = schema
                .keys
                .iter()
                .map(|key| {
                    let (summary, description, position) = info
                        .texts
                        .get(&(schema.id.clone(), key.name.clone()))
                        .map(|(summary, description, order)| {
                            (summary.as_str(), description.as_str(), *order)
                        })
                        .unwrap_or(("", "", usize::MAX));
                    KeyInfo::from_schema_key(&schema.id, &path, key, summary, description, position)
                })
                .collect();
            keys.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.name.cmp(&b.name)));
            // Keys without XML text get positions after those that have one.
            let known = keys.iter().filter(|key| key.order != usize::MAX).count();
            for (index, key) in keys.iter_mut().enumerate() {
                if key.order == usize::MAX {
                    key.order = index.max(known);
                }
            }
            let index = self.schemas.len();
            for (key_index, key) in keys.iter().enumerate() {
                self.by_path
                    .insert(key.key.path().to_owned(), (index, key_index));
            }
            self.schemas.push(SchemaInfo {
                id: schema.id.clone(),
                path,
                root: root.to_owned(),
                schema,
                keys,
                dir: dir.cloned(),
            });
        }
    }

    /// No schemas (no compiled schema found).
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

    /// A key by path.
    pub fn key(&self, key: &KeyRef) -> Option<&KeyInfo> {
        let (schema, index) = *self.by_path.get(key.path())?;
        self.schemas.get(schema)?.keys.get(index)
    }

    /// Every key, schema by schema in the model's order.
    pub fn keys(&self) -> impl Iterator<Item = &KeyInfo> + '_ {
        self.schemas.iter().flat_map(|schema| schema.keys.iter())
    }

    /// Whether the root was found.
    pub fn has_root(&self, root: &str) -> bool {
        self.schemas.iter().any(|schema| schema.id == root)
    }

    /// The schema of a key.
    pub fn schema_of(&self, key: &KeyRef) -> Option<&SchemaInfo> {
        let (schema, _) = *self.by_path.get(key.path())?;
        self.schemas.get(schema)
    }
}

/// The XML texts of the `*.gschema.xml` files in `dir`: (schema id, key name) → (summary, description, order).
/// Files that do not parse are skipped (logged).
#[allow(
    dead_code,
    reason = "contract API of docs/SETTINGS.md (the page modules may use it)"
)]
pub fn xml_texts(dir: &Path) -> HashMap<(String, String), (String, String, usize)> {
    XmlInfo::of_dir(dir).texts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    fn model() -> std::rc::Rc<SchemaModel> {
        testing::model()
    }

    fn key<'a>(model: &'a SchemaModel, path: &str) -> &'a KeyInfo {
        model
            .key(&KeyRef::owned(path.to_owned()))
            .unwrap_or_else(|| panic!("{path} is in the model"))
    }

    /// `<key` elements of an XML file.
    fn key_count(path: &Path) -> usize {
        std::fs::read_to_string(path)
            .expect("the schema XML")
            .matches("<key ")
            .count()
    }

    #[test]
    fn key_refs_split_into_directory_and_name() {
        let key = KeyRef::new("/org/hyperde/hyperwm/general/border-size");
        assert_eq!(key.dir(), "/org/hyperde/hyperwm/general/");
        assert_eq!(key.name(), "border-size");
        assert_eq!(key.path(), "/org/hyperde/hyperwm/general/border-size");
    }

    #[test]
    fn the_search_path_follows_glib() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| OsString::from(value))
            }
        };
        let lookup = env(&[
            ("GSETTINGS_SCHEMA_DIR", "/a/schemas::relative:/b/schemas"),
            ("XDG_DATA_HOME", "/srv/user/.data"),
            ("XDG_DATA_DIRS", "/opt/share:rel/share:/usr/share"),
            ("HOME", "/srv/user"),
        ]);
        assert_eq!(
            search_path(&lookup),
            [
                "/a/schemas",
                "relative",
                "/b/schemas",
                "/srv/user/.data/glib-2.0/schemas",
                "/opt/share/glib-2.0/schemas",
                "/usr/share/glib-2.0/schemas",
            ]
            .map(PathBuf::from)
        );
        // XDG_DATA_HOME unset: $HOME/.local/share; XDG_DATA_DIRS unset: GLib's defaults.
        let lookup = env(&[("HOME", "/srv/user")]);
        assert_eq!(
            search_path(&lookup),
            [
                "/srv/user/.local/share/glib-2.0/schemas",
                "/usr/local/share/glib-2.0/schemas",
                "/usr/share/glib-2.0/schemas",
            ]
            .map(PathBuf::from)
        );
        // Only relative data directories: the defaults.
        let lookup = env(&[("XDG_DATA_DIRS", "rel:also/rel"), ("XDG_DATA_HOME", "rel")]);
        assert_eq!(
            search_path(&lookup),
            [
                "/usr/local/share/glib-2.0/schemas",
                "/usr/share/glib-2.0/schemas",
            ]
            .map(PathBuf::from)
        );
    }

    #[test]
    fn both_schemas_build_the_model_in_glibs_order() {
        let model = model();
        let compositor: Vec<&SchemaInfo> = model
            .schemas()
            .iter()
            .filter(|schema| schema.root == COMPOSITOR_SCHEMA)
            .collect();
        // HyperWM's schema: 419 keys in 46 schemas with paths (the root has none).
        assert_eq!(compositor.len(), 46);
        assert_eq!(compositor.iter().map(|s| s.keys.len()).sum::<usize>(), 419);
        assert_eq!(
            419,
            key_count(&testing::compositor_schema_xml()),
            "the XML's <key count"
        );
        let shell_keys: usize = model
            .schemas()
            .iter()
            .filter(|schema| schema.root == SHELL_SCHEMA)
            .map(|schema| schema.keys.len())
            .sum();
        assert_eq!(shell_keys, key_count(&testing::shell_schema_xml()));
        // Roots in ROOTS order, then the children depth first in <child> order (the XML's).
        let ids: Vec<&str> = model.schemas().iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids[0], SHELL_SCHEMA);
        let shell_children = [
            "org.hyperde.shell.screensaver",
            "org.hyperde.shell.wallpaper-video",
            "org.hyperde.shell.idle",
        ];
        assert_eq!(&ids[1..4], &shell_children);
        assert_eq!(ids[4], COMPOSITOR_SCHEMA);
        assert_eq!(ids[5], "org.hyperde.hyperwm.general");
        assert_eq!(ids[6], "org.hyperde.hyperwm.general.snap");
        assert_eq!(ids[7], "org.hyperde.hyperwm.decoration");
        assert_eq!(ids[8], "org.hyperde.hyperwm.decoration.shadow");
        assert_eq!(*ids.last().unwrap(), "org.hyperde.hyperwm.lists");
        // Keys in XML order with their texts.
        let general = model.schema("org.hyperde.hyperwm.general").unwrap();
        assert_eq!(general.keys[0].name, "border-size");
        assert_eq!(general.keys[1].name, "gaps-in");
        assert_eq!(general.keys[0].summary, "size of the border around windows");
        assert!(
            general.keys[0]
                .description
                .starts_with("Hyprland option: general:border_size")
        );
        let shell = model.schema(SHELL_SCHEMA).unwrap();
        assert_eq!(shell.keys[0].name, "wallpaper");
        assert_eq!(shell.keys[1].name, "draw-wallpaper");
        assert!(
            model.keys().all(|key| !key.summary.is_empty()),
            "every key has a summary"
        );
        assert!(model.has_root(SHELL_SCHEMA) && model.has_root(COMPOSITOR_SCHEMA));
        let border = KeyRef::new("/org/hyperde/hyperwm/general/border-size");
        assert_eq!(model.schema_of(&border).unwrap().id, general.id);
    }

    #[test]
    fn kinds_per_row_of_the_table() {
        let model = model();
        assert_eq!(
            key(&model, "/org/hyperde/hyperwm/general/border-size").kind,
            KeyKind::Integer {
                min: 0,
                max: 20,
                ranged: true
            }
        );
        assert!(matches!(
            key(&model, "/org/hyperde/hyperwm/decoration/rounding-power").kind,
            KeyKind::Double { .. }
        ));
        assert_eq!(
            key(&model, "/org/hyperde/hyperwm/cursor/no-hardware-cursors").kind,
            KeyKind::Enum {
                nicks: vec!["Disabled".into(), "Enabled".into(), "Auto".into()]
            }
        );
        assert_eq!(
            key(&model, "/org/hyperde/hyperwm/general/col-active-border").kind,
            KeyKind::Gradient
        );
        assert_eq!(
            key(&model, "/org/hyperde/hyperwm/general/gaps-in").kind,
            KeyKind::Gaps
        );
        assert_eq!(
            key(&model, "/org/hyperde/hyperwm/decoration/shadow/offset").kind,
            KeyKind::Vec2 {
                min: Some((-250.0, -250.0)),
                max: Some((250.0, 250.0))
            }
        );
        match &key(&model, "/org/hyperde/hyperwm/lists/monitors").kind {
            KeyKind::DictList { fields } => {
                assert_eq!(fields[0].name, "output");
                assert_eq!(fields[0].default, None);
            }
            other => panic!("monitors is {other:?}"),
        }
        assert_eq!(
            key(&model, "/org/hyperde/shell/seed-color").kind,
            KeyKind::Color(ColorEncoding::Hex)
        );
        assert_eq!(
            key(&model, "/org/hyperde/hyperwm/decoration/blur/acrylic/tint").kind,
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
    fn the_monitor_fields_parse_with_types_and_defaults() {
        let model = model();
        let monitors = key(&model, "/org/hyperde/hyperwm/lists/monitors");
        let fields = parse_fields(&monitors.description);
        let find = |name: &str| fields.iter().find(|f| f.name == name).unwrap();
        // The description: output (s, required), mode (s, default 'preferred'), reserved ((xxxx), default (0, 0, 0,
        // 0)), disabled (b, default false), transform (x, default 0), sdrbrightness (d, default 1.0).
        assert_eq!(fields.len(), 23);
        assert_eq!(find("output").value_type.as_str(), "s");
        assert_eq!(find("output").default, None);
        assert_eq!(
            find("mode").default,
            Some(Variant::String("preferred".into()))
        );
        assert_eq!(find("reserved").value_type.as_str(), "(xxxx)");
        assert_eq!(
            find("reserved").default,
            Some(Variant::Tuple(vec![Variant::Int64(0); 4]))
        );
        assert_eq!(find("disabled").default, Some(Variant::Boolean(false)));
        assert_eq!(find("transform").default, Some(Variant::Int64(0)));
        assert_eq!(find("sdrbrightness").default, Some(Variant::Double(1.0)));
        assert_eq!(find("vrr").default, Some(Variant::Int64(-1)));
        assert!(find("output").description.starts_with("the output's name"));
        // A line that does not parse is skipped.
        assert!(
            parse_fields("Field broken (zz, default 1): x\nField ok (b, required): y").len() == 1
        );
    }

    #[test]
    fn validation_sentences() {
        let model = model();
        let border = key(&model, "/org/hyperde/hyperwm/general/border-size");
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
        let cursors = key(&model, "/org/hyperde/hyperwm/cursor/no-hardware-cursors");
        assert_eq!(cursors.validate(&Variant::String("Auto".into())), Ok(()));
        assert_eq!(
            cursors.validate(&Variant::String("maybe".into())),
            Err("'maybe' is not one of the choices".to_owned())
        );
        assert_eq!(border.parse_text("7"), Ok(Variant::Int64(7)));
        assert!(border.parse_text("seven").is_err());
        assert_eq!(border.print(&Variant::Int64(7)), "7");
    }

    #[test]
    fn xml_texts_skip_a_broken_file() {
        let dir = testing::tmp_dir("settings-xml-texts");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("broken.gschema.xml"), "<schemalist><schema").unwrap();
        std::fs::write(
            dir.join("ok.gschema.xml"),
            r#"<schemalist><schema id="t.a" path="/t/a/">
                <key name="one" type="b"><default>true</default><summary>One</summary><description>First</description></key>
                <key name="two" type="i"><default>2</default></key>
            </schema></schemalist>"#,
        )
        .unwrap();
        std::fs::write(dir.join("ignored.xml"), "not a schema").unwrap();
        let texts = xml_texts(&dir);
        assert_eq!(
            texts.get(&("t.a".to_owned(), "one".to_owned())),
            Some(&("One".to_owned(), "First".to_owned(), 0))
        );
        assert_eq!(
            texts.get(&("t.a".to_owned(), "two".to_owned())),
            Some(&(String::new(), String::new(), 1))
        );
        assert_eq!(texts.len(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_compiled_directory_loads_with_the_texts_beside_it() {
        let dir = testing::tmp_dir("settings-load");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let text = r#"<schemalist><schema id="t.root" path="/t/root/">
                <key name="b" type="b"><default>true</default><summary>B</summary></key>
                <key name="a" type="i"><default>2</default><summary>A</summary></key>
                <child name="z" schema="t.root.z"/>
                <child name="y" schema="t.root.y"/>
            </schema>
            <schema id="t.root.z" path="/t/root/z/"><key name="k" type="s"><default>''</default></key></schema>
            <schema id="t.root.y" path="/t/root/y/"><key name="k" type="s"><default>''</default></key></schema>
            <schema id="t.root.other" path="/t/other/"><key name="k" type="s"><default>''</default></key></schema>
            <schema id="t.root.relocatable"><key name="k" type="s"><default>''</default></key></schema>
            </schemalist>"#;
        std::fs::write(dir.join("t.gschema.xml"), text).unwrap();
        let file = parse_schema_xml(text, "t.gschema.xml").unwrap();
        std::fs::write(dir.join("gschemas.compiled"), compile(&[file]).unwrap()).unwrap();
        let model = SchemaModel::load(&[dir.join("missing"), dir.clone()], &["t.root", "t.absent"]);
        let ids: Vec<&str> = model.schemas().iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["t.root", "t.root.z", "t.root.y", "t.root.other"]);
        let root = model.schema("t.root").unwrap();
        assert_eq!(
            root.keys
                .iter()
                .map(|k| k.name.as_str())
                .collect::<Vec<_>>(),
            ["b", "a"]
        );
        assert_eq!(root.keys[0].summary, "B");
        assert_eq!(root.dir.as_deref(), Some(dir.as_path()));
        assert!(!model.has_root("t.absent"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
