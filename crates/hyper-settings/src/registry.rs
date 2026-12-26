// hyper-shell, no QML counterpart: the pages in navigation order and where each key is placed (docs/SETTINGS.md
// section 4.4).
//
// Owner: settings-core.

use crate::advanced;
use crate::page::PageSpec;
use crate::pages;
use crate::schema::{KeyRef, SchemaModel};

/// The designed pages: the shell's (`pages::shell::pages()`), then the compositor's (`pages::compositor::pages()`),
/// each in its module's order.
pub fn designed_pages() -> Vec<PageSpec> {
    let mut pages = pages::shell::pages();
    pages.extend(pages::compositor::pages());
    pages
}

/// The pages the navigation shows for a model: the designed pages that show in it (`PageSpec::shows_in`), then the
/// Advanced page (`advanced::page_spec`, always).
pub fn shown_pages(model: &SchemaModel) -> Vec<PageSpec> {
    shown_of(designed_pages(), model)
}

/// [`shown_pages`] of given designed pages.
pub(crate) fn shown_of(pages: Vec<PageSpec>, model: &SchemaModel) -> Vec<PageSpec> {
    let mut shown: Vec<PageSpec> = pages
        .into_iter()
        .filter(|page| page.shows_in(model))
        .collect();
    shown.push(advanced::page_spec());
    shown
}

/// The keys only the Advanced page shows: `pages::shell::ADVANCED_ONLY` and `pages::compositor::ADVANCED_ONLY`.
#[allow(
    dead_code,
    reason = "contract API of docs/SETTINGS.md (the page modules may use it)"
)]
pub fn advanced_only() -> Vec<KeyRef> {
    pages::shell::ADVANCED_ONLY
        .iter()
        .chain(pages::compositor::ADVANCED_ONLY)
        .map(|path| KeyRef::new(path))
        .collect()
}

/// The designed page and row that place a key: (page id, row id); `None` for an Advanced-only key or one no page
/// places.
pub fn place_of(pages: &[PageSpec], key: &KeyRef) -> Option<(&'static str, String)> {
    pages.iter().find_map(|page| {
        page.sections
            .iter()
            .flat_map(|section| section.rows.iter())
            .find(|row| row.keys().contains(key))
            .map(|row| (page.id, row.id.clone()))
    })
}

