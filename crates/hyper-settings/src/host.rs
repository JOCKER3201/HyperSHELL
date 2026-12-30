// hyper-shell, no QML counterpart: what the settings application hands its service (docs/SETTINGS.md section 1): its
// App, its theme's colour roles (crate::app::theme, the shell's palette from the shell's keys), its fonts (the
// shell's font files), its clock and the service configuration.
//
// Owner: settings-core.

use std::collections::BTreeMap;
use std::rc::Rc;

use hypertk::core::geom::Color;
use hypertk::{App, Memo, Prop};
use hypertk_color::utils::string::argb_from_hex;

use crate::services::ServiceConfig;

/// Role name (Material Color Utilities' camel case: `primaryContainer`) → `[dark, light]`, as the shell's
/// `core::theme::RoleTable` has them.
pub type RoleTable = BTreeMap<String, [Color; 2]>;

/// The theme: the shell's colour roles and mode, followed by the open window (docs/SETTINGS.md section 6.3).
#[derive(Clone)]
pub struct ThemeSource {
    /// The roles (the shell's `Theme::scheme`).
    pub scheme: Memo<Rc<RoleTable>>,
    /// Dark mode (the shell's `Theme::dark`).
    pub dark: Memo<bool>,
}

impl ThemeSource {
    /// Material 3's baseline roles (hyper-shell-logic's `core::baseline::ROLES`), constant: headless hosts and tests.
    pub fn baseline(dark: bool) -> ThemeSource {
        let table: RoleTable = hyper_shell_logic::core::baseline::ROLES
            .iter()
            .filter_map(|(name, [dark_hex, light_hex])| {
                let color = |hex: &str| {
                    argb_from_hex(hex).map(|argb| {
                        Color::from_rgba8((argb >> 16) as u8, (argb >> 8) as u8, argb as u8, 255)
                    })
                };
                Some(((*name).to_owned(), [color(dark_hex)?, color(light_hex)?]))
            })
            .collect();
        ThemeSource {
            scheme: Prop::new(Rc::new(table)).read_only(),
            dark: Prop::new(dark).read_only(),
        }
    }
}

/// The shell's font families (its `core::fonts::Fonts`): the text family and the icon family, already in the App's
/// font database.
#[derive(Clone)]
pub struct FontFamilies {
    /// Google Sans Flex once loaded, else `sans-serif`.
    pub text: Memo<String>,
    /// Material Symbols Rounded.
    pub icons: Memo<String>,
}

impl FontFamilies {
    /// The fallback names (the shell's `Fonts::fallback`): headless hosts and tests.
    pub fn fallback() -> FontFamilies {
        FontFamilies {
            text: Prop::new("sans-serif".to_owned()).read_only(),
            icons: Prop::new("Material Symbols Rounded".to_owned()).read_only(),
        }
    }
}

/// The local date and time (the Date and time page shows it): the application's minute clock from
/// `hyper_shell_logic::core::local_time` (the library forbids unsafe code, so it has no `localtime_r` of its own).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LocalDateTime {
    pub year: i32,
    /// 1 to 12.
    pub month: u32,
    /// 1 to 31.
    pub day: u32,
    /// 0 (Sunday) to 6.
    pub weekday: u32,
    pub hour: u32,
    pub minute: u32,
}

/// What the application gives its service (docs/SETTINGS.md section 1).
#[derive(Clone)]
pub struct Host {
    /// The application's App (the window is a `ToplevelWindow` on it; its dconf client; its icon theme). `None`: a
    /// headless host (unit tests): the service is inert (nothing connects, no window).
    pub app: Option<App>,
    /// The colours.
    pub theme: ThemeSource,
    /// The fonts.
    pub fonts: FontFamilies,
    /// The clock.
    pub clock: Memo<LocalDateTime>,
    /// Where the services are (the process environment in production, [`ServiceConfig::headless`] otherwise).
    pub services: ServiceConfig,
    /// `HYPER_SHELL_DEV=1`: the IPC's `layout` function answers.
    pub dev: bool,
}

impl Host {
    /// A headless host: no App, the baseline dark theme, the fallback fonts, a fixed clock, headless services under
    /// `dir` (see [`ServiceConfig::headless`]).
    pub fn headless(dir: &std::path::Path) -> Host {
        Host {
            app: None,
            theme: ThemeSource::baseline(true),
            fonts: FontFamilies::fallback(),
            clock: Prop::new(LocalDateTime::default()).read_only(),
            services: ServiceConfig::headless(dir),
            dev: false,
        }
    }
}
