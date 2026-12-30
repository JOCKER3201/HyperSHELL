// hyper-shell, no QML counterpart.
// Follows hyper-shell (Apache-2.0):
//   Core/Theme.qml, as crates/hyper-shell/src/core/theme.rs ports it
// See LICENSES/Apache-2.0.txt.
//
// The settings application's own theme: the shell's palette computed here from the same keys the shell reads
// (`dark-mode`, `theme-source`, `theme-wallpaper`, `seed-color`, `color-scheme` of org.hyperde.shell), since the
// application has a process of its own and cannot wear the shell's scheme. The rule of the colour source
// is hyper-shell-logic's `theme_source::image_of` (the shell, hyper-dialog and hyper-screenshot apply it too); the
// roles are the Appearance preview's `role_table_for` (the 2021 spec, contrast 0, the light on*Container roles at tone
// 10). An image's source colour is decoded on a worker thread (a photograph of several megabytes would hold up the
// window) and applied on the loop; the baseline shows until the first result.
//
// Owner: settings-core.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use hypertk::core::{EventLoop, Registration, Sender};
use hypertk::{Memo, Prop, Subscription};
use hypertk_color::ScoreOptions;

use crate::data::{KeyRef, Store};
use crate::host::{RoleTable, ThemeSource};
use crate::pages::system::appearance::preview::{role_table_for, source_of_seed};

/// `org.hyperde.shell dark-mode`.
pub const DARK_MODE: KeyRef = KeyRef::new("/org/hyperde/shell/dark-mode");
/// `org.hyperde.shell theme-source`.
pub const THEME_SOURCE: KeyRef = KeyRef::new("/org/hyperde/shell/theme-source");
/// `org.hyperde.shell theme-wallpaper`.
pub const THEME_WALLPAPER: KeyRef = KeyRef::new("/org/hyperde/shell/theme-wallpaper");
/// `org.hyperde.shell seed-color`.
pub const SEED_COLOR: KeyRef = KeyRef::new("/org/hyperde/shell/seed-color");
/// `org.hyperde.shell color-scheme`.
pub const COLOR_SCHEME: KeyRef = KeyRef::new("/org/hyperde/shell/color-scheme");

/// The decoder of an image's source colour (ARGB); blocking, called on the worker thread.
pub type Decoder = fn(&Path) -> Result<u32, String>;

/// A result from the worker: its generation and the roles or the error.
type ImageResult = (u64, Result<RoleTable, String>);

/// What the scheme is computed from.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Inputs {
    /// The image ('' for the seed).
    image: String,
    seed: String,
    scheme_type: String,
}

/// The live theme: [`LiveTheme::source`] follows the keys.
pub struct LiveTheme {
    scheme: Prop<Rc<RoleTable>>,
    dark: Memo<bool>,
    inputs: Memo<Inputs>,
    decode: Decoder,
    /// The worker's results on the loop (`None` without a loop: images are decoded in place, tests only).
    images: Option<(Sender<ImageResult>, Registration)>,
    /// The generation whose result counts (older image results are dropped).
    generation: Rc<Cell<u64>>,
    _subscriptions: RefCell<Vec<Subscription>>,
}

impl LiveTheme {
    /// The theme's colours and mode, as the window follows them.
    pub fn source(&self) -> ThemeSource {
        ThemeSource {
            scheme: self.scheme.read_only(),
            dark: self.dark.clone(),
        }
    }

    /// Recomputes the scheme from the inputs now: the seed's at once, an image's on the worker.
    fn generate(&self) {
        let id = self.generation.get() + 1;
        self.generation.set(id);
        let inputs = self.inputs.get_untracked();
        if inputs.image.is_empty() {
            let result = source_of_seed(&inputs.seed)
                .map(|argb| role_table_for(argb, &inputs.scheme_type))
                .ok_or_else(|| format!("the seed colour {:?} is not #rrggbb", inputs.seed));
            self.apply(result);
            return;
        }
        let (path, scheme_type, decode) =
            (PathBuf::from(inputs.image), inputs.scheme_type, self.decode);
        let work = move || decode(&path).map(|argb| role_table_for(argb, &scheme_type));
        match &self.images {
            Some((sender, _)) => {
                let sender = sender.clone();
                let spawned = std::thread::Builder::new()
                    .name("hyper-settings-theme".to_owned())
                    .spawn(move || {
                        let _ = sender.send((id, work()));
                    });
                if let Err(error) = spawned {
                    self.apply(Err(error.to_string()));
                }
            }
            None => self.apply(work()),
        }
    }

