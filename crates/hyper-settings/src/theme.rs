// hyper-shell, no QML counterpart.
// Follows hyper-shell (Apache-2.0):
//   Core/Theme.qml, as crates/hyper-shell/src/core/theme.rs ports it (role_table_for, source_color_of_image,
//   source_color_of_seed, the baseline fallback, the worker thread for images)
// See LICENSES/Apache-2.0.txt.
//
// The window's colours are the shell's: the same roles from the same keys of org.hyperde.shell, recomputed when they
// change (the application changes them itself on the wallpaper page) (docs/SETTINGS.md section 7.1).
//
// Owner: settings-core.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use hyper_shell_logic::core::baseline;
use hypertk::core::geom::Color;
use hypertk::core::{EventLoop, Registration, Sender};
use hypertk::{Memo, Prop, Subscription, Timer};
use hypertk_color::utils::string::argb_from_hex;
use hypertk_color::{OnContainerTones, ScoreOptions, SpecVersion};

use crate::schema::KeyRef;
use crate::store::Store;

/// Role name (Material Color Utilities' camel case: `surfaceContainerHigh`, `onSurface`) → `[dark, light]`.
pub type RoleTable = BTreeMap<String, [Color; 2]>;

/// `pick`'s colour for a role that is in neither the scheme nor the baseline: `#ff00ff`.
pub const MISSING_ROLE: Color = Color::new(1.0, 0.0, 1.0, 1.0);

/// The interval that gathers several changed sources into one generation (hyper-shell's `REGENERATE_MS`).
pub const REGENERATE_MS: u64 = 50;

/// The role names the application draws with.
#[allow(
    dead_code,
    reason = "contract API of docs/SETTINGS.md (the page modules may use it)"
)]
pub mod roles {
    pub const SURFACE: &str = "surface";
    pub const ON_SURFACE: &str = "onSurface";
    pub const ON_SURFACE_VARIANT: &str = "onSurfaceVariant";
    pub const SURFACE_CONTAINER_LOW: &str = "surfaceContainerLow";
    pub const SURFACE_CONTAINER: &str = "surfaceContainer";
    pub const SURFACE_CONTAINER_HIGH: &str = "surfaceContainerHigh";
    pub const SURFACE_CONTAINER_HIGHEST: &str = "surfaceContainerHighest";
    pub const PRIMARY: &str = "primary";
    pub const ON_PRIMARY: &str = "onPrimary";
    pub const PRIMARY_CONTAINER: &str = "primaryContainer";
    pub const ON_PRIMARY_CONTAINER: &str = "onPrimaryContainer";
    pub const SECONDARY: &str = "secondary";
    pub const SECONDARY_CONTAINER: &str = "secondaryContainer";
    pub const ON_SECONDARY_CONTAINER: &str = "onSecondaryContainer";
    pub const OUTLINE: &str = "outline";
    pub const OUTLINE_VARIANT: &str = "outlineVariant";
    pub const ERROR: &str = "error";
    pub const INVERSE_SURFACE: &str = "inverseSurface";
    pub const INVERSE_ON_SURFACE: &str = "inverseOnSurface";
    pub const INVERSE_PRIMARY: &str = "inversePrimary";
    pub const SCRIM: &str = "scrim";
}

/// The keys of org.hyperde.shell the theme reads, and their defaults when the shell's schema is missing.
pub const DARK_MODE_KEY: &str = "/org/hyperde/shell/dark-mode";
pub const WALLPAPER_KEY: &str = "/org/hyperde/shell/wallpaper";
pub const SEED_COLOR_KEY: &str = "/org/hyperde/shell/seed-color";
pub const COLOR_SCHEME_KEY: &str = "/org/hyperde/shell/color-scheme";

/// Material You for the window (section 7.1).
pub struct Theme {
    /// `dark-mode` (true without the shell's schema).
    pub dark: Memo<bool>,
    /// The roles; the baseline until the first generation lands.
    pub scheme: Prop<Rc<RoleTable>>,
    /// `wallpaper`, `seed-color` and `color-scheme` ('' without the shell's schema).
    sources: Option<Sources>,
    /// The reactive roles by name.
    colors: RefCell<HashMap<&'static str, Memo<Color>>>,
    /// The regeneration timer (with an event loop).
    regenerate: Option<Timer>,
    /// Image results from the worker thread, and the registration of their channel.
    images: Option<(Sender<ImageResult>, Registration)>,
    /// The generation whose result counts (older image results are dropped).
    generation: Rc<Cell<u64>>,
    _subscriptions: RefCell<Vec<Subscription>>,
}

