// hyper-shell, no QML counterpart: the checks of the shell's GSettings schema file as fleet 3 left it
// (data/org.hyperde.shell.gschema.xml, owned by shell-core): it compiles with hypertk-dconf's compiler (the same
// rules as `glib-compile-schemas --strict`), `org.hyperde.shell` lists its three P5 children, and the child schemas
// hold every key of docs/SHELL-P5.md section 5 with its type, default, range and enum (expected values from that
// table, and `keyboard-modes` from docs/SHELL-P4.md section 11).

use hypertk::dconf::schema::{CompiledSchemas, compile, parse_schema_xml};
use hypertk::gvariant::{Variant, VariantType};

use crate::core::settings::SCHEMA_XML;

const FILE: &str = "org.hyperde.shell.gschema.xml";

fn compiled() -> CompiledSchemas {
    let file = parse_schema_xml(SCHEMA_XML, FILE).expect("the schema file parses");
    let bytes = compile(&[file]).expect("the schema file compiles");
    CompiledSchemas::from_bytes(bytes).expect("the compiled schemas read")
}

/// (key, type, default as GVariant text, enum id).
type Key = (
    &'static str,
    &'static str,
    &'static str,
    Option<&'static str>,
);

const HDR_MODE: Option<&str> = Some("org.hyperde.shell.HdrMode");
const TONE_MAPPING: Option<&str> = Some("org.hyperde.shell.ToneMapping");
const SUSPEND_ACTION: Option<&str> = Some("org.hyperde.shell.SuspendAction");

const SCREENSAVER: &[Key] = &[
    ("enabled", "b", "true", None),
    ("video", "s", "''", None),
    ("outputs", "as", "[]", None),
    ("wait-for-fullscreen", "b", "true", None),
    ("gamepad-activity", "b", "true", None),
    ("manual-control", "b", "false", None),
    ("hdr-mode", "s", "'passthrough'", HDR_MODE),
    ("hdr-peak-nits", "u", "1000", None),
    ("tone-mapping", "s", "'auto'", TONE_MAPPING),
    ("peak-detection", "b", "true", None),
    ("mpvbackground-migrated", "b", "false", None),
];

const WALLPAPER_VIDEO: &[Key] = &[
    ("enabled", "b", "false", None),
    ("video", "s", "''", None),
    ("outputs", "as", "[]", None),
    ("hdr-mode", "s", "'passthrough'", HDR_MODE),
    ("hdr-peak-nits", "u", "1000", None),
    ("tone-mapping", "s", "'auto'", TONE_MAPPING),
    ("peak-detection", "b", "true", None),
];

const IDLE: &[Key] = &[
    ("enabled", "b", "true", None),
    ("honor-inhibitors", "b", "true", None),
    ("dim-ac", "u", "0", None),
    ("dim-battery", "u", "120", None),
    ("dim-level", "d", "0.6", None),
    ("screensaver-ac", "u", "300", None),
    ("screensaver-battery", "u", "180", None),
    ("lock-ac", "u", "0", None),
    ("lock-battery", "u", "0", None),
    ("displays-off-ac", "u", "600", None),
    ("displays-off-battery", "u", "300", None),
    ("suspend-ac", "u", "0", None),
    ("suspend-battery", "u", "900", None),
    ("suspend-action-ac", "s", "'suspend'", SUSPEND_ACTION),
    ("suspend-action-battery", "s", "'suspend'", SUSPEND_ACTION),
    ("locked-displays-off", "u", "60", None),
    ("fade-seconds", "u", "5", None),
    ("lock-before-suspend", "b", "true", None),
];

/// The values of an enum of the file.
fn enum_values(id: &str) -> Vec<(String, i32)> {
    parse_schema_xml(SCHEMA_XML, FILE)
        .unwrap()
        .enums
        .into_iter()
        .find(|definition| definition.id == id)
        .unwrap_or_else(|| panic!("enum {id}"))
        .values
}

