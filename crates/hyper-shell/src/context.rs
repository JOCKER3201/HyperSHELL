// hyper-shell, no QML counterpart: the shell's context, created once, through which every module reaches the Core
// singletons and the services (QML's `pragma Singleton` objects and Quickshell's service singletons).
//
// Owner: shell-core (p2-core in P2 and P3; docs/SHELL.md, "The shell context"; docs/SHELL-P4.md for fleet 3).

use std::cell::OnceCell;
use std::path::PathBuf;
use std::rc::Rc;

use hypertk::{App, IpcHandler, IpcServer, Memo, Prop, Screens, Signal};

use crate::core::auto_rotate::AutoRotate;
use crate::core::disk_usage::DiskUsage;
use crate::core::drag_controller::{self, DragController};
use crate::core::folder_state::FolderState;
use crate::core::fonts::Fonts;
use crate::core::gesture_navigation::GestureNavigation;
use crate::core::gnome_settings::GnomeSettings;
use crate::core::home_items::HomeItems;
use crate::core::hotspot::Hotspot;
use crate::core::inputs::Inputs;
use crate::core::keep_awake::KeepAwake;
use crate::core::keyboard_state::KeyboardState;
use crate::core::launch_feedback::LaunchFeedback;
use crate::core::night_light::NightLight;
use crate::core::nm_connections::NmConnections;
use crate::core::overrides::Overrides;
use crate::core::printers::Printers;
use crate::core::radios::Radios;
use crate::core::running_apps::RunningApps;
use crate::core::screen_effects::ScreenEffects;
use crate::core::screen_recorder::ScreenRecorder;
use crate::core::settings::Settings;
use crate::core::shell_state::ShellState;
use crate::core::tailscale_state::TailscaleState;
use crate::core::theme::{Theme, ThemeWallpaper};
use crate::core::torch::Torch;
use crate::core::vpn_connections::VpnConnections;
use crate::core::window_colors::WindowColors;
use crate::core::window_decoration::WindowDecoration;
use crate::idle::IdlePolicy;
use crate::notifications::notification_store::NotificationStore;
use crate::screensaver::Screensaver;
use crate::services::Services;
use crate::services::accessible_focus::AccessibleFocus;
use crate::services::agents::Agents;
use crate::services::audio::Audio;
use crate::services::backlight::Backlight;
use crate::services::battery::Battery;
use crate::services::bluetooth::Bluetooth;
use crate::services::clock::{LocalTime, SystemClock};
use crate::services::desktop_entries::DesktopEntries;
use crate::services::hyperwm::HyperwmState;
use crate::services::input_method::InputMethod;
use crate::services::logind::LogindSession;
use crate::services::mpris::Mpris;
use crate::services::network::Network;
use crate::services::notifications::Notifications;
use crate::services::pam::Pam;
use crate::services::power::Power;
use crate::services::toplevels::Toplevels;
use crate::services::tray::SystemTray;
use crate::settings_app::SettingsApp;
use crate::shade::shade_control::ShadeControl;
use crate::wallpaper::video::VideoWallpaper;
use crate::wallpaper::video::settings::WallpaperVideoSettings;

/// The shell's context: one per process, shared by every module (cheap to clone).
pub type Shell = Rc<ShellContext>;

