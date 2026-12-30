// hyper-shell, no QML counterpart.
//
//! The shell's settings catalogue: every key of `hyper-shell.lua` and of the shell's state file, with its type,
//! built-in default, range, choices, summary, storage, legacy id, secret flag and bridge target (SPEC sections 4.2
//! and 4.4). One table, shared by the shell, the settings app, hyper-dialog and hyper-screenshot, built once.
//!
//! # What is in it
//!
//! - **The shell keys** (69): the former dconf schema `org.hyperde.shell` and its children, converted once from
//!   its XML file, which is gone. Dashes became underscores, and the child schemas `screensaver`,
//!   `wallpaper-video` and `idle` the tables `screensaver`, `wallpaper_video` and `idle`
//!   (`idle.dim_ac`, `screensaver.hdr_mode`).
//! - **The GNOME-origin keys**: every GNOME key the settings app shows, in topic sections: `appearance` (themes,
//!   fonts, font rendering, text scaling, animations, overlay scrolling), `accessibility`, `mouse`, `sound`,
//!   `privacy`, `clock` (`clock.format` and the date and time switches), `region`, `notifications` and `proxy`.
//!   There is no `window_buttons` section: the settings app shows no window button key.
//! - **State keys** ([`Storage::State`](hypertk_luaconf::catalogue::Storage)): the runtime state of the shell,
//!   which lives in the state file and never in `hyper-shell.lua` (SPEC 4.4). Every other key is a setting. The
//!   list is [`state_keys`].
//!
//! # Notifications
//!
//! `notifications.show_banners` and `notifications.show_in_lock_screen` are global. The per-application settings
//! are the map `notifications.apps`, one table per application:
//!
//! ```lua
//! hypershell.config{ notifications = { apps = { ["org-example-app"] = { enable = false } } } }
//! ```
//!
//! The application's key is its **settings id** in today's canonical form ([`canonical_app_id`]: the desktop file id
//! without `.desktop`, lower case, every character but a letter, digit or dash replaced by a dash). That is the
//! name of the application's dconf directory. The map is made of four keys with a
//! `*` position (`notifications.apps.*.enable`, `.show_banners`, `.show_in_lock_screen`,
//! `.details_in_lock_screen`), so every leaf is a key of its own and `notifications.apps` itself is a section. An
//! application missing from the map has the defaults: everything on but `details_in_lock_screen`. The shell
//! plays no notification sounds, so GNOME's per-application `enable-sound-alerts` has no key.
//!
//! # Secrets
//!
//! `proxy.http.authentication_password` is the one secret ([`KeyDesc::secret`]). Its storage stays `Setting`,
//! but it is never written to a Lua file: the settings app reads and writes it in its dconf key
//! (`/system/proxy/http/authentication-password`), where GIO reads it. The bridge skips it.
//!
//! # The bridge
//!
//! GTK applications read their settings from dconf, so a bridge in the shell writes the catalogue's GNOME keys
//! there (SPEC section 7). [`bridge_targets`] lists every dconf key it writes. A target is *direct* (the key's
//! value as it is), or *derived* from a shell key (see [`Derivation`]). `KeyDesc::bridge` of a key holds the dconf
//! path of its (first) target; it is `None` for the keys the bridge leaves alone: every key of `notifications`,
//! `appearance.cursor_theme` and `appearance.cursor_size` (the compositor's own cursor sync is their only writer)
//! and the secret.
//!
//! # Legacy ids and dconf locations
//!
//! `KeyDesc::legacy_id` is the id the settings app's `KeyRef` carries and the key's dconf path:
//! `/org/hyperde/shell/dark-mode`, `/org/hyperde/shell/idle/dim-ac`, `/org/gnome/desktop/interface/gtk-theme`,
//! `/system/proxy/mode`. For the per-application keys it is a pattern with `*` for the settings id
//! (`/org/gnome/desktop/notifications/application/*/enable`); [`resolve_legacy_id`] resolves a concrete id.
//! [`dconf_location`] and [`dconf_keys`] give the schema directory, key name and GVariant type of each key (the
//! settings app's value types, the bridge's targets).
//!
//! # Evaluation
//!
//! The catalogue is `Strict` ([`catalogue`]); [`lenient_catalogue`] has the same keys and ignores unknown ones, for a
//! reader of this workspace that must not report keys it does not know. The standalone compositor's overview cannot
//! use it (HyperWM's workspace does not link this crate): it keeps its own lenient catalogue of the theme keys, which
//! is why SPEC D.3 fixes their names. A `DataApi` for the shell is
//! `DataApi { program: PROGRAM, catalogue: catalogue(), lists: list_specs() }` (the shell has no lists). It is not
//! a function here because `DataApi` exists only with hypertk-luaconf's `eval` feature, which this crate does not
//! enable.
//!
//! # Names fixed for other components
//!
//! SPEC D.3 fixes `wallpaper`, `draw_wallpaper`, `seed_color`, `dark_mode`, `color_scheme`, `theme_source` and
//! `appearance.icon_theme` in `hyper-shell.lua`, and `theme_wallpaper` in the state file: see [`names`].

