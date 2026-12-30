// Ported from hyper-shell (Apache-2.0):
//   Core/Theme.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the colour roles come from hypertk-color (Material Color Utilities' schemes, the 2021 spec, contrast 0, with
// `OnContainerTones::Original2021`: the light on*Container roles at tone 10 as matugen and Core/js/baseline.js have
// them) instead of running matugen; the wallpaper's source colour is the first of hypertk-color's scored source
// colours of the image decoded at AOSP's extraction size (matugen's `--source-color-index 0`). Images are decoded and
// quantised on a worker thread; the result replaces the scheme on the main thread.
//
// The colour source is Android's wallpaper colours / basic colours (docs/SETTINGS.md section 5.1), which Theme.qml did
// not have: with `theme-source` "accent" the colours come from `seed-color`; with "wallpaper" (the default) from
// `theme-wallpaper`, the image they were last taken from, and from `seed-color` while it is empty. The theme never reads
// `wallpaper` itself: `ThemeWallpaper` copies it into `theme-wallpaper` while the still wallpaper is shown (the video
// wallpaper is off) and leaves `theme-wallpaper` alone while the video plays, so that the colours stay when the
// wallpaper turns to a video, also when the image is changed meanwhile by any program. The upgrade takes the image once
// (`Settings::adopt_theme_wallpaper`). Every other program that computes this palette (HyperWM's overview, hyper-dialog,
// hyper-screenshot) must read `theme-source` and `theme-wallpaper` the same way. The settings window, which runs in the
// shell, computes nothing: its style previews wear `scheme` itself (through its host's theme).
//
// Owner: shell-core.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use hyper_shell_logic::core::baseline;
use hypertk::core::geom::Color;
use hypertk::core::{EventLoop, Registration, Sender};
use hypertk::{Memo, Prop, Subscription, Timer};
use hypertk_color::ScoreOptions;
use hypertk_color::utils::string::argb_from_hex;

use crate::core::settings::Settings;
use crate::wallpaper::video::settings::WallpaperVideoSettings;

/// Role name (QML's camel case: `primaryContainer`) → `[dark, light]`.
pub type RoleTable = BTreeMap<String, [Color; 2]>;

/// `pick`'s colour for a role that is in neither the scheme nor the baseline: `"#ff00ff"`.
pub const MISSING_ROLE: Color = Color::new(1.0, 0.0, 1.0, 1.0);

/// A generation's result from the worker thread: its id and the roles or the error.
type ImageResult = (u64, Result<RoleTable, String>);

/// The interval of the `regenerate` timer: settings can change several of the sources at once.
pub const REGENERATE_MS: u64 = 50;

