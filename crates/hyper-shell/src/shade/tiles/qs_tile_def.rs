// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/QsTileDef.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: a tile file's QsTileDef root with its overrides becomes a `QsTileDef` the tile's `new` makes and binds:
// `toggle` is a closure the tile sets (`set_toggle`), `details` a factory (`set_details`) of a `TileDetailsView`
// (the QML Component made with `tile`, `profile` and `maxListHeight`), and what the tile keeps alive (its timers,
// processes, subscriptions) is held with `keep`. Equality is identity.
//
// Owner: p2-quick-settings.

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use hypertk::{Item, Memo, Prop};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;

/// What a details view is made with (QsDetailsHost's `tile`, `profile`, `maxListHeight`; the host binds the width).
#[derive(Clone)]
pub struct DetailsArgs {
    pub shell: Shell,
    /// `tile`.
    pub tile: Rc<QsTileDef>,
    /// `profile`: the screen's.
    pub profile: Rc<ScreenProfile>,
    /// `maxListHeight`, px.
    pub max_list_height: Memo<f64>,
}

/// A tile's details view (a `<Name>Details.qml`): its root item, kept alive by the host while it shows.
pub trait TileDetailsView {
    fn item(&self) -> &Item;
}

/// Makes a tile's details view (the QML `Component`).
pub type DetailsFactory = Rc<dyn Fn(&DetailsArgs) -> Rc<dyn TileDetailsView>>;

/// One quick settings tile, shared by the shade on every screen: its state as SystemUI's QSTile.State and its
/// availability, plus what the edit mode needs (the QML file's comments are the members' documentation).
pub struct QsTileDef {
    /// `key`: the catalogue key, set by the registry.
    pub key: String,
    /// `label`.
    pub label: Prop<String>,
    /// `secondary`.
    pub secondary: Prop<String>,
    /// `icon`: a Material Symbols Rounded ligature.
    pub icon: Prop<String>,
    /// `outline`.
    pub outline: Prop<bool>,
    /// `active`.
    pub active: Prop<bool>,
    /// `available`: STATE_UNAVAILABLE when false.
    pub available: Prop<bool>,
    /// `shown`: QSTile.isAvailable.
    pub shown: Prop<bool>,
    /// `toggles`.
    pub toggles: Prop<bool>,
    /// `tapOpensDetails`: bound to `!toggles && has details` unless a tile sets it.
    pub tap_opens_details: Prop<bool>,
    /// `details !== null`, tracked.
    pub has_details: Prop<bool>,
    /// `detailsTitle`: bound to `label` unless set.
    pub details_title: Prop<String>,
    /// `localEffect`.
    pub local_effect: Prop<bool>,
    /// `watchers`: raised by QuickSettingsModel while a shade shows the tile.
    pub watchers: Prop<u32>,
    /// `watched`.
    pub watched: Memo<bool>,
    /// `standIn`.
    pub stand_in: Prop<bool>,
    /// `dryRun`: `HYPER_SHELL_DEV_DRYRUN=1 && !localEffect && !standIn`.
    pub dry_run: Memo<bool>,
    toggle: RefCell<Option<Rc<dyn Fn()>>>,
    details: RefCell<Option<DetailsFactory>>,
    kept: RefCell<Vec<Box<dyn Any>>>,
}

