// hyper-shell, no QML counterpart: HyperDE's pages (the settings specification's sections 3.7 and 4.3): the session
// (what it starts, its services, how it ends, its commands, the developer options), the background apps (freezing and
// the apps that are never stopped) and screen sharing (the portal's section), all keys of `hyperde.lua`. Every row
// carries its badge: "applies at once" for the keys HyperDE applies on a reload (developer options, background apps,
// the services' restart policy, the portal), "applies at the next login" for the keys it reads at the start.
//
// Owner: settings-desktop.

use super::CATEGORY;
use hypertk::dconf::Variant;

use crate::controls::{ChoiceOption, ControlKind, NumberParams, Unit};
use crate::data::KeyRef;
use crate::page::{Condition, HubGroup, PageSpec, RowSpec, SectionSpec};

/// The id of the session's page.
pub(super) const SESSION_ID: &str = "desktop/session";
/// The id of the background apps' page.
pub(super) const BACKGROUND_ID: &str = "desktop/background-apps";
/// The id of the screen sharing page.
pub(super) const SCREEN_SHARING_ID: &str = "desktop/screen-sharing";
/// The hub group of HyperDE's pages.
pub(super) const HUB_GROUP: HubGroup = HubGroup::Named("Session");

/// The id of a key of `hyperde.lua` from its dotted path.
macro_rules! hyperde_key {
    ($path:literal) => {
        concat!("hyperde:", $path)
    };
}

/// The developer options' switch.
const DEV_ENABLED: &str = hyperde_key!("dev.enabled");
/// Freezing background apps.
const FREEZE: &str = hyperde_key!("background.freeze");

/// A stepper of seconds from 0 to `max` (a decimal key).
fn seconds(max: f64) -> ControlKind {
    ControlKind::Stepper(NumberParams {
        min: 0.0,
        max,
        step: 1.0,
        decimals: 1,
        integer: false,
        unit: Unit::Seconds,
    })
}

/// HyperDE's pages, in order.
pub(super) fn pages() -> Vec<PageSpec> {
    vec![session_page(), background_page(), screen_sharing_page()]
}

/// The session: what starts with it, its services, how it ends, its commands and the developer options.
fn session_page() -> PageSpec {
    let max_seconds = hyperde_config::MAX_SECONDS;
    let developer = |path: &'static str, title: &'static str| {
        RowSpec::key(path, title).enabled_when(Condition::True(KeyRef::new(DEV_ENABLED)))
    };
    PageSpec::new(SESSION_ID, CATEGORY, "Session", "rocket_launch")
        .hint("Startup, services, ending the session")
        .keywords(&["hyperde", "login", "startup", "autostart", "services", "logout"])
        .hub_group(HUB_GROUP)
        .section(
            SectionSpec::new(
                "Startup",
                vec![
                    RowSpec::key(hyperde_key!("autostart"), "Autostart apps")
                        .summary(
                            "Start the apps of the XDG autostart entries. While unset, the session mode decides.",
                        )
                        .keywords(&["xdg", "autostart", "login"]),
                    RowSpec::key(hyperde_key!("portals"), "Portals")
                        .summary(
                            "Start the desktop portals (file chooser, screen sharing, settings). While unset, the session mode decides.",
                        )
                        .keywords(&["portal", "xdg-desktop-portal"]),
                    RowSpec::key(hyperde_key!("accessibility"), "Accessibility bus")
                        .summary(
                            "Start the accessibility bus and turn it on for screen readers. While unset, the session mode decides.",
                        )
                        .keywords(&["screen reader", "at-spi"]),
                ],
            )
            .footer("These apply at the next login."),
        )
        .section(super::autostart::section())
        .section(SectionSpec::new(
            "Services",
            vec![
                RowSpec::key(hyperde_key!("services"), "Services")
                    .summary(
                        "Programs the session starts and starts again when they crash. A change of a command applies at the next login; the restart policy applies at once.",
                    )
                    .keywords(&["daemon", "supervise", "restart"]),
            ],
        ))
        .section(SectionSpec::new(
            "Ending the session",
            vec![
                RowSpec::key(hyperde_key!("dialog_timeout"), "End-session countdown")
                    .summary("Seconds the end-session dialog counts down; 0 means no countdown.")
                    .unit(Unit::Seconds)
                    .keywords(&["logout", "shutdown", "dialog"]),
                RowSpec::key(hyperde_key!("end_grace"), "Time for apps to close")
                    .summary(
                        "Seconds apps get at the end of the session, once for their close requests and once after they are told to end.",
                    )
                    .control(seconds(max_seconds)),
                RowSpec::key(hyperde_key!("stop_timeout"), "Time for services to stop")
                    .summary("Seconds a service gets to end before it is killed.")
                    .control(seconds(max_seconds)),
            ],
        ))
        .section(
            SectionSpec::new(
                "Commands",
                vec![
                    RowSpec::key(hyperde_key!("compositor"), "Compositor (HyperDE mode)")
                        .summary("The compositor command of the HyperDE mode: the program and its arguments."),
                    RowSpec::key(
                        hyperde_key!("standalone_compositor"),
                        "Compositor (standalone mode)",
                    )
                    .summary("The compositor command of the standalone mode: the program and its arguments."),
                    RowSpec::key(hyperde_key!("session_bus"), "Session bus")
                        .summary(
                            "The message bus started when the login session has none: the program and its arguments.",
                        )
                        .keywords(&["dbus"]),
                    RowSpec::key(
                        hyperde_key!("activation_env_command"),
                        "Activation environment",
                    )
                    .summary(
                        "The command that hands the session's variables to the service manager; empty turns it off.",
                    )
                    .keywords(&["dbus", "environment"]),
                    RowSpec::key(hyperde_key!("env_timeout"), "Environment report timeout")
                        .summary("Seconds the services wait for the compositor's environment report.")
                        .control(seconds(max_seconds)),
                ],
            )
            .footer("These apply at the next login.")
            .collapsible(),
        )
        .section(
            SectionSpec::new(
                "Developer options",
                vec![
                    RowSpec::key(DEV_ENABLED, "Developer options")
                        .summary("No other developer option applies unless this is on."),
                    developer(hyperde_key!("dev.tablet_mode"), "Tablet mode").control(
                        ControlKind::button_group(&[
                            ("auto", "Automatic"),
                            ("on", "On"),
                            ("off", "Off"),
                        ]),
                    ),
                    developer(hyperde_key!("dev.phone"), "Play a phone").summary(
                        "Lay one output out as a phone's screen of the diagonal below.",
                    ),
                    developer(hyperde_key!("dev.phone_diagonal"), "Phone diagonal")
                        .summary("In inches; at most 7."),
                    developer(hyperde_key!("dev.phone_output"), "Phone output")
                        .summary("The output that plays the phone; empty: none.")
                        .control(ControlKind::Text {
                            placeholder: "None".to_owned(),
                        }),
                    developer(hyperde_key!("dev.shell_dev"), "Shell developer IPC"),
                    developer(hyperde_key!("dev.shell_debug"), "Shell debug overlay"),
                    developer(hyperde_key!("dev.touch_first"), "Touch-first layout"),
                    developer(hyperde_key!("dev.verbose"), "Verbose log"),
                ],
            )
            .collapsible(),
        )
}