/// Material You: the colour roles of Material 3 from the theme's wallpaper image (`theme-wallpaper`, with
/// `theme-source` "wallpaper") or from the seed colour (`theme-source` "accent", or no image).
#[allow(
    dead_code,
    reason = "every colour role of Core/Theme.qml; later phases read the ones P1 does not"
)]
pub struct Theme {
    /// `dark`: `Settings.darkMode`.
    pub dark: Memo<bool>,
    /// `source`: the image the colours come from, '' for the seed: `theme-wallpaper` with `theme-source` "wallpaper",
    /// '' with "accent" (`source_of`).
    pub source: Memo<String>,
    /// `seed`: `Settings.seedColor`.
    pub seed: Memo<String>,
    /// `schemeType`: `Settings.colorScheme`.
    pub scheme_type: Memo<String>,
    /// `scheme`: role → `[dark, light]`; the baseline until the first generation lands.
    pub scheme: Prop<Rc<RoleTable>>,
    pub primary: Memo<Color>,
    /// `primaryText` (`onPrimary`).
    pub primary_text: Memo<Color>,
    pub primary_container: Memo<Color>,
    /// `primaryContainerText` (`onPrimaryContainer`).
    pub primary_container_text: Memo<Color>,
    pub secondary: Memo<Color>,
    pub secondary_text: Memo<Color>,
    pub secondary_container: Memo<Color>,
    pub secondary_container_text: Memo<Color>,
    pub tertiary: Memo<Color>,
    pub tertiary_text: Memo<Color>,
    pub tertiary_container: Memo<Color>,
    pub tertiary_container_text: Memo<Color>,
    pub error: Memo<Color>,
    pub error_text: Memo<Color>,
    pub surface: Memo<Color>,
    pub surface_dim: Memo<Color>,
    pub surface_bright: Memo<Color>,
    pub surface_container_lowest: Memo<Color>,
    pub surface_container_low: Memo<Color>,
    pub surface_container: Memo<Color>,
    pub surface_container_high: Memo<Color>,
    pub surface_container_highest: Memo<Color>,
    /// `surfaceText` (`onSurface`).
    pub surface_text: Memo<Color>,
    /// `surfaceVariantText` (`onSurfaceVariant`).
    pub surface_variant_text: Memo<Color>,
    pub outline: Memo<Color>,
    pub outline_variant: Memo<Color>,
    pub inverse_surface: Memo<Color>,
    /// `inverseSurfaceText` (`inverseOnSurface`).
    pub inverse_surface_text: Memo<Color>,
    pub inverse_primary: Memo<Color>,
    pub scrim: Memo<Color>,
    pub shadow: Memo<Color>,
    /// The `regenerate` timer (with an event loop).
    regenerate: Option<Timer>,
    /// Image results from the worker thread, and the registration of their channel.
    images: Option<(Sender<ImageResult>, Registration)>,
    /// The generation whose result counts (older image results are dropped).
    generation: Rc<Cell<u64>>,
    /// How many times `generate` ran (tests).
    generated: Cell<u64>,
    _subscriptions: RefCell<Vec<Subscription>>,
}

