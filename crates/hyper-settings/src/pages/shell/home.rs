// hyper-shell, no QML counterpart: the page "Home screen" (putting the apps and folders and the app suggestions back; docs/SETTINGS.md section 4.6).
//
// Owner: settings-pages-shell.

use crate::controls::ControlKind;
use crate::page::{PageGroup, PageSpec, RowSpec, SectionSpec};

/// The page's id.
pub const ID: &str = "shell/home";

/// The page.
pub fn page() -> PageSpec {
    PageSpec {
        id: ID,
        group: PageGroup::Shell,
        title: "Home screen",
        summary: "Reset the layout and app suggestions",
        icon: "home",
        keywords: &["desktop", "apps", "folders", "launcher", "layout"],
        sections: vec![SectionSpec::new(
            "Reset",
            vec![
                RowSpec::new("/org/hyperde/shell/home-items", "Home screen layout")
                    .summary("Puts the apps and folders of the desktop, the dock and All apps back where the shell first placed them.")
                    .control(ControlKind::reset_action(
                        "Reset home screen",
                        Some("The apps and folders of your desktop, the dock and All apps go back to their defaults."),
                    )),
                RowSpec::new("/org/hyperde/shell/apps-launched", "App suggestions")
                    .summary("The shell sorts apps by when you last opened them; this makes it forget.")
                    .control(ControlKind::reset_action(
                        "Clear app suggestions",
                        Some("The shell forgets when you last opened each app, so the lists sorted by recent use start over."),
                    )),
            ],
        )],
    }
}

#[cfg(test)]
mod tests {
    use hypertk::dconf::{Variant, VariantType};

    use super::*;
    use crate::overlay::OverlayKind;
    use crate::pages::shell::widgets::testing::{get, mount, printed, row_control, set, tap};
    use crate::testing;

    /// Taps a reset row's button: the confirmation shows, Cancel keeps the value, the button's own label resets it.
    fn check_reset(row: &str, label: &str, changed: Variant, default_text: &str) {
        let (window, context) = testing::context(700.0, 600.0);
        let control = row_control(&context, &page(), row);
        mount(&window, &control, None);
        set(&context, row, changed.clone());
        assert_eq!(control.value_text().get(), label);
        tap(&window, control.item());
        assert_eq!(context.overlay.kind(), OverlayKind::Dialog);
        let entries: Vec<String> = context
            .overlay
            .entries()
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert_eq!(entries, ["Cancel", label]);
        assert!(context.overlay.activate("Cancel"));
        assert_eq!(get(&context, row), changed);
        tap(&window, control.item());
        assert!(context.overlay.activate(label));
        assert_eq!(printed(&context, row), default_text);
        assert!(
            !context
                .store
                .value(&crate::pages::shell::widgets::testing::key(row))
                .unwrap()
                .is_set()
                .get()
        );
    }

    #[test]
    fn resetting_the_home_screen_asks_first_and_restores_the_default() {
        check_reset(
            "/org/hyperde/shell/home-items",
            "Reset home screen",
            Variant::String("{\"version\": 1}".to_owned()),
            "'{}'",
        );
    }

    #[test]
    fn clearing_the_app_suggestions_asks_first_and_restores_the_default() {
        check_reset(
            "/org/hyperde/shell/apps-launched",
            "Clear app suggestions",
            Variant::parse(
                "{'org.example.App.desktop': 5}",
                Some(&VariantType::new("a{sx}").unwrap()),
            )
            .unwrap(),
            "{}",
        );
    }
}
