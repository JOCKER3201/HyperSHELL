// Ported from hyper-shell (Apache-2.0):
//   Modules/Notifications/NotificationMenu.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: a QtObject with two functions becomes two functions.
//
// Owner: p2-notifications.

use std::rc::Rc;

use crate::notifications::notification_entry::NotificationEntry;
use crate::notifications::notification_store::NotificationStore;
use crate::widgets::item_menu::MenuAction;

/// `sameApp(entry)`: the notifications of the entry's app, the entry's own included.
pub fn same_app(
    store: &NotificationStore,
    entry: &NotificationEntry,
) -> Vec<Rc<NotificationEntry>> {
    store.notifications.with(|notifications| {
        notifications
            .iter()
            .filter(|other| {
                other.desktop_entry == entry.desktop_entry && other.app_name == entry.app_name
            })
            .cloned()
            .collect()
    })
}

/// `actionsFor(entry)`: Open, Dismiss and (with more than one) "Dismiss all from {label}", for the item menu.
pub fn actions_for(
    store: &Rc<NotificationStore>,
    entry: &Rc<NotificationEntry>,
) -> Vec<MenuAction> {
    let others = same_app(store, entry);
    let mut actions = vec![
        MenuAction {
            label: "Open".to_owned(),
            icon: "open_in_new".to_owned(),
            run: Some({
                let (store, entry) = (Rc::downgrade(store), entry.clone());
                Rc::new(move || {
                    if let Some(store) = store.upgrade() {
                        store.invoke_default(&entry);
                    }
                })
            }),
            ..MenuAction::default()
        },
        MenuAction {
            label: "Dismiss".to_owned(),
            icon: "close".to_owned(),
            run: Some({
                let (store, entry) = (Rc::downgrade(store), entry.clone());
                Rc::new(move || {
                    if let Some(store) = store.upgrade() {
                        store.dismiss(&entry);
                    }
                })
            }),
            ..MenuAction::default()
        },
    ];
    if others.len() > 1 {
        actions.push(MenuAction {
            label: format!("Dismiss all from {}", entry.label.get_untracked()),
            icon: "clear_all".to_owned(),
            run: Some({
                let (store, entry) = (Rc::downgrade(store), entry.clone());
                Rc::new(move || {
                    if let Some(store) = store.upgrade() {
                        let entries = same_app(&store, &entry);
                        store.dismiss_group(&entries);
                    }
                })
            }),
            ..MenuAction::default()
        });
    }
    actions
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notifications::notification_store::testing::{arrive, shell, source, source_with};

    fn labels(actions: &[MenuAction]) -> Vec<(String, String)> {
        actions
            .iter()
            .map(|action| (action.label.clone(), action.icon.clone()))
            .collect()
    }

    #[test]
    fn actions_for_one_and_for_several() {
        let shell = shell();
        let store = shell.notification_store();
        let first = source_with(1, "Mail", "", "org.example.Mail", 1, false);
        arrive(&shell, &first);
        let entry = store.notifications.get()[0].clone();
        assert_eq!(same_app(&store, &entry).len(), 1);
        let actions = actions_for(&store, &entry);
        assert_eq!(
            labels(&actions),
            [
                ("Open".to_owned(), "open_in_new".to_owned()),
                ("Dismiss".to_owned(), "close".to_owned())
            ]
        );
        // Another app, and another of the same app (desktop entry and name both equal).
        arrive(&shell, &source(2, "Chat", 1));
        let second = source_with(3, "Mail", "", "org.example.Mail", 0, false);
        arrive(&shell, &second);
        let other_name = source_with(4, "Webmail", "", "org.example.Mail", 1, false);
        arrive(&shell, &other_name);
        assert_eq!(same_app(&store, &entry).len(), 2);
        let actions = actions_for(&store, &entry);
        assert_eq!(actions.len(), 3);
        assert_eq!(actions[2].label, "Dismiss all from Mail");
        assert_eq!(actions[2].icon, "clear_all");
        // The rows run the store's functions.
        (actions[1].run.as_ref().unwrap())();
        assert_eq!(first.recorded(), ["dismiss"]);
        (actions[2].run.as_ref().unwrap())();
        assert_eq!(first.recorded(), ["dismiss"]);
        assert_eq!(second.recorded(), ["dismiss"]);
        assert!(other_name.recorded().is_empty());
        (actions[0].run.as_ref().unwrap())();
        assert_eq!(
            first.recorded(),
            ["dismiss"],
            "Open without a default action or window dismisses"
        );
    }
}