mod gnome;
mod shell;
mod spec;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use hypertk_luaconf::catalogue::{Apply, Catalogue, KeyDesc, Storage, Strictness};
use hypertk_luaconf::paths::Program;
use hypertk_luaconf::stage::ListSpec;
use hypertk_luaconf::value::KeyPath;

use spec::Spec;

pub use gnome::APPLICATION_DIR_PATTERN;

/// The program this catalogue belongs to: the API global of its files is `hypershell`.
pub const PROGRAM: Program = Program::HyperShell;

/// Key paths other components rely on (SPEC D.3), dotted.
pub mod names {
    pub const WALLPAPER: &str = "wallpaper";
    pub const DRAW_WALLPAPER: &str = "draw_wallpaper";
    pub const SEED_COLOR: &str = "seed_color";
    pub const DARK_MODE: &str = "dark_mode";
    pub const COLOR_SCHEME: &str = "color_scheme";
    pub const THEME_SOURCE: &str = "theme_source";
    pub const ICON_THEME: &str = "appearance.icon_theme";
    /// A state key: it lives in the state file.
    pub const THEME_WALLPAPER: &str = "theme_wallpaper";
    /// The section of the per-application notification settings.
    pub const NOTIFICATION_APPS: &str = "notifications.apps";
}

/// Where a key lives in dconf: its schema directory, its name and its GVariant type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DconfLocation {
    /// The directory with a leading and a trailing slash (`/org/hyperde/shell/idle/`). For a per-application
    /// notification key of the catalogue it contains `*` for the settings id.
    pub dir: String,
    /// The key's name (`dim-ac`).
    pub name: String,
    /// The GVariant type the key has in dconf (`u`, `s`, `a{sx}`, ...); enums are stored as strings (`s`).
    pub gvariant_type: &'static str,
}

impl DconfLocation {
    /// The full path of the key: `dir` and `name`.
    pub fn path(&self) -> String {
        format!("{}{}", self.dir, self.name)
    }

    /// Whether `dir` has a `*` for an application's settings id.
    pub fn is_relocatable(&self) -> bool {
        self.dir.contains('*')
    }
}

/// How the bridge makes the value of a dconf key from the catalogue's key or keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Derivation {
    /// The key's value as it is.
    Direct,
    /// `/org/gnome/desktop/interface/color-scheme` from `dark_mode`: true is `prefer-dark`, false `default`.
    ColorScheme,
    /// `/org/gnome/desktop/interface/accent-color` from `seed_color`: the nick of GNOME's accent colour that is
    /// nearest to the colour.
    AccentColor,
    /// `/org/gnome/desktop/background/picture-uri` from `wallpaper`: the image as a `file://` URI, empty for none.
    PictureUri,
    /// `/org/gnome/desktop/background/picture-uri-dark` from `wallpaper`: as `PictureUri`.
    PictureUriDark,
    /// `/org/gnome/desktop/background/picture-options` from `wallpaper`: `zoom`, or `none` without an image.
    PictureOptions,
}

/// One dconf key the bridge writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BridgeTarget {
    pub dconf: DconfLocation,
    /// The catalogue keys the value comes from (one for every target today).
    pub sources: Vec<KeyPath>,
    pub derivation: Derivation,
}

/// A legacy id resolved to a catalogue key.
#[derive(Clone, Debug)]
pub struct LegacyKey {
    /// The concrete key path: for a per-application id, with the application's settings id in place of `*`.
    pub path: KeyPath,
    pub desc: &'static KeyDesc,
}

