// Ported from hyper-shell (Apache-2.0):
//   Modules/Notifications/NotificationGroup.qml
// See LICENSES/Apache-2.0.txt.
//
// Owner: p2-notifications.

use std::rc::Rc;

use hypertk::{Memo, Prop};

use crate::notifications::notification_entry::NotificationEntry;

/// One app's notifications in a section (the store keeps one object per key while the group exists).
pub struct NotificationGroup {
    /// `key`.
    pub key: String,
    /// `section`: "alerting" or "silent".
    pub section: Prop<String>,
    /// `appKey`.
    pub app_key: Prop<String>,
    /// `entries`, newest first.
    pub entries: Prop<Vec<Rc<NotificationEntry>>>,
    /// `time`.
    pub time: Prop<f64>,
    /// `critical`.
    pub critical: Prop<bool>,
    /// `count`.
    pub count: Memo<usize>,
    /// `newest`.
    #[allow(
        dead_code,
        reason = "a member of the contract's public interface (docs/SHELL.md section 22) that no file reads yet"
    )]
    pub newest: Memo<Option<Rc<NotificationEntry>>>,
    /// `label`.
    pub label: Memo<String>,
    /// `iconSource`: the first entry's with one.
    pub icon_source: Memo<Option<hypertk::image::ImageSource>>,
}

impl PartialEq for NotificationGroup {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl std::fmt::Debug for NotificationGroup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NotificationGroup")
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

impl NotificationGroup {
    pub fn new(key: &str) -> Rc<NotificationGroup> {
        let entries: Prop<Vec<Rc<NotificationEntry>>> = Prop::new(Vec::new());
        let count = {
            let entries = entries.clone();
            Memo::new(move || entries.with(Vec::len))
        };
        let newest = {
            let entries = entries.clone();
            Memo::new(move || entries.with(|entries| entries.first().cloned()))
        };
        // What the app is called and its icon, from the newest notification that has them.
        let label = {
            let newest = newest.clone();
            Memo::new(move || {
                newest
                    .get()
                    .map(|entry| entry.label.get())
                    .unwrap_or_default()
            })
        };
        let icon_source = {
            let entries = entries.clone();
            Memo::new(move || {
                entries.with(|entries| {
                    entries
                        .iter()
                        .find(|entry| !entry.icon_key.with(String::is_empty))
                        .and_then(|entry| entry.icon_source.get())
                })
            })
        };
        Rc::new(NotificationGroup {
            key: key.to_owned(),
            section: Prop::new("alerting".to_owned()),
            app_key: Prop::new(String::new()),
            entries,
            time: Prop::new(0.0),
            critical: Prop::new(false),
            count,
            newest,
            label,
            icon_source,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use hypertk::image::ImageSource;

    use super::*;
    use crate::notifications::notification_store::testing::{shell, source_with};

    #[test]
    fn a_group_reads_its_entries() {
        let shell = shell();
        let group = NotificationGroup::new("alerting|mail");
        assert_eq!(group.key, "alerting|mail");
        assert_eq!(group.section.get(), "alerting");
        assert_eq!(group.count.get(), 0);
        assert_eq!(group.newest.get(), None);
        assert_eq!(group.label.get(), "");
        assert_eq!(group.icon_source.get(), None);
        let newest = NotificationEntry::new(&shell, source_with(2, "Mail", "", "", 1, false));
        let older = NotificationEntry::new(
            &shell,
            source_with(1, "Mail", "/icons/mail.png", "", 1, false),
        );
        group.entries.set(vec![newest.clone(), older]);
        assert_eq!(group.count.get(), 2);
        assert_eq!(group.newest.get(), Some(newest));
        assert_eq!(group.label.get(), "Mail");
        // The first entry that has an icon gives it.
        assert_eq!(
            group.icon_source.get(),
            Some(ImageSource::Path(PathBuf::from("/icons/mail.png")))
        );
    }
}
