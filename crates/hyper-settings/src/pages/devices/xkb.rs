// hyper-shell, no QML counterpart: XKB's registry of layouts, variants and options (`rules/evdev.xml` of
// xkeyboard-config, its published format) and the comma lists of HyperWM's `kb_layout`, `kb_variant` and `kb_options`
// (docs/SETTINGS.md section 5.6).
//
// Owner: settings-devices.

use crate::compositor::EMPTY_MARKER;
use crate::services::Services;

/// Where the registry is, under the services' root.
pub const REGISTRY_PATH: &str = "/usr/share/X11/xkb/rules/evdev.xml";

/// One variant of a layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VariantInfo {
    /// Its name (`dvorak`).
    pub name: String,
    /// Its description (`English (Dvorak)`).
    pub description: String,
}

/// One layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutInfo {
    /// Its name (`us`).
    pub name: String,
    /// Its description (`English (US)`).
    pub description: String,
    /// Its variants.
    pub variants: Vec<VariantInfo>,
}

/// One option of an option group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptionInfo {
    /// Its name (`grp:alt_shift_toggle`).
    pub name: String,
    /// Its description (`Alt+Shift`).
    pub description: String,
}

/// A group of options (`grp`, `compose`, …).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptionGroup {
    /// Its name (`grp`).
    pub name: String,
    /// Its description (`Switching to another layout`).
    pub description: String,
    /// Its options.
    pub options: Vec<OptionInfo>,
}

/// The registry's layouts and option groups.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Registry {
    /// The layouts in the file's order.
    pub layouts: Vec<LayoutInfo>,
    /// The option groups in the file's order.
    pub groups: Vec<OptionGroup>,
}

impl Registry {
    /// A layout by name.
    pub fn layout(&self, name: &str) -> Option<&LayoutInfo> {
        self.layouts.iter().find(|layout| layout.name == name)
    }

    /// The options of the group whose options start with `prefix:` (`grp`, `compose`).
    pub fn options_of(&self, prefix: &str) -> Vec<&OptionInfo> {
        let start = format!("{prefix}:");
        self.groups
            .iter()
            .flat_map(|group| group.options.iter())
            .filter(|option| option.name.starts_with(&start))
            .collect()
    }

    /// The text of a layout and a variant: `English (US)`, `English (Dvorak)`; the names when unknown.
    pub fn describe(&self, layout: &str, variant: &str) -> String {
        let Some(info) = self.layout(layout) else {
            return if variant.is_empty() {
                layout.to_owned()
            } else {
                format!("{layout} ({variant})")
            };
        };
        if variant.is_empty() {
            return info.description.clone();
        }
        info.variants
            .iter()
            .find(|known| known.name == variant)
            .map_or_else(
                || format!("{} ({variant})", info.description),
                |known| known.description.clone(),
            )
    }
}

/// One piece of XML.
enum Piece {
    Start(String),
    End(String),
    Text(String),
}

/// Decodes the five predefined entities and numeric references.
fn unescape(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(end) = rest.find(';') else { break };
        let entity = &rest[1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .or_else(|| entity.strip_prefix('#').and_then(|dec| dec.parse().ok()))
                .and_then(char::from_u32),
        };
        match decoded {
            Some(c) => out.push(c),
            None => out.push_str(&rest[..=end]),
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

/// The pieces of an XML text: start and end tags and text; comments, declarations and attributes are dropped (the
/// registry's elements carry no attribute that matters here).
fn pieces(text: &str) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let Some(open) = rest.find('<') else {
            pieces.push(Piece::Text(unescape(rest)));
            break;
        };
        if open > 0 {
            pieces.push(Piece::Text(unescape(&rest[..open])));
        }
        rest = &rest[open..];
        if let Some(after) = rest.strip_prefix("<!--") {
            rest = after.find("-->").map_or("", |end| &after[end + 3..]);
            continue;
        }
        let Some(close) = rest.find('>') else { break };
        let tag = &rest[1..close];
        rest = &rest[close + 1..];
        if tag.starts_with('?') || tag.starts_with('!') {
            continue;
        }
        if let Some(name) = tag.strip_prefix('/') {
            pieces.push(Piece::End(name.trim().to_owned()));
            continue;
        }
        let self_closing = tag.ends_with('/');
        let name = tag
            .trim_end_matches('/')
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_owned();
        pieces.push(Piece::Start(name.clone()));
        if self_closing {
            pieces.push(Piece::End(name));
        }
    }
    pieces
}