#[allow(
    dead_code,
    reason = "every colour role of Core/Theme.qml; later phases read the ones P1 does not"
)]
impl Theme {
    /// The theme of `settings`; with an event loop it regenerates `REGENERATE_MS` after any of its sources changed
    /// and once at the start (`Component.onCompleted: regenerate.restart()`); without one (tests) `generate` must be
    /// called.
    pub fn new(settings: &Rc<Settings>, event_loop: Option<&EventLoop>) -> Rc<Theme> {
        let dark = {
            let settings = settings.clone();
            Memo::new(move || settings.dark_mode.get())
        };
        let source = {
            let settings = settings.clone();
            Memo::new(move || {
                source_of(&settings.theme_source.get(), settings.theme_wallpaper.get())
            })
        };
        let seed = {
            let settings = settings.clone();
            Memo::new(move || settings.seed_color.get())
        };
        let scheme_type = {
            let settings = settings.clone();
            Memo::new(move || settings.color_scheme.get())
        };
        let scheme = Prop::new(Rc::new(baseline_table()));
        let role = |name: &'static str| {
            let (scheme, dark) = (scheme.clone(), dark.clone());
            Memo::new(move || pick_in(&scheme.get(), name, dark.get()))
        };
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
                dark: dark.clone(),
                source: source.clone(),
                seed: seed.clone(),
                scheme_type: scheme_type.clone(),
                scheme: scheme.clone(),
                primary: role("primary"),
                primary_text: role("onPrimary"),
                primary_container: role("primaryContainer"),
                primary_container_text: role("onPrimaryContainer"),
                secondary: role("secondary"),
                secondary_text: role("onSecondary"),
                secondary_container: role("secondaryContainer"),
                secondary_container_text: role("onSecondaryContainer"),
                tertiary: role("tertiary"),
                tertiary_text: role("onTertiary"),
                tertiary_container: role("tertiaryContainer"),
                tertiary_container_text: role("onTertiaryContainer"),
                error: role("error"),
                error_text: role("onError"),
                surface: role("surface"),
                surface_dim: role("surfaceDim"),
                surface_bright: role("surfaceBright"),
                surface_container_lowest: role("surfaceContainerLowest"),
                surface_container_low: role("surfaceContainerLow"),
                surface_container: role("surfaceContainer"),
                surface_container_high: role("surfaceContainerHigh"),
                surface_container_highest: role("surfaceContainerHighest"),
                surface_text: role("onSurface"),
                surface_variant_text: role("onSurfaceVariant"),
                outline: role("outline"),
                outline_variant: role("outlineVariant"),
                inverse_surface: role("inverseSurface"),
                inverse_surface_text: role("inverseOnSurface"),
                inverse_primary: role("inversePrimary"),
                scrim: role("scrim"),
                shadow: role("shadow"),
                regenerate,
                images,
                generation,
                generated: Cell::new(0),
                _subscriptions: RefCell::new(Vec::new()),
            }
        });
        if let Some(timer) = &theme.regenerate {
            // onSourceChanged, onSeedChanged, onSchemeTypeChanged: regenerate.restart(). `source` follows
            // `theme-source` and `theme-wallpaper`.
            let mut subscriptions = theme._subscriptions.borrow_mut();
            for memo in [&theme.source, &theme.seed, &theme.scheme_type] {
                let timer = timer.clone();
                subscriptions.push(memo.on_change(move |_| timer.restart()));
            }
            // Component.onCompleted: regenerate.restart().
            timer.restart();
        }
        theme
    }

    /// `pick(role)`: the role's colour in the current mode from the scheme, else from the baseline, else
    /// [`MISSING_ROLE`] (tracked).
    pub fn pick(&self, role: &str) -> Color {
        pick_in(&self.scheme.get(), role, self.dark.get())
    }

    /// A generation's result: the new scheme, or the warning.
    fn apply(&self, result: Result<RoleTable, String>) {
        match result {
            Ok(table) if !table.is_empty() => self.scheme.set(Rc::new(table)),
            Ok(_) => log::warn!("the theme got no colours: no roles"),
            Err(error) => log::warn!("the theme got no colours: {error}"),
        }
    }

    /// How many times `generate` ran.
    #[cfg(test)]
    fn generated(&self) -> u64 {
        self.generated.get()
    }

    /// `withAlpha(color, alpha)`.
    pub fn with_alpha(color: Color, alpha: f32) -> Color {
        Color::new(color.r, color.g, color.b, alpha)
    }

    /// `generate()`: the scheme from the theme's image (when `source` is set) or the seed, replacing `scheme` when it
    /// gives colours; when it gives none, the scheme stays and a warning is logged
    /// (`` `the theme got no colours: ${error}` ``).
    pub fn generate(&self) {
        self.generated.set(self.generated.get() + 1);
        // `generator.running = false`: a result still to come from an earlier generation no longer counts.
        let id = self.generation.get() + 1;
        self.generation.set(id);
        let source = self.source.get_untracked();
        let scheme_type = self.scheme_type.get_untracked();
        if source.is_empty() {
            let seed = self.seed.get_untracked();
            let result = source_color_of_seed(&seed)
                .map(|argb| role_table_for(argb, &scheme_type))
                .ok_or_else(|| format!("the seed colour {seed:?} is not #rrggbb"));
            self.apply(result);
            return;
        }
        let path = PathBuf::from(source);
        match &self.images {
            Some((sender, _)) => {
                let sender = sender.clone();
                let spawned = std::thread::Builder::new()
                    .name("hyper-shell-theme".to_owned())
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

/// The image the colours come from for a `theme-source` and a `theme-wallpaper`: the image with "wallpaper" (and any
/// nick but "accent"), '' (the seed) with "accent". The rule is hyper-shell-logic's, which hyper-dialog and
/// hyper-screenshot apply too.
pub fn source_of(theme_source: &str, theme_wallpaper: String) -> String {
    hyper_shell_logic::core::theme_source::image_of(theme_source, theme_wallpaper)
}

/// The shell's keeper of `theme-wallpaper` (docs/SETTINGS.md section 5.1), which lives as long as the shell: it takes
/// the image once on the upgrade (`Settings::adopt_theme_wallpaper`, also while the video wallpaper plays), then writes
/// `wallpaper` into `theme-wallpaper` at the start and whenever either changes while the video wallpaper is off, and
/// never while it is on. The shell keeps it rather than the settings window, so that every writer of `wallpaper` (the
/// window, `shell wallpaper`, gsettings) is covered.
pub struct ThemeWallpaper {
    /// The video wallpaper's keys (`enabled`); held for their binding.
    _video: Rc<WallpaperVideoSettings>,
    /// `wallpaper` while the still wallpaper is shown, `None` while the video plays.
    _followed: Memo<Option<String>>,
    _subscription: Subscription,
}

impl ThemeWallpaper {
    /// Keeps `settings`' `theme-wallpaper` by `video`'s `enabled`.
    pub fn keep(settings: &Rc<Settings>, video: Rc<WallpaperVideoSettings>) -> ThemeWallpaper {
        if settings.adopt_theme_wallpaper() {
            log::info!(
                "theme: the colours' image is the wallpaper's: {:?}",
                settings.theme_wallpaper.get_untracked()
            );
        }
        let followed = {
            let (settings, video) = (settings.clone(), video.clone());
            Memo::new(move || (!video.enabled.get()).then(|| settings.wallpaper.get()))
        };
        let follow = {
            let settings = settings.clone();
            move |image: &Option<String>| match image {
                Some(image) => {
                    if settings.theme_wallpaper.get_untracked() != *image {
                        log::info!("theme: theme-wallpaper follows the wallpaper: {image:?}");
                    }
                    settings.theme_wallpaper.set(image.clone());
                }
                None => log::info!("theme: the video wallpaper plays; theme-wallpaper stays"),
            }
        };
        follow(&followed.get_untracked());
        let subscription = followed.on_change(follow);
        ThemeWallpaper {
            _video: video,
            _followed: followed,
            _subscription: subscription,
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

/// The baseline (`Core/js/baseline.js`, hyper-shell-logic's `core::baseline::ROLES`) as a role table.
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

/// The variant of a scheme type (`"scheme-tonal-spot"`, also without the `scheme-` prefix; an unknown name is tonal
/// spot, as matugen's default).
pub fn variant_of(scheme_type: &str) -> hypertk_color::dynamiccolor::Variant {
    hypertk_color::dynamiccolor::Variant::from_name(scheme_type)
        .unwrap_or(hypertk_color::dynamiccolor::Variant::TonalSpot)
}

/// Every role of a scheme type from a source colour (ARGB): `hypertk_color::scheme::shell_role_table(source,
/// variant_of(scheme_type), 0.0)` (the 2021 spec, the light on*Container roles at tone 10 as matugen; the one function
/// every program that shares the shell's palette calls), by `Role::camel_name()`.
pub fn role_table_for(source: u32, scheme_type: &str) -> RoleTable {
    hypertk_color::scheme::shell_role_table(source, variant_of(scheme_type), 0.0)
        .into_iter()
        .map(|colors| {
            (
                colors.role.camel_name(),
                [color_of_argb(colors.dark), color_of_argb(colors.light)],
            )
        })
        .collect()
}

/// The source colour of an image file: decoded at `hypertk_color::theme::extraction_size` of its size, the first of
/// `source_colors_from_rgba` (default score options). Blocking: call it on a worker.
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

/// The source colour of a seed text (`"#6750A4"`); `None` when it is not `#rrggbb`.
pub fn source_color_of_seed(seed: &str) -> Option<u32> {
    let hex = seed.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16)
        .ok()
        .map(|rgb| 0xff00_0000 | rgb)
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::rc::Rc;
    use std::time::Duration;

    use hyper_shell_logic::core::baseline;
    use hypertk::core::geom::Color;
    use hypertk::core::{EventLoop, Timer};

    use super::*;
    use crate::core::settings::Settings;

    fn fixture(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/theme")
            .join(name)
    }

    fn hex(text: &str) -> Color {
        color_of_hex(text).unwrap()
    }

    #[test]
    fn the_baseline_seed_gives_baseline_js_in_every_role() {
        // Core/js/baseline.js: Material 3's baseline, matugen's tonal spot of #6750A4 (hypertk-color.md section 6).
        let table = role_table_for(0xff67_50a4, "scheme-tonal-spot");
        assert_eq!(baseline::ROLES.len(), 49);
        for (role, [dark, light]) in baseline::ROLES {
            let pair = table
                .get(role)
                .unwrap_or_else(|| panic!("{role} is missing"));
            assert_eq!(pair[0], hex(dark), "{role} dark");
            assert_eq!(pair[1], hex(light), "{role} light");
        }
        assert_eq!(baseline_table().len(), 49);
        // The prefix is optional and an unknown name is tonal spot (matugen's default).
        assert_eq!(role_table_for(0xff67_50a4, "tonal-spot"), table);
        assert_eq!(role_table_for(0xff67_50a4, "no-such-scheme"), table);
    }

    #[test]
    fn the_shared_scheme_function_equals_the_old_computation_for_the_default_seed() {
        use hypertk_color::{OnContainerTones, SpecVersion};
        // What `role_table_for` computed before hypertk-color had `scheme::shell_role_table`.
        let old = hypertk_color::theme::role_table_with(
            0xff67_50a4,
            variant_of("scheme-tonal-spot"),
            0.0,
            SpecVersion::Spec2021,
            OnContainerTones::Original2021,
        );
        let table = role_table_for(0xff67_50a4, "scheme-tonal-spot");
        assert_eq!(table.len(), old.len());
        for colors in old {
            let pair = &table[&colors.role.camel_name()];
            assert_eq!(
                pair[0],
                color_of_argb(colors.dark),
                "{:?} dark",
                colors.role
            );
            assert_eq!(
                pair[1],
                color_of_argb(colors.light),
                "{:?} light",
                colors.role
            );
        }
    }

    #[test]
    fn pick_reads_the_mode_and_falls_back() {
        let settings = Settings::in_memory(true);
        let theme = Theme::new(&settings, None);
        // Theme.qml: the baseline until the first generation; [dark, light] by darkMode.
        assert_eq!(theme.surface_container.get(), hex("#211f24"));
        assert_eq!(theme.pick("primary"), hex("#cfbdfe"));
        settings.dark_mode.set(false);
        assert_eq!(theme.surface_container.get(), hex("#f2ecf4"));
        assert_eq!(theme.pick("primary"), hex("#65558f"));
        assert_eq!(theme.pick("noSuchRole"), MISSING_ROLE);
        // A scheme without a role falls back to the baseline's.
        theme.scheme.set(Rc::new(RoleTable::from([(
            "primary".to_owned(),
            [hex("#000001"), hex("#000002")],
        )])));
        assert_eq!(theme.primary.get(), hex("#000002"));
        assert_eq!(theme.surface.get(), hex("#fdf7ff"));
        assert_eq!(
            Theme::with_alpha(hex("#ffffff"), 0.25),
            Color::new(1.0, 1.0, 1.0, 0.25)
        );
    }

    #[test]
    fn the_seed_gives_the_scheme() {
        let settings = Settings::in_memory(true);
        let theme = Theme::new(&settings, None);
        settings.seed_color.set("#E53935".into());
        settings.color_scheme.set("scheme-vibrant".into());
        theme.generate();
        let expected = role_table_for(0xffe5_3935, "scheme-vibrant");
        assert_eq!(*theme.scheme.get(), expected);
        assert_eq!(theme.primary.get(), expected["primary"][0]);
        // A seed that is not #rrggbb leaves the scheme.
        settings.seed_color.set("red".into());
        theme.generate();
        assert_eq!(*theme.scheme.get(), expected);
        assert_eq!(source_color_of_seed("#6750A4"), Some(0xff67_50a4));
        assert_eq!(source_color_of_seed("#6750A"), None);
        assert_eq!(source_color_of_seed("6750A4"), None);
        assert_eq!(source_color_of_seed("#6750G4"), None);
    }

    #[test]
    fn the_wallpaper_image_gives_its_source_colour() {
        // Material Color Utilities (image_utils.ts sourceColorFromImageBytes): an image of one opaque colour
        // quantises to that colour, which the scoring keeps (chroma above 5, all of the image): #e53935.
        assert_eq!(
            source_color_of_image(&fixture("red-600.png")),
            Ok(0xffe5_3935)
        );
        // No opaque pixel: the score's fallback colour, Google blue #4285f4 (SCORE_OPTION_DEFAULTS).
        assert_eq!(
            source_color_of_image(&fixture("transparent.png")),
            Ok(0xff42_85f4)
        );
        assert!(source_color_of_image(&fixture("missing.png")).is_err());

        let settings = Settings::in_memory(true);
        let theme = Theme::new(&settings, None);
        settings
            .theme_wallpaper
            .set(fixture("red-600.png").display().to_string());
        theme.generate();
        assert_eq!(
            *theme.scheme.get(),
            role_table_for(0xffe5_3935, "scheme-tonal-spot")
        );
        // An unreadable image leaves the scheme.
        settings
            .theme_wallpaper
            .set(fixture("missing.png").display().to_string());
        theme.generate();
        assert_eq!(
            *theme.scheme.get(),
            role_table_for(0xffe5_3935, "scheme-tonal-spot")
        );
    }

    /// Runs the loop for `duration`.
    fn run_for(event_loop: &EventLoop, duration: Duration) {
        let quit = event_loop.clone();
        let timer = Timer::new(event_loop, move || quit.quit(0)).unwrap();
        timer.start(duration);
        event_loop.run().unwrap();
    }

    #[test]
    fn several_changes_within_50_ms_regenerate_once() {
        let event_loop = EventLoop::new().unwrap();
        let settings = Settings::in_memory(true);
        let theme = Theme::new(&settings, Some(&event_loop));
        // Component.onCompleted: once at the start, 50 ms later.
        assert_eq!(theme.generated(), 0);
        run_for(&event_loop, Duration::from_millis(150));
        assert_eq!(theme.generated(), 1);
        settings.seed_color.set("#E53935".into());
        settings.color_scheme.set("scheme-expressive".into());
        settings.seed_color.set("#1E88E5".into());
        run_for(&event_loop, Duration::from_millis(150));
        assert_eq!(theme.generated(), 2);
        assert_eq!(
            *theme.scheme.get(),
            role_table_for(0xff1e_88e5, "scheme-expressive")
        );
        // The image is read on a worker; its result lands on the loop.
        settings
            .theme_wallpaper
            .set(fixture("red-600.png").display().to_string());
        run_for(&event_loop, Duration::from_millis(400));
        assert_eq!(theme.generated(), 3);
        assert_eq!(
            *theme.scheme.get(),
            role_table_for(0xffe5_3935, "scheme-expressive")
        );
        // The colour source regenerates too: the accent's colours, then the image's again.
        settings.theme_source.set("accent".into());
        run_for(&event_loop, Duration::from_millis(150));
        assert_eq!(theme.generated(), 4);
        assert_eq!(
            *theme.scheme.get(),
            role_table_for(0xff1e_88e5, "scheme-expressive")
        );
        settings.theme_source.set("wallpaper".into());
        run_for(&event_loop, Duration::from_millis(400));
        assert_eq!(theme.generated(), 5);
        assert_eq!(
            *theme.scheme.get(),
            role_table_for(0xffe5_3935, "scheme-expressive")
        );
        // `wallpaper` itself is not a source of the theme.
        settings
            .wallpaper
            .set(fixture("transparent.png").display().to_string());
        run_for(&event_loop, Duration::from_millis(150));
        assert_eq!(theme.generated(), 5);
    }

    fn path(name: &str) -> String {
        fixture(name).display().to_string()
    }

    /// The red fixture's scheme (#e53935) and the seed's (#1e88e5), tonal spot.
    fn red() -> RoleTable {
        role_table_for(0xffe5_3935, "scheme-tonal-spot")
    }

    fn blue_seed() -> RoleTable {
        role_table_for(0xff1e_88e5, "scheme-tonal-spot")
    }

    /// Google blue, the transparent fixture's colour (the score's fallback).
    fn google_blue() -> RoleTable {
        role_table_for(0xff42_85f4, "scheme-tonal-spot")
    }

    #[test]
    fn the_accent_source_takes_the_seed_even_with_an_image() {
        let settings = Settings::in_memory(true);
        let theme = Theme::new(&settings, None);
        settings.seed_color.set("#1E88E5".into());
        settings.theme_wallpaper.set(path("red-600.png"));
        settings.wallpaper.set(path("red-600.png"));
        settings.theme_source.set("accent".into());
        assert_eq!(theme.source.get(), "");
        theme.generate();
        assert_eq!(*theme.scheme.get(), blue_seed());
        // The palette style applies to the accent's colours too.
        settings.color_scheme.set("scheme-vibrant".into());
        theme.generate();
        assert_eq!(
            *theme.scheme.get(),
            role_table_for(0xff1e_88e5, "scheme-vibrant")
        );
        assert_eq!(source_of("accent", "/a.png".into()), "");
        assert_eq!(source_of("wallpaper", "/a.png".into()), "/a.png");
    }

    #[test]
    fn the_wallpaper_source_takes_theme_wallpaper_and_the_seed_without_one() {
        let settings = Settings::in_memory(true);
        let theme = Theme::new(&settings, None);
        assert_eq!(settings.theme_source.get(), "wallpaper", "the default");
        settings.seed_color.set("#1E88E5".into());
        // `wallpaper` alone is not the theme's image: with an empty theme-wallpaper the colours are the seed's.
        settings.wallpaper.set(path("red-600.png"));
        theme.generate();
        assert_eq!(*theme.scheme.get(), blue_seed());
        settings.theme_wallpaper.set(path("red-600.png"));
        assert_eq!(theme.source.get(), path("red-600.png"));
        theme.generate();
        assert_eq!(*theme.scheme.get(), red());
        // The palette style applies to the image's colours.
        settings.color_scheme.set("scheme-expressive".into());
        theme.generate();
        assert_eq!(
            *theme.scheme.get(),
            role_table_for(0xffe5_3935, "scheme-expressive")
        );
        settings.color_scheme.set("scheme-tonal-spot".into());
        // Emptied, the seed again.
        settings.theme_wallpaper.set(String::new());
        theme.generate();
        assert_eq!(*theme.scheme.get(), blue_seed());
    }

    #[test]
    fn theme_wallpaper_follows_the_still_wallpaper_and_freezes_while_the_video_plays() {
        let settings = Settings::in_memory(true);
        let video = WallpaperVideoSettings::in_memory();
        let theme = Theme::new(&settings, None);
        let _keeper = ThemeWallpaper::keep(&settings, video.clone());
        assert_eq!(settings.theme_wallpaper.get(), "");
        // The still wallpaper is shown: the image follows, whoever writes it.
        settings.wallpaper.set(path("red-600.png"));
        assert_eq!(settings.theme_wallpaper.get(), path("red-600.png"));
        theme.generate();
        assert_eq!(*theme.scheme.get(), red());
        // The video wallpaper turns on: the colours stay, also when the image is changed or removed meanwhile.
        video.enabled.set(true);
        assert_eq!(settings.theme_wallpaper.get(), path("red-600.png"));
        settings.wallpaper.set(path("transparent.png"));
        assert_eq!(settings.theme_wallpaper.get(), path("red-600.png"));
        theme.generate();
        assert_eq!(*theme.scheme.get(), red());
        settings.wallpaper.set(String::new());
        settings.wallpaper.set(path("transparent.png"));
        assert_eq!(settings.theme_wallpaper.get(), path("red-600.png"));
        // Off again: the still wallpaper's image is the theme's.
        video.enabled.set(false);
        assert_eq!(settings.theme_wallpaper.get(), path("transparent.png"));
        theme.generate();
        assert_eq!(*theme.scheme.get(), google_blue());
        settings.wallpaper.set(String::new());
        assert_eq!(settings.theme_wallpaper.get(), "");
    }

    /// The keeper on props bound to the settings files, the video wallpaper's switch and the image written by another
    /// program (as the settings application and an editor do), each change applied as the settings source applies a
    /// generation: on, a new image, off; theme_wallpaper is the new image in the state file.
    #[test]
    fn theme_wallpaper_follows_the_file_again_when_the_video_turns_off() {
        use hypertk_luaconf::value::{KeyPath, Value};

        use crate::core::settings::testing::{LuaFixture, run_until, settle};
        use crate::idle::keys::KeySet;
        use crate::wallpaper::video::settings::SECTION as VIDEO_SECTION;

        let fixture = LuaFixture::new("theme-wallpaper-bound");
        let event_loop = EventLoop::new().unwrap();
        let source = fixture.attached_source(&event_loop);
        let settings = Settings::bind(&source).unwrap();
        let video = Rc::new(WallpaperVideoSettings::build(KeySet::bind(
            &source,
            VIDEO_SECTION,
        )));
        assert!(video.is_bound());
        let _keeper = ThemeWallpaper::keep(&settings, video);
        let write = |wallpaper: &str, video: bool| {
            fixture.write(
                "hyper-shell.lua",
                &format!(
                    "hypershell.config{{ wallpaper = \"{wallpaper}\", wallpaper_video = {{ enabled = {video} }} }}\n"
                ),
            );
        };
        let stored = || match fixture
            .source()
            .get(&KeyPath::parse_dotted("theme_wallpaper"))
            .unwrap()
        {
            Value::Str(path) => path,
            other => panic!("theme_wallpaper is {other:?}"),
        };
        write("/fixture/still-a.png", false);
        run_until(&event_loop, "still-a", || {
            stored() == "/fixture/still-a.png"
        });
        write("/fixture/still-a.png", true);
        settle(&event_loop, Duration::from_millis(300));
        write("/fixture/still-b.png", true);
        settle(&event_loop, Duration::from_millis(300));
        assert_eq!(stored(), "/fixture/still-a.png");
        write("/fixture/still-b.png", false);
        run_until(&event_loop, "still-b after the video", || {
            stored() == "/fixture/still-b.png"
        });
        assert!(
            !fixture.read("hyper-shell.lua").contains("theme_wallpaper"),
            "the state stays out of hyper-shell.lua"
        );
    }

    #[test]
    fn the_keeper_takes_the_still_wallpaper_at_the_start() {
        // The image changed while the shell was not running, the video off: the start takes it.
        let settings = Settings::in_memory(true);
        assert!(settings.adopt_theme_wallpaper(), "the upgrade, here");
        settings.wallpaper.set(path("red-600.png"));
        let video = WallpaperVideoSettings::in_memory();
        let _keeper = ThemeWallpaper::keep(&settings, video);
        assert_eq!(settings.theme_wallpaper.get(), path("red-600.png"));
    }

    #[test]
    fn the_upgrade_takes_the_image_while_the_video_plays() {
        // Settings as they were before the keys existed: an image set, the video wallpaper on.
        let settings = Settings::in_memory(true);
        settings.wallpaper.set(path("red-600.png"));
        let video = WallpaperVideoSettings::in_memory();
        video.enabled.set(true);
        let theme = Theme::new(&settings, None);
        let _keeper = ThemeWallpaper::keep(&settings, video);
        assert_eq!(settings.theme_wallpaper.get(), path("red-600.png"));
        theme.generate();
        assert_eq!(*theme.scheme.get(), red(), "the colours are what they were");
        // The video still plays: an image chosen now does not reach the colours.
        settings.wallpaper.set(path("transparent.png"));
        assert_eq!(settings.theme_wallpaper.get(), path("red-600.png"));
    }

    #[test]
    fn the_upgrade_happens_once() {
        // The first start took an empty wallpaper with the video on; an image chosen later while the video plays is
        // not taken by the next start (an empty theme-wallpaper is not a first run).
        let settings = Settings::in_memory(true);
        let video = WallpaperVideoSettings::in_memory();
        video.enabled.set(true);
        drop(ThemeWallpaper::keep(&settings, video.clone()));
        assert_eq!(settings.theme_wallpaper.get(), "");
        settings.wallpaper.set(path("red-600.png"));
        let _again = ThemeWallpaper::keep(&settings, video);
        assert_eq!(settings.theme_wallpaper.get(), "");
        assert!(!settings.adopt_theme_wallpaper());
    }
}