/// The theme's sources in the store.
struct Sources {
    wallpaper: Memo<String>,
    seed: Memo<String>,
    scheme_type: Memo<String>,
}

/// A generation's result from the worker thread: its id and the roles or the error.
type ImageResult = (u64, Result<RoleTable, String>);

/// A string key's value, `default` when the key is missing.
fn string_memo(store: &Store, path: &'static str, default: &'static str) -> Memo<String> {
    match store.value(&KeyRef::new(path)) {
        Some(value) => Memo::new(move || {
            value
                .get()
                .as_str()
                .map_or_else(|| default.to_owned(), str::to_owned)
        }),
        None => Memo::new(move || default.to_owned()),
    }
}

impl Theme {
    /// Follows the store's `dark-mode`, `wallpaper`, `seed-color` and `color-scheme`; images are decoded on a worker
    /// thread whose result comes back through `event_loop` (without one: synchronously).
    pub fn new(store: &Store, event_loop: Option<&EventLoop>) -> Rc<Theme> {
        let dark = match store.value(&KeyRef::new(DARK_MODE_KEY)) {
            Some(value) => Memo::new(move || value.get().as_bool().unwrap_or(true)),
            None => Memo::new(|| true),
        };
        let sources = store.value(&KeyRef::new(WALLPAPER_KEY)).map(|_| Sources {
            wallpaper: string_memo(store, WALLPAPER_KEY, ""),
            seed: string_memo(store, SEED_COLOR_KEY, "#6750A4"),
            scheme_type: string_memo(store, COLOR_SCHEME_KEY, "scheme-tonal-spot"),
        });
        let generation = Rc::new(Cell::new(0));
        let theme = Rc::new_cyclic(|weak: &std::rc::Weak<Theme>| {
            let regenerate = event_loop.map(|_| {
                let timer = Timer::with_interval(Duration::from_millis(REGENERATE_MS));
                let weak = weak.clone();
                timer
                    .triggered
                    .connect(move |()| {
                        if let Some(theme) = weak.upgrade() {
                            theme.generate();
                        }
                    })
                    .detach();
                timer
            });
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
                    .map_err(|error| log::warn!("theme: {error}"))
                    .ok()
            });
            Theme {
                dark,
                scheme: Prop::new(Rc::new(baseline_table())),
                sources,
                colors: RefCell::new(HashMap::new()),
                regenerate,
                images,
                generation: generation.clone(),
                _subscriptions: RefCell::new(Vec::new()),
            }
        });
        if let Some(sources) = &theme.sources {
            match &theme.regenerate {
                Some(timer) => {
                    let mut subscriptions = theme._subscriptions.borrow_mut();
                    for memo in [&sources.wallpaper, &sources.seed, &sources.scheme_type] {
                        let timer = timer.clone();
                        subscriptions.push(memo.on_change(move |_| timer.restart()));
                    }
                    timer.restart();
                }
                None => {
                    // Without an event loop: generate now and on every change.
                    theme.generate();
                    let mut subscriptions = theme._subscriptions.borrow_mut();
                    for memo in [&sources.wallpaper, &sources.seed, &sources.scheme_type] {
                        let weak = Rc::downgrade(&theme);
                        subscriptions.push(memo.on_change(move |_| {
                            if let Some(theme) = weak.upgrade() {
                                theme.generate();
                            }
                        }));
                    }
                }
            }
        }
        theme
    }

    /// Fixed baseline roles in a mode (headless tests).
    pub fn baseline(dark: bool) -> Rc<Theme> {
        Rc::new(Theme {
            dark: Memo::new(move || dark),
            scheme: Prop::new(Rc::new(baseline_table())),
            sources: None,
            colors: RefCell::new(HashMap::new()),
            regenerate: None,
            images: None,
            generation: Rc::new(Cell::new(0)),
            _subscriptions: RefCell::new(Vec::new()),
        })
    }

    /// A role in the current mode, reactive (cached per name).
    pub fn color(&self, role: &'static str) -> Memo<Color> {
        if let Some(memo) = self.colors.borrow().get(role) {
            return memo.clone();
        }
        let (scheme, dark) = (self.scheme.clone(), self.dark.clone());
        let memo = Memo::new(move || pick_in(&scheme.get(), role, dark.get()));
        self.colors.borrow_mut().insert(role, memo.clone());
        memo
    }

    /// A role in the current mode now (tracked): the scheme's, else the baseline's, else [`MISSING_ROLE`].
    pub fn pick(&self, role: &str) -> Color {
        pick_in(&self.scheme.get(), role, self.dark.get())
    }

    /// `color` with its alpha multiplied by `alpha` (state layers, disabled content at 38 %).
    pub fn with_alpha(color: Color, alpha: f32) -> Color {
        Color::new(color.r, color.g, color.b, color.a * alpha)
    }

    /// A generation's result: the new scheme, or the warning.
    fn apply(&self, result: Result<RoleTable, String>) {
        match result {
            Ok(table) if !table.is_empty() => self.scheme.set(Rc::new(table)),
            Ok(_) => log::warn!("the theme got no colours: no roles"),
            Err(error) => log::warn!("the theme got no colours: {error}"),
        }
    }

    /// The scheme from the wallpaper image (when set) or the seed, as hyper-shell's `Theme::generate`.
    fn generate(&self) {
        let Some(sources) = &self.sources else {
            return;
        };
        let id = self.generation.get() + 1;
        self.generation.set(id);
        let wallpaper = sources.wallpaper.get_untracked();
        let scheme_type = sources.scheme_type.get_untracked();
        if wallpaper.is_empty() {
            let seed = sources.seed.get_untracked();
            let result = source_color_of_seed(&seed)
                .map(|argb| role_table_for(argb, &scheme_type))
                .ok_or_else(|| format!("the seed colour {seed:?} is not #rrggbb"));
            self.apply(result);
            return;
        }
        let path = PathBuf::from(wallpaper);
        match &self.images {
            Some((sender, _)) => {
                let sender = sender.clone();
                let spawned = std::thread::Builder::new()
                    .name("hyper-settings-theme".to_owned())
                    .spawn(move || {
                        let result = source_color_of_image(&path)
                            .map(|argb| role_table_for(argb, &scheme_type));
                        let _ = sender.send((id, result));
                    });
                if let Err(error) = spawned {
                    self.apply(Err(error.to_string()));
                }
            }
            None => {
                let result =
                    source_color_of_image(&path).map(|argb| role_table_for(argb, &scheme_type));
                self.apply(result);
            }
        }
    }
}