/// The background apps: freezing, and the apps that are never stopped.
fn background_page() -> PageSpec {
    PageSpec::new(BACKGROUND_ID, CATEGORY, "Background apps", "ac_unit")
        .hint("Freezing, apps that are never stopped")
        .keywords(&["freeze", "suspend", "memory", "battery", "never stop"])
        .hub_group(HUB_GROUP)
        .section(SectionSpec::new(
            "Freezing",
            vec![
                RowSpec::key(FREEZE, "Freeze background apps").summary(
                    "Apps built with HyperTK are frozen some seconds after all their windows went to the background.",
                ),
                RowSpec::key(hyperde_key!("background.freeze_delay"), "Delay")
                    .summary(
                        "Seconds between all windows of an app going to the background and the app being frozen.",
                    )
                    .unit(Unit::Seconds)
                    .enabled_when(Condition::True(KeyRef::new(FREEZE))),
            ],
        ))
        .section(SectionSpec::new(
            "Never stopped",
            vec![
                RowSpec::key(hyperde_key!("background.never_stop"), "Apps that are never stopped")
                    .summary(
                        "App ids (desktop file names without .desktop): never frozen, never put to sleep, named last when memory runs low.",
                    )
                    .keywords(&["exceptions", "whitelist", "allow"]),
            ],
        ))
}

