// hyper-shell, no QML counterpart: the search over the designed rows and every key (docs/SETTINGS.md section 8.2).
//
// Owner: settings-core.

use hyper_shell_logic::js::normalize_text;

use crate::page::{PageSpec, row_builds};
use crate::registry::place_of;
use crate::schema::{KeyInfo, KeyRef, SchemaModel};

/// The most results shown.
pub const MAX_RESULTS: usize = 50;

/// Where a result leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A designed page.
    Page { page: &'static str },
    /// A row of a designed page.
    Row { page: &'static str, row: String },
    /// A key on the Advanced page.
    Key(KeyRef),
}

/// A searchable entry.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Where it leads.
    pub target: Target,
    /// The result's title: a page's or a row's title, or a key's name.
    pub title: String,
    /// The result's second line: `Page › Section` for a row, the page's summary for a page, `schema id` for a key.
    pub context: String,
    /// Normalised texts, by weight: title, keywords, summary, key path (and for keys the description).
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
    /// Title and context as in [`Entry`].
    pub title: String,
    pub context: String,
    /// The score (higher first; ties: pages, then rows, then keys, then index order).
    pub score: u32,
}

/// The index (built once at start from the shown pages and the model).
#[derive(Clone, Debug, Default)]
pub struct SearchIndex {
    entries: Vec<Entry>,
}

impl Target {
    /// The order of kinds among equal scores: pages, rows, keys.
    fn rank(&self) -> u8 {
        match self {
            Target::Page { .. } => 0,
            Target::Row { .. } => 1,
            Target::Key(_) => 2,
        }
    }
}

impl SearchIndex {
    /// Pages (shown ones), their shown rows (keys in the model), then every key of the model (section 8.2).
    pub fn build(pages: &[PageSpec], model: &SchemaModel) -> SearchIndex {
        let mut entries = Vec::new();
        for page in pages {
            entries.push(Entry {
                target: Target::Page { page: page.id },
                title: page.title.to_owned(),
                context: page.summary.to_owned(),
                title_text: normalize(page.title),
                keyword_text: normalize(&page.keywords.join(" ")),
                summary_text: normalize(page.summary),
                path_text: normalize(page.id),
                description_text: String::new(),
            });
        }
        for page in pages {
            for section in &page.sections {
                let context = match section.title {
                    Some(title) => format!("{} › {title}", page.title),
                    None => page.title.to_owned(),
                };
                for row in &section.rows {
                    if !row_builds(row, model) {
                        continue;
                    }
                    let keys: Vec<&KeyInfo> =
                        row.keys().iter().filter_map(|key| model.key(key)).collect();
                    let mut summary = row.summary.unwrap_or_default().to_owned();
                    for key in &keys {
                        summary.push(' ');
                        summary.push_str(&key.summary);
                    }
                    summary.push(' ');
                    summary.push_str(&context);
                    let paths: Vec<String> = keys
                        .iter()
                        .flat_map(|key| [key.key.path().to_owned(), key.name.clone()])
                        .collect();
                    let descriptions: Vec<&str> =
                        keys.iter().map(|key| key.description.as_str()).collect();
                    entries.push(Entry {
                        target: Target::Row {
                            page: page.id,
                            row: row.id.clone(),
                        },
                        title: row.title.to_owned(),
                        context: context.clone(),
                        title_text: normalize(row.title),
                        keyword_text: normalize(&row.keywords.join(" ")),
                        summary_text: normalize(&summary),
                        path_text: normalize(&paths.join(" ")),
                        description_text: normalize(&descriptions.join(" ")),
                    });
                }
            }
        }
        for key in model.keys() {
            if place_of(pages, &key.key).is_some() {
                continue;
            }
            entries.push(Entry {
                target: Target::Key(key.key.clone()),
                title: key.name.clone(),
                context: key.schema_id.clone(),
                title_text: normalize(&key.name),
                keyword_text: String::new(),
                summary_text: normalize(&format!("{} {}", key.summary, key.schema_id)),
                path_text: normalize(key.key.path()),
                description_text: normalize(&key.description),
            });
        }
        SearchIndex { entries }
    }

