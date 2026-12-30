//! hyper-shell, no QML counterpart: the shell's theme push to HyperWM's overview (embed contract 1.10, settings
//! specification 5). The overview draws with the colours, the dark mode and the icon theme of the shell, and the shell
//! is the one program that evaluates `hyper-shell.lua` and its state file while it is registered, so it hands the
//! values over as a [`ShellTheme`] through `Host::set_shell_theme` instead of the compositor reading the files a second
//! time.
//!
//! The values are the shell's own props (`wallpaper`, `draw_wallpaper`, `seed_color`, `dark_mode`, `color_scheme`,
//! `theme_source`, `theme_wallpaper`) and `appearance.icon_theme` of its one settings source, as the shell itself uses
//! them (so `theme_wallpaper` is the state file's value, or the kept one in safe mode). One memo builds the
//! [`ShellTheme`] from them. HyperTK applies the changes of one generation of the settings files in one batch and runs
//! the memo's handler once with the final value, and only when the value differs: a generation that changes no theme
//! key, or an unrelated key, makes no call. The push runs once when the shell starts (the compositor registered it
//! just before) and then on every change. A restarted shell object starts it again, which hands the values over again.
//!
//! A compositor that answers `NotSupported` (one without the contract's 1.10 method) is logged once at debug level and
//! the shell goes on; any other error is logged as a warning, and the next change pushes again.

use std::cell::Cell;

use hypertk::embedded::contract::{HostError, ShellTheme};
use hypertk::embedded::services::Compositor;
use hypertk::settings::{LuaSettings, SettingError};
use hypertk::{Memo, Prop, Setting, Subscription};

use crate::core::settings::{Settings, bind_key, default_of};
use crate::settings_app::ICON_THEME_KEY;

/// What the push needs of the host's call: it is the host's, so that the tests answer it.
type Push = dyn Fn(ShellTheme) -> Result<(), HostError>;

/// The theme push while the shell lives: it follows the theme props and stops when dropped.
pub(crate) struct ThemePush {
    /// The binding of `appearance.icon_theme`, held for its prop.
    _icon_theme: Option<Setting<String>>,
    /// The theme as the overview should have it; held so that its handler keeps running.
    _theme: Memo<ShellTheme>,
    _subscription: Subscription,
}

impl ThemePush {
    /// Starts the push on `settings` (the shell's props) and `source` (where `appearance.icon_theme` is read; `None`
    /// when the files cannot be located: the built-in icon theme), handing the values to `compositor`'s host now and
    /// after every change of one of them.
    pub(crate) fn start(
        compositor: &Compositor,
        settings: &Settings,
        source: Option<&LuaSettings>,
    ) -> ThemePush {
        let compositor = compositor.clone();
        ThemePush::start_with(
            settings,
            source,
            Box::new(move |theme| match compositor.host() {
                Some(host) => host.set_shell_theme(theme),
                None => Err(HostError::Failed("no compositor is attached".to_owned())),
            }),
        )
    }

    /// [`ThemePush::start`] with `push` making the host's call.
    fn start_with(settings: &Settings, source: Option<&LuaSettings>, push: Box<Push>) -> ThemePush {
        let icon_theme =
            source.and_then(|source| match bind_key::<String>(source, ICON_THEME_KEY) {
                Ok(setting) => Some(setting),
                Err(error) => {
                    log::warn!("theme: {ICON_THEME_KEY} cannot be followed: {error}");
                    None
                }
            });
        let icon_prop: Prop<String> = match &icon_theme {
            Some(setting) => setting.prop().clone(),
            None => Prop::new(builtin_icon_theme()),
        };
        let theme = {
            let props = ThemeProps {
                wallpaper: settings.wallpaper.clone(),
                draw_wallpaper: settings.draw_wallpaper.clone(),
                seed_color: settings.seed_color.clone(),
                dark_mode: settings.dark_mode.clone(),
                color_scheme: settings.color_scheme.clone(),
                theme_source: settings.theme_source.clone(),
                theme_wallpaper: settings.theme_wallpaper.clone(),
                icon_theme: icon_prop,
            };
            Memo::new(move || props.read())
        };
        let sender = Sender {
            push,
            not_supported_noted: Cell::new(false),
        };
        sender.send(theme.get_untracked());
        let subscription = theme.on_change(move |theme| sender.send(theme.clone()));
        ThemePush {
            _icon_theme: icon_theme,
            _theme: theme,
            _subscription: subscription,
        }
    }