/// The environment the shell's files read (docs/SHELL.md, "Dev hooks"), read once at startup.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DevHooks {
    /// `HYPER_SHELL_DEV=1`: the dev functions of the IPC (`frame inset`, `frame menu`, and in later phases the played
    /// fingers and keys).
    pub dev: bool,
    /// `HYPER_SHELL_DEV_DRYRUN=1` (read by no P1 file; kept for P2's tiles and power menu).
    pub dev_dryrun: bool,
    /// `HYPER_SHELL_MODULES`: the modules to load (comma-separated, trimmed); `None` when unset or empty: all.
    pub modules: Option<Vec<String>>,
    /// `HYPER_SHELL_DEBUG=1`: the profile overlay on every screen.
    pub debug: bool,
    /// `HYPER_SHELL_DATA_DIR` (new): the directory holding `fonts/`; `None`: `<executable's directory>/../share/
    /// hyper-shell`.
    pub data_dir: Option<PathBuf>,
    // Phase P2 (docs/SHELL.md, "Dev hooks"): stand-ins for the programs the QML runs. Where a native replacement exists
    // (nmcli, rfkill, df), a stand-in set means the QML's program path; unset means the native service.
    /// `HYPER_SHELL_NMCLI`: core/nm_connections.rs, hotspot.rs, vpn_connections.rs.
    pub nmcli: Option<String>,
    /// `HYPER_SHELL_RFKILL`: core/radios.rs.
    pub rfkill: Option<String>,
    /// `HYPER_SHELL_DF`: core/disk_usage.rs.
    pub df: Option<String>,
    /// `HYPER_SHELL_LEDS_DIR`: core/torch.rs (a stand-in for /sys/class/leds).
    pub leds_dir: Option<PathBuf>,
    /// `HYPER_SHELL_BACKLIGHT_DIR`: services/backlight.rs (a stand-in for /sys/class/backlight, written directly).
    pub backlight_dir: Option<PathBuf>,
    /// `HYPER_SHELL_TAILSCALE`: core/tailscale_state.rs.
    pub tailscale: Option<String>,
    /// `HYPER_SHELL_CUPS_BIN`: core/printers.rs (a directory holding the CUPS programs).
    pub cups_bin: Option<String>,
    /// `HYPER_SHELL_LPSTAT`: core/printers.rs.
    pub lpstat: Option<String>,
    /// `HYPER_SHELL_RECORDER`: core/screen_recorder.rs.
    pub recorder: Option<String>,
    /// `HYPER_SHELL_DMS`: the screenshot and colour picker tiles' program (default `hyper-screenshot`, which keeps
    /// `dms screenshot`'s and `dms color pick`'s command line: docs/SCREENSHOT.md section 3).
    pub dms: Option<String>,
    /// `HYPER_SHELL_POLKIT_HELPER` (new): the polkit agent helper the agent runs (tests: a fake helper); `None`:
    /// hypertk-svc-polkit's default.
    pub polkit_helper: Option<PathBuf>,
    /// `XDG_RUNTIME_DIR`: the pid files (core/pid_file.rs).
    pub runtime_dir: Option<PathBuf>,
    /// `HOME`: the screen recorder's videos folder.
    pub home: Option<PathBuf>,
    /// `XDG_CONFIG_HOME`: the screen recorder's user-dirs.dirs.
    pub config_home: Option<PathBuf>,
    // Phase P4 (docs/SHELL-P4.md, "Dev hooks").
    /// `XDG_SESSION_ID`: the logind session (lock/logind_lock.rs, services/logind.rs); `None`: not a logind session.
    pub session_id: Option<String>,
    /// `HYPER_SHELL_LIBPAM` (new): the libpam the lock screen's PAM conversations open (tests: the fake libpam);
    /// `None`: the system's `libpam.so.0`.
    pub libpam: Option<PathBuf>,
    /// `HYPER_SHELL_PAM_DIR` (new): the directory of the lock screen's PAM service file; set, nothing else is looked at
    /// (not /etc/pam.d, /usr/lib/pam.d or the data directory's `pam/`); `None`: pam_service's choice.
    pub pam_dir: Option<PathBuf>,
    // Phase P5 (docs/SHELL-P5.md, "Dev hooks").
    /// `HYPER_SHELL_GAMEPAD_ROOT`: a directory with `sys/` and `dev/` for the gamepads (P5).
    pub gamepad_root: Option<PathBuf>,
    // Settings is its own application (docs/SETTINGS.md).
    /// `HYPER_SHELL_SETTINGS_PROGRAM` (new): the settings application the shell starts (rigs: a stand-in); `None`:
    /// `hyper-settings` next to the shell's own executable, else from `PATH`.
    pub settings_program: Option<PathBuf>,
    // The settings files (docs/CONFIG.md).
    /// Safe mode: `HYPERDE_SAFE_MODE=1`, or the hyper-shell binary's `--safe-mode`, which the embedded shell is given
    /// (`embedded::shell_factory`). Only the built-in and packaged defaults of hyper-shell.lua load, the user's files
    /// are neither read nor changed, and no skeleton is written.
    pub safe_mode: bool,
}

impl DevHooks {
    /// From the process environment.
    pub fn from_env() -> DevHooks {
        DevHooks::from_lookup(|name| std::env::var(name).ok())
    }

    /// From a lookup function (tests).
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> DevHooks {
        let set = |name: &str| lookup(name).filter(|value| !value.is_empty());
        let one = |name: &str| lookup(name).as_deref() == Some("1");
        DevHooks {
            dev: one("HYPER_SHELL_DEV"),
            dev_dryrun: one("HYPER_SHELL_DEV_DRYRUN"),
            modules: set("HYPER_SHELL_MODULES").map(|text| crate::shell::module_names(Some(&text))),
            debug: one("HYPER_SHELL_DEBUG"),
            data_dir: set("HYPER_SHELL_DATA_DIR").map(PathBuf::from),
            nmcli: set("HYPER_SHELL_NMCLI"),
            rfkill: set("HYPER_SHELL_RFKILL"),
            df: set("HYPER_SHELL_DF"),
            leds_dir: set("HYPER_SHELL_LEDS_DIR").map(PathBuf::from),
            backlight_dir: set("HYPER_SHELL_BACKLIGHT_DIR").map(PathBuf::from),
            tailscale: set("HYPER_SHELL_TAILSCALE"),
            cups_bin: set("HYPER_SHELL_CUPS_BIN"),
            lpstat: set("HYPER_SHELL_LPSTAT"),
            recorder: set("HYPER_SHELL_RECORDER"),
            dms: set("HYPER_SHELL_DMS"),
            polkit_helper: set("HYPER_SHELL_POLKIT_HELPER").map(PathBuf::from),
            runtime_dir: set("XDG_RUNTIME_DIR").map(PathBuf::from),
            home: set("HOME").map(PathBuf::from),
            config_home: set("XDG_CONFIG_HOME").map(PathBuf::from),
            session_id: set("XDG_SESSION_ID"),
            libpam: set("HYPER_SHELL_LIBPAM").map(PathBuf::from),
            pam_dir: set("HYPER_SHELL_PAM_DIR").map(PathBuf::from),
            gamepad_root: set("HYPER_SHELL_GAMEPAD_ROOT").map(PathBuf::from),
            settings_program: set("HYPER_SHELL_SETTINGS_PROGRAM").map(PathBuf::from),
            safe_mode: one("HYPERDE_SAFE_MODE"),
        }
    }
}