/// Parses `evdev.xml`: the layouts with their variants and the option groups with their options. Anything else
/// (models, languages) is ignored; a broken file gives what was read.
pub fn parse(text: &str) -> Registry {
    let mut registry = Registry::default();
    let mut path: Vec<String> = Vec::new();
    // The `configItem` being read: its name and description.
    let mut name = String::new();
    let mut description = String::new();
    for piece in pieces(text) {
        match piece {
            Piece::Start(tag) => {
                if tag == "configItem" {
                    name.clear();
                    description.clear();
                }
                path.push(tag);
            }
            Piece::Text(text) => {
                let text = text.trim();
                if text.is_empty() {
                    continue;
                }
                let depth = path.len();
                if depth >= 2 && path[depth - 2] == "configItem" {
                    match path[depth - 1].as_str() {
                        "name" => name = text.to_owned(),
                        "description" => description = text.to_owned(),
                        _ => {}
                    }
                }
            }
            Piece::End(tag) => {
                if tag == "configItem" {
                    // The item's parent says what it is.
                    let parents: Vec<&str> = path.iter().map(String::as_str).collect();
                    match parents.as_slice() {
                        [.., "layoutList", "layout", "configItem"] => {
                            registry.layouts.push(LayoutInfo {
                                name: name.clone(),
                                description: description.clone(),
                                variants: Vec::new(),
                            });
                        }
                        [.., "variantList", "variant", "configItem"] => {
                            if let Some(layout) = registry.layouts.last_mut() {
                                layout.variants.push(VariantInfo {
                                    name: name.clone(),
                                    description: description.clone(),
                                });
                            }
                        }
                        [.., "optionList", "group", "configItem"] => {
                            registry.groups.push(OptionGroup {
                                name: name.clone(),
                                description: description.clone(),
                                options: Vec::new(),
                            });
                        }
                        [.., "group", "option", "configItem"] => {
                            if let Some(group) = registry.groups.last_mut() {
                                group.options.push(OptionInfo {
                                    name: name.clone(),
                                    description: description.clone(),
                                });
                            }
                        }
                        _ => {}
                    }
                }
                while let Some(open) = path.pop() {
                    if open == tag {
                        break;
                    }
                }
            }
        }
    }
    registry
}

/// The registry of this system (empty without the file).
pub fn load(services: &Services) -> Registry {
    std::fs::read_to_string(services.path(REGISTRY_PATH))
        .map(|text| parse(&text))
        .unwrap_or_default()
}

/// The entries of a comma list; HyperWM's empty-string marker is the empty list. Entries keep their positions
/// (`",dvorak"` has an empty first entry).
pub fn split_list(text: &str) -> Vec<String> {
    let text = text.trim();
    if text.is_empty() || text == EMPTY_MARKER {
        return Vec::new();
    }
    text.split(',')
        .map(|entry| entry.trim().to_owned())
        .collect()
}

/// A comma list; no entries (or only empty ones) give the empty-string marker.
pub fn join_list(entries: &[String]) -> String {
    if entries.iter().all(String::is_empty) {
        EMPTY_MARKER.to_owned()
    } else {
        entries.join(",")
    }
}

/// The layouts and the variants of the two lists as pairs: the variant list is as long as the layout list (missing
/// variants are empty).
pub fn input_sources(layouts: &str, variants: &str) -> Vec<(String, String)> {
    let variants = split_list(variants);
    split_list(layouts)
        .into_iter()
        .enumerate()
        .filter(|(_, layout)| !layout.is_empty())
        .map(|(at, layout)| (layout, variants.get(at).cloned().unwrap_or_default()))
        .collect()
}

/// The two lists of pairs (the layout list never is the marker: no sources give `us`).
pub fn source_lists(sources: &[(String, String)]) -> (String, String) {
    if sources.is_empty() {
        return ("us".to_owned(), EMPTY_MARKER.to_owned());
    }
    let layouts: Vec<String> = sources.iter().map(|(layout, _)| layout.clone()).collect();
    let variants: Vec<String> = sources.iter().map(|(_, variant)| variant.clone()).collect();
    (layouts.join(","), join_list(&variants))
}

