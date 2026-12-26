// hyper-shell, no QML counterpart: the page "Lock screen" (locking when idle, while locked and before suspend: the idle schema's lock keys; docs/SETTINGS.md section 4.6).
//
// Owner: settings-pages-shell.

use super::common::seconds;
use crate::page::{PageGroup, PageSpec, RowSpec, SectionSpec};

/// The page's id.
pub const ID: &str = "shell/lock";

/// The page. The lock screen itself has no setting; its timings belong to the idle policy
/// (`org.hyperde.shell.idle`, docs/SHELL-P4.md section 11).
pub fn page() -> PageSpec {
    PageSpec {
        id: ID,
        group: PageGroup::Shell,
        title: "Lock screen",
        summary: "When the session locks",
        icon: "lock",
        keywords: &["password", "security", "idle", "timeout", "suspend"],
        sections: vec![
            SectionSpec::new(
                "Lock after",
                vec![
                    seconds("/org/hyperde/shell/idle/lock-ac", "On AC power")
                        .summary("Locks the session after this much time without input; 0 never locks it.")
                        .keywords(&["idle", "timeout", "automatic"]),
                    seconds("/org/hyperde/shell/idle/lock-battery", "On battery")
                        .summary("Locks the session after this much time without input; 0 never locks it.")
                        .keywords(&["idle", "timeout", "automatic"]),
                ],
            )
            .footer("The idle times only count while idle timeouts are on, under Idle and power."),
            SectionSpec::new(
                "While locked",
                vec![
                    seconds("/org/hyperde/shell/idle/locked-displays-off", "Turn displays off after")
                        .summary("Switches the displays off after this much time without input while the lock screen is up; 0 keeps them on.")
                        .keywords(&["screen", "blank", "dpms"]),
                    RowSpec::new("/org/hyperde/shell/idle/lock-before-suspend", "Lock before suspend")
                        .summary("Locks the session before the system goes to sleep."),
                ],
            ),
        ],
    }
}

#[cfg(test)]
mod tests {
    use hypertk::dconf::Variant;

    use super::*;
    use crate::pages::shell::widgets::testing::{get, mount, part, printed, row_control, set, tap};
    use crate::testing;

    #[test]
    fn the_lock_times_are_seconds_and_zero_means_never() {
        for (key, default) in [
            ("/org/hyperde/shell/idle/lock-ac", "0 s"),
            ("/org/hyperde/shell/idle/lock-battery", "0 s"),
            ("/org/hyperde/shell/idle/locked-displays-off", "60 s"),
        ] {
            let (window, context) = testing::context(700.0, 600.0);
            let control = row_control(&context, &page(), key);
            mount(&window, &control, None);
            assert_eq!(control.value_text().get(), default, "{key}");
            tap(&window, &part(&control, "increment"));
            let after = get(&context, key);
            let Variant::Uint32(seconds) = after else {
                panic!("{key}: {after:?}");
            };
            assert_eq!(seconds, if default == "60 s" { 90 } else { 30 }, "{key}");
            // Back down to the lowest value, which is 0.
            for _ in 0..5 {
                tap(&window, &part(&control, "decrement"));
            }
            assert_eq!(get(&context, key), Variant::Uint32(0), "{key}");
            assert_eq!(control.value_text().get(), "0 s");
        }
    }

    #[test]
    fn lock_before_suspend_is_a_switch_that_follows_the_key() {
        let key = "/org/hyperde/shell/idle/lock-before-suspend";
        let (window, context) = testing::context(700.0, 600.0);
        let control = row_control(&context, &page(), key);
        mount(&window, &control, None);
        assert_eq!(printed(&context, key), "true");
        tap(&window, control.item());
        assert_eq!(printed(&context, key), "false");
        set(&context, key, Variant::Boolean(true));
        assert_eq!(control.value_text().get(), "On");
    }
}
