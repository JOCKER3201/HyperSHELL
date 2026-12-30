// Ported from hyper-shell (Apache-2.0):
//   Modules/Notifications/NotificationEntry.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: `iconSource` and `imageSource` are image sources for the toolkit (`None` for ""); `Quickshell.iconPath(name,
// true)` is the app's icon theme lookup (`None` when the theme has no such icon), `icon_key` the text the QML compared
// and keyed by. Equality is identity (QML object identity).
// PORT: the texts the QML compares are kept as Quickshell gives them: `Quickshell.iconPath(name, true)` is
// `image://icon/<name>` when the loader's icon theme has the icon, else ""; a picture of pixel data (the
// `image-data` hint) is `image://qsimage/<id>/<n>`, a new text for every new picture. Such a text becomes an
// `ImageSource` only where an image loads it (`image_source_of`).
// PORT: the `settle` timer of interval 0 is the event loop's next iteration (an idle callback); without an event loop
// (headless tests) `updated` is emitted at once.
//
// Owner: p2-notifications.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};

use hyper_shell_logic::notifications::notification_model::{self, Entry};
use hypertk::image::ImageSource;
use hypertk::{Memo, Prop, Signal};

use crate::context::Shell;
use crate::core::gnome_settings::{self, AppPolicy, GnomeSettings};
use crate::notifications::notification_store::clock;
use crate::services::desktop_entries::AppEntry;
use crate::services::notifications::{NotificationAction, NotificationImage, NotificationSource};

/// The prefix of `Quickshell.iconPath(name)`'s answers.
const ICON_URL: &str = "image://icon/";
/// The prefix of a picture of pixel data, as Quickshell names it.
const PIXELS_URL: &str = "image://qsimage/";

/// One notification as the shell keeps it.
pub struct NotificationEntry {
    /// `source`.
    pub source: Rc<NotificationSource>,
    /// `id`.
    pub id: u32,
    /// `appName`.
    pub app_name: String,
    /// `desktopEntry`.
    pub desktop_entry: String,
    /// `summary`.
    pub summary: Memo<String>,
    /// `body`.
    pub body: Memo<String>,
    /// `urgency`.
    pub urgency: Memo<i32>,
    /// `resident`.
    pub resident: bool,
    /// `ephemeral`: `source.transient`.
    pub ephemeral: bool,
    /// `restored`: `source.lastGeneration`.
    pub restored: bool,
    /// `actions`: without the default one.
    pub actions: Memo<Vec<NotificationAction>>,
    /// `defaultAction`.
    pub default_action: Memo<Option<NotificationAction>>,
    /// `app`: the desktop entry (`heuristicLookup` of `desktopEntry`, else of `appName`).
    #[allow(
        dead_code,
        reason = "a member of the contract's public interface (docs/SHELL.md section 22) that no file reads yet"
    )]
    pub app: Memo<Option<AppEntry>>,
    /// `label`: `appName || app.name || "Unknown app"`.
    pub label: Memo<String>,
    /// `iconSource`.
    pub icon_source: Memo<Option<ImageSource>>,
    /// The text `iconSource` was in the QML ("" for none): NotificationIcons' and NotificationGroup's key.
    pub icon_key: Memo<String>,
    /// `imageSource`: the picture, not the app's own icon.
    pub image_source: Memo<Option<ImageSource>>,
    /// `time`: when it arrived or last alerted again, ms since the epoch.
    pub time: Prop<f64>,
    /// `seen`.
    pub seen: Prop<bool>,
    /// `alive`.
    pub alive: Prop<bool>,
    /// `closed`.
    pub closed: Signal<()>,
    /// `updated`: summary, body, urgency, image or actions changed (after the `settle` timer of interval 0, as the
    /// QML: the changes of one replacement count as one).
    pub updated: Signal<()>,
    /// `settle` is pending.
    settling: Rc<Cell<bool>>,
    /// The handlers on the source (`watch`), held while the entry lives.
    watch: RefCell<Vec<hypertk::Subscription>>,
}

