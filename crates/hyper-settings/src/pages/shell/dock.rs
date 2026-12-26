// hyper-shell, no QML counterpart: the page "Dock" (the apps pinned to the dock; docs/SETTINGS.md section 4.6).
//
// Owner: settings-pages-shell.

use crate::page::{PageGroup, PageSpec, RowSpec, SectionSpec};

/// The page's id.
pub const ID: &str = "shell/dock";

/// The page.
pub fn page() -> PageSpec {
    PageSpec {
        id: ID,
        group: PageGroup::Shell,
        title: "Dock",
        summary: "Pinned apps",
        icon: "dock_to_bottom",
        keywords: &["favourites", "favorites", "taskbar", "launcher"],
        sections: vec![SectionSpec::new(
            "Apps",
            vec![
                RowSpec::new("/org/hyperde/shell/pinned-apps", "Pinned apps")
                    .summary("Desktop entry ids of apps for the dock. The shell moves them into the home screen layout and empties this list.")
                    .keywords(&["pin", "favourite", "favorite"]),
            ],
        )],
    }
}

#[cfg(test)]
mod tests {
    use hypertk::dconf::Variant;

    use super::*;
    use crate::pages::shell::widgets::testing::{get, mount, part, row_control, set, tap};
    use crate::testing;

    #[test]
    fn the_pinned_apps_list_follows_the_key_and_adds_entries() {
        let key = "/org/hyperde/shell/pinned-apps";
        let (window, context) = testing::context(700.0, 700.0);
        let control = row_control(&context, &page(), key);
        mount(&window, &control, Some(600.0));
        assert_eq!(control.value_text().get(), "0 items");
        set(
            &context,
            key,
            Variant::string_array(&["org.example.A.desktop", "org.example.B.desktop"]),
        );
        assert_eq!(control.value_text().get(), "2 items");
        // "Add" appends an empty entry, which is written only once it has text.
        tap(&window, &part(&control, "add"));
        assert_eq!(
            get(&context, key),
            Variant::string_array(&["org.example.A.desktop", "org.example.B.desktop"])
        );
    }
}