/// The derived bridge targets: (dconf path, source key, derivation).
const DERIVED_TARGETS: [(&str, &str, Derivation); 5] = [
    (
        "/org/gnome/desktop/interface/color-scheme",
        names::DARK_MODE,
        Derivation::ColorScheme,
    ),
    (
        "/org/gnome/desktop/interface/accent-color",
        names::SEED_COLOR,
        Derivation::AccentColor,
    ),
    (
        "/org/gnome/desktop/background/picture-uri",
        names::WALLPAPER,
        Derivation::PictureUri,
    ),
    (
        "/org/gnome/desktop/background/picture-uri-dark",
        names::WALLPAPER,
        Derivation::PictureUriDark,
    ),
    (
        "/org/gnome/desktop/background/picture-options",
        names::WALLPAPER,
        Derivation::PictureOptions,
    ),
];

/// Everything derived from the descriptor tables, built once.
struct Built {
    catalogue: Arc<Catalogue>,
    lenient: Arc<Catalogue>,
    state_keys: Vec<KeyPath>,
    locations: BTreeMap<KeyPath, DconfLocation>,
    bridge_targets: Vec<BridgeTarget>,
}

fn built() -> &'static Built {
    static BUILT: OnceLock<Built> = OnceLock::new();
    BUILT.get_or_init(Built::new)
}

/// The shell's catalogue, built once (strict: unknown keys are errors).
pub fn catalogue() -> Arc<Catalogue> {
    Arc::clone(&built().catalogue)
}

/// The same keys as [`catalogue`], but the evaluator ignores unknown keys silently (invalid values of known keys are
/// still reported).
pub fn lenient_catalogue() -> Arc<Catalogue> {
    Arc::clone(&built().lenient)
}

/// The shell's lists: none.
pub fn list_specs() -> Vec<ListSpec> {
    Vec::new()
}

/// The keys of the state file (SPEC 4.4), in catalogue order.
pub fn state_keys() -> &'static [KeyPath] {
    &built().state_keys
}

/// Whether `path` is a state key (an exact catalogue key whose storage is `State`).
pub fn is_state_key(path: &KeyPath) -> bool {
    built().state_keys.contains(path)
}

/// The key with this legacy id (`/org/hyperde/shell/dark-mode`), as the catalogue stores it. A per-application
/// notification id is found only by its pattern; use [`resolve_legacy_id`] for concrete ids.
pub fn by_legacy_id(id: &str) -> Option<&'static KeyDesc> {
    catalogue_ref().by_legacy_id(id)
}

/// Resolves a legacy id, including the per-application notification keys
/// (`/org/gnome/desktop/notifications/application/org-example-app/enable`).
pub fn resolve_legacy_id(id: &str) -> Option<LegacyKey> {
    let catalogue = catalogue_ref();
    if let Some(desc) = catalogue.by_legacy_id(id) {
        return Some(LegacyKey {
            path: desc.path.clone(),
            desc,
        });
    }
    let rest = id.strip_prefix(APPLICATION_DIR_PATTERN.split('*').next()?)?;
    let (app, field) = rest.split_once('/')?;
    if app.is_empty() || field.contains('/') {
        return None;
    }
    let pattern = format!("{}{field}", APPLICATION_DIR_PATTERN);
    let desc = catalogue.by_legacy_id(&pattern)?;
    let path = KeyPath(
        desc.path
            .0
            .iter()
            .map(|segment| {
                if segment == "*" {
                    app.to_owned()
                } else {
                    segment.clone()
                }
            })
            .collect(),
    );
    Some(LegacyKey { path, desc })
}

/// Every dconf key the bridge writes, with where its value comes from. Direct targets first (catalogue order), then
/// the derived ones.
pub fn bridge_targets() -> &'static [BridgeTarget] {
    &built().bridge_targets
}

/// The bridge target that writes this dconf path (`/org/gnome/desktop/interface/gtk-theme`).
pub fn by_bridge_target(dconf_path: &str) -> Option<&'static BridgeTarget> {
    built()
        .bridge_targets
        .iter()
        .find(|target| target.dconf.path() == dconf_path)
}

/// Where the catalogue key `path` lives in dconf. `path` may be concrete for a per-application key
/// (`notifications.apps.org-example-app.enable`): the location then names that application's directory, with the
/// id in its canonical form.
pub fn dconf_location(path: &KeyPath) -> Option<DconfLocation> {
    let desc = catalogue_ref().get(path)?;
    let mut location = built().locations.get(&desc.path)?.clone();
    if let Some(index) = desc.path.0.iter().position(|segment| segment == "*") {
        let app = path.0.get(index)?;
        if app != "*" {
            location.dir = location.dir.replace('*', &canonical_app_id(app));
        }
    }
    Some(location)
}