fn check_schema(schemas: &CompiledSchemas, id: &str, path: &str, keys: &[Key]) {
    let schema = schemas
        .schema(id)
        .unwrap_or_else(|| panic!("{id} is there"));
    assert_eq!(schema.path.as_deref(), Some(path), "{id}'s path");
    assert_eq!(
        schema.keys.len(),
        keys.len(),
        "{id}: no key more, no key less"
    );
    for &(name, ty, default, enum_id) in keys {
        let key = schema
            .key(name)
            .unwrap_or_else(|| panic!("{id}: key {name} missing"));
        assert_eq!(key.value_type.as_str(), ty, "{id} {name}'s type");
        let ty = VariantType::new(ty).unwrap();
        assert_eq!(
            key.default,
            Variant::parse(default, Some(&ty)).unwrap(),
            "{id} {name}'s default"
        );
        // A compiled schema keeps no summary: the source file has one for every key.
        let summarized = parse_schema_xml(SCHEMA_XML, FILE)
            .unwrap()
            .schemas
            .iter()
            .any(|schema| {
                schema.id == id
                    && schema
                        .keys
                        .iter()
                        .any(|key| key.name == name && key.summary.is_some())
            });
        assert!(summarized, "{id} {name} has a summary");
        let values = key.enum_id.is_some().then(|| key.enum_values.clone());
        assert_eq!(values, enum_id.map(enum_values), "{id} {name}'s enum");
    }
}

#[test]
fn the_child_schemas_hold_every_key_of_p5_with_its_default() {
    let schemas = compiled();
    let shell = schemas.schema("org.hyperde.shell").unwrap();
    let mut children = shell.children.clone();
    children.sort();
    assert_eq!(
        children,
        [
            ("idle".to_owned(), "org.hyperde.shell.idle".to_owned()),
            (
                "screensaver".to_owned(),
                "org.hyperde.shell.screensaver".to_owned()
            ),
            (
                "wallpaper-video".to_owned(),
                "org.hyperde.shell.wallpaper-video".to_owned()
            ),
        ]
    );
    check_schema(
        &schemas,
        "org.hyperde.shell.screensaver",
        "/org/hyperde/shell/screensaver/",
        SCREENSAVER,
    );
    check_schema(
        &schemas,
        "org.hyperde.shell.wallpaper-video",
        "/org/hyperde/shell/wallpaper-video/",
        WALLPAPER_VIDEO,
    );
    check_schema(
        &schemas,
        "org.hyperde.shell.idle",
        "/org/hyperde/shell/idle/",
        IDLE,
    );
    // The ranges docs/SHELL-P5.md section 5 and R1 give.
    let range = |id: &str, name: &str| schemas.schema(id).unwrap().key(name).unwrap().range.clone();
    for id in [
        "org.hyperde.shell.screensaver",
        "org.hyperde.shell.wallpaper-video",
    ] {
        assert_eq!(
            range(id, "hdr-peak-nits"),
            Some((Variant::Uint32(100), Variant::Uint32(10000)))
        );
    }
    assert_eq!(
        range("org.hyperde.shell.idle", "dim-level"),
        Some((Variant::Double(0.1), Variant::Double(0.9)))
    );
    assert_eq!(
        range("org.hyperde.shell.idle", "fade-seconds"),
        Some((Variant::Uint32(0), Variant::Uint32(60)))
    );
}

#[test]
fn the_new_enums_hold_mpvbackground_mpv_and_logind_names() {
    let nicks = |id: &str| -> Vec<(String, i32)> { enum_values(id) };
    let expect = |values: &[(&str, i32)]| -> Vec<(String, i32)> {
        values
            .iter()
            .map(|&(nick, value)| (nick.to_owned(), value))
            .collect()
    };
    assert_eq!(
        nicks("org.hyperde.shell.HdrMode"),
        expect(&[("passthrough", 0), ("tonemap", 1)])
    );
    assert_eq!(
        nicks("org.hyperde.shell.ToneMapping"),
        expect(&[
            ("auto", 0),
            ("spline", 1),
            ("bt.2390", 2),
            ("bt.2446a", 3),
            ("st2094-40", 4),
            ("st2094-10", 5),
            ("hable", 6),
            ("mobius", 7),
            ("reinhard", 8),
            ("clip", 9),
        ])
    );
    assert_eq!(
        nicks("org.hyperde.shell.SuspendAction"),
        expect(&[
            ("suspend", 0),
            ("hibernate", 1),
            ("suspend-then-hibernate", 2),
            ("hybrid-sleep", 3),
        ])
    );
}

#[test]
fn keyboard_modes_is_in_the_shell_schema() {
    let schemas = compiled();
    let key = schemas
        .schema("org.hyperde.shell")
        .unwrap()
        .key("keyboard-modes")
        .cloned()
        .expect("keyboard-modes");
    assert_eq!(key.value_type.as_str(), "a{ss}");
    let ty = VariantType::new("a{ss}").unwrap();
    assert_eq!(key.default, Variant::parse("{}", Some(&ty)).unwrap());
}