/// What a command-line or IPC target opens: a page id as is; a key path → its designed page and row, else the
/// Advanced page at that key; `None` for anything else (section 3).
pub fn resolve_target(
    pages: &[PageSpec],
    model: &SchemaModel,
    target: &str,
) -> Option<(String, Option<KeyRef>)> {
    if target == advanced::PAGE_ID || pages.iter().any(|page| page.id == target) {
        return Some((target.to_owned(), None));
    }
    if !target.starts_with('/') {
        return None;
    }
    let key = KeyRef::owned(target.to_owned());
    model.key(&key)?;
    match place_of(pages, &key) {
        Some((page, _)) => Some((page.to_owned(), Some(key))),
        None => Some((advanced::PAGE_ID.to_owned(), Some(key))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::{PageGroup, RowSpec, SectionSpec};
    use crate::schema::{COMPOSITOR_SCHEMA, ROOTS, SHELL_SCHEMA};
    use crate::testing;

    /// A fixture page of the compositor's set.
    fn fixture() -> Vec<PageSpec> {
        vec![
            PageSpec {
                id: "compositor/gaps",
                group: PageGroup::Compositor,
                title: "Gaps and borders",
                summary: "Gaps, borders",
                icon: "border_style",
                keywords: &[],
                sections: vec![SectionSpec::new(
                    "Borders",
                    vec![RowSpec::new(
                        "/org/hyperde/hyperwm/general/border-size",
                        "Border size",
                    )],
                )],
            },
            PageSpec {
                id: "shell/dock",
                group: PageGroup::Shell,
                title: "Dock",
                summary: "Pinned apps",
                icon: "dock_to_bottom",
                keywords: &[],
                sections: vec![SectionSpec::untitled(vec![RowSpec::new(
                    "/org/hyperde/shell/pinned-apps",
                    "Pinned apps",
                )])],
            },
        ]
    }

    #[test]
    fn targets_resolve_to_pages_and_keys() {
        let model = testing::model();
        let pages = fixture();
        assert_eq!(
            resolve_target(&pages, &model, "compositor/gaps"),
            Some(("compositor/gaps".to_owned(), None))
        );
        assert_eq!(
            resolve_target(&pages, &model, "advanced"),
            Some(("advanced".to_owned(), None))
        );
        let border = KeyRef::new("/org/hyperde/hyperwm/general/border-size");
        assert_eq!(
            resolve_target(&pages, &model, border.path()),
            Some(("compositor/gaps".to_owned(), Some(border.clone())))
        );
        assert_eq!(
            place_of(&pages, &border),
            Some(("compositor/gaps", border.path().to_owned()))
        );
        // A key no page places (an Advanced-only one): the Advanced page at it.
        let migrated = KeyRef::new("/org/hyperde/shell/settings-json-migrated");
        assert_eq!(
            resolve_target(&pages, &model, migrated.path()),
            Some(("advanced".to_owned(), Some(migrated)))
        );
        assert_eq!(resolve_target(&pages, &model, "bogus"), None);
        assert_eq!(resolve_target(&pages, &model, "/org/hyperde/nope"), None);
    }

    #[test]
    fn pages_without_their_schema_are_not_shown() {
        let shell = std::fs::read_to_string(testing::shell_schema_xml()).unwrap();
        let compositor = std::fs::read_to_string(testing::compositor_schema_xml()).unwrap();
        let without_shell = SchemaModel::from_xml(
            &[
                ("org.hyperde.shell.gschema.xml", &shell),
                ("org.hyperde.hyperwm.gschema.xml", &compositor),
            ],
            &[COMPOSITOR_SCHEMA],
        )
        .unwrap();
        assert!(!without_shell.has_root(SHELL_SCHEMA));
        let shown: Vec<&str> = shown_of(fixture(), &without_shell)
            .iter()
            .map(|page| page.id)
            .collect();
        assert_eq!(shown, ["compositor/gaps", "advanced"]);
        let full = SchemaModel::from_xml(
            &[
                ("org.hyperde.shell.gschema.xml", &shell),
                ("org.hyperde.hyperwm.gschema.xml", &compositor),
            ],
            &ROOTS,
        )
        .unwrap();
        let shown: Vec<&str> = shown_of(fixture(), &full)
            .iter()
            .map(|page| page.id)
            .collect();
        assert_eq!(shown, ["compositor/gaps", "shell/dock", "advanced"]);
        let empty: Vec<&str> = shown_of(fixture(), &SchemaModel::empty())
            .iter()
            .map(|page| page.id)
            .collect();
        assert_eq!(empty, ["advanced"]);
    }

    #[test]
    fn advanced_only_joins_both_lists() {
        let keys = advanced_only();
        assert!(keys.contains(&KeyRef::new("/org/hyperde/shell/settings-json-migrated")));
        assert_eq!(
            keys.len(),
            pages::shell::ADVANCED_ONLY.len() + pages::compositor::ADVANCED_ONLY.len()
        );
    }

    /// Explicit controls of the designed rows fit their keys: number bounds inside the key's range, every choice a
    /// value the key accepts, and an enum key's choices covering all its nicks (otherwise a value could not be chosen
    /// or a pick would be refused).
    #[test]
    fn explicit_controls_fit_their_keys() {
        use crate::controls::ControlKind;
        use crate::page::ControlSpec;
        use crate::schema::KeyKind;
        let model = testing::model();
        let mut problems = Vec::new();
        for page in designed_pages() {
            for row in page.sections.iter().flat_map(|section| section.rows.iter()) {
                let Some(key) = row.key.as_ref().and_then(|key| model.key(key)) else {
                    continue;
                };
                let ControlSpec::Kind(kind) = &row.control else {
                    continue;
                };
                let path = key.key.path();
                match kind {
                    ControlKind::Slider(params) | ControlKind::SpinBox(params) => {
                        let (min, max) = match &key.kind {
                            KeyKind::Integer { min, max, .. } => (*min as f64, *max as f64),
                            KeyKind::Double { min, max, .. } => (*min, *max),
                            other => {
                                problems.push(format!("{path}: a number control on {other:?}"));
                                continue;
                            }
                        };
                        if params.min < min || params.max > max {
                            problems.push(format!(
                                "{path}: {}..{} outside {min}..{max}",
                                params.min, params.max
                            ));
                        }
                    }
                    ControlKind::Choice { options, .. } => {
                        for option in options {
                            if let Err(error) = key.validate(&option.value) {
                                problems.push(format!("{path}: {error}"));
                            }
                        }
                        if let KeyKind::Enum { nicks } = &key.kind {
                            for nick in nicks {
                                if !options.iter().any(|o| o.value.as_str() == Some(nick)) {
                                    problems.push(format!("{path}: no choice for {nick}"));
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        assert!(problems.is_empty(), "{problems:#?}");
    }
}
