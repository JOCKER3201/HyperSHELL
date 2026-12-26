// hyper-shell, no QML counterpart: the page "Notifications" (Do Not Disturb; docs/SETTINGS.md section 4.6).
//
// Owner: settings-pages-shell.

use crate::page::{PageGroup, PageSpec, RowSpec, SectionSpec};

/// The page's id.
pub const ID: &str = "shell/notifications";

/// The page.
pub fn page() -> PageSpec {
    PageSpec {
        id: ID,
        group: PageGroup::Shell,
        title: "Notifications",
        summary: "Do Not Disturb",
        icon: "notifications",
        keywords: &["dnd", "silent", "quiet", "popups"],
        sections: vec![SectionSpec::untitled(vec![
            RowSpec::new("/org/hyperde/shell/do-not-disturb", "Do Not Disturb")
                .summary("Notifications arrive without popping up.")
                .keywords(&["dnd", "silent", "quiet"]),
        ])],
    }
}

#[cfg(test)]
mod tests {
    use hypertk::dconf::Variant;

    use super::*;
    use crate::pages::shell::widgets::testing::{mount, printed, row_control, set, tap};
    use crate::testing;

    #[test]
    fn do_not_disturb_is_written_and_follows_external_changes() {
        let key = "/org/hyperde/shell/do-not-disturb";
        let (window, context) = testing::context(700.0, 600.0);
        let control = row_control(&context, &page(), key);
        mount(&window, &control, None);
        assert_eq!(printed(&context, key), "false");
        tap(&window, control.item());
        assert_eq!(printed(&context, key), "true");
        assert_eq!(control.value_text().get(), "On");
        set(&context, key, Variant::Boolean(false));
        assert_eq!(control.value_text().get(), "Off");
    }
}
