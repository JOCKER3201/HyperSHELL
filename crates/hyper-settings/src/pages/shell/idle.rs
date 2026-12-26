// hyper-shell, no QML counterpart: the page "Idle and power" (the idle policy's stages: dimming, turning the displays off and suspending, on AC power and on battery; docs/SETTINGS.md section 4.6 and 4.6.1).
//
// Owner: settings-pages-shell.

use super::common::seconds;
use crate::controls::{ControlKind, Unit};
use crate::page::{Condition, PageGroup, PageSpec, RowSpec, SectionSpec};
use crate::schema::KeyRef;

/// The page's id.
pub const ID: &str = "shell/idle";

/// The key that turns the idle stages on.
const ENABLED: KeyRef = KeyRef::new("/org/hyperde/shell/idle/enabled");

/// The labels of `org.hyperde.shell.SuspendAction`'s nicks (logind's sleep methods; docs/SHELL-P5.md section 5).
const SUSPEND_ACTIONS: [(&str, &str); 4] = [
    ("suspend", "Suspend"),
    ("hibernate", "Hibernate"),
    ("suspend-then-hibernate", "Suspend then hibernate"),
    ("hybrid-sleep", "Hybrid sleep"),
];

/// The page.
pub fn page() -> PageSpec {
    let running = Condition::True(ENABLED);
    let stage = |path: &'static str, title: &'static str, summary: &'static str| {
        seconds(path, title)
            .summary(summary)
            .enabled_when(running.clone())
    };
    PageSpec {
        id: ID,
        group: PageGroup::Shell,
        title: "Idle and power",
        summary: "Dimming, displays off, suspend",
        icon: "bedtime",
        keywords: &["sleep", "timeout", "power saving", "battery", "inactive", "hibernate"],
        sections: vec![
            SectionSpec::untitled(vec![
                RowSpec::new("/org/hyperde/shell/idle/enabled", "Idle timeouts")
                    .summary("Dims the screen, locks the session, turns the displays off and suspends after their times. Off, none of these comes; the screen saver has its own switch."),
            ]),
            SectionSpec::new(
                "When plugged in",
                vec![
                    stage(
                        "/org/hyperde/shell/idle/dim-ac",
                        "Dim the screen after",
                        "Time without input before the screen dims; 0 never dims it.",
                    ),
                    stage(
                        "/org/hyperde/shell/idle/displays-off-ac",
                        "Turn displays off after",
                        "Time without input before the displays switch off; 0 keeps them on.",
                    ),
                    stage(
                        "/org/hyperde/shell/idle/suspend-ac",
                        "Suspend after",
                        "Time without input before the system sleeps; 0 never sleeps.",
                    ),
                ],
            ),
            SectionSpec::new(
                "On battery",
                vec![
                    stage(
                        "/org/hyperde/shell/idle/dim-battery",
                        "Dim the screen after",
                        "Time without input before the screen dims; 0 never dims it.",
                    ),
                    stage(
                        "/org/hyperde/shell/idle/displays-off-battery",
                        "Turn displays off after",
                        "Time without input before the displays switch off; 0 keeps them on.",
                    ),
                    stage(
                        "/org/hyperde/shell/idle/suspend-battery",
                        "Suspend after",
                        "Time without input before the system sleeps; 0 never sleeps.",
                    ),
                ],
            ),
            SectionSpec::new(
                "Dimming",
                vec![
                    RowSpec::new("/org/hyperde/shell/idle/dim-level", "Dim level")
                        .summary("How dark the screen gets while it is dimmed.")
                        .control(ControlKind::slider(0.1, 0.9, 0.05, Unit::Fraction))
                        .enabled_when(running.clone()),
                    RowSpec::new("/org/hyperde/shell/idle/fade-seconds", "Fade to black")
                        .summary("How long the screen fades to black before it locks and before the displays turn off; 0 skips the fade.")
                        .unit(Unit::Seconds)
                        .enabled_when(running.clone()),
                ],
            ),
            SectionSpec::new(
                "Suspend",
                vec![
                    RowSpec::new("/org/hyperde/shell/idle/suspend-action-ac", "Sleep method when plugged in")
                        .summary("What suspending does on AC power.")
                        .labels(&SUSPEND_ACTIONS)
                        .enabled_when(running.clone()),
                    RowSpec::new("/org/hyperde/shell/idle/suspend-action-battery", "Sleep method on battery")
                        .summary("What suspending does on battery.")
                        .labels(&SUSPEND_ACTIONS)
                        .enabled_when(running.clone()),
                ],
            ),
            SectionSpec::new(
                "Inhibitors",
                vec![
                    RowSpec::new("/org/hyperde/shell/idle/honor-inhibitors", "Respect inhibitors")
                        .summary("Programs that ask to keep the screen on, such as video players, hold the stages back.")
                        .enabled_when(running),
                    RowSpec::new("/org/hyperde/shell/keep-awake", "Keep awake")
                        .summary("Keeps the screen on until you turn it off; the quick settings tile does the same.")
                        .keywords(&["caffeine", "inhibit", "stay on"]),
                ],
            ),
        ],
    }
}

