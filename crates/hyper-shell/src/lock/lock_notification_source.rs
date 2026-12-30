// Ported from hyper-shell (Apache-2.0):
//   Modules/Lock/LockNotificationSource.qml
// See LICENSES/Apache-2.0.txt.
//
// The Notifications module's notifications as the lock screen shows them (LockNotifications), newest first.
//
// PORT: the QML loads this file only when the Notifications module's files are there; this build always has the module,
// so the store (`ShellContext::notification_store`) is always read. `NotificationStore.notifications.map(...)` is a
// memo over the store's entries and each entry's tracked `label`, `icon_source`, `summary`, `body` and `seen`.
//
// Owner: p4-lock (docs/SHELL-P4.md).

use hypertk::Memo;

use crate::context::Shell;
use crate::lock::lock_notifications::LockNotification;

/// `notifications`: `{ appName: entry.label, appIcon: entry.iconSource, summary, body, seen }` for every entry of the
/// store, in the store's order (newest first).
pub fn lock_notifications(shell: &Shell) -> Memo<Vec<LockNotification>> {
    let store = shell.notification_store();
    let gnome = shell.gnome_settings();
    Memo::new(move || {
        store.notifications.with(|entries| {
            entries
                .iter()
                .filter_map(|entry| {
                    // GNOME's lock screen switches (the global one and the application's), and its message content
                    // switch: without it the card has the application's name and no text.
                    let policy = entry.policy(&gnome);
                    if !gnome.lock_screen_allowed(&policy) {
                        return None;
                    }
                    let (summary, body) = if policy.details_in_lock_screen {
                        (entry.summary.get(), entry.body.get())
                    } else {
                        (String::new(), String::new())
                    };
                    Some(LockNotification {
                        app_name: entry.label.get(),
                        app_icon: entry.icon_source.get(),
                        summary,
                        body,
                        seen: entry.seen.get(),
                    })
                })
                .collect()
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::services::notifications::NotificationSource;

    #[test]
    fn the_stores_entries_newest_first() {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let notifications = lock_notifications(&shell);
        assert!(notifications.get().is_empty());
        let store = shell.notification_store();
        // `details_in_lock_screen` is off by default (GNOME's default): the lock screen lists the cards without their
        // text, so the applications of this test have it on.
        for app in ["org-example-mail", "org-example-chat"] {
            shell.gnome_settings().set_in_memory(
                &format!("notifications.apps.{app}.details_in_lock_screen"),
                hypertk_luaconf::value::Value::Bool(true),
            );
        }
        store.add(NotificationSource::headless(
            1,
            "Mail",
            "",
            "org.example.Mail",
            "First",
            "One",
            1,
            false,
        ));
        store.add(NotificationSource::headless(
            2,
            "Chat",
            "",
            "org.example.Chat",
            "Second",
            "Two",
            1,
            false,
        ));
        let list = notifications.get();
        let entries = store.notifications.get();
        assert_eq!(list.len(), 2);
        for (shown, entry) in list.iter().zip(&entries) {
            assert_eq!(shown.app_name, entry.label.get());
            assert_eq!(shown.app_icon, entry.icon_source.get());
            assert_eq!(shown.summary, entry.summary.get());
            assert_eq!(shown.body, entry.body.get());
            assert_eq!(shown.seen, entry.seen.get());
        }
        // Newest first, as the store keeps them.
        assert_eq!(list[0].summary, "Second");
        assert_eq!(list[1].summary, "First");
        assert!(!list[0].seen);
        // `seen` is followed.
        entries[1].seen.set(true);
        assert!(notifications.get()[1].seen);
    }
}