impl PartialEq for NotificationEntry {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl std::fmt::Debug for NotificationEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NotificationEntry")
            .field("id", &self.id)
            .field("app_name", &self.app_name)
            .finish_non_exhaustive()
    }
}

/// `Quickshell.iconPath(name, true)`: `image://icon/<name>` when the icon theme of the app's image loader has the
/// icon, else "" (also without a loader).
pub(crate) fn icon_path(name: &str) -> String {
    let Some(loader) = hypertk::elements::image_loader() else {
        return String::new();
    };
    if loader.theme().lookup(name, 48, 1).is_some() {
        format!("{ICON_URL}{name}")
    } else {
        String::new()
    }
}

/// The source an `Image` loads for one of the QML's image texts: `file://` URLs as files, `image://icon/` as theme
/// icons, a picture of pixel data as its pixels; anything else (another scheme) loads nothing.
pub(crate) fn image_source_of(text: &str, pixels: Option<&ImageSource>) -> Option<ImageSource> {
    if text.is_empty() {
        return None;
    }
    if let Some(path) = text.strip_prefix("file://") {
        return Some(ImageSource::Path(PathBuf::from(path)));
    }
    if let Some(name) = text.strip_prefix(ICON_URL) {
        return Some(ImageSource::Icon(name.to_owned()));
    }
    if text.starts_with(PIXELS_URL) {
        return pixels.cloned();
    }
    None
}

/// `iconSource` as the QML computes its text: the app icon given, else the desktop entry's; a path as a file URL, a URL
/// as it is, a name through `Quickshell.iconPath(name, true)`.
fn icon_text(app_icon: &str, app: Option<&AppEntry>) -> String {
    let name = if app_icon.is_empty() {
        app.map_or("", AppEntry::icon)
    } else {
        app_icon
    };
    if name.is_empty() {
        return String::new();
    }
    if name.starts_with('/') {
        return format!("file://{name}");
    }
    if name.contains("://") {
        return name.to_owned();
    }
    icon_path(name)
}

/// `source.image` as Quickshell's text: a path, an icon name, a picture's own URL (`generation` tells pictures
/// apart), "" for none.
fn image_text(image: &NotificationImage, id: u32, generation: u64) -> String {
    match image {
        NotificationImage::None => String::new(),
        NotificationImage::Path(path) => path.to_string_lossy().into_owned(),
        NotificationImage::IconName(name) => name.clone(),
        NotificationImage::Pixels(_) => format!("{PIXELS_URL}{id}/{generation}"),
    }
}

