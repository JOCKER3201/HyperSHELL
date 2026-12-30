// hyper-shell, no QML counterpart: the tests of the GNOME-origin settings the shell honours (docs/SETTINGS.md sections
// 5.3 and 5.15): the keys and their defaults, the policy per application, the settings source and its changes, and
// what the notification store, the pop-ups, the lock screen's list and the lock clock do with them. Expected values
// come from GNOME's schemas (defaults) and from GNOME Shell's documented rules, not from running this code.
//
// Owner: settings-system (gap closing, round 2).

use hypertk::core::EventLoop;

use super::*;
use crate::core::settings::testing::{LuaFixture, run_until};
use crate::lock::lock_clock::LockClock;
use crate::lock::lock_notification_source::lock_notifications;
use crate::notifications::notification_store::testing::{arrive, shell, source_with};
use crate::notifications::notifications::Notifications;
use crate::panel::panel::{format_time, pattern_for};
use crate::services::clock::LocalTime;

fn app_key(id: &str, field: &str) -> String {
    format!("notifications.apps.{id}.{field}")
}

fn set(shell: &crate::context::Shell, key: &str, value: Value) {
    shell.gnome_settings().set_in_memory(key, value);
}

fn text(value: &str) -> Value {
    Value::Str(value.to_owned())
}

#[test]
fn an_unset_key_is_the_schemas_default() {
    // GNOME's schemas: show-banners, show-in-lock-screen, enable, show-banners, show-in-lock-screen true;
    // details-in-lock-screen false.
    let gnome = GnomeSettings::in_memory();
    assert!(gnome.show_banners());
    assert!(gnome.show_in_lock_screen());
    let policy = gnome.app_policy(Some("org-example-chat"));
    assert_eq!(
        policy,
        AppPolicy {
            enable: true,
            show_banners: true,
            show_in_lock_screen: true,
            details_in_lock_screen: false,
        }
    );
    // An application nobody knows has the generic policy.
    assert_eq!(gnome.app_policy(None), policy);
    // In memory an unset clock format leaves the clocks to the locale.
    assert_eq!(gnome.clock_format(), None);
    assert!(gnome.use_24_hour(true));
    assert!(!gnome.use_24_hour(false));
}

#[test]
fn the_switches_combine_as_gnome_shell_combines_them() {
    let gnome = GnomeSettings::in_memory();
    let chat = "org-example-chat";
    gnome.set_in_memory(&app_key(chat, "show_banners"), Value::Bool(false));
    let policy = gnome.app_policy(Some(chat));
    assert!(!gnome.banner_allowed(&policy), "the application's switch");
    assert!(gnome.banner_allowed(&gnome.app_policy(Some("org-example-mail"))));
    gnome.set_in_memory(&app_key(chat, "show_banners"), Value::Bool(true));
    gnome.set_in_memory(SHOW_BANNERS_KEY, Value::Bool(false));
    assert!(
        !gnome.banner_allowed(&gnome.app_policy(Some(chat))),
        "the global switch"
    );
    gnome.set_in_memory(SHOW_IN_LOCK_SCREEN_KEY, Value::Bool(false));
    assert!(!gnome.lock_screen_allowed(&gnome.app_policy(Some(chat))));
    gnome.set_in_memory(SHOW_IN_LOCK_SCREEN_KEY, Value::Bool(true));
    gnome.set_in_memory(&app_key(chat, "show_in_lock_screen"), Value::Bool(false));
    assert!(!gnome.lock_screen_allowed(&gnome.app_policy(Some(chat))));
    assert!(gnome.lock_screen_allowed(&gnome.app_policy(Some("org-example-mail"))));
}

#[test]
fn the_settings_id_is_the_canonical_id_of_the_desktop_entry() {
    assert_eq!(
        settings_id(Some("org.Example.Chat.desktop"), "ignored"),
        Some("org-example-chat".to_owned())
    );
    assert_eq!(
        settings_id(None, "org.example.Mail"),
        Some("org-example-mail".to_owned())
    );
    assert_eq!(settings_id(Some(""), ""), None);
    assert_eq!(settings_id(None, ""), None);
}

#[test]
fn a_question_follows_the_keys_it_tracks() {
    let gnome = GnomeSettings::in_memory();
    let memo = {
        let gnome = gnome.clone();
        hypertk::Memo::new(move || gnome.show_banners())
    };
    assert!(memo.get());
    gnome.set_in_memory(SHOW_BANNERS_KEY, Value::Bool(false));
    assert!(!memo.get());
}

