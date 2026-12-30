// Ported from DankMaterialShell (MIT):
//   quickshell/Modals/Settings/SettingsSidebar.qml (the search field's behaviour: results in place of the categories,
//   ↑/↓, Return, Escape, "No matches")
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: DMS's search service indexes its own cards; this index holds every shown page, every built row and the GNOME
// panels this system does not serve (docs/SETTINGS.md section 10). The normalisation and
// scoring are the build of 26 December's (its section 8.2), kept.
//
// Owner: settings-core.

use hyper_shell_logic::js::normalize_text;

use crate::data::SchemaModel;
use crate::page::{PageSpec, RowKind};

/// The most results shown.
pub const MAX_RESULTS: usize = 50;

/// Where a result leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A category (its hub or its single page).
    Category { category: &'static str },
    /// A designed page.
    Page { page: &'static str },
    /// A row of a designed page.
    Row { page: &'static str, row: String },
    /// A GNOME panel this system does not serve (docs/SETTINGS.md section 4.6): opening it shows the reason in the
    /// snackbar.
    Absent { reason: &'static str },
}

impl Target {
    /// The order of kinds among equal scores: categories and pages, rows, absent panels.
    pub fn rank(&self) -> u8 {
        match self {
            Target::Category { .. } | Target::Page { .. } => 0,
            Target::Row { .. } => 1,
            Target::Absent { .. } => 2,
        }
    }
}

/// A searchable entry.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Where it leads.
    pub target: Target,
    /// The result's title.
    pub title: String,
    /// The result's second line: `Category › Page › Section` for a row, the page's hint.
    pub context: String,
    /// The icon of the result (the page's or category's).
    pub icon: &'static str,
    /// Normalised texts, by weight: title, keywords, summary, key path, description.
    pub title_text: String,
    pub keyword_text: String,
    pub summary_text: String,
    pub path_text: String,
    pub description_text: String,
}

/// A ranked result.
#[derive(Clone, Debug, PartialEq)]
pub struct SearchResult {
    /// Where it leads.
    pub target: Target,
    /// Title, context and icon as in [`Entry`].
    pub title: String,
    pub context: String,
    pub icon: &'static str,
    /// The score (higher first; ties by [`Target::rank`], then index order).
    pub score: u32,
}

/// The absent GNOME panels (docs/SETTINGS.md section 4.6): (title, keywords, reason).
pub const ABSENT_PANELS: &[(&str, &str, &str)] = &[
    (
        "Multitasking",
        "hot corner screen edges workspaces",
        "Hot corners, screen edges and workspace behaviour are the compositor's, set in its Lua files.",
    ),
    (
        "Search",
        "search providers",
        "This desktop has no search providers to configure.",
    ),
    (
        "Online Accounts",
        "online accounts google nextcloud",
        "Online accounts need GNOME Online Accounts, which is not installed.",
    ),
    (
        "Sharing",
        "sharing remote desktop media file sharing remote login ssh",
        "Sharing needs GNOME's sharing services, which are not installed.",
    ),
    (
        "Color",
        "colour color profiles calibration icc",
        "Colour profiles need colord, which is not installed.",
    ),
    (
        "Wacom Tablet",
        "wacom tablet stylus pen",
        "Tablets are set in the compositor's Lua files.",
    ),
    (
        "Wellbeing",
        "screen time break reminders wellbeing",
        "Screen time and break reminders need GNOME Shell.",
    ),
    (
        "Removable Media",
        "removable media automount autorun usb drive disc camera",
        "Automatic mounting and actions for inserted media need a file manager that follows GNOME's settings; this \
         desktop has none.",
    ),
    (
        "Thunderbolt",
        "thunderbolt usb4 device authorisation authorization",
        "Thunderbolt device authorisation needs bolt, which is not installed.",
    ),
    (
        "Location Services",
        "location services geolocation gps privacy",
        "Location services need GeoClue, which is not installed.",
    ),
];

/// The index (built when the window opens, from the shown pages and the model).
#[derive(Clone, Debug, Default)]
pub struct SearchIndex {
    entries: Vec<Entry>,
}

impl SearchIndex {
    /// The index of the shown pages (their built rows) and the absent panels.
    pub fn build(pages: &[PageSpec], model: &SchemaModel) -> SearchIndex {
        let mut entries = Vec::new();
        for category in &crate::registry::CATEGORIES {
            let of_category: Vec<&PageSpec> = pages
                .iter()
                .filter(|page| page.category == category.id)
                .collect();
            if of_category.is_empty() {
                continue;
            }
            // A category with a hub is a result of its own; a single page is its category.
            if !of_category.iter().any(|page| page.id == category.id) {
                entries.push(Entry {
                    target: Target::Category {
                        category: category.id,
                    },
                    title: category.title.to_owned(),
                    context: category.hint.to_owned(),
                    icon: category.icon,
                    title_text: normalize(category.title),
                    keyword_text: normalize(category.hint),
                    summary_text: String::new(),
                    path_text: normalize(category.id),
                    description_text: String::new(),
                });
            }
            for page in of_category {
                let context = if page.id == category.id {
                    category.hint.to_owned()
                } else {
                    format!("{} › {}", category.title, page.title)
                };
                entries.push(Entry {
                    target: Target::Page { page: page.id },
                    title: page.title.to_owned(),
                    context,
                    icon: page.icon,
                    title_text: normalize(page.title),
                    keyword_text: normalize(&format!("{} {}", page.keywords.join(" "), page.hint)),
                    summary_text: normalize(page.hint),
                    path_text: normalize(page.id),
                    description_text: String::new(),
                });
                for section in &page.sections {
                    for row in &section.rows {
                        if !crate::page::row_builds(row, model) {
                            continue;
                        }
                        let title = match (&row.kind, row.title) {
                            (RowKind::Note(text), "") => *text,
                            (_, title) => title,
                        };
                        if title.is_empty() {
                            continue;
                        }
                        let mut trail = vec![category.title];
                        if page.id != category.id {
                            trail.push(page.title);
                        }
                        if let Some(section) = section.title.filter(|title| !title.is_empty()) {
                            trail.push(section);
                        }
                        let mut paths = Vec::new();
                        let mut descriptions = Vec::new();
                        for key in &row.placed_keys() {
                            paths.push(format!("{} {}", key.path(), key.name()));
                            if let Some(info) = model.key(key) {
                                descriptions.push(format!("{} {}", info.summary, info.description));
                            }
                        }
                        entries.push(Entry {
                            target: Target::Row {
                                page: page.id,
                                row: row.id.clone(),
                            },
                            title: title.to_owned(),
                            context: trail.join(" › "),
                            icon: page.icon,
                            title_text: normalize(title),
                            keyword_text: normalize(&row.keywords.join(" ")),
                            summary_text: normalize(&format!(
                                "{} {} {}",
                                row.summary.unwrap_or_default(),
                                row.read_only.unwrap_or_default(),
                                trail.join(" ")
                            )),
                            path_text: normalize(&paths.join(" ")),
                            description_text: normalize(&descriptions.join(" ")),
                        });
                    }
                }
            }
        }
        for &(title, keywords, reason) in ABSENT_PANELS {
            entries.push(Entry {
                target: Target::Absent { reason },
                title: title.to_owned(),
                context: reason.to_owned(),
                icon: "block",
                title_text: normalize(title),
                keyword_text: normalize(keywords),
                summary_text: String::new(),
                path_text: String::new(),
                description_text: String::new(),
            });
        }
        SearchIndex { entries }
    }

    /// Its entries in index order.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The results of a query, at most `limit`, best first.
    pub fn search(&self, query: &str, limit: usize) -> Vec<SearchResult> {
        let words: Vec<String> = normalize(query)
            .split(' ')
            .filter(|word| !word.is_empty())
            .map(str::to_owned)
            .collect();
        if words.is_empty() {
            return Vec::new();
        }
        let mut results: Vec<(usize, SearchResult)> = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                let mut total = score(entry, &words)?;
                let query = words.join(" ");
                if entry.title_text.starts_with(&query) {
                    total += 50;
                }
                Some((
                    index,
                    SearchResult {
                        target: entry.target.clone(),
                        title: entry.title.clone(),
                        context: entry.context.clone(),
                        icon: entry.icon,
                        score: total,
                    },
                ))
            })
            .collect();
        results.sort_by(|(a_index, a), (b_index, b)| {
            b.score
                .cmp(&a.score)
                .then(a.target.rank().cmp(&b.target.rank()))
                .then(a_index.cmp(b_index))
        });
        results
            .into_iter()
            .take(limit)
            .map(|(_, result)| result)
            .collect()
    }
}