/// How to make a headless context (tests without Wayland, settings files or services).
#[derive(Clone, Debug, PartialEq)]
#[allow(dead_code, reason = "headless contexts serve the unit tests")]
pub struct HeadlessOptions {
    /// `Settings::in_memory(ready)`.
    pub settings_ready: bool,
    /// The environment.
    pub hooks: DevHooks,
    /// `HYPER_SHELL_DISPLAYS`.
    pub displays: Option<String>,
    /// `HYPER_SHELL_INPUT`.
    pub input: Option<String>,
    /// The screens' names in order (`Quickshell.screens`).
    pub screen_names: Vec<String>,
}

impl Default for HeadlessOptions {
    fn default() -> Self {
        HeadlessOptions {
            settings_ready: true,
            hooks: DevHooks::default(),
            displays: None,
            input: None,
            screen_names: vec!["HEADLESS-1".into()],
        }
    }
}

/// The shell's context (see docs/SHELL.md for the creation order). Every field is created once by
/// [`ShellContext::new`] (or [`ShellContext::headless`]) and lives as long as the process.
pub struct ShellContext {
    /// The application; `None` only in a headless context.
    pub app: Option<App>,
    /// The environment.
    pub hooks: DevHooks,
    /// The IPC server (`$XDG_RUNTIME_DIR/hypertk-ipc/hyper-shell.sock`); `None` in a headless context.
    pub ipc: Option<IpcServer>,
    /// The screens (`Quickshell.screens`); `None` in a headless context.
    pub screens: Option<Screens>,
    /// The screens' names in order, tracked (`Quickshell.screens.map(s => s.name)`).
    pub screen_names: Memo<Vec<String>>,
    /// The service adapters.
    pub services: Services,
    pub overrides: Rc<Overrides>,
    pub settings: Rc<Settings>,
    pub theme: Rc<Theme>,
    /// The keeper of `theme-wallpaper` (docs/SETTINGS.md section 5.1).
    #[allow(dead_code, reason = "held so that theme-wallpaper keeps following")]
    theme_wallpaper: ThemeWallpaper,
    pub fonts: Rc<Fonts>,
    pub inputs: Rc<Inputs>,
    pub window_decoration: Rc<WindowDecoration>,
    /// HyperWM's border, group, glow, blur and shadow colours, following the theme.
    #[allow(
        dead_code,
        reason = "held so that the colours keep following the theme"
    )]
    pub window_colors: Rc<WindowColors>,
    /// HyperWM's gesture navigation from the bottom edge of a touchscreen (the frame's gesture handle).
    pub gesture_navigation: Rc<GestureNavigation>,
    pub keyboard_state: Rc<KeyboardState>,
    pub shell_state: Rc<ShellState>,
    pub shade_control: Rc<ShadeControl>,
    pub home_items: Rc<HomeItems>,
    pub running_apps: Rc<RunningApps>,
    /// The apps that are starting, whose icons pulse until a window appears.
    pub launch_feedback: Rc<LaunchFeedback>,
    pub folder_state: Rc<FolderState>,
    /// `DragController` (Core/DragController.qml).
    pub drag_controller: Rc<DragController>,
    /// A request to close the home overlay's popups (the item menu, the folder panel) on the named screen: the
    /// compositor's overview opening there (embedded, docs/SHELL-P7.md section 5).
    pub home_overlay_close: Signal<String>,
    /// The IPC targets `shell` and `frame` (registered while the context lives).
    #[allow(
        dead_code,
        reason = "held so that the targets stay registered; the tests read them"
    )]
    ipc_handlers: Vec<IpcHandler>,
    /// P2's singletons, made on first use as QML makes a singleton when a file first names it (docs/SHELL.md, "The
    /// shell context"): the accessors below.
    lazy: LazySingletons,
}