    /// The theme the overview has now, as the shell last handed it over.
    #[cfg(test)]
    pub(crate) fn current(&self) -> ShellTheme {
        self._theme.get_untracked()
    }
}

/// The built-in icon theme, for a shell without a settings source.
fn builtin_icon_theme() -> String {
    default_of::<String>(ICON_THEME_KEY).unwrap_or_else(|error: SettingError| {
        log::warn!("theme: the built-in icon theme is unknown: {error}");
        ShellTheme::default().icon_theme
    })
}

/// The props a [`ShellTheme`] is made of.
struct ThemeProps {
    wallpaper: Prop<String>,
    draw_wallpaper: Prop<bool>,
    seed_color: Prop<String>,
    dark_mode: Prop<bool>,
    color_scheme: Prop<String>,
    theme_source: Prop<String>,
    theme_wallpaper: Prop<String>,
    icon_theme: Prop<String>,
}

impl ThemeProps {
    /// The theme from the props' values (tracked: the memo follows them).
    fn read(&self) -> ShellTheme {
        ShellTheme {
            wallpaper: self.wallpaper.get(),
            draw_wallpaper: self.draw_wallpaper.get(),
            seed_color: self.seed_color.get(),
            dark_mode: self.dark_mode.get(),
            color_scheme: self.color_scheme.get(),
            theme_source: Some(self.theme_source.get()),
            theme_wallpaper: self.theme_wallpaper.get(),
            icon_theme: self.icon_theme.get(),
        }
    }
}

/// What makes the host's call and reports its answer.
struct Sender {
    push: Box<Push>,
    /// Whether a `NotSupported` answer was logged already.
    not_supported_noted: Cell<bool>,
}

