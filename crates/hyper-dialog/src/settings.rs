// hyper-shell, no QML counterpart: the shell settings the dialog reads, once and read only, from dconf
// (org.hyperde.shell, data/org.hyperde.shell.gschema.xml; hyper-shell's core/settings.rs owns and writes them).
//
// Owner: app-dialog.

use std::collections::BTreeMap;

use hypertk::App;
use hypertk::gvariant::Variant;

/// The schema's path.
pub const SCHEMA_PATH: &str = "/org/hyperde/shell/";

/// The keys read and their defaults as the schema file writes them.
#[allow(
    dead_code,
    reason = "the contract's table; a test checks it against the schema and `ShellSettings::default`"
)]
pub const DEFAULTS: [(&str, &str); 6] = [
    ("dark-mode", "true"),
    ("wallpaper", "''"),
    ("seed-color", "'#6750A4'"),
    ("color-scheme", "'scheme-tonal-spot'"),
    ("display-size", "1.0"),
    ("displays", "{}"),
];

/// The settings.
#[derive(Clone, PartialEq, Debug)]
pub struct ShellSettings {
    pub dark_mode: bool,
    pub wallpaper: String,
    pub seed_color: String,
    pub color_scheme: String,
    /// `display-size`: Android's display size factor.
    pub display_size: f64,
    /// `displays`: the `diagonal` (inches) of each output name that has one.
    pub diagonals: BTreeMap<String, f64>,
}

impl Default for ShellSettings {
    /// [`DEFAULTS`].
    fn default() -> ShellSettings {
        ShellSettings {
            dark_mode: true,
            wallpaper: String::new(),
            seed_color: "#6750A4".to_owned(),
            color_scheme: "scheme-tonal-spot".to_owned(),
            display_size: 1.0,
            diagonals: BTreeMap::new(),
        }
    }
}

impl ShellSettings {
    /// From a lookup of full key paths (`/org/hyperde/shell/dark-mode`, ...); missing or mistyped values take the
    /// defaults.
    pub fn from_lookup(lookup: &dyn Fn(&str) -> Option<Variant>) -> ShellSettings {
        let defaults = ShellSettings::default();
        let read = |name: &str| lookup(&format!("{SCHEMA_PATH}{name}"));
        let text = |name: &str, default: String| {
            read(name)
                .and_then(|value| value.as_str().map(str::to_owned))
                .unwrap_or(default)
        };
        ShellSettings {
            dark_mode: read("dark-mode")
                .and_then(|value| value.as_bool())
                .unwrap_or(defaults.dark_mode),
            wallpaper: text("wallpaper", defaults.wallpaper),
            seed_color: text("seed-color", defaults.seed_color),
            color_scheme: text("color-scheme", defaults.color_scheme),
            display_size: read("display-size")
                .and_then(|value| value.as_f64())
                .filter(|size| size.is_finite())
                .unwrap_or(defaults.display_size),
            diagonals: read("displays")
                .map(|value| diagonals_of(&value))
                .unwrap_or_default(),
        }
    }

    /// From the App's dconf client (`App::dconf`), the defaults when there is none.
    pub fn read(app: &App) -> ShellSettings {
        match app.dconf() {
            Ok(client) => ShellSettings::from_lookup(&|key| client.read(key)),
            Err(error) => {
                log::warn!("settings: no dconf ({error}); the defaults apply");
                ShellSettings::default()
            }
        }
    }

    /// The diagonal of an output, 0 when the settings name none.
    pub fn diagonal(&self, output: &str) -> f64 {
        self.diagonals.get(output).copied().unwrap_or(0.0)
    }
}