/// Screen sharing: the portal's section.
fn screen_sharing_page() -> PageSpec {
    let mode = |value: i64, label: &str| ChoiceOption {
        value: Variant::Int64(value),
        label: label.to_owned(),
    };
    PageSpec::new(SCREEN_SHARING_ID, CATEGORY, "Screen sharing", "screen_share")
        .hint("Frame rate, cursor, picker")
        .keywords(&["portal", "screencast", "screen capture", "share"])
        .hub_group(HUB_GROUP)
        .section(SectionSpec::new(
            "Sharing",
            vec![
                // Any integer is valid (0 or less: no limit), so the control is a stepper over the whole range.
                RowSpec::key(hyperde_key!("portal.screencopy.max_fps"), "Frame rate limit")
                    .summary("The highest frame rate of a sharing session; 0 or less means no limit.")
                    .unit(Unit::Hertz)
                    .keywords(&["fps", "frames"]),
                RowSpec::key(hyperde_key!("portal.screencopy.cursor_mode"), "Cursor")
                    .summary("How the cursor is shared when the application does not choose.")
                    .control(ControlKind::Dropdown {
                        options: vec![
                            mode(0, "The portal's choice"),
                            mode(1, "Hidden"),
                            mode(2, "Embedded in the picture"),
                        ],
                    }),
                RowSpec::key(
                    hyperde_key!("portal.screencopy.allow_token_by_default"),
                    "Remember sharing choices",
                )
                .summary(
                    "A sharing session gets a restore token unless the application asks for none, so the choice is not asked again.",
                ),
                RowSpec::key(
                    hyperde_key!("portal.screencopy.custom_picker_binary"),
                    "Custom picker",
                )
                .summary("A program that replaces the share picker; empty: the default picker.")
                .control(ControlKind::Text {
                    placeholder: "Default picker".to_owned(),
                }),
            ],
        ))
        .section(
            SectionSpec::new(
                "Advanced",
                vec![
                    RowSpec::key(
                        hyperde_key!("portal.screencopy.force_shm"),
                        "Shared memory capture",
                    )
                    .summary("Capture into shared memory buffers instead of GPU buffers."),
                    RowSpec::key(
                        hyperde_key!("portal.toplevel_dynamic_bind"),
                        "Dynamic window capture binding",
                    )
                    .summary("Bind the window capture protocols dynamically."),
                ],
            )
            .collapsible(),
        )
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::data::SchemaModel;
    use crate::data::schema::{HYPERDE_SCHEMA, KeyKind};
    use crate::page::ControlSpec;

    /// Every key of `hyperde.lua` the model lists is placed by exactly one row of the designed pages.
    #[test]
    fn every_hyperde_key_is_placed_exactly_once() {
        let model = SchemaModel::application();
        let mut placed: BTreeMap<String, usize> = BTreeMap::new();
        for page in crate::registry::designed_pages() {
            for key in page.placed_keys() {
                if key.path().starts_with("hyperde:") {
                    *placed.entry(key.path().to_owned()).or_default() += 1;
                }
            }
        }
        let keys: Vec<String> = model
            .keys()
            .filter(|key| model.family_of(&key.key) == Some(HYPERDE_SCHEMA))
            .map(|key| key.key.path().to_owned())
            .collect();
        assert_eq!(keys.len(), 30);
        for key in &keys {
            assert_eq!(placed.get(key), Some(&1), "{key}");
        }
        for key in placed.keys() {
            assert!(keys.contains(key), "{key} is no key of the model");
        }
    }

    #[test]
    fn the_pages_show_with_hyperdes_catalogue_only() {
        let with = SchemaModel::application();
        let without = SchemaModel::embedded(None);
        for page in pages() {
            assert_eq!(page.category, CATEGORY);
            assert_eq!(page.hub_group, HUB_GROUP, "{}", page.id);
            assert!(page.shows_in(&with), "{}", page.id);
            // Without HyperDE's catalogue none of its rows is built (the list of autostart entries has no key, so it
            // is built anyway: it reads the user's files).
            assert!(
                page.rows()
                    .filter(|row| row.id.starts_with("hyperde:"))
                    .all(|row| !crate::page::row_builds(row, &without)),
                "{}",
                page.id
            );
        }
        let ids: Vec<&str> = pages().iter().map(|page| page.id).collect();
        assert_eq!(ids, [SESSION_ID, BACKGROUND_ID, SCREEN_SHARING_ID]);
    }

    /// The portal's frame rate takes any integer: its control is the automatic stepper over the key's whole range,
    /// shown in hertz; the cursor mode is a choice of the three meanings.
    #[test]
    fn the_screen_sharing_rows_keep_the_portals_ranges() {
        let model = SchemaModel::application();
        let page = screen_sharing_page();
        let fps = page
            .row(hyperde_key!("portal.screencopy.max_fps"))
            .expect("the frame rate row");
        assert!(matches!(fps.control, ControlSpec::Auto));
        assert_eq!(fps.unit, Unit::Hertz);
        let info = model
            .key(&KeyRef::new(hyperde_key!("portal.screencopy.max_fps")))
            .unwrap();
        assert!(matches!(info.kind, KeyKind::Integer { ranged: false, .. }));
        let cursor = page
            .row(hyperde_key!("portal.screencopy.cursor_mode"))
            .expect("the cursor row");
        let ControlSpec::Kind(ControlKind::Dropdown { options }) = &cursor.control else {
            panic!("the cursor mode is a dropdown");
        };
        let values: Vec<Variant> = options.iter().map(|option| option.value.clone()).collect();
        assert_eq!(
            values,
            [Variant::Int64(0), Variant::Int64(1), Variant::Int64(2)]
        );
    }

    #[test]
    fn developer_options_need_the_developer_switch() {
        let page = session_page();
        for row in page.rows().filter(|row| row.id.starts_with("hyperde:dev.")) {
            if row.id == DEV_ENABLED {
                assert!(row.enabled_when.is_none());
            } else {
                assert!(
                    matches!(&row.enabled_when, Some(Condition::True(key)) if key.path() == DEV_ENABLED),
                    "{}",
                    row.id
                );
            }
        }
    }
}