impl NotificationEntry {
    pub fn new(shell: &Shell, source: Rc<NotificationSource>) -> Rc<NotificationEntry> {
        let desktop_entries = shell.services.desktop_entries.clone();
        let summary = {
            let prop = source.summary.clone();
            Memo::new(move || prop.get())
        };
        let body = {
            let prop = source.body.clone();
            Memo::new(move || prop.get())
        };
        let urgency = {
            let prop = source.urgency.clone();
            Memo::new(move || prop.get())
        };
        let actions = {
            let prop = source.actions.clone();
            Memo::new(move || {
                prop.with(|actions| {
                    actions
                        .iter()
                        .filter(|action| action.identifier != "default")
                        .cloned()
                        .collect()
                })
            })
        };
        let default_action = {
            let prop = source.actions.clone();
            Memo::new(move || {
                prop.with(|actions| {
                    actions
                        .iter()
                        .find(|action| action.identifier == "default")
                        .cloned()
                })
            })
        };
        let app = {
            let (desktop_entry, app_name) = (source.desktop_entry.clone(), source.app_name.clone());
            Memo::new(move || {
                if !desktop_entry.is_empty() {
                    desktop_entries.heuristic_lookup(&desktop_entry)
                } else if !app_name.is_empty() {
                    desktop_entries.heuristic_lookup(&app_name)
                } else {
                    None
                }
            })
        };
        let label = {
            let (app, app_name) = (app.clone(), source.app_name.clone());
            Memo::new(move || {
                if !app_name.is_empty() {
                    return app_name.clone();
                }
                match app.get() {
                    Some(app) if !app.name().is_empty() => app.name().to_owned(),
                    _ => "Unknown app".to_owned(),
                }
            })
        };
        let icon_key = {
            let (app, app_icon) = (app.clone(), source.app_icon.clone());
            Memo::new(move || icon_text(&app_icon, app.get().as_ref()))
        };
        let icon_source = {
            let icon_key = icon_key.clone();
            Memo::new(move || image_source_of(&icon_key.get(), None))
        };
        // Each new picture of pixel data gets a text of its own (Quickshell's image URLs change with the picture).
        let generation = Rc::new(Cell::new(0u64));
        let image = {
            let (prop, id, generation) = (source.image.clone(), source.id, generation.clone());
            Memo::new(move || {
                let image = prop.get();
                if matches!(image, NotificationImage::Pixels(_)) {
                    generation.set(generation.get() + 1);
                }
                let pixels = match &image {
                    NotificationImage::Pixels(pixels) => Some(pixels.clone()),
                    _ => None,
                };
                (image_text(&image, id, generation.get()), pixels)
            })
        };
        let image_source = {
            let (image, icon_key, app_icon) =
                (image.clone(), icon_key.clone(), source.app_icon.clone());
            Memo::new(move || {
                let (text, pixels) = image.get();
                let url = notification_model::image_url(&text, &icon_path);
                if url == icon_key.get() || text == app_icon {
                    None
                } else {
                    image_source_of(&url, pixels.as_ref())
                }
            })
        };
        let entry = Rc::new(NotificationEntry {
            id: source.id,
            app_name: source.app_name.clone(),
            desktop_entry: source.desktop_entry.clone(),
            summary,
            body,
            urgency,
            resident: source.resident,
            ephemeral: source.transient,
            restored: source.last_generation,
            actions,
            default_action,
            app,
            label,
            icon_source,
            icon_key,
            image_source,
            time: Prop::new(clock()),
            seen: Prop::new(false),
            alive: Prop::new(true),
            closed: Signal::new(),
            updated: Signal::new(),
            settling: Rc::new(Cell::new(false)),
            watch: RefCell::new(Vec::new()),
            source,
        });
        entry.connect();
        entry
    }

    /// The `watch` Connections on the source.
    fn connect(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let mut watch = self.watch.borrow_mut();
        watch.push(self.source.closed.connect({
            let weak = weak.clone();
            move |_| {
                if let Some(entry) = weak.upgrade() {
                    entry.alive.set(false);
                    entry.closed.emit(());
                }
            }
        }));
        let settle = |weak: &Weak<NotificationEntry>| {
            let weak = weak.clone();
            move || {
                if let Some(entry) = weak.upgrade() {
                    entry.restart_settle();
                }
            }
        };
        let on_summary = settle(&weak);
        watch.push(self.source.summary.on_change(move |_| on_summary()));
        let on_body = settle(&weak);
        watch.push(self.source.body.on_change(move |_| on_body()));
        let on_urgency = settle(&weak);
        watch.push(self.source.urgency.on_change(move |_| on_urgency()));
        let on_image = settle(&weak);
        watch.push(self.source.image.on_change(move |_| on_image()));
        let on_actions = settle(&weak);
        watch.push(self.source.actions.on_change(move |_| on_actions()));
    }

    /// `settle.restart()`: `updated` once at the next iteration of the event loop.
    fn restart_settle(self: &Rc<Self>) {
        if self.settling.get() {
            return;
        }
        let Some(event_loop) = hypertk::core::EventLoop::current() else {
            self.updated.emit(());
            return;
        };
        self.settling.set(true);
        let weak = Rc::downgrade(self);
        event_loop
            .add_idle(move || {
                if let Some(entry) = weak.upgrade() {
                    entry.settling.set(false);
                    hypertk::batch(|| entry.updated.emit(()));
                }
            })
            .detach();
    }