/// P2's and P5's singletons, each made once by its accessor.
#[derive(Default)]
struct LazySingletons {
    notification_store: OnceCell<Rc<NotificationStore>>,
    nm_connections: OnceCell<Rc<NmConnections>>,
    hotspot: OnceCell<Rc<Hotspot>>,
    vpn_connections: OnceCell<Rc<VpnConnections>>,
    radios: OnceCell<Rc<Radios>>,
    tailscale_state: OnceCell<Rc<TailscaleState>>,
    night_light: OnceCell<Rc<NightLight>>,
    screen_effects: OnceCell<Rc<ScreenEffects>>,
    keep_awake: OnceCell<Rc<KeepAwake>>,
    torch: OnceCell<Rc<Torch>>,
    auto_rotate: OnceCell<Rc<AutoRotate>>,
    screen_recorder: OnceCell<Rc<ScreenRecorder>>,
    printers: OnceCell<Rc<Printers>>,
    disk_usage: OnceCell<Rc<DiskUsage>>,
    // P5's (docs/SHELL-P5.md, R2).
    idle_policy: OnceCell<Rc<IdlePolicy>>,
    video_wallpaper: OnceCell<Rc<VideoWallpaper>>,
    screensaver: OnceCell<Rc<Screensaver>>,
    // HyperDE's settings (docs/SETTINGS.md section 3.3).
    settings_app: OnceCell<Rc<SettingsApp>>,
    // GNOME's settings the shell honours (docs/SETTINGS.md sections 5.3 and 5.15).
    gnome_settings: OnceCell<Rc<GnomeSettings>>,
}

impl ShellContext {
    /// Creates the context on the embedded app: binds the IPC socket (an instance already running is an error), binds
    /// the settings, creates the services and the singletons in the order of docs/SHELL.md, and registers the IPC
    /// targets `shell` and `frame`.
    pub fn new(app: App, hooks: DevHooks) -> Result<Shell, hypertk::Error> {
        let ipc = crate::ipc::bind()?;
        let event_loop = app.event_loop();
        let hyperwm = HyperwmState::connect();
        let desktop_entries = DesktopEntries::connect(&event_loop);
        let toplevels = Toplevels::connect();
        let battery = Battery::connect(&app);
        let clock = SystemClock::start(&event_loop);
        // P2's adapters after the clock, in docs/SHELL.md section 23's order.
        let network = Network::connect(&app);
        let audio = Audio::connect(&app);
        let bluetooth = Bluetooth::connect(&app);
        let mpris = Mpris::connect(&app);
        let notifications = Notifications::serve(&app);
        let tray = SystemTray::connect(&app);
        let power = Power::connect(&app);
        let backlight = Backlight::connect(&app, &hooks);
        let agents = Agents::register(&app, &hooks);
        // P4's adapters after the agents (docs/SHELL-P4.md, "Service adapters").
        let pam = Pam::connect(&hooks);
        // The on-screen keyboard types through the compositor's text input (docs/SHELL-P7.md section 7.3).
        let input_method = InputMethod::connect();
        let accessible_focus = AccessibleFocus::connect(&app);
        let logind = LogindSession::connect(&app, &hooks);
        let services = Services {
            hyperwm,
            toplevels,
            desktop_entries,
            battery,
            network,
            clock,
            audio,
            bluetooth,
            mpris,
            notifications,
            tray,
            power,
            backlight,
            agents,
            pam,
            input_method,
            accessible_focus,
            logind,
        };
        let overrides = Rc::new(Overrides::from_env());
        // hyper-shell.lua and the state file, evaluated once per generation and shared by every prop of the shell.
        let source = crate::core::settings::open_source(&app, hooks.safe_mode);
        // A failing hyper-shell.lua file or a corrupt state file becomes a desktop notification (settings
        // specification, sections 3.2 and 4.4), posted once the shell's own server serves.
        if let Some(source) = &source {
            let notifications = services.notifications.clone();
            crate::core::settings::notices::follow(
                source,
                Rc::new(move |notice: crate::core::settings::notices::Notice| {
                    crate::services::notifications::post_own_warning(
                        &notifications,
                        notice.summary,
                        notice.body,
                    )
                }),
            );
        }
        let settings = Settings::open(source.as_ref());
        let theme = Theme::new(&settings, Some(&event_loop));
        let theme_wallpaper = ThemeWallpaper::keep(
            &settings,
            WallpaperVideoSettings::open_or_in_memory(settings.source()),
        );
        let fonts = {
            let data_dir = crate::core::fonts::data_dir(hooks.data_dir.as_deref());
            let font_db = app.fonts();
            let mut font_db = font_db.borrow_mut();
            Fonts::load(&mut font_db, data_dir.as_deref())
        };
        let screens = app.screens();
        // `Quickshell.screens.map(s => s.name)`, following the screens' model (`Model::rows` is tracked).
        let screen_names = {
            let model = screens.model();
            Memo::new(move || model.rows().iter().map(hypertk::Screen::name).collect())
        };
        let singletons = Singletons::new(
            &services,
            overrides,
            settings,
            theme,
            theme_wallpaper,
            fonts,
            screen_names.clone(),
            Some(screens.clone()),
        );
        let ipc_handlers = vec![
            singletons
                .shell_state
                .register_ipc(&ipc, &singletons.settings),
            singletons
                .keyboard_state
                .register_ipc(&ipc, &singletons.shell_state, hooks.dev),
        ];
        Ok(Rc::new(singletons.into_context(
            Some(app),
            hooks,
            Some(ipc),
            Some(screens),
            screen_names,
            services,
            ipc_handlers,
        )))
    }