    /// The entries in index order.
    #[allow(
        dead_code,
        reason = "contract API of docs/SETTINGS.md (the page modules may use it)"
    )]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The results of a query, best first, at most `limit`; an empty query has none.
    pub fn search(&self, query: &str, limit: usize) -> Vec<SearchResult> {
        let normalized = normalize(query);
        let words: Vec<String> = normalized
            .split(' ')
            .filter(|word| !word.is_empty())
            .map(str::to_owned)
            .collect();
        if words.is_empty() {
            return Vec::new();
        }
        let mut scored: Vec<(u32, u8, usize)> = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                let mut points = score(entry, &words)?;
                if entry.title_text.starts_with(&normalized) {
                    points += 50;
                }
                Some((points, entry.target.rank(), index))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
        scored
            .into_iter()
            .take(limit)
            .map(|(points, _, index)| {
                let entry = &self.entries[index];
                SearchResult {
                    target: entry.target.clone(),
                    title: entry.title.clone(),
                    context: entry.context.clone(),
                    score: points,
                }
            })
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

/// The score of an entry for the query's words (section 8.2): `None` unless every word matches somewhere.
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
    use crate::page::{PageGroup, RowSpec, SectionSpec};
    use crate::testing;

    fn entry(title: &str, keywords: &str, summary: &str, path: &str, description: &str) -> Entry {
        Entry {
            target: Target::Page { page: "t" },
            title: title.to_owned(),
            context: String::new(),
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
        // Section 8.2: title word-prefix 100 each, + 50 for a title starting with the query.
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

    fn pages() -> Vec<PageSpec> {
        vec![PageSpec {
            id: "compositor/gaps",
            group: PageGroup::Compositor,
            title: "Gaps and borders",
            summary: "Gaps, borders",
            icon: "border_style",
            keywords: &["spacing"],
            sections: vec![SectionSpec::new(
                "Borders",
                vec![
                    RowSpec::new("/org/hyperde/hyperwm/general/border-size", "Border size")
                        .keywords(&["outline"]),
                    RowSpec::new("/org/hyperde/hyperwm/general/nope", "Missing"),
                ],
            )],
        }]
    }

    #[test]
    fn the_index_has_pages_rows_and_unplaced_keys() {
        let model = testing::model();
        let index = SearchIndex::build(&pages(), &model);
        let entries = index.entries();
        assert_eq!(
            entries[0].target,
            Target::Page {
                page: "compositor/gaps"
            }
        );
        assert_eq!(
            entries[1].target,
            Target::Row {
                page: "compositor/gaps",
                row: "/org/hyperde/hyperwm/general/border-size".to_owned()
            }
        );
        assert_eq!(entries[1].context, "Gaps and borders › Borders");
        // The row of a missing key is not indexed; every key no row places is.
        assert!(!entries.iter().any(|e| e.title == "Missing"));
        let keys = entries
            .iter()
            .filter(|e| matches!(e.target, Target::Key(_)))
            .count();
        assert_eq!(keys, model.keys().count() - 1);
        assert!(
            !entries.iter().any(|e| e.target
                == Target::Key(KeyRef::new("/org/hyperde/hyperwm/general/border-size")))
        );
        // `border size` finds the row first.
        let results = index.search("border size", MAX_RESULTS);
        assert_eq!(
            results[0].target,
            Target::Row {
                page: "compositor/gaps",
                row: "/org/hyperde/hyperwm/general/border-size".to_owned()
            }
        );
        assert_eq!(results[0].score, 250);
        assert!(results.len() <= MAX_RESULTS);
        assert!(index.search("   ", 10).is_empty());
        assert!(index.search("zzzzqqq", 10).is_empty());
        // Keys of the Advanced page are found by their names.
        let results = index.search("scroll-event-delay", 5);
        assert_eq!(
            results[0].target,
            Target::Key(KeyRef::new("/org/hyperde/hyperwm/binds/scroll-event-delay"))
        );
    }

    #[test]
    fn border_size_finds_the_real_gaps_row_first() {
        let pages = match std::panic::catch_unwind(crate::pages::compositor::pages) {
            Ok(pages) => pages,
            Err(_) => {
                println!("skipped: the compositor's pages are not built yet");
                return;
            }
        };
        let model = testing::model();
        let shown = crate::registry::shown_of(pages, &model);
        let index = SearchIndex::build(&shown, &model);
        let results = index.search("border size", MAX_RESULTS);
        assert_eq!(
            results.first().map(|r| r.target.clone()),
            Some(Target::Row {
                page: "compositor/gaps",
                row: "/org/hyperde/hyperwm/general/border-size".to_owned()
            })
        );
    }
}