/// A role's colour in a mode: the scheme's, else the baseline's, else [`MISSING_ROLE`].
fn pick_in(scheme: &RoleTable, role: &str, dark: bool) -> Color {
    let index = if dark { 0 } else { 1 };
    if let Some(pair) = scheme.get(role) {
        return pair[index];
    }
    baseline::ROLES
        .iter()
        .find(|(name, _)| *name == role)
        .and_then(|(_, pair)| color_of_hex(pair[index]))
        .unwrap_or(MISSING_ROLE)
}

/// An opaque ARGB colour.
fn color_of_argb(argb: u32) -> Color {
    Color::from_rgba8((argb >> 16) as u8, (argb >> 8) as u8, argb as u8, 255)
}

/// A `#rrggbb` colour.
fn color_of_hex(hex: &str) -> Option<Color> {
    argb_from_hex(hex).map(color_of_argb)
}

/// The variant of a scheme type (`scheme-` prefix optional; unknown names are tonal spot, as matugen's default).
fn variant_of(scheme_type: &str) -> hypertk_color::dynamiccolor::Variant {
    hypertk_color::dynamiccolor::Variant::from_name(scheme_type)
        .unwrap_or(hypertk_color::dynamiccolor::Variant::TonalSpot)
}

/// Every role of a scheme type from a source colour (ARGB), as hyper-shell's `role_table_for`.
pub fn role_table_for(source: u32, scheme_type: &str) -> RoleTable {
    hypertk_color::theme::role_table_with(
        source,
        variant_of(scheme_type),
        0.0,
        SpecVersion::Spec2021,
        OnContainerTones::Original2021,
    )
    .into_iter()
    .map(|colors| {
        (
            colors.role.camel_name(),
            [color_of_argb(colors.dark), color_of_argb(colors.light)],
        )
    })
    .collect()
}