/// The option of `kb_options` in the group `prefix` (`grp`): its first entry that starts with `prefix:`.
pub fn option_of_group(options: &str, prefix: &str) -> Option<String> {
    let start = format!("{prefix}:");
    split_list(options)
        .into_iter()
        .find(|option| option.starts_with(&start))
}

/// `kb_options` with the group's entries replaced by `chosen` (none: removed); the other entries keep their order.
pub fn options_with_group(options: &str, prefix: &str, chosen: Option<&str>) -> String {
    let start = format!("{prefix}:");
    let mut entries: Vec<String> = split_list(options)
        .into_iter()
        .filter(|option| !option.is_empty() && !option.starts_with(&start))
        .collect();
    if let Some(chosen) = chosen.filter(|chosen| !chosen.is_empty()) {
        entries.push(chosen.to_owned());
    }
    join_list(&entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A registry in xkeyboard-config's format (invented content).
    const FIXTURE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE xkbConfigRegistry SYSTEM "xkb.dtd">
<xkbConfigRegistry version="1.1">
  <modelList>
    <model><configItem><name>pc105</name><description>Generic 105-key PC</description></configItem></model>
  </modelList>
  <layoutList>
    <layout>
      <configItem>
        <name>us</name>
        <shortDescription>en</shortDescription>
        <description>English (US)</description>
        <languageList><iso639Id>eng</iso639Id></languageList>
      </configItem>
      <variantList>
        <variant>
          <configItem><name>dvorak</name><description>English (Dvorak)</description></configItem>
        </variant>
        <variant>
          <configItem><name>intl</name><description>English (intl., with dead keys) &amp; more</description></configItem>
        </variant>
      </variantList>
    </layout>
    <layout>
      <configItem><name>pl</name><description>Polish</description></configItem>
    </layout>
  </layoutList>
  <optionList>
    <group allowMultipleSelection="true">
      <!-- the switch -->
      <configItem><name>grp</name><description>Switching to another layout</description></configItem>
      <option><configItem><name>grp:alt_shift_toggle</name><description>Alt+Shift</description></configItem></option>
      <option><configItem><name>grp:win_space_toggle</name><description>Win+Space</description></configItem></option>
    </group>
    <group allowMultipleSelection="false">
      <configItem><name>compose</name><description>Position of Compose key</description></configItem>
      <option><configItem><name>compose:ralt</name><description>Right Alt</description></configItem></option>
    </group>
  </optionList>
</xkbConfigRegistry>
"#;

    #[test]
    fn layouts_variants_and_options_are_read_in_the_files_order() {
        let registry = parse(FIXTURE);
        let names: Vec<&str> = registry.layouts.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["us", "pl"]);
        let us = registry.layout("us").unwrap();
        assert_eq!(us.description, "English (US)");
        assert_eq!(us.variants.len(), 2);
        assert_eq!(
            us.variants[1].description,
            "English (intl., with dead keys) & more"
        );
        assert!(registry.layout("pl").unwrap().variants.is_empty());
        assert_eq!(registry.groups.len(), 2);
        let grp: Vec<&str> = registry
            .options_of("grp")
            .iter()
            .map(|o| o.name.as_str())
            .collect();
        assert_eq!(grp, ["grp:alt_shift_toggle", "grp:win_space_toggle"]);
        assert_eq!(registry.options_of("compose")[0].description, "Right Alt");
        // The model is not a layout; the group items are not layouts either.
        assert_eq!(registry.layouts.len(), 2);
    }

    #[test]
    fn descriptions_fall_back_to_the_names() {
        let registry = parse(FIXTURE);
        assert_eq!(registry.describe("us", ""), "English (US)");
        assert_eq!(registry.describe("us", "dvorak"), "English (Dvorak)");
        assert_eq!(registry.describe("us", "colemak"), "English (US) (colemak)");
        assert_eq!(registry.describe("xx", ""), "xx");
        assert_eq!(registry.describe("xx", "y"), "xx (y)");
    }

    #[test]
    fn a_broken_file_gives_what_was_read() {
        let registry = parse("<xkbConfigRegistry><layoutList><layout><configItem><name>us</name>");
        assert!(registry.layouts.is_empty());
        assert_eq!(parse("").layouts.len(), 0);
    }

    #[test]
    fn the_system_registry_names_the_us_layout_and_its_dvorak_variant() {
        // xkeyboard-config's documented layout `us` and variant `dvorak`; skipped without the file.
        let Ok(text) = std::fs::read_to_string(REGISTRY_PATH) else {
            eprintln!("skipped: {REGISTRY_PATH} is not installed");
            return;
        };
        let registry = parse(&text);
        let us = registry.layout("us").expect("the layout us");
        assert_eq!(us.description, "English (US)");
        assert!(us.variants.iter().any(|variant| variant.name == "dvorak"));
        assert!(!registry.options_of("grp").is_empty());
        assert!(
            registry
                .options_of("compose")
                .iter()
                .any(|option| option.name == "compose:ralt")
        );
    }

    #[test]
    fn comma_lists_keep_positions_and_the_marker_is_empty() {
        assert_eq!(split_list("us,pl"), ["us", "pl"]);
        assert_eq!(split_list(",dvorak"), ["", "dvorak"]);
        assert!(split_list("[[EMPTY]]").is_empty());
        assert!(split_list("").is_empty());
        assert_eq!(join_list(&["".to_owned(), "".to_owned()]), "[[EMPTY]]");
        assert_eq!(join_list(&["".to_owned(), "dvorak".to_owned()]), ",dvorak");
    }

    #[test]
    fn layouts_and_variants_pair_by_position() {
        assert_eq!(
            input_sources("us,pl", ",dvorak"),
            [
                ("us".to_owned(), String::new()),
                ("pl".to_owned(), "dvorak".to_owned())
            ]
        );
        assert_eq!(
            input_sources("us,pl", "[[EMPTY]]"),
            [
                ("us".to_owned(), String::new()),
                ("pl".to_owned(), String::new())
            ]
        );
        // More variants than layouts: the extra ones are dropped.
        assert_eq!(input_sources("us", "a,b").len(), 1);
    }

    #[test]
    fn the_lists_of_sources_round_trip() {
        let sources = vec![
            ("us".to_owned(), "dvorak".to_owned()),
            ("pl".to_owned(), String::new()),
        ];
        let (layouts, variants) = source_lists(&sources);
        assert_eq!((layouts.as_str(), variants.as_str()), ("us,pl", "dvorak,"));
        assert_eq!(input_sources(&layouts, &variants), sources);
        let plain = vec![("us".to_owned(), String::new())];
        assert_eq!(
            source_lists(&plain),
            ("us".to_owned(), "[[EMPTY]]".to_owned())
        );
        assert_eq!(source_lists(&[]), ("us".to_owned(), "[[EMPTY]]".to_owned()));
    }

    #[test]
    fn a_group_of_kb_options_is_replaced_and_the_rest_is_kept() {
        assert_eq!(
            options_with_group(
                "caps:escape,grp:alt_shift_toggle",
                "grp",
                Some("grp:win_space_toggle")
            ),
            "caps:escape,grp:win_space_toggle"
        );
        assert_eq!(
            options_with_group("grp:alt_shift_toggle", "grp", None),
            "[[EMPTY]]"
        );
        assert_eq!(
            options_with_group("[[EMPTY]]", "compose", Some("compose:ralt")),
            "compose:ralt"
        );
        // Both groups at once.
        let both = options_with_group("compose:ralt", "grp", Some("grp:alt_shift_toggle"));
        assert_eq!(both, "compose:ralt,grp:alt_shift_toggle");
        assert_eq!(
            option_of_group(&both, "grp").as_deref(),
            Some("grp:alt_shift_toggle")
        );
        assert_eq!(
            option_of_group(&both, "compose").as_deref(),
            Some("compose:ralt")
        );
        assert_eq!(option_of_group("caps:escape", "grp"), None);
        // `grp_led:` is another group: not touched by `grp`.
        assert_eq!(
            options_with_group("grp_led:caps,grp:alt_shift_toggle", "grp", None),
            "grp_led:caps"
        );
    }
}