    /// The id GNOME's per-application notification settings are kept under for this notification's application (the
    /// desktop entry it resolves to, else its `desktop-entry` hint); `None` when no application is known.
    pub fn settings_id(&self) -> Option<String> {
        let app = self.app.get_untracked();
        gnome_settings::settings_id(app.as_ref().map(AppEntry::id), &self.desktop_entry)
    }

    /// GNOME's settings for this notification's application, tracked: the policy the pop-ups, the lock screen and the
    /// store follow (`core::gnome_settings`).
    pub fn policy(&self, gnome: &GnomeSettings) -> AppPolicy {
        gnome.app_policy(self.settings_id().as_deref())
    }

    /// As `notificationModel.js` takes it.
    pub fn to_model(&self) -> Entry {
        Entry {
            id: i64::from(self.id),
            app_name: self.app_name.clone(),
            desktop_entry: self.desktop_entry.clone(),
            urgency: self.urgency.get(),
            time: self.time.get(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::path::PathBuf;
    use std::rc::Rc;

    use hypertk::core::EventLoop;
    use hypertk::image::{IconSearchPath, IconTheme, ImageLoader};

    use super::*;
    use crate::notifications::notification_store::testing::{
        T0, action, app_entry, fixture, shell, source, source_with,
    };

    /// An image loader whose theme finds the fixture icons (`icons/<name>.png` as the fallback directory).
    fn icon_loader(event_loop: &EventLoop) {
        let theme = IconTheme::with_search_path(
            "hicolor",
            IconSearchPath {
                base_dirs: Vec::new(),
                fallback_dirs: vec![fixture("icons")],
            },
        );
        let loader = ImageLoader::new(event_loop, theme).expect("an image loader");
        hypertk::elements::set_image_loader(Rc::new(loader));
    }

    #[test]
    fn what_the_entry_reads_from_its_source() {
        let shell = shell();
        let mail = source_with(9, "", "", "org.example.Mail", 2, true);
        mail.actions.set(vec![
            action("reply", "Reply"),
            action("default", "Open"),
            action("mark", "Mark read"),
        ]);
        let entry = NotificationEntry::new(&shell, mail.clone());
        assert_eq!(entry.id, 9);
        assert_eq!(entry.urgency.get(), 2);
        assert!(entry.ephemeral);
        assert!(!entry.restored);
        assert_eq!(entry.time.get(), T0);
        assert_eq!(
            entry.actions.get(),
            [action("reply", "Reply"), action("mark", "Mark read")]
        );
        assert_eq!(entry.default_action.get(), Some(action("default", "Open")));
        // No name and no desktop entry found: "Unknown app"; the entry's name once it is installed.
        assert_eq!(entry.label.get(), "Unknown app");
        assert_eq!(entry.app.get(), None);
        shell.services.desktop_entries.set_entries(vec![app_entry(
            "org.example.Mail",
            "Mail",
            "/icons/mail.png",
            "",
        )]);
        assert_eq!(entry.label.get(), "Mail");
        // The desktop entry's icon, a path, as a file URL.
        assert_eq!(entry.icon_key.get(), "file:///icons/mail.png");
        assert_eq!(
            entry.icon_source.get(),
            Some(ImageSource::Path(PathBuf::from("/icons/mail.png")))
        );
        assert_eq!(
            entry.to_model(),
            Entry {
                id: 9,
                app_name: String::new(),
                desktop_entry: "org.example.Mail".into(),
                urgency: 2,
                time: T0,
            }
        );
        // The name the app gave wins.
        let named = NotificationEntry::new(
            &shell,
            source_with(1, "Webmail", "", "org.example.Mail", 1, false),
        );
        assert_eq!(named.label.get(), "Webmail");
    }

    #[test]
    fn icon_sources() {
        let shell = shell();
        let entry =
            |icon: &str| NotificationEntry::new(&shell, source_with(1, "App", icon, "", 1, false));
        // A URL stays (no image loads it); a name without an icon theme is "".
        let url = entry("https://example.org/icon.png");
        assert_eq!(url.icon_key.get(), "https://example.org/icon.png");
        assert_eq!(url.icon_source.get(), None);
        assert_eq!(entry("rig-app").icon_key.get(), "");
        // With the theme: Quickshell's icon URL, loaded as a theme icon.
        let event_loop = EventLoop::new().unwrap();
        icon_loader(&event_loop);
        let named = entry("rig-app");
        assert_eq!(named.icon_key.get(), "image://icon/rig-app");
        assert_eq!(
            named.icon_source.get(),
            Some(ImageSource::Icon("rig-app".into()))
        );
        assert_eq!(entry("no-such-icon").icon_key.get(), "");
    }

    #[test]
    fn the_picture_is_not_the_app_icon() {
        let shell = shell();
        let event_loop = EventLoop::new().unwrap();
        icon_loader(&event_loop);
        let wide = fixture("wide.png");
        let make = |icon: &str, image: NotificationImage| {
            let source = source_with(1, "App", icon, "", 1, false);
            source.image.set(image);
            NotificationEntry::new(&shell, source)
        };
        assert_eq!(make("", NotificationImage::None).image_source.get(), None);
        assert_eq!(
            make("rig-app", NotificationImage::Path(wide.clone()))
                .image_source
                .get(),
            Some(ImageSource::Path(wide.clone()))
        );
        // The same file as the app's icon, or the same icon name: no picture.
        let wide_text = wide.to_string_lossy().into_owned();
        assert_eq!(
            make(&wide_text, NotificationImage::Path(wide.clone()))
                .image_source
                .get(),
            None
        );
        assert_eq!(
            make("rig-app", NotificationImage::IconName("rig-app".into()))
                .image_source
                .get(),
            None
        );
        // Another icon name: the theme's icon; an unknown one: nothing.
        assert_eq!(
            make("", NotificationImage::IconName("rig-app".into()))
                .image_source
                .get(),
            Some(ImageSource::Icon("rig-app".into()))
        );
        assert_eq!(
            make("", NotificationImage::IconName("no-such-icon".into()))
                .image_source
                .get(),
            None
        );
        // Pixels: their own source.
        let pixels = ImageSource::Path(fixture("square.png"));
        assert_eq!(
            make("rig-app", NotificationImage::Pixels(pixels.clone()))
                .image_source
                .get(),
            Some(pixels)
        );
    }

    #[test]
    fn updated_and_closed() {
        let shell = shell();
        let mail = source(1, "Mail", 1);
        let entry = NotificationEntry::new(&shell, mail.clone());
        let (updated, closed) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let _u = {
            let updated = updated.clone();
            entry
                .updated
                .connect(move |_| updated.set(updated.get() + 1))
        };
        let _c = {
            let closed = closed.clone();
            entry.closed.connect(move |_| closed.set(closed.get() + 1))
        };
        // Without an event loop the settle timer's turn is at once.
        mail.urgency.set(2);
        assert_eq!(updated.get(), 1);
        mail.actions.set(vec![action("default", "Open")]);
        assert_eq!(updated.get(), 2);
        // With a loop, one replacement (several properties) counts once, at the loop's next turn.
        let event_loop = EventLoop::new().unwrap();
        mail.summary.set("New".into());
        mail.body.set("Text".into());
        mail.image.set(NotificationImage::IconName("mail".into()));
        assert_eq!(updated.get(), 2);
        event_loop
            .dispatch(Some(std::time::Duration::from_millis(10)))
            .unwrap();
        assert_eq!(updated.get(), 3);
        mail.closed.emit(());
        assert!(!entry.alive.get());
        assert_eq!(closed.get(), 1);
    }
}