impl PartialEq for QsTileDef {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl QsTileDef {
    /// A tile with QsTileDef's defaults (`available`, `shown`, `toggles` true; the rest empty or false).
    pub fn new(shell: &Shell, key: &str) -> Rc<QsTileDef> {
        let label = Prop::new(String::new());
        let toggles = Prop::new(true);
        let has_details = Prop::new(false);
        let tap_opens_details = {
            let (toggles, has_details) = (toggles.clone(), has_details.clone());
            Prop::bound(move || !toggles.get() && has_details.get())
        };
        let details_title = {
            let label = label.clone();
            Prop::bound(move || label.get())
        };
        let watchers = Prop::new(0_u32);
        let watched = {
            let watchers = watchers.clone();
            Memo::new(move || watchers.get() > 0)
        };
        let local_effect = Prop::new(false);
        let stand_in = Prop::new(false);
        let dry_run = {
            let env_dry_run = shell.hooks.dev_dryrun;
            let (local_effect, stand_in) = (local_effect.clone(), stand_in.clone());
            Memo::new(move || env_dry_run && !local_effect.get() && !stand_in.get())
        };
        Rc::new(QsTileDef {
            key: key.to_owned(),
            label,
            secondary: Prop::new(String::new()),
            icon: Prop::new(String::new()),
            outline: Prop::new(false),
            active: Prop::new(false),
            available: Prop::new(true),
            shown: Prop::new(true),
            toggles,
            tap_opens_details,
            has_details,
            details_title,
            local_effect,
            watchers,
            watched,
            stand_in,
            dry_run,
            toggle: RefCell::new(None),
            details: RefCell::new(None),
            kept: RefCell::new(Vec::new()),
        })
    }

    /// The tile's `function toggle()`.
    pub fn set_toggle(&self, toggle: impl Fn() + 'static) {
        *self.toggle.borrow_mut() = Some(Rc::new(toggle));
    }

    /// The tile's `details: Component` (sets `has_details`).
    pub fn set_details(&self, factory: DetailsFactory) {
        *self.details.borrow_mut() = Some(factory);
        self.has_details.set(true);
    }

    /// Makes the details view (`None` without details).
    pub fn make_details(&self, args: &DetailsArgs) -> Option<Rc<dyn TileDetailsView>> {
        // The factory is cloned out first: a details view may ask its tile for anything while it is made.
        let factory = self.details.borrow().clone();
        factory.map(|factory| factory(args))
    }

    /// Keeps an object as long as the tile lives (the QML's `property Timer`, `property Process`, ...).
    pub fn keep(&self, object: impl Any) {
        self.kept.borrow_mut().push(Box::new(object));
    }

    /// `toggle()`: what a tap does.
    pub fn toggle(&self) {
        // Cloned out of the cell: a toggle may replace itself or read the tile.
        let toggle = self.toggle.borrow().clone();
        if let Some(toggle) = toggle {
            toggle();
        }
    }

    /// `activate()`: nothing while unavailable, else `run("toggle {key}", toggle)`.
    pub fn activate(&self) {
        if !self.available.get_untracked() {
            return;
        }
        let what = format!("toggle {}", self.key);
        self.run(&what, || self.toggle());
    }