    /// A context without Wayland, settings files, IPC or service backends, for unit tests: in-memory settings, the
    /// services' props unset (no monitors, no toplevels, no desktop entries until a test adds them), the fonts'
    /// fallback names.
    #[allow(dead_code, reason = "headless contexts serve the unit tests")]
    pub fn headless(options: HeadlessOptions) -> Shell {
        let services = Services {
            hyperwm: HyperwmState::headless(),
            toplevels: Toplevels::headless(),
            desktop_entries: DesktopEntries::headless(),
            battery: Battery::headless(),
            network: Network::headless(),
            clock: SystemClock::fixed(LocalTime::default()),
            audio: Audio::headless(),
            bluetooth: Bluetooth::headless(),
            mpris: Mpris::headless(),
            notifications: Notifications::headless(),
            tray: SystemTray::headless(),
            power: Power::headless(),
            backlight: Backlight::headless(),
            agents: Agents::headless(),
            pam: Pam::headless(),
            input_method: InputMethod::headless(),
            accessible_focus: AccessibleFocus::headless(),
            logind: LogindSession::headless(),
        };
        let overrides = Rc::new(Overrides::from_values(
            options.displays.as_deref(),
            options.input.as_deref(),
        ));
        let settings = Settings::in_memory(options.settings_ready);
        let theme = Theme::new(&settings, None);
        let theme_wallpaper = ThemeWallpaper::keep(&settings, WallpaperVideoSettings::in_memory());
        let screen_names = Prop::new(options.screen_names.clone()).read_only();
        let singletons = Singletons::new(
            &services,
            overrides,
            settings,
            theme,
            theme_wallpaper,
            Fonts::fallback(),
            screen_names.clone(),
            None,
        );
        Rc::new(singletons.into_context(
            None,
            options.hooks,
            None,
            None,
            screen_names,
            services,
            Vec::new(),
        ))
    }

    /// The IPC handlers of the context's targets (`shell`, `frame`).
    #[allow(dead_code, reason = "the tests read the registered targets")]
    pub fn ipc_handlers(&self) -> &[IpcHandler] {
        &self.ipc_handlers
    }

    /// The application (panics in a headless context: only window-creating code calls it).
    pub fn app(&self) -> &App {
        self.app
            .as_ref()
            .expect("a headless shell context has no App")
    }

    // P2's singletons (Modules/Notifications/NotificationStore.qml and the Core backends of quick settings), made on
    // first use; a constructor must not ask for its own singleton.

    /// GNOME's notification and clock settings as the shell honours them (`core::gnome_settings`).
    pub fn gnome_settings(self: &Rc<Self>) -> Rc<GnomeSettings> {
        self.lazy
            .gnome_settings
            .get_or_init(|| GnomeSettings::open(self.settings.source()))
            .clone()
    }

    /// `NotificationStore` (made at startup by the panel's notification icons).
    pub fn notification_store(self: &Rc<Self>) -> Rc<NotificationStore> {
        self.lazy
            .notification_store
            .get_or_init(|| NotificationStore::new(self))
            .clone()
    }

    /// `NmConnections`.
    pub fn nm_connections(self: &Rc<Self>) -> Rc<NmConnections> {
        self.lazy
            .nm_connections
            .get_or_init(|| NmConnections::new(self))
            .clone()
    }

    /// `Hotspot`.
    pub fn hotspot(self: &Rc<Self>) -> Rc<Hotspot> {
        self.lazy.hotspot.get_or_init(|| Hotspot::new(self)).clone()
    }

    /// `VpnConnections`.
    pub fn vpn_connections(self: &Rc<Self>) -> Rc<VpnConnections> {
        self.lazy
            .vpn_connections
            .get_or_init(|| VpnConnections::new(self))
            .clone()
    }

    /// `Radios`.
    pub fn radios(self: &Rc<Self>) -> Rc<Radios> {
        self.lazy.radios.get_or_init(|| Radios::new(self)).clone()
    }

    /// `TailscaleState`.
    pub fn tailscale_state(self: &Rc<Self>) -> Rc<TailscaleState> {
        self.lazy
            .tailscale_state
            .get_or_init(|| TailscaleState::new(self))
            .clone()
    }

    /// `NightLight`.
    pub fn night_light(self: &Rc<Self>) -> Rc<NightLight> {
        self.lazy
            .night_light
            .get_or_init(|| NightLight::new(self))
            .clone()
    }

    /// Makes `light` the `NightLight` singleton before anything asked for it (tests: the light on a recording host).
    #[cfg(test)]
    pub(crate) fn install_night_light(&self, light: Rc<NightLight>) {
        assert!(
            self.lazy.night_light.set(light).is_ok(),
            "the night light was made already"
        );
    }

    /// `ScreenEffects`.
    pub fn screen_effects(self: &Rc<Self>) -> Rc<ScreenEffects> {
        self.lazy
            .screen_effects
            .get_or_init(|| ScreenEffects::new(self))
            .clone()
    }