    /// A result: the new scheme, or the warning (the scheme stays).
    fn apply(&self, result: Result<RoleTable, String>) {
        match result {
            Ok(table) if !table.is_empty() => self.scheme.set(Rc::new(table)),
            Ok(_) => log::warn!("settings: the theme got no colours: no roles"),
            Err(error) => log::warn!("settings: the theme got no colours: {error}"),
        }
    }
}

/// The live theme of `store`'s shell keys with the default decoder ([`source_color_of_image`]); `event_loop` carries
/// the worker's results (without one, tests only, an image is decoded in place).
pub fn live(store: &Rc<Store>, event_loop: Option<&EventLoop>) -> Rc<LiveTheme> {
    live_with(store, event_loop, source_color_of_image)
}

/// [`live`] with a decoder of its own (tests).
pub fn live_with(
    store: &Rc<Store>,
    event_loop: Option<&EventLoop>,
    decode: Decoder,
) -> Rc<LiveTheme> {
    let text = |key: &KeyRef| -> Memo<String> {
        match store.value(key) {
            Some(value) => {
                let value = value.value();
                Memo::new(move || value.get().as_str().unwrap_or_default().to_owned())
            }
            None => {
                log::warn!("settings: the theme has no key {}", key.path());
                Prop::new(String::new()).read_only()
            }
        }
    };
    let dark = match store.value(&DARK_MODE) {
        Some(value) => {
            let value = value.value();
            Memo::new(move || value.get().as_bool().unwrap_or(true))
        }
        None => Prop::new(true).read_only(),
    };
    let inputs = {
        let (source, wallpaper, seed, scheme_type) = (
            text(&THEME_SOURCE),
            text(&THEME_WALLPAPER),
            text(&SEED_COLOR),
            text(&COLOR_SCHEME),
        );
        Memo::new(move || Inputs {
            image: hyper_shell_logic::core::theme_source::image_of(&source.get(), wallpaper.get()),
            seed: seed.get(),
            scheme_type: scheme_type.get(),
        })
    };
    let generation = Rc::new(Cell::new(0));
    let theme = Rc::new_cyclic(|weak: &std::rc::Weak<LiveTheme>| {
        let images = event_loop.and_then(|event_loop| {
            let (weak, generation) = (weak.clone(), generation.clone());
            event_loop
                .channel(move |(id, result): ImageResult| {
                    if id != generation.get() {
                        return;
                    }
                    if let Some(theme) = weak.upgrade() {
                        theme.apply(result);
                    }
                })
                .map_err(|error| log::warn!("settings: theme: {error}"))
                .ok()
        });
        LiveTheme {
            scheme: Prop::new(Rc::new(baseline_table())),
            dark,
            inputs: inputs.clone(),
            decode,
            images,
            generation: generation.clone(),
            _subscriptions: RefCell::new(Vec::new()),
        }
    });
    {
        let weak = Rc::downgrade(&theme);
        let subscription = inputs.on_change(move |_| {
            if let Some(theme) = weak.upgrade() {
                theme.generate();
            }
        });
        theme._subscriptions.borrow_mut().push(subscription);
    }
    theme.generate();
    theme
}

/// Material 3's baseline roles (hyper-shell-logic's `core::baseline::ROLES`), until the first result.
fn baseline_table() -> RoleTable {
    (*crate::host::ThemeSource::baseline(true)
        .scheme
        .get_untracked())
    .clone()
}