#[cfg(test)]
mod tests {
    use hypertk::dconf::Variant;

    use super::*;
    use crate::overlay::OverlayKind;
    use crate::pages::shell::widgets::testing::{
        get, mount, now, part, printed, row_control, set, tap, tap_right_end,
    };
    use crate::testing;

    const ENABLED: &str = "/org/hyperde/shell/idle/enabled";

    #[test]
    fn the_stage_rows_wait_for_the_idle_switch() {
        let (window, context) = testing::context(700.0, 700.0);
        let page = page();
        let switch = row_control(&context, &page, ENABLED);
        mount(&window, &switch, None);
        let dim = row_control(&context, &page, "/org/hyperde/shell/idle/dim-battery");
        mount(&window, &dim, None);
        let action = row_control(&context, &page, "/org/hyperde/shell/idle/suspend-action-ac");
        mount(&window, &action, None);
        let keep_awake = row_control(&context, &page, "/org/hyperde/shell/keep-awake");
        mount(&window, &keep_awake, None);
        assert!(dim.item().effective_enabled());
        assert!(action.item().effective_enabled());
        tap(&window, switch.item());
        window.frame(now());
        assert_eq!(printed(&context, ENABLED), "false");
        assert!(!dim.item().effective_enabled());
        assert!(!action.item().effective_enabled());
        // Keep awake is the tile's own switch, whatever the idle policy does.
        assert!(keep_awake.item().effective_enabled());
    }

    #[test]
    fn the_times_are_seconds_in_the_pairs_defaults() {
        for (key, shown) in [
            ("/org/hyperde/shell/idle/dim-ac", "0 s"),
            ("/org/hyperde/shell/idle/dim-battery", "120 s"),
            ("/org/hyperde/shell/idle/displays-off-ac", "600 s"),
            ("/org/hyperde/shell/idle/displays-off-battery", "300 s"),
            ("/org/hyperde/shell/idle/suspend-ac", "0 s"),
            ("/org/hyperde/shell/idle/suspend-battery", "900 s"),
        ] {
            let (_window, context) = testing::context(700.0, 600.0);
            let control = row_control(&context, &page(), key);
            assert_eq!(control.value_text().get(), shown, "{key}");
        }
    }

    #[test]
    fn the_dim_level_slider_stays_between_10_and_90_per_cent() {
        let key = "/org/hyperde/shell/idle/dim-level";
        let (window, context) = testing::context(700.0, 600.0);
        let control = row_control(&context, &page(), key);
        mount(&window, &control, Some(600.0));
        assert_eq!(control.value_text().get(), "60 %");
        tap_right_end(&window, &part(&control, "track"));
        assert_eq!(get(&context, key), Variant::Double(0.9));
        assert_eq!(control.value_text().get(), "90 %");
    }

    #[test]
    fn the_fade_slider_runs_from_zero_to_a_minute() {
        let key = "/org/hyperde/shell/idle/fade-seconds";
        let (window, context) = testing::context(700.0, 600.0);
        let control = row_control(&context, &page(), key);
        mount(&window, &control, Some(600.0));
        assert_eq!(control.value_text().get(), "5 s");
        tap_right_end(&window, &part(&control, "track"));
        assert_eq!(get(&context, key), Variant::Uint32(60));
    }

    #[test]
    fn the_sleep_method_choices_show_loginds_methods() {
        for key in [
            "/org/hyperde/shell/idle/suspend-action-ac",
            "/org/hyperde/shell/idle/suspend-action-battery",
        ] {
            let (window, context) = testing::context(700.0, 600.0);
            let control = row_control(&context, &page(), key);
            mount(&window, &control, None);
            assert_eq!(control.value_text().get(), "Suspend");
            tap(&window, control.item());
            assert_eq!(context.overlay.kind(), OverlayKind::Menu);
            let labels: Vec<String> = context
                .overlay
                .entries()
                .into_iter()
                .map(|(label, _)| label)
                .collect();
            assert_eq!(
                labels,
                [
                    "Suspend",
                    "Hibernate",
                    "Suspend then hibernate",
                    "Hybrid sleep"
                ]
            );
            assert!(context.overlay.activate("Suspend then hibernate"));
            assert_eq!(printed(&context, key), "'suspend-then-hibernate'");
        }
    }

    #[test]
    fn keep_awake_is_written_and_follows_external_changes() {
        let key = "/org/hyperde/shell/keep-awake";
        let (window, context) = testing::context(700.0, 600.0);
        let control = row_control(&context, &page(), key);
        mount(&window, &control, None);
        tap(&window, control.item());
        assert_eq!(printed(&context, key), "true");
        set(&context, key, Variant::Boolean(false));
        assert_eq!(control.value_text().get(), "Off");
    }
}