/// hyper-shell-logic's `core::baseline::ROLES` as a table.
pub fn baseline_table() -> RoleTable {
    baseline::ROLES
        .iter()
        .filter_map(|(name, [dark, light])| {
            Some((
                (*name).to_owned(),
                [color_of_hex(dark)?, color_of_hex(light)?],
            ))
        })
        .collect()
}

/// The source colour of an image file, as hyper-shell's `source_color_of_image`.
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

/// The source colour of `#rrggbb`; `None` otherwise.
pub fn source_color_of_seed(seed: &str) -> Option<u32> {
    let hex = seed.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16)
        .ok()
        .map(|rgb| 0xff00_0000 | rgb)
}

/// A colour as `0xAARRGGBB`.
pub fn argb_of_color(color: Color) -> u32 {
    let channel = |value: f32| u32::from((value.clamp(0.0, 1.0) * 255.0).round() as u8);
    channel(color.a) << 24 | channel(color.r) << 16 | channel(color.g) << 8 | channel(color.b)
}

/// `0xAARRGGBB` as a colour.
pub fn color_of_argb_alpha(argb: u32) -> Color {
    Color::from_rgba8(
        (argb >> 16) as u8,
        (argb >> 8) as u8,
        argb as u8,
        (argb >> 24) as u8,
    )
}

/// The dark-mode key's value as a variant (tests).
#[cfg(test)]
fn boolean(value: bool) -> hypertk::dconf::Variant {
    hypertk::dconf::Variant::Boolean(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    fn hex(text: &str) -> Color {
        color_of_hex(text).expect("a #rrggbb colour")
    }

    #[test]
    fn the_baseline_seed_with_tonal_spot_gives_the_baseline_roles() {
        // Core/js/baseline.js: Material 3's baseline is tonal spot of #6750A4.
        let table = role_table_for(0xff67_50a4, "scheme-tonal-spot");
        for (role, [dark, light]) in baseline::ROLES {
            let pair = table
                .get(role)
                .unwrap_or_else(|| panic!("{role} is missing"));
            assert_eq!([pair[0], pair[1]], [hex(dark), hex(light)], "{role}");
        }
        assert_eq!(baseline_table().len(), baseline::ROLES.len());
    }

    #[test]
    fn dark_mode_in_the_store_flips_the_surface() {
        let store = testing::store();
        let theme = Theme::new(&store, None);
        let surface = theme.color(roles::SURFACE);
        // baseline.js: surface is #141218 dark and #fdf7ff light.
        assert_eq!(theme.pick("surface"), hex("#141218"));
        assert_eq!(surface.get(), hex("#141218"));
        store
            .value(&KeyRef::new(DARK_MODE_KEY))
            .unwrap()
            .set(boolean(false))
            .unwrap();
        assert_eq!(theme.pick("surface"), hex("#fdf7ff"));
        assert_eq!(surface.get(), hex("#fdf7ff"));
        assert_eq!(theme.pick("noSuchRole"), MISSING_ROLE);
    }

    #[test]
    fn a_seed_change_recolours_without_an_event_loop() {
        let store = testing::store();
        let theme = Theme::new(&store, None);
        store
            .value(&KeyRef::new(SEED_COLOR_KEY))
            .unwrap()
            .set(hypertk::dconf::Variant::String("#4285F4".into()))
            .unwrap();
        let table = role_table_for(0xff42_85f4, "scheme-tonal-spot");
        assert_eq!(theme.pick("primary"), table["primary"][0]);
    }

    #[test]
    fn seeds_colours_and_alpha() {
        assert_eq!(source_color_of_seed("#6750A4"), Some(0xff67_50a4));
        assert_eq!(source_color_of_seed("6750A4"), None);
        assert_eq!(source_color_of_seed("#6750A"), None);
        assert_eq!(argb_of_color(color_of_argb_alpha(0x80ff_3366)), 0x80ff_3366);
        assert_eq!(
            Theme::with_alpha(Color::new(1.0, 0.0, 0.0, 0.5), 0.5),
            Color::new(1.0, 0.0, 0.0, 0.25)
        );
        let theme = Theme::baseline(false);
        assert_eq!(theme.pick("surface"), hex("#fdf7ff"));
    }
}