/// The source colour of an image file: decoded at `hypertk_color::theme::extraction_size` of its size, the first of
/// `source_colors_from_rgba` (default score options), as the shell takes it. Blocking: called on the worker.
pub fn source_color_of_image(path: &Path) -> Result<u32, String> {
    let error = |error: &dyn std::fmt::Display| format!("{}: {error}", path.display());
    let bytes = std::fs::read(path).map_err(|e| error(&e))?;
    let (width, height) = hypertk::image::image_size(&bytes).map_err(|e| error(&e))?;
    let size = hypertk_color::theme::extraction_size(width, height);
    // The pixmap is premultiplied; only opaque pixels count, and those are the same straight.
    let pixmap = hypertk::image::decode(&bytes, Some(size), 1).map_err(|e| error(&e))?;
    hypertk_color::theme::source_colors_from_rgba(&pixmap.data, ScoreOptions::default())
        .first()
        .copied()
        .ok_or_else(|| error(&"no source colour"))
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::thread::ThreadId;
    use std::time::{Duration, Instant};

    use hypertk::dconf::Variant;

    use super::*;
    use crate::pages::system::appearance::preview::role_in;
    use crate::testing;

    #[test]
    fn the_scheme_follows_the_seed_the_palette_and_dark_mode() {
        let store = testing::store();
        let value = |key: &KeyRef| store.value(key).expect("the key");
        value(&THEME_SOURCE)
            .set(Variant::String("accent".to_owned()))
            .unwrap();
        value(&SEED_COLOR)
            .set(Variant::String("#00897b".to_owned()))
            .unwrap();
        let theme = live(&store, None);
        let source = theme.source();
        let expected = role_table_for(0xff00_897b, "scheme-tonal-spot");
        assert_eq!(*source.scheme.get(), expected);
        assert!(source.dark.get());
        value(&SEED_COLOR)
            .set(Variant::String("#d81b60".to_owned()))
            .unwrap();
        assert_eq!(
            role_in(&source.scheme.get(), "primary", true),
            role_in(
                &role_table_for(0xffd8_1b60, "scheme-tonal-spot"),
                "primary",
                true
            )
        );
        value(&COLOR_SCHEME)
            .set(Variant::String("scheme-fidelity".to_owned()))
            .unwrap();
        assert_eq!(
            *source.scheme.get(),
            role_table_for(0xffd8_1b60, "scheme-fidelity")
        );
        value(&DARK_MODE).set(Variant::Boolean(false)).unwrap();
        assert!(!source.dark.get());
    }

    static DECODED_ON: Mutex<Vec<ThreadId>> = Mutex::new(Vec::new());

    fn recording_decoder(_: &Path) -> Result<u32, String> {
        DECODED_ON.lock().unwrap().push(std::thread::current().id());
        Ok(0xff00_897b)
    }

    #[test]
    fn an_image_is_decoded_on_a_worker_and_applied_on_the_loop() {
        let event_loop = EventLoop::new().expect("an event loop");
        let store = testing::store();
        store
            .value(&THEME_WALLPAPER)
            .expect("theme-wallpaper")
            .set(Variant::String("/no/such/wallpaper.jpg".to_owned()))
            .unwrap();
        let theme = live_with(&store, Some(&event_loop), recording_decoder);
        let source = theme.source();
        // The baseline until the worker's result is applied on the loop.
        assert_eq!(*source.scheme.get(), baseline_table());
        let expected = role_table_for(0xff00_897b, "scheme-tonal-spot");
        let end = Instant::now() + Duration::from_secs(10);
        while *source.scheme.get() != expected && Instant::now() < end {
            event_loop
                .dispatch(Some(Duration::from_millis(20)))
                .expect("the loop runs");
        }
        assert_eq!(*source.scheme.get(), expected);
        let threads = DECODED_ON.lock().unwrap().clone();
        assert!(!threads.is_empty());
        assert!(
            threads
                .iter()
                .all(|thread| *thread != std::thread::current().id()),
            "never decoded on the loop's thread"
        );
    }
}