#[test]
fn the_files_are_read_and_their_changes_followed() {
    let fixture = LuaFixture::new("gnome-settings-lua");
    // Written before the settings open: read at once.
    fixture.write(
        "hyper-shell.lua",
        "hypershell.config{ notifications = { apps = { [\"org-example-chat\"] = { enable = false } } } }\n",
    );
    let event_loop = EventLoop::new().unwrap();
    let source = fixture.attached_source(&event_loop);
    let gnome = GnomeSettings::on_source(&source);
    assert!(!gnome.app_policy(Some("org-example-chat")).enable);
    assert!(gnome.app_policy(Some("org-example-mail")).enable);
    // On a settings source an unset clock format is the built-in default, 24h.
    assert_eq!(gnome.clock_format(), Some(ClockFormat::H24));
    // Another program (the settings window, an editor) writes a module: the questions follow, also a memo.
    let memo = {
        let gnome = gnome.clone();
        hypertk::Memo::new(move || gnome.show_banners())
    };
    assert!(memo.get());
    fixture.write(
        "hyper-shell.lua.d/20-desktop.lua",
        "hypershell.config{ clock = { format = \"12h\" }, notifications = { show_banners = false } }\n",
    );
    run_until(&event_loop, "the module's keys", || {
        gnome.clock_format() == Some(ClockFormat::H12) && !gnome.show_banners()
    });
    assert!(!memo.get());
    assert!(!gnome.use_24_hour(true));
}

#[test]
fn an_application_key_that_is_no_settings_id_is_read_as_one() {
    let fixture = LuaFixture::new("gnome-settings-alias");
    // The desktop file id instead of the settings id: read as org-example-chat.
    fixture.write(
        "hyper-shell.lua",
        "hypershell.config{ notifications = { apps = {\n  [\"org.example.Chat\"] = { show_banners = false, enable = false },\n  [\"org-example-chat\"] = { enable = true },\n} } }\n",
    );
    let gnome = GnomeSettings::on_source(&fixture.source());
    let policy = gnome.app_policy(settings_id(None, "org.example.Chat").as_deref());
    assert!(!policy.show_banners, "the other spelling applies");
    assert!(policy.enable, "the settings id's own value wins");
    assert!(gnome.app_policy(Some("org-example-mail")).show_banners);
}

#[test]
fn a_disabled_application_is_dropped_and_the_others_are_kept() {
    let shell = shell();
    let store = shell.notification_store();
    set(
        &shell,
        &app_key("org-example-chat", "enable"),
        Value::Bool(false),
    );
    let dropped = source_with(1, "Chat", "", "org.example.Chat", 1, false);
    let kept = source_with(2, "Mail", "", "org.example.Mail", 1, false);
    arrive(&shell, &dropped);
    arrive(&shell, &kept);
    assert_eq!(dropped.recorded(), ["dismiss"]);
    assert!(kept.recorded().is_empty());
    let ids: Vec<u32> = store
        .notifications
        .get()
        .iter()
        .map(|entry| entry.id)
        .collect();
    assert_eq!(ids, [2]);
    // Enabled again: the next one stays.
    set(
        &shell,
        &app_key("org-example-chat", "enable"),
        Value::Bool(true),
    );
    arrive(
        &shell,
        &source_with(3, "Chat", "", "org.example.Chat", 1, false),
    );
    assert_eq!(store.count.get(), 2);
}

#[test]
fn banners_follow_the_global_and_the_application_switches() {
    let shell = shell();
    let manager = Notifications::new(&shell).unwrap();
    let chat = |id| source_with(id, "Chat", "", "org.example.Chat", 1, false);
    let shown = || manager.current.get().map(|entry| entry.id);
    // Both on: a pop-up.
    arrive(&shell, &chat(1));
    assert_eq!(shown(), Some(1));
    manager.clear_popups();
    // The application's banners off: no pop-up, the notification stays in the shade.
    set(
        &shell,
        &app_key("org-example-chat", "show_banners"),
        Value::Bool(false),
    );
    arrive(&shell, &chat(2));
    assert_eq!(shown(), None);
    assert!(
        shell
            .notification_store()
            .notifications
            .get()
            .iter()
            .any(|entry| entry.id == 2)
    );
    // Another application is not affected.
    arrive(
        &shell,
        &source_with(3, "Mail", "", "org.example.Mail", 1, false),
    );
    assert_eq!(shown(), Some(3));
    manager.clear_popups();
    // The global switch off: nobody pops up; on again: they do.
    set(&shell, SHOW_BANNERS_KEY, Value::Bool(false));
    arrive(
        &shell,
        &source_with(4, "Mail", "", "org.example.Mail", 1, false),
    );
    assert_eq!(shown(), None);
    set(&shell, SHOW_BANNERS_KEY, Value::Bool(true));
    arrive(
        &shell,
        &source_with(5, "Mail", "", "org.example.Mail", 1, false),
    );
    assert_eq!(shown(), Some(5));
}