impl Sender {
    fn send(&self, theme: ShellTheme) {
        match (self.push)(theme) {
            Ok(()) => {}
            Err(HostError::NotSupported(method)) => {
                if !self.not_supported_noted.replace(true) {
                    log::debug!(
                        "theme: the compositor does not take the shell's theme ({method}); its overview keeps its own"
                    );
                }
            }
            Err(error) => {
                log::warn!("theme: the compositor did not take the shell's theme: {error}")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;
    use std::time::Duration;

    use hypertk::core::EventLoop;

    use super::*;
    use crate::core::settings::testing::{LuaFixture, run_until, settle};
    use crate::embedded::host_calls::testing::{RecordingHost, compositor};

    /// A running push on a fixture's files, with the host that records what it is given.
    struct Rig {
        fixture: LuaFixture,
        event_loop: EventLoop,
        settings: Rc<Settings>,
        host: Rc<RecordingHost>,
        push: ThemePush,
    }

    impl Rig {
        /// Starts the shell's settings on `config` (the text of hyper-shell.lua) and the push on a recording host.
        fn start(name: &str, config: &str) -> Rig {
            let fixture = LuaFixture::new(name);
            fixture.write("hyper-shell.lua", config);
            let event_loop = EventLoop::new().unwrap();
            let source = fixture.attached_source(&event_loop);
            let settings = Settings::bind(&source).unwrap();
            let (host, services) = compositor(Vec::new());
            let push = ThemePush::start(&services, &settings, Some(&source));
            Rig {
                fixture,
                event_loop,
                settings,
                host,
                push,
            }
        }

        /// The themes the host was given so far.
        fn themes(&self) -> Vec<ShellTheme> {
            self.host.shell_themes.borrow().clone()
        }

        /// Waits until the host was given `count` themes.
        fn until_pushes(&self, what: &str, count: usize) {
            run_until(&self.event_loop, what, || self.themes().len() >= count);
        }

        /// Lets the files' watcher run for a while, to show that no push follows.
        fn settle(&self) {
            settle(&self.event_loop, Duration::from_millis(400));
        }
    }

    fn theme(edit: impl FnOnce(&mut ShellTheme)) -> ShellTheme {
        let mut theme = ShellTheme::default();
        edit(&mut theme);
        theme
    }

    #[test]
    fn the_theme_is_pushed_when_the_shell_registers() {
        let rig = Rig::start(
            "theme-push-start",
            "hypershell.config{ wallpaper = \"/example/wall.png\", seed_color = \"#E53935\", dark_mode = false, \
             color_scheme = \"scheme-vibrant\", theme_source = \"accent\", \
             appearance = { icon_theme = \"Example Icons\" } }\n",
        );
        assert_eq!(
            rig.themes(),
            [ShellTheme {
                wallpaper: "/example/wall.png".to_owned(),
                draw_wallpaper: true,
                seed_color: "#E53935".to_owned(),
                dark_mode: false,
                color_scheme: "scheme-vibrant".to_owned(),
                theme_source: Some("accent".to_owned()),
                theme_wallpaper: String::new(),
                icon_theme: "Example Icons".to_owned(),
            }]
        );
        assert_eq!(rig.host.take_calls(), ["set_shell_theme"]);
        assert_eq!(rig.push.current(), rig.themes()[0]);
    }

    #[test]
    fn the_built_in_values_are_the_contracts_defaults() {
        let rig = Rig::start("theme-push-defaults", "");
        assert_eq!(rig.themes(), [ShellTheme::default()]);
    }

    #[test]
    fn a_generation_that_changes_a_theme_key_pushes_once() {
        let rig = Rig::start("theme-push-generation", "");
        rig.fixture.write(
            "hyper-shell.lua",
            "hypershell.config{ seed_color = \"#1E88E5\", dark_mode = false, draw_wallpaper = false, \
             appearance = { icon_theme = \"Other Icons\" } }\n",
        );
        rig.until_pushes("the new theme", 2);
        rig.settle();
        // Four keys changed in one generation: one call, with all of them.
        assert_eq!(
            rig.themes()[1..],
            [theme(|theme| {
                theme.seed_color = "#1E88E5".to_owned();
                theme.dark_mode = false;
                theme.draw_wallpaper = false;
                theme.icon_theme = "Other Icons".to_owned();
            })]
        );
    }

    #[test]
    fn a_wallpaper_change_pushes_the_wallpaper_and_the_image_the_colours_follow() {
        let rig = Rig::start("theme-push-wallpaper", "");
        // The shell's keeper of `theme_wallpaper` follows `wallpaper` while the still wallpaper shows; here the props
        // are set as it does.
        rig.settings.wallpaper.set("/example/one.png".to_owned());
        rig.settings
            .theme_wallpaper
            .set("/example/one.png".to_owned());
        rig.settle();
        let themes = rig.themes();
        assert_eq!(
            themes.last().unwrap(),
            &theme(|theme| {
                theme.wallpaper = "/example/one.png".to_owned();
                theme.theme_wallpaper = "/example/one.png".to_owned();
            })
        );
    }

    #[test]
    fn a_change_of_theme_wallpaper_in_the_state_file_pushes() {
        let rig = Rig::start("theme-push-state", "");
        let state = rig.fixture.state_file();
        std::fs::create_dir_all(state.parent().unwrap()).unwrap();
        std::fs::write(
            &state,
            "return { version = 1, values = { theme_wallpaper = \"/example/state.png\" } }\n",
        )
        .unwrap();
        rig.until_pushes("the colours' image", 2);
        assert_eq!(
            rig.themes()[1..],
            [theme(
                |theme| theme.theme_wallpaper = "/example/state.png".to_owned()
            )]
        );
        // The shell's own write of the key (the keeper, the settings app) pushes the same way.
        rig.settings
            .theme_wallpaper
            .set("/example/other.png".to_owned());
        assert_eq!(rig.themes().len(), 3);
        assert_eq!(rig.themes()[2].theme_wallpaper, "/example/other.png");
    }

    #[test]
    fn an_unrelated_key_and_an_unchanged_generation_push_nothing() {
        let rig = Rig::start(
            "theme-push-unrelated",
            "hypershell.config{ dark_mode = false }\n",
        );
        rig.host.take_calls();
        // A setting of another part of the shell.
        rig.fixture.write(
            "hyper-shell.lua",
            "hypershell.config{ dark_mode = false, display_size = 1.5 }\n",
        );
        run_until(&rig.event_loop, "the new generation", || {
            rig.settings.display_size.get_untracked() == 1.5
        });
        rig.settle();
        // A new generation with the same theme values (a comment, a reordered file): wait until it has been applied,
        // so that the absence of a push is not just a slow watcher.
        let generations: Rc<Cell<u32>> = Rc::default();
        let _generation = {
            let generations = generations.clone();
            rig.settings
                .source()
                .expect("the fixture's source")
                .watch_generation(move |_| generations.set(generations.get() + 1))
        };
        rig.fixture.write(
            "hyper-shell.lua",
            "-- the same values\nhypershell.config{ display_size = 1.5, dark_mode = false }\n",
        );
        run_until(&rig.event_loop, "the unchanged generation", || {
            generations.get() > 0
        });
        rig.settle();
        assert_eq!(rig.themes().len(), 1, "{:?}", rig.themes());
        assert!(rig.host.take_calls().is_empty());
    }

    #[test]
    fn a_compositor_without_the_call_is_tolerated() {
        let fixture = LuaFixture::new("theme-push-unsupported");
        let event_loop = EventLoop::new().unwrap();
        let source = fixture.attached_source(&event_loop);
        let settings = Settings::bind(&source).unwrap();
        let (host, services) = compositor(Vec::new());
        host.unsupported.borrow_mut().insert("set_shell_theme");
        let push = ThemePush::start(&services, &settings, Some(&source));
        // The start went through (the host was asked), and a later change is asked again without a failure.
        assert_eq!(host.take_calls(), ["set_shell_theme"]);
        settings.dark_mode.set(false);
        assert_eq!(host.take_calls(), ["set_shell_theme"]);
        assert!(!push.current().dark_mode);
    }

    #[test]
    fn a_not_supported_answer_is_noted_once() {
        let calls: Rc<Cell<u32>> = Rc::default();
        let sender = {
            let calls = calls.clone();
            Sender {
                push: Box::new(move |_| {
                    calls.set(calls.get() + 1);
                    Err(HostError::NotSupported("set_shell_theme"))
                }),
                not_supported_noted: Cell::new(false),
            }
        };
        sender.send(ShellTheme::default());
        assert!(sender.not_supported_noted.get());
        sender.send(ShellTheme::default());
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn a_shell_without_a_settings_source_pushes_the_built_in_values() {
        let settings = Settings::in_memory(false);
        let (host, services) = compositor(Vec::new());
        let push = ThemePush::start(&services, &settings, None);
        assert_eq!(*host.shell_themes.borrow(), [ShellTheme::default()]);
        settings.seed_color.set("#1E88E5".to_owned());
        assert_eq!(host.shell_themes.borrow().len(), 2);
        assert_eq!(push.current().seed_color, "#1E88E5");
    }

    #[test]
    fn a_detached_compositor_is_a_warning_not_a_failure() {
        let settings = Settings::in_memory(false);
        let push = ThemePush::start(&Compositor::detached(), &settings, None);
        settings.dark_mode.set(false);
        assert!(!push.current().dark_mode);
    }
}
