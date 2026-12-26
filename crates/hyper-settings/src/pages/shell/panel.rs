// hyper-shell, no QML counterpart: the page "Status bar" (the shell's panel; docs/SETTINGS.md section 4.6).
//
// Owner: settings-pages-shell.

use crate::page::{PageGroup, PageSpec};

/// The page's id.
pub const ID: &str = "shell/panel";

/// The page. The panel has no key of its own in the shell's schema, so the page has no row and is not shown
/// (section 4.5); it takes its place as soon as the schema has one.
pub fn page() -> PageSpec {
    PageSpec {
        id: ID,
        group: PageGroup::Shell,
        title: "Status bar",
        summary: "The panel along the top edge",
        icon: "top_panel_open",
        keywords: &["panel", "clock", "indicators"],
        sections: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    #[test]
    fn the_page_has_no_row_so_it_is_not_shown() {
        let page = page();
        assert!(page.keys().is_empty());
        assert!(!page.shows_in(&testing::model()));
    }
}