#[test]
fn the_lock_screen_lists_what_gnome_lets_it_and_hides_content_by_default() {
    let shell = shell();
    let list = lock_notifications(&shell);
    arrive(
        &shell,
        &source_with(1, "Chat", "", "org.example.Chat", 1, false),
    );
    arrive(
        &shell,
        &source_with(2, "Mail", "", "org.example.Mail", 1, false),
    );
    // Default: both listed, no message content (the schema's default of details-in-lock-screen).
    let shown = list.get();
    assert_eq!(shown.len(), 2);
    assert!(
        shown
            .iter()
            .all(|n| n.summary.is_empty() && n.body.is_empty()),
        "{shown:?}"
    );
    assert_eq!(shown[0].app_name, "Mail");
    // The application's content switch on: its title and text show, the other's do not.
    set(
        &shell,
        &app_key("org-example-chat", "details_in_lock_screen"),
        Value::Bool(true),
    );
    let shown = list.get();
    let chat = shown.iter().find(|n| n.app_name == "Chat").unwrap();
    assert_eq!(
        (chat.summary.as_str(), chat.body.as_str()),
        ("Title", "Body")
    );
    let mail = shown.iter().find(|n| n.app_name == "Mail").unwrap();
    assert!(mail.summary.is_empty() && mail.body.is_empty());
    // The application's lock screen switch off: gone from the list.
    set(
        &shell,
        &app_key("org-example-chat", "show_in_lock_screen"),
        Value::Bool(false),
    );
    assert_eq!(list.get().len(), 1);
    // The global switch off: the list is empty; on again: the other comes back.
    set(&shell, SHOW_IN_LOCK_SCREEN_KEY, Value::Bool(false));
    assert!(list.get().is_empty());
    set(&shell, SHOW_IN_LOCK_SCREEN_KEY, Value::Bool(true));
    assert_eq!(list.get().len(), 1);
}

#[test]
fn the_clock_patterns_follow_the_format() {
    assert_eq!(pattern_for(Some(ClockFormat::H24), "h:mmp"), "HH:mm");
    assert_eq!(pattern_for(Some(ClockFormat::H12), "HH:mm"), "h:mm ap");
    assert_eq!(pattern_for(None, "H:mm"), "H:mm");
    assert_eq!(format_time("h:mm ap", 14, 5), "2:05 pm");
    assert_eq!(format_time("h:mm ap", 0, 30), "12:30 am");
    assert_eq!(format_time("HH:mm", 14, 5), "14:05");
}

#[test]
fn the_lock_clock_follows_the_format_key_over_the_locale() {
    let shell = shell();
    let parent = hypertk::Item::new();
    // A 24-hour locale and a 12-hour one.
    let by_locale = LockClock::with_locale(&shell, &parent, "C");
    let by_locale_12 = LockClock::with_locale(&shell, &parent, "en_US.UTF-8");
    for clock in [&by_locale, &by_locale_12] {
        clock.time.set(LocalTime {
            hour: 14,
            minute: 5,
        });
    }
    assert_eq!(by_locale.hours.get(), "14");
    assert_eq!(by_locale_12.hours.get(), "2");
    // The key decides over the locale, both ways, and the clocks follow a change.
    set(&shell, CLOCK_FORMAT_KEY, text("12h"));
    assert_eq!(by_locale.hours.get(), "2");
    assert!(!by_locale.use_24_hour.get());
    set(&shell, CLOCK_FORMAT_KEY, text("24h"));
    assert_eq!(by_locale_12.hours.get(), "14");
    assert!(by_locale_12.use_24_hour.get());
}