    /// Makes `effects` the `ScreenEffects` singleton before anything asked for it (tests: effects on a recording host).
    #[cfg(test)]
    pub(crate) fn install_screen_effects(&self, effects: Rc<ScreenEffects>) {
        assert!(
            self.lazy.screen_effects.set(effects).is_ok(),
            "the screen effects were made already"
        );
    }

    /// `KeepAwake`.
    pub fn keep_awake(self: &Rc<Self>) -> Rc<KeepAwake> {
        self.lazy
            .keep_awake
            .get_or_init(|| KeepAwake::new(self))
            .clone()
    }

    /// `Torch`.
    pub fn torch(self: &Rc<Self>) -> Rc<Torch> {
        self.lazy.torch.get_or_init(|| Torch::new(self)).clone()
    }

    /// `AutoRotate`.
    pub fn auto_rotate(self: &Rc<Self>) -> Rc<AutoRotate> {
        self.lazy
            .auto_rotate
            .get_or_init(|| AutoRotate::new(self))
            .clone()
    }

    /// Makes `rotate` the `AutoRotate` singleton before anything asked for it (tests: the compositor's tablet mode on
    /// a recording host).
    #[cfg(test)]
    pub(crate) fn install_auto_rotate(&self, rotate: Rc<AutoRotate>) {
        assert!(
            self.lazy.auto_rotate.set(rotate).is_ok(),
            "the auto-rotate was made already"
        );
    }

    /// `ScreenRecorder`.
    pub fn screen_recorder(self: &Rc<Self>) -> Rc<ScreenRecorder> {
        self.lazy
            .screen_recorder
            .get_or_init(|| ScreenRecorder::new(self))
            .clone()
    }

    /// `Printers`.
    pub fn printers(self: &Rc<Self>) -> Rc<Printers> {
        self.lazy
            .printers
            .get_or_init(|| Printers::new(self))
            .clone()
    }

    /// `DiskUsage`.
    pub fn disk_usage(self: &Rc<Self>) -> Rc<DiskUsage> {
        self.lazy
            .disk_usage
            .get_or_init(|| DiskUsage::new(self))
            .clone()
    }

    // P5's singletons (docs/SHELL-P5.md, R2). `get_or_init` must not be re-entered: `VideoWallpaper::new` calls
    // `idle_policy()` and `Screensaver::new` calls both, never the other way.

    /// The idle policy (docs/SHELL-P5.md section 10), made on first use; armed by the `Idle` module.
    pub fn idle_policy(self: &Rc<Self>) -> Rc<IdlePolicy> {
        self.lazy
            .idle_policy
            .get_or_init(|| IdlePolicy::new(self))
            .clone()
    }

    /// The launcher of HyperDE's settings application (settings_app.rs, docs/SETTINGS.md section 12.1): opens, raises,
    /// toggles or closes the hyper-settings program through its IPC, or starts it; made on first use (by the `Settings`
    /// module at the shell's start, else by the quick settings' button).
    pub fn settings_app(self: &Rc<Self>) -> Rc<SettingsApp> {
        self.lazy
            .settings_app
            .get_or_init(|| SettingsApp::new(self))
            .clone()
    }

    /// The video wallpaper (docs/SHELL-P5.md section 8), made on first use; the wallpaper windows take its views.
    pub fn video_wallpaper(self: &Rc<Self>) -> Rc<VideoWallpaper> {
        self.lazy
            .video_wallpaper
            .get_or_init(|| VideoWallpaper::new(self))
            .clone()
    }

    /// The screensaver (docs/SHELL-P5.md section 9), made on first use; started by the `Screensaver` module.
    pub fn screensaver(self: &Rc<Self>) -> Rc<Screensaver> {
        self.lazy
            .screensaver
            .get_or_init(|| Screensaver::new(self))
            .clone()
    }
}

/// The singletons after `Settings` and `Theme`, created in docs/SHELL.md's order.
struct Singletons {
    overrides: Rc<Overrides>,
    settings: Rc<Settings>,
    theme: Rc<Theme>,
    theme_wallpaper: ThemeWallpaper,
    fonts: Rc<Fonts>,
    inputs: Rc<Inputs>,
    window_decoration: Rc<WindowDecoration>,
    window_colors: Rc<WindowColors>,
    gesture_navigation: Rc<GestureNavigation>,
    keyboard_state: Rc<KeyboardState>,
    shell_state: Rc<ShellState>,
    shade_control: Rc<ShadeControl>,
    home_items: Rc<HomeItems>,
    running_apps: Rc<RunningApps>,
    launch_feedback: Rc<LaunchFeedback>,
    folder_state: Rc<FolderState>,
    drag_controller: Rc<DragController>,
}