    /// `run(what, action)`: the action, unless this is a dry run, which logs `quick settings: dry run, would {what}`
    /// and returns false.
    pub fn run(&self, what: &str, action: impl FnOnce()) -> bool {
        if self.dry_run.get_untracked() {
            log::info!("quick settings: dry run, would {what}");
            return false;
        }
        action();
        true
    }
}

/// A details view with nothing in it: the marker the Internet, Wi-Fi and Bluetooth tiles set (their lists are
/// TileDetails', which QuickSettingsContent shows for them).
pub struct MarkerDetails {
    pub item: Item,
}

impl TileDetailsView for MarkerDetails {
    fn item(&self) -> &Item {
        &self.item
    }
}

/// The factory of [`MarkerDetails`] (`details: Component { Item {} }`).
pub fn marker_details() -> DetailsFactory {
    Rc::new(|_args: &DetailsArgs| {
        Rc::new(MarkerDetails { item: Item::new() }) as Rc<dyn TileDetailsView>
    })
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::{DetailsArgs, QsTileDef, marker_details};
    use crate::context::DevHooks;
    use crate::core::nm_connections::test_support::{capture_log, log_lines};
    use crate::shade::quick_settings_model::test_support::{profile, shell, shell_with};

    #[test]
    fn defaults_and_bindings() {
        let shell = shell();
        let def = QsTileDef::new(&shell, "dnd");
        assert_eq!(def.key, "dnd");
        assert!(def.available.get() && def.shown.get() && def.toggles.get());
        assert!(
            !def.active.get()
                && !def.outline.get()
                && !def.local_effect.get()
                && !def.stand_in.get()
        );
        assert!(!def.has_details.get());
        // tapOpensDetails: !toggles && details !== null.
        assert!(!def.tap_opens_details.get());
        def.toggles.set(false);
        assert!(!def.tap_opens_details.get());
        def.set_details(marker_details());
        assert!(def.has_details.get());
        assert!(def.tap_opens_details.get());
        // A tile may set it.
        def.tap_opens_details.set(false);
        def.toggles.set(true);
        def.toggles.set(false);
        assert!(!def.tap_opens_details.get());
        // detailsTitle follows the label until set.
        def.label.set("Do Not Disturb".into());
        assert_eq!(def.details_title.get(), "Do Not Disturb");
        def.details_title.set("Other".into());
        def.label.set("Changed".into());
        assert_eq!(def.details_title.get(), "Other");
        // watched: watchers > 0.
        assert!(!def.watched.get());
        def.watchers.set(1);
        assert!(def.watched.get());
        assert!(def == def.clone());
        assert!(*def != *QsTileDef::new(&shell, "dnd"));
    }

    #[test]
    fn activate_runs_the_toggle_unless_unavailable() {
        let shell = shell();
        let def = QsTileDef::new(&shell, "dnd");
        let count = Rc::new(Cell::new(0));
        {
            let count = count.clone();
            def.set_toggle(move || count.set(count.get() + 1));
        }
        def.activate();
        assert_eq!(count.get(), 1);
        def.toggle();
        assert_eq!(count.get(), 2);
        def.available.set(false);
        def.activate();
        assert_eq!(count.get(), 2);
        // run: the action, true.
        let ran = Cell::new(false);
        assert!(def.run("anything", || ran.set(true)));
        assert!(ran.get());
    }

    #[test]
    fn dry_run_logs_instead() {
        let capturing = capture_log();
        let shell = shell_with(DevHooks {
            dev_dryrun: true,
            ..DevHooks::default()
        });
        let def = QsTileDef::new(&shell, "quick-settings-dry-run-tile");
        assert!(def.dry_run.get());
        let count = Rc::new(Cell::new(0));
        {
            let count = count.clone();
            def.set_toggle(move || count.set(count.get() + 1));
        }
        def.activate();
        assert_eq!(count.get(), 0);
        let ran = Cell::new(false);
        assert!(!def.run("connect the test profile", || ran.set(true)));
        assert!(!ran.get());
        if capturing {
            let lines = log_lines();
            assert!(
                lines.contains(
                    &"INFO quick settings: dry run, would toggle quick-settings-dry-run-tile"
                        .to_owned()
                )
            );
            assert!(lines.contains(
                &"INFO quick settings: dry run, would connect the test profile".to_owned()
            ));
        }
        // A local effect or a stand-in runs anyway.
        def.local_effect.set(true);
        assert!(!def.dry_run.get());
        def.activate();
        assert_eq!(count.get(), 1);
        def.local_effect.set(false);
        def.stand_in.set(true);
        assert!(!def.dry_run.get());
    }

    #[test]
    fn details_and_kept_objects() {
        let shell = shell();
        let def = QsTileDef::new(&shell, "printers");
        let args = DetailsArgs {
            shell: shell.clone(),
            tile: def.clone(),
            profile: profile(&shell),
            max_list_height: hypertk::Prop::new(400.0).read_only(),
        };
        assert!(def.make_details(&args).is_none());
        def.set_details(marker_details());
        let view = def.make_details(&args).unwrap();
        assert_eq!(view.item().child_count(), 0);
        // What a tile keeps lives as long as the tile.
        let alive = Rc::new(());
        def.keep(alive.clone());
        assert_eq!(Rc::strong_count(&alive), 2);
        drop(args);
        drop(def);
        assert_eq!(Rc::strong_count(&alive), 1);
    }
}