/// The `diagonal` of every output of a `displays` value (`a{sa{sv}}`); entries of another shape are skipped.
fn diagonals_of(displays: &Variant) -> BTreeMap<String, f64> {
    let Variant::Array(_, entries) = displays else {
        return BTreeMap::new();
    };
    entries
        .iter()
        .filter_map(|entry| {
            let Variant::DictEntry(name, properties) = entry else {
                return None;
            };
            let Variant::Array(_, properties) = &**properties else {
                return None;
            };
            let diagonal = properties.iter().find_map(|property| match property {
                Variant::DictEntry(key, value) if key.as_str() == Some("diagonal") => {
                    let value = value.as_variant().unwrap_or(value);
                    value.as_f64()
                }
                _ => None,
            })?;
            Some((name.as_str()?.to_owned(), diagonal))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use hypertk::gvariant::VariantType;

    use super::*;

    /// The schema file's `<key name=...>` and `<default>` texts.
    fn schema_defaults() -> BTreeMap<String, String> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../data/org.hyperde.shell.gschema.xml");
        let xml = std::fs::read_to_string(path).expect("the schema file");
        let mut defaults = BTreeMap::new();
        let mut rest = xml.as_str();
        while let Some(start) = rest.find("<key name=\"") {
            rest = &rest[start + "<key name=\"".len()..];
            let name = &rest[..rest.find('"').expect("a closing quote")];
            let key_end = rest.find("</key>").expect("a closing key tag");
            let body = &rest[..key_end];
            let open = body.find("<default>").expect("a default") + "<default>".len();
            let close = body.find("</default>").expect("a closing default");
            defaults.insert(name.to_owned(), body[open..close].to_owned());
            rest = &rest[key_end..];
        }
        defaults
    }

    #[test]
    fn the_defaults_are_the_schemas() {
        let schema = schema_defaults();
        for (name, default) in DEFAULTS {
            assert_eq!(
                schema.get(name).map(String::as_str),
                Some(default),
                "{name}"
            );
        }
        // `ShellSettings::default` holds the same values as the texts.
        let parse = |name: &str, ty: &str| {
            let text = DEFAULTS
                .iter()
                .find(|(key, _)| *key == name)
                .expect("a key")
                .1;
            Variant::parse(text, Some(&VariantType::new(ty).expect("a type"))).expect("a value")
        };
        let defaults = ShellSettings::default();
        assert_eq!(parse("dark-mode", "b").as_bool(), Some(defaults.dark_mode));
        assert_eq!(
            parse("wallpaper", "s").as_str(),
            Some(defaults.wallpaper.as_str())
        );
        assert_eq!(
            parse("seed-color", "s").as_str(),
            Some(defaults.seed_color.as_str())
        );
        assert_eq!(
            parse("color-scheme", "s").as_str(),
            Some(defaults.color_scheme.as_str())
        );
        assert_eq!(
            parse("display-size", "d").as_f64(),
            Some(defaults.display_size)
        );
        assert_eq!(
            diagonals_of(&parse("displays", "a{sa{sv}}")),
            defaults.diagonals
        );
    }

    fn displays(entries: &[(&str, &[(&str, Variant)])]) -> Variant {
        let inner = VariantType::new("{sv}").expect("a type");
        Variant::Array(
            VariantType::new("{sa{sv}}").expect("a type"),
            entries
                .iter()
                .map(|(name, properties)| {
                    Variant::DictEntry(
                        Box::new(Variant::String((*name).to_owned())),
                        Box::new(Variant::Array(
                            inner.clone(),
                            properties
                                .iter()
                                .map(|(key, value)| {
                                    Variant::DictEntry(
                                        Box::new(Variant::String((*key).to_owned())),
                                        Box::new(Variant::Variant(Box::new(value.clone()))),
                                    )
                                })
                                .collect(),
                        )),
                    )
                })
                .collect(),
        )
    }

    fn lookup_of(values: Vec<(&'static str, Variant)>) -> impl Fn(&str) -> Option<Variant> {
        move |key| {
            values
                .iter()
                .find(|(name, _)| key == format!("{SCHEMA_PATH}{name}"))
                .map(|(_, value)| value.clone())
        }
    }

    #[test]
    fn nothing_found_gives_the_defaults() {
        assert_eq!(
            ShellSettings::from_lookup(&|_| None),
            ShellSettings::default()
        );
        assert_eq!(ShellSettings::default().diagonal("DP-1"), 0.0);
    }

    #[test]
    fn values_are_read_from_their_keys() {
        let lookup = lookup_of(vec![
            ("dark-mode", Variant::Boolean(false)),
            ("wallpaper", Variant::String("/some/image.png".into())),
            ("seed-color", Variant::String("#4285F4".into())),
            ("color-scheme", Variant::String("scheme-expressive".into())),
            ("display-size", Variant::Double(1.15)),
            (
                "displays",
                displays(&[
                    (
                        "DP-1",
                        &[
                            ("diagonal", Variant::Double(27.0)),
                            ("touch", Variant::Boolean(true)),
                        ],
                    ),
                    ("eDP-1", &[("name", Variant::String("Panel".into()))]),
                ]),
            ),
        ]);
        let settings = ShellSettings::from_lookup(&lookup);
        assert!(!settings.dark_mode);
        assert_eq!(settings.wallpaper, "/some/image.png");
        assert_eq!(settings.seed_color, "#4285F4");
        assert_eq!(settings.color_scheme, "scheme-expressive");
        assert_eq!(settings.display_size, 1.15);
        assert_eq!(settings.diagonal("DP-1"), 27.0);
        // An output without a diagonal and an output nobody named: 0.
        assert_eq!(settings.diagonal("eDP-1"), 0.0);
        assert_eq!(settings.diagonal("HDMI-A-1"), 0.0);
    }

    #[test]
    fn mistyped_values_take_the_defaults() {
        let lookup = lookup_of(vec![
            ("dark-mode", Variant::String("yes".into())),
            ("wallpaper", Variant::Boolean(true)),
            ("seed-color", Variant::Double(1.0)),
            ("color-scheme", Variant::Int32(3)),
            ("display-size", Variant::String("big".into())),
            ("displays", Variant::String("{}".into())),
        ]);
        assert_eq!(
            ShellSettings::from_lookup(&lookup),
            ShellSettings::default()
        );
        let lookup = lookup_of(vec![("display-size", Variant::Double(f64::NAN))]);
        assert_eq!(ShellSettings::from_lookup(&lookup).display_size, 1.0);
    }
}