impl Singletons {
    #[allow(clippy::too_many_arguments)]
    fn new(
        services: &Services,
        overrides: Rc<Overrides>,
        settings: Rc<Settings>,
        theme: Rc<Theme>,
        theme_wallpaper: ThemeWallpaper,
        fonts: Rc<Fonts>,
        screen_names: Memo<Vec<String>>,
        screens: Option<Screens>,
    ) -> Singletons {
        let inputs = Inputs::new(&overrides, &services.hyperwm);
        let window_decoration = WindowDecoration::new(&services.hyperwm);
        let window_colors = WindowColors::new(&theme, &services.hyperwm);
        let gesture_navigation = GestureNavigation::new(&services.hyperwm);
        let keyboard_state = KeyboardState::new();
        let shell_state = ShellState::new(&settings, &services.hyperwm, screen_names);
        let shade_control = ShadeControl::new(&shell_state);
        let home_items = HomeItems::new(
            &settings,
            &shell_state,
            &services.desktop_entries,
            &services.toplevels,
        );
        let running_apps = RunningApps::new(&services.toplevels, &home_items);
        let launch_feedback = LaunchFeedback::new(&running_apps, &home_items);
        let folder_state = FolderState::new(&shell_state, &home_items, &services.toplevels);
        let drag_controller = DragController::connect(
            &shell_state,
            &home_items,
            &folder_state,
            drag_controller::screen_size_of(screens),
        );
        Singletons {
            overrides,
            settings,
            theme,
            theme_wallpaper,
            fonts,
            inputs,
            window_decoration,
            window_colors,
            gesture_navigation,
            keyboard_state,
            shell_state,
            shade_control,
            home_items,
            running_apps,
            launch_feedback,
            folder_state,
            drag_controller,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn into_context(
        self,
        app: Option<App>,
        hooks: DevHooks,
        ipc: Option<IpcServer>,
        screens: Option<Screens>,
        screen_names: Memo<Vec<String>>,
        services: Services,
        ipc_handlers: Vec<IpcHandler>,
    ) -> ShellContext {
        ShellContext {
            app,
            hooks,
            ipc,
            screens,
            screen_names,
            services,
            overrides: self.overrides,
            settings: self.settings,
            theme: self.theme,
            theme_wallpaper: self.theme_wallpaper,
            fonts: self.fonts,
            inputs: self.inputs,
            window_decoration: self.window_decoration,
            window_colors: self.window_colors,
            gesture_navigation: self.gesture_navigation,
            keyboard_state: self.keyboard_state,
            shell_state: self.shell_state,
            shade_control: self.shade_control,
            home_items: self.home_items,
            running_apps: self.running_apps,
            launch_feedback: self.launch_feedback,
            folder_state: self.folder_state,
            drag_controller: self.drag_controller,
            home_overlay_close: Signal::new(),
            ipc_handlers,
            lazy: LazySingletons::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn the_accessors_make_each_singleton_once() {
        let event_loop = crate::core::nm_connections::test_support::event_loop();
        let dir = crate::core::nm_connections::test_support::test_dir("context");
        let shell = ShellContext::headless(HeadlessOptions {
            hooks: DevHooks {
                // Fixture programs that are not there: the singletons' first reads fail quietly (the QML's guard).
                nmcli: Some(dir.join("nmcli").display().to_string()),
                rfkill: Some(dir.join("rfkill").display().to_string()),
                tailscale: Some(dir.join("tailscale").display().to_string()),
                ..DevHooks::default()
            },
            ..HeadlessOptions::default()
        });
        let nm = shell.nm_connections();
        assert!(Rc::ptr_eq(&nm, &shell.nm_connections()));
        // Hotspot and VpnConnections ask for NmConnections, which exists once.
        let hotspot = shell.hotspot();
        assert!(Rc::ptr_eq(&hotspot, &shell.hotspot()));
        let vpn = shell.vpn_connections();
        assert!(Rc::ptr_eq(&vpn, &shell.vpn_connections()));
        hotspot.watched.set(true);
        vpn.watched.set(false);
        assert!(
            nm.watched.get(),
            "the hotspot's watch reached the shared listing"
        );
        hotspot.watched.set(false);
        assert!(!nm.watched.get());
        let radios = shell.radios();
        assert!(Rc::ptr_eq(&radios, &shell.radios()));
        assert_eq!(radios.program, dir.join("rfkill").display().to_string());
        let tailscale = shell.tailscale_state();
        assert!(Rc::ptr_eq(&tailscale, &shell.tailscale_state()));
        let store = shell.notification_store();
        assert!(Rc::ptr_eq(&store, &shell.notification_store()));
        crate::core::nm_connections::test_support::run_for(
            &event_loop,
            std::time::Duration::from_millis(200),
        );
    }

    #[test]
    fn dev_hooks_come_from_the_environment() {
        let empty = DevHooks::from_lookup(|_| None);
        assert_eq!(empty, DevHooks::default());
        let pairs = [
            ("HYPER_SHELL_DEV", "1"),
            ("HYPER_SHELL_DEV_DRYRUN", "1"),
            ("HYPER_SHELL_MODULES", "Wallpaper, Shade"),
            ("HYPER_SHELL_DEBUG", "1"),
            ("HYPER_SHELL_DATA_DIR", "/usr/share/hyper-shell"),
            ("HYPER_SHELL_SETTINGS_PROGRAM", "/opt/fake/hyper-settings"),
            ("HYPERDE_SAFE_MODE", "1"),
        ];
        let lookup = |name: &str| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_owned())
        };
        assert_eq!(
            DevHooks::from_lookup(lookup),
            DevHooks {
                dev: true,
                dev_dryrun: true,
                modules: Some(vec!["Wallpaper".into(), "Shade".into()]),
                debug: true,
                data_dir: Some(PathBuf::from("/usr/share/hyper-shell")),
                settings_program: Some(PathBuf::from("/opt/fake/hyper-settings")),
                safe_mode: true,
                ..DevHooks::default()
            }
        );
        // Only "1" turns a flag on (`=== "1"`); empty values are unset.
        let other = DevHooks::from_lookup(|name| {
            match name {
                "HYPER_SHELL_DEV" => Some("true"),
                "HYPER_SHELL_DEBUG" => Some("0"),
                "HYPER_SHELL_MODULES" => Some(""),
                "HYPER_SHELL_SETTINGS_PROGRAM" => Some(""),
                _ => None,
            }
            .map(str::to_owned)
        });
        assert!(!other.dev && !other.debug);
        assert_eq!(other.settings_program, None);
        // P2's stand-ins: set and not empty.
        let p2 = DevHooks::from_lookup(|name| {
            match name {
                "HYPER_SHELL_NMCLI" => Some("/opt/fake/nmcli"),
                "HYPER_SHELL_RFKILL" => Some(""),
                "HYPER_SHELL_DMS" => Some("/opt/fake/dms"),
                "XDG_RUNTIME_DIR" => Some("/run/user/1000"),
                _ => None,
            }
            .map(str::to_owned)
        });
        assert_eq!(p2.nmcli.as_deref(), Some("/opt/fake/nmcli"));
        assert_eq!(p2.rfkill, None);
        assert_eq!(p2.dms.as_deref(), Some("/opt/fake/dms"));
        assert_eq!(p2.runtime_dir, Some(PathBuf::from("/run/user/1000")));
        assert_eq!(other.modules, None);
        // P4's: the logind session and the libpam of the lock screen, set and not empty.
        let p4 = DevHooks::from_lookup(|name| {
            match name {
                "XDG_SESSION_ID" => Some("c7"),
                "HYPER_SHELL_LIBPAM" => Some("/opt/fake/libpam.so"),
                "HYPER_SHELL_PAM_DIR" => Some("/opt/fake/pam.d"),
                _ => None,
            }
            .map(str::to_owned)
        });
        assert_eq!(p4.session_id.as_deref(), Some("c7"));
        assert_eq!(p4.libpam, Some(PathBuf::from("/opt/fake/libpam.so")));
        assert_eq!(p4.pam_dir, Some(PathBuf::from("/opt/fake/pam.d")));
        assert_eq!(
            DevHooks::from_lookup(|name| (name == "XDG_SESSION_ID").then(String::new)).session_id,
            None
        );
        // P5's: the gamepads' fixture root, set and not empty.
        assert_eq!(
            DevHooks::from_lookup(|name| {
                (name == "HYPER_SHELL_GAMEPAD_ROOT").then(|| "/opt/fake/gamepads".to_owned())
            })
            .gamepad_root,
            Some(PathBuf::from("/opt/fake/gamepads"))
        );
        assert_eq!(
            DevHooks::from_lookup(|name| (name == "HYPER_SHELL_GAMEPAD_ROOT").then(String::new))
                .gamepad_root,
            None
        );
    }

    #[test]
    fn a_headless_context_has_every_singleton_without_backends() {
        let shell = ShellContext::headless(HeadlessOptions {
            screen_names: vec!["DP-1".into(), "HDMI-A-1".into()],
            displays: Some(r#"{"DP-1": {"diagonal": 14}}"#.into()),
            ..HeadlessOptions::default()
        });
        assert!(shell.app.is_none() && shell.ipc.is_none() && shell.screens.is_none());
        assert_eq!(shell.screen_names.get(), ["DP-1", "HDMI-A-1"]);
        assert!(shell.settings.ready.get());
        assert_eq!(shell.fonts.text.get(), "sans-serif");
        assert_eq!(shell.shell_state.focused_screen(), "DP-1");
        assert_eq!(
            shell.overrides.display("DP-1"),
            Some(serde_json::json!({"diagonal": 14}))
        );
        assert!(shell.services.toplevels.toplevels.get().is_empty());
        assert!(!shell.services.battery.is_laptop_battery.get());
        assert!(shell.ipc_handlers().is_empty());
        assert_eq!(shell.window_decoration.rounding.get(), -1.0);
        let not_ready = ShellContext::headless(HeadlessOptions {
            settings_ready: false,
            ..HeadlessOptions::default()
        });
        assert!(!not_ready.settings.ready.get());
        assert_eq!(not_ready.screen_names.get(), ["HEADLESS-1"]);
    }
}

#[cfg(test)]
mod catalogue_tests;