/// Text as the search compares it: `hyper_shell_logic::js::normalize_text`, then `-`, `_`, `.`, `:` and `/` as
/// spaces, runs of white space as one space.
pub fn normalize(text: &str) -> String {
    let lowered = normalize_text(text);
    let spaced: String = lowered
        .chars()
        .map(|c| match c {
            '-' | '_' | '.' | ':' | '/' => ' ',
            c if c.is_whitespace() => ' ',
            c => c,
        })
        .collect();
    spaced
        .split(' ')
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether a word of `text` starts with `word`.
fn word_prefix(text: &str, word: &str) -> bool {
    text.split(' ').any(|candidate| candidate.starts_with(word))
}

/// The score of an entry for the query's words: `None` unless every word matches somewhere; per word its best of
/// title word-prefix 100, title substring 60, keyword word-prefix 50, summary or context substring 30, path substring
/// 20, description substring 10.
pub fn score(entry: &Entry, words: &[String]) -> Option<u32> {
    let mut total = 0;
    for word in words {
        let best = if word_prefix(&entry.title_text, word) {
            100
        } else if entry.title_text.contains(word.as_str()) {
            60
        } else if word_prefix(&entry.keyword_text, word) {
            50
        } else if entry.summary_text.contains(word.as_str()) {
            30
        } else if entry.path_text.contains(word.as_str()) {
            20
        } else if entry.description_text.contains(word.as_str()) {
            10
        } else {
            return None;
        };
        total += best;
    }
    Some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(title: &str, keywords: &str, summary: &str, path: &str, description: &str) -> Entry {
        Entry {
            target: Target::Page { page: "t" },
            title: title.to_owned(),
            context: String::new(),
            icon: "settings",
            title_text: normalize(title),
            keyword_text: normalize(keywords),
            summary_text: normalize(summary),
            path_text: normalize(path),
            description_text: normalize(description),
        }
    }

    fn words(query: &str) -> Vec<String> {
        normalize(query).split(' ').map(str::to_owned).collect()
    }

    #[test]
    fn texts_normalise_to_lower_case_words() {
        assert_eq!(normalize("Border_Size"), "border size");
        assert_eq!(normalize("Écran"), "ecran");
        assert_eq!(
            normalize("  /org/hyperde/hyperwm:general.gaps-in "),
            "org hyperde hyperwm general gaps in"
        );
    }

    #[test]
    fn scores_by_where_each_word_matches() {
        let e = entry(
            "Border size",
            "outline frame",
            "Thickness of borders",
            "/a/border-size",
            "pixels",
        );
        // Title word-prefix 100 each.
        assert_eq!(score(&e, &words("bor siz")), Some(200));
        // A title substring (not a word's start): 60.
        assert_eq!(score(&e, &words("rder")), Some(60));
        // Keyword word-prefix 50, summary substring 30, path substring 20, description substring 10.
        assert_eq!(score(&e, &words("frame")), Some(50));
        assert_eq!(score(&e, &words("thick")), Some(30));
        assert_eq!(score(&e, &words("a border")), Some(20 + 100));
        assert_eq!(score(&e, &words("pixel")), Some(10));
        assert_eq!(score(&e, &words("border nothing")), None);
    }

    #[test]
    fn results_rank_by_score_then_kind_then_order() {
        let mut row = entry("Wi-Fi", "", "", "", "");
        row.target = Target::Row {
            page: "network/wifi",
            row: "network/wifi/enabled".into(),
        };
        let page = entry("Wi-Fi", "wireless", "", "", "");
        let mut absent = entry("Online Accounts", "", "", "", "");
        absent.target = Target::Absent { reason: "r" };
        let index = SearchIndex {
            entries: vec![row.clone(), page.clone(), absent],
        };
        // Both "Wi-Fi" entries score 100 + 100 + 50 (the title starts with the query); the page ranks before the row.
        let results = index.search("wi fi", 10);
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].target, page.target);
        assert_eq!(results[1].target, row.target);
        assert!(index.search("", 10).is_empty());
        assert_eq!(index.search("online", 10).len(), 1);
    }

    #[test]
    fn the_index_holds_pages_rows_and_absent_panels() {
        use crate::page::{RowSpec, SectionSpec};
        let model = crate::testing::model_with_gnome();
        let pages = vec![
            PageSpec::new("network/proxy", "network", "Proxy", "vpn_lock")
                .hint("GNOME's proxy")
                .section(SectionSpec::new(
                    "Manual",
                    vec![
                        RowSpec::key("/system/proxy/mode", "Proxy").keywords(&["socks"]),
                        RowSpec::key("/org/gnome/desktop/interface/no-such-key", "Missing"),
                    ],
                )),
            PageSpec::new("network/wifi", "network", "Wi-Fi", "wifi"),
        ];
        let index = SearchIndex::build(&pages, &model);
        let entries = index.entries();
        // The category (it has a hub), its pages, the built row (the missing key's row is not built).
        assert_eq!(
            entries[0].target,
            Target::Category {
                category: "network"
            }
        );
        assert_eq!(
            entries[1].target,
            Target::Page {
                page: "network/proxy"
            }
        );
        assert_eq!(
            entries[2].target,
            Target::Row {
                page: "network/proxy",
                row: "/system/proxy/mode".into()
            }
        );
        assert_eq!(entries[2].context, "Network › Proxy › Manual");
        assert!(!entries.iter().any(|entry| entry.title == "Missing"));
        // Keys are not entries of their own: a key no row places is set in the Lua files only.
        assert!(
            !entries
                .iter()
                .any(|entry| entry.path_text.contains("autoconfig-url"))
        );
        // The absent panels (docs/SETTINGS.md section 4.6), found by name and answered with their reasons.
        let results = index.search("online accounts", 5);
        assert_eq!(
            results[0].target,
            Target::Absent {
                reason: "Online accounts need GNOME Online Accounts, which is not installed."
            }
        );
        // GNOME's panels this system cannot serve, also those with installed schemas nothing here reads
        // (media handling, location): found by name, answered with the reason.
        for (query, reason) in [
            (
                "removable media",
                "Automatic mounting and actions for inserted media need a file manager that follows GNOME's \
                 settings; this desktop has none.",
            ),
            (
                "thunderbolt",
                "Thunderbolt device authorisation needs bolt, which is not installed.",
            ),
            (
                "location services",
                "Location services need GeoClue, which is not installed.",
            ),
        ] {
            assert!(
                index
                    .search(query, 10)
                    .iter()
                    .any(|result| result.target == Target::Absent { reason }),
                "{query}"
            );
        }
        // Keywords find rows.
        assert!(
            index
                .search("socks", 10)
                .iter()
                .any(|result| result.title == "Proxy")
        );
        assert_eq!(
            index.search("wi fi", 1)[0].target,
            Target::Page {
                page: "network/wifi"
            }
        );
    }

    #[test]
    fn absent_panels_that_point_to_the_compositor_say_the_lua_files() {
        // The compositor has no pages here: an answer that leads to it names its Lua files, and the contract's table
        // of 4.6 has the same words.
        let contract = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/SETTINGS.md"),
        )
        .expect("the contract");
        let mut pointing = 0;
        for (title, _, reason) in ABSENT_PANELS {
            assert!(
                contract.contains(&format!("| {title} | \"{reason}\" |"))
                    || contract.contains(&format!("\"{reason}\"")),
                "{title}: the reason is in section 4.6"
            );
            assert!(
                !reason.contains("Desktop › Compositor"),
                "{title}: {reason}"
            );
            if reason.contains("Lua files") {
                pointing += 1;
                assert!(!reason.contains("installed"), "{title}: {reason}");
            }
        }
        assert_eq!(pointing, 2, "Multitasking and Wacom Tablet");
    }

    #[test]
    fn mobile_network_is_a_page_of_the_network_category_not_an_absent_panel() {
        // ModemManager is installed here: GNOME's Mobile Network panel has a page (`network/mobile`), and the search
        // leads there instead of answering that the desktop has no such settings.
        assert!(
            !ABSENT_PANELS
                .iter()
                .any(|(title, _, _)| *title == "Mobile Network")
        );
        let model = crate::testing::model_with_gnome();
        let pages = crate::registry::designed_pages();
        let index = SearchIndex::build(&pages, &model);
        for query in [
            "mobile network",
            "mobile data",
            "cellular",
            "apn",
            "sim card",
        ] {
            let results = index.search(query, 5);
            assert!(
                results.iter().any(|result| result.target
                    == Target::Page {
                        page: "network/mobile"
                    }),
                "{query}: {results:?}"
            );
            assert!(
                !results
                    .iter()
                    .any(|result| matches!(result.target, Target::Absent { .. })),
                "{query}: no absent answer"
            );
        }
    }
}