/// Every key of the catalogue with its dconf location, in catalogue order. Per-application keys carry the pattern
/// directory ([`DconfLocation::is_relocatable`]).
pub fn dconf_keys() -> impl Iterator<Item = (&'static KeyDesc, &'static DconfLocation)> {
    let built = built();
    built.catalogue.keys().filter_map(|desc| {
        built
            .locations
            .get(&desc.path)
            .map(|location| (desc, location))
    })
}

/// The key path of one field of an application's notification settings:
/// `notifications.apps.<settings id>.<field>`.
pub fn notification_app_key(app_id: &str, field: &str) -> KeyPath {
    KeyPath(vec![
        "notifications".to_owned(),
        "apps".to_owned(),
        canonical_app_id(app_id),
        field.to_owned(),
    ])
}

/// The id GNOME names an application's notification settings by, and the key of `notifications.apps`: the desktop
/// file id without `.desktop`, lower case, every character that is not an ASCII letter, digit or dash a dash
/// (`org.example.App.desktop` becomes `org-example-app`).
pub fn canonical_app_id(desktop_id: &str) -> String {
    desktop_id
        .strip_suffix(".desktop")
        .unwrap_or(desktop_id)
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect()
}

fn catalogue_ref() -> &'static Catalogue {
    &built().catalogue
}

/// The descriptors of every key: the shell's, then the GNOME-origin ones.
fn specs() -> Vec<Spec> {
    let mut specs = shell::keys();
    specs.extend(gnome::keys());
    specs
}

fn key_desc(spec: &Spec) -> KeyDesc {
    KeyDesc {
        path: KeyPath::parse_dotted(spec.path),
        ty: spec.ty.clone(),
        default: spec.default.clone(),
        summary: spec.summary.to_owned(),
        description: spec.description.to_owned(),
        apply: Apply::Live,
        storage: spec.storage,
        legacy_id: spec.legacy_id.clone(),
        secret: spec.secret,
        bridge: spec.bridge.map(str::to_owned),
    }
}

/// Splits a dconf path into its directory (with both slashes) and its key name.
fn location_of(path: &str, gvariant_type: &'static str) -> DconfLocation {
    let split = path.rfind('/').map_or(0, |index| index + 1);
    DconfLocation {
        dir: path[..split].to_owned(),
        name: path[split..].to_owned(),
        gvariant_type,
    }
}

impl Built {
    fn new() -> Built {
        let specs = specs();
        let keys: Vec<KeyDesc> = specs.iter().map(key_desc).collect();
        let catalogue = Arc::new(
            Catalogue::new(keys.clone(), Strictness::Strict)
                .expect("the shell's catalogue is consistent"),
        );
        let lenient = Arc::new(
            Catalogue::new(keys, Strictness::Lenient).expect("the shell's catalogue is consistent"),
        );
        let state_keys = specs
            .iter()
            .filter(|spec| spec.storage == Storage::State)
            .map(|spec| KeyPath::parse_dotted(spec.path))
            .collect();
        let mut locations = BTreeMap::new();
        let mut bridge_targets = Vec::new();
        for spec in &specs {
            let path = KeyPath::parse_dotted(spec.path);
            let legacy = spec
                .legacy_id
                .as_deref()
                .expect("every key has a legacy id");
            locations.insert(path.clone(), location_of(legacy, spec.gvariant));
            // A direct target: a GNOME key the bridge writes to its own dconf path.
            if spec.bridge == spec.legacy_id.as_deref() && spec.bridge.is_some() {
                bridge_targets.push(BridgeTarget {
                    dconf: location_of(legacy, spec.gvariant),
                    sources: vec![path],
                    derivation: Derivation::Direct,
                });
            }
        }
        for (dconf_path, source, derivation) in DERIVED_TARGETS {
            bridge_targets.push(BridgeTarget {
                dconf: location_of(dconf_path, "s"),
                sources: vec![KeyPath::parse_dotted(source)],
                derivation,
            });
        }
        Built {
            catalogue,
            lenient,
            state_keys,
            locations,
            bridge_targets,
        }
    }
}
