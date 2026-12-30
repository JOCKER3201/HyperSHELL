// hyper-shell, no QML counterpart: HyperDE's settings from the shell (docs/SETTINGS.md section 3.3). The settings are
// an application of their own (the `hyper-settings` program, a Wayland client of HyperWM with its own window and
// services); the shell opens, raises, toggles and closes it through the application's IPC, or starts the program when
// no instance answers. The shell runs on HyperWM's thread, so it never waits for the application: requests are sent
// without blocking (embedded/ipc_async.rs) and answered '' once sent. The module `Settings` registers the shell's IPC
// target `settings` and keeps the session's housekeeping running (hyper-settings' housekeeping of the trash and the
// temporary files, with the privacy keys of hyper-shell.lua) and follows the session's icon theme
// (`appearance.icon_theme` of hyper-shell.lua).
//
// Owner: settings-core (the hook of docs/SETTINGS.md section 3.3).

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use hyper_settings::app::APP_IPC_NAME;
use hyper_settings::pages::system::housekeeping::{self, Policy, Schedule};
use hyper_settings::services::ServiceConfig;
use hypertk::core::EventLoop;
use hypertk::settings::LuaSettings;
use hypertk::{App, IpcHandler, IpcServer, IpcType, IpcValue, Setting, Subscription};
use hypertk_luaconf::value::{KeyPath, Value};
use hypertk_svc_desktop::{Process, ProcessBuilder, StdioMode};

use crate::context::{Shell, ShellContext};
use crate::shell::Module;

/// The settings application's program name: looked up next to the shell's own executable, then in `PATH`.
pub const PROGRAM: &str = "hyper-settings";

/// The way to the settings application (one per shell: `ShellContext::settings_app`).
pub struct SettingsLauncher {
    /// The loop the started program is reaped on; `None`: a headless context, which only records requests.
    event_loop: Option<EventLoop>,
    /// A stand-in program (`HYPER_SHELL_SETTINGS_PROGRAM`); `None`: [`PROGRAM`] next to the executable, else in
    /// `PATH`.
    program: Option<PathBuf>,
    /// The application's IPC socket (`None` without `XDG_RUNTIME_DIR`).
    socket: Option<PathBuf>,
    /// What a headless launcher was asked: `open TARGET`, `toggle`, `close`.
    requests: RefCell<Vec<String>>,
}

/// The name `ShellContext` knows the launcher by.
pub type SettingsApp = SettingsLauncher;

impl SettingsLauncher {
    /// The launcher of a shell: headless (recording) without an App; the program from the dev hook
    /// (`DevHooks::settings_program`, `HYPER_SHELL_SETTINGS_PROGRAM`), else the default; the socket of the
    /// application's IPC name.
    pub fn new(shell: &ShellContext) -> Rc<SettingsLauncher> {
        SettingsLauncher::with(
            shell.app.as_ref().map(App::event_loop),
            shell.hooks.settings_program.clone(),
            hypertk::ipc::socket_path(APP_IPC_NAME),
        )
    }

    /// A launcher on an event loop (`None`: headless), with a program override and the application's socket.
    pub fn with(
        event_loop: Option<EventLoop>,
        program: Option<PathBuf>,
        socket: Option<PathBuf>,
    ) -> Rc<SettingsLauncher> {
        Rc::new(SettingsLauncher {
            event_loop,
            program,
            socket,
            requests: RefCell::new(Vec::new()),
        })
    }

    /// Opens the settings on `target` (`None` or `""`: the current page), raised with the caller's activation `token`
    /// when given: sent to the running application, else by starting the program. `Err` with the sentence the IPC
    /// answers when the program cannot be started. An unknown target is the application's to show.
    pub fn open(&self, target: Option<&str>, token: Option<&str>) -> Result<(), String> {
        let target = target.unwrap_or_default();
        let token = token.unwrap_or_default();
        if self.event_loop.is_none() {
            self.requests.borrow_mut().push(format!("open {target}"));
            return Ok(());
        }
        if self.send("openWithToken", &[target.to_owned(), token.to_owned()]) {
            return Ok(());
        }
        let args: Vec<&str> = if target.is_empty() {
            Vec::new()
        } else {
            vec![target]
        };
        self.start(&args, token)
    }

    /// Closes the settings when open, else opens them at the current page.
    pub fn toggle(&self) -> Result<(), String> {
        if self.event_loop.is_none() {
            self.requests.borrow_mut().push("toggle".to_owned());
            return Ok(());
        }
        if self.send("toggle", &[]) {
            return Ok(());
        }
        // No instance runs: the toggle opens.
        self.start(&[], "")
    }

    /// Closes the settings (nothing when no instance runs).
    pub fn close(&self) {
        if self.event_loop.is_none() {
            self.requests.borrow_mut().push("close".to_owned());
            return;
        }
        self.send("close", &[]);
    }

    /// The requests a headless launcher got since the last call (the unit tests of the button and the IPC).
    #[allow(dead_code, reason = "headless contexts serve the unit tests")]
    pub fn requests(&self) -> Vec<String> {
        std::mem::take(&mut *self.requests.borrow_mut())
    }

    /// Sends `settings FUNCTION ARGS` to the running application without waiting; false when no instance takes it.
    /// Its answer is logged when it is an error or a refusal.
    fn send(&self, function: &'static str, args: &[String]) -> bool {
        let Some(socket) = &self.socket else {
            return false;
        };
        let sent = crate::embedded::ipc_async::send(
            socket,
            hyper_settings::IPC_TARGET,
            function,
            args,
            move |answer| match answer {
                Ok(serde_json::Value::String(refusal)) if !refusal.is_empty() => {
                    log::warn!("settings {function}: {refusal}");
                }
                Ok(_) => {}
                Err(message) => log::warn!("settings {function}: {message}"),
            },
        );
        match sent {
            Ok(()) => true,
            Err(error) => {
                log::debug!(
                    "settings: no instance answers on {} ({error})",
                    socket.display()
                );
                false
            }
        }
    }

    /// The program to start: the override, else [`PROGRAM`] next to the running executable when it is there (the
    /// installed layout and a build's target directory), else [`PROGRAM`] through `PATH`.
    pub fn program(&self) -> PathBuf {
        if let Some(program) = &self.program {
            return program.clone();
        }
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|dir| dir.join(PROGRAM)))
            .filter(|path| path.is_file())
            .unwrap_or_else(|| PathBuf::from(PROGRAM))
    }

    /// Starts the program with `args` in a new session, the caller's activation token as `XDG_ACTIVATION_TOKEN` and
    /// `DESKTOP_STARTUP_ID` (none: both removed), stdin on `/dev/null`, its output into the shell's (the session's
    /// log). The child outlives the request and is reaped on the loop.
    fn start(&self, args: &[&str], token: &str) -> Result<(), String> {
        let Some(event_loop) = &self.event_loop else {
            return Ok(());
        };
        let program = self.program();
        let result = spawn(event_loop, &program, args, token);
        result.map_err(|error| {
            let sentence = format!("the settings application could not be started: {error}");
            log::warn!("{sentence} ({})", program.display());
            sentence
        })
    }
}

/// Starts `program args` detached (see [`SettingsLauncher::start`]).
fn spawn(
    event_loop: &EventLoop,
    program: &Path,
    args: &[&str],
    token: &str,
) -> std::io::Result<()> {
    let mut argv: Vec<std::ffi::OsString> = vec![program.as_os_str().to_owned()];
    argv.extend(args.iter().map(std::ffi::OsString::from));
    let mut builder = ProcessBuilder::new(argv);
    builder.new_session = true;
    builder.stdin = StdioMode::Null;
    builder.stdout = StdioMode::Inherit;
    builder.stderr = StdioMode::Inherit;
    for variable in ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"] {
        if token.is_empty() {
            builder.env_remove.push(variable.into());
        } else {
            builder.env.push((variable.into(), token.into()));
        }
    }
    Process::spawn(event_loop, builder).map(Process::detach)
}

/// The key of the session's icon theme.
pub const ICON_THEME_KEY: &str = hyper_shell_logic::catalogue::names::ICON_THEME;
/// The housekeeping's keys (docs/SETTINGS.md section 5.13): remove old trash items, remove old temporary files, and
/// their age in days.
pub const HOUSEKEEPING_KEYS: [&str; 3] = [
    "privacy.remove_old_trash_files",
    "privacy.remove_old_temp_files",
    "privacy.old_files_age",
];

/// The module `Settings`: the shell's IPC target `settings`, the session's housekeeping and the session's icon theme,
/// from the shell's start.
pub struct SettingsModule {
    /// The launcher the IPC target holds weakly.
    _launcher: Rc<SettingsLauncher>,
    /// The IPC target `settings` (registered while the module lives; `None` without an IPC server).
    _ipc: Option<IpcHandler>,
    /// The housekeeping's timer (`None` headless).
    housekeeping: RefCell<Option<housekeeping::Running>>,
    /// The binding of `appearance.icon_theme` and what applies it (`None` headless).
    _icon_theme: Option<(Setting<String>, Subscription)>,
}

impl SettingsModule {
    /// Registers the IPC target on the shell's server, starts the housekeeping on the shell's loop and follows the
    /// session's icon theme.
    pub fn new(shell: &Shell) -> Result<Rc<SettingsModule>, hypertk::Error> {
        let launcher = shell.settings_app();
        let ipc = shell
            .ipc
            .as_ref()
            .map(|server| register_ipc(&launcher, server));
        let source = shell.settings.source();
        let housekeeping = shell
            .app
            .as_ref()
            .and_then(|app| start_housekeeping(app, source));
        let icon_theme = shell
            .app
            .as_ref()
            .zip(source)
            .and_then(|(app, source)| follow_icon_theme(app, source));
        Ok(Rc::new(SettingsModule {
            _launcher: launcher,
            _ipc: ipc,
            housekeeping: RefCell::new(housekeeping),
            _icon_theme: icon_theme,
        }))
    }
}

impl Module for SettingsModule {
    fn close(&self) {
        self.housekeeping.borrow_mut().take();
    }
}

/// The housekeeping's policy now, from the three keys of `source` (in memory: the built-in defaults, nothing to do).
pub fn housekeeping_policy(source: Option<&LuaSettings>) -> Policy {
    let read = |key: &str| source.and_then(|source| source.get(&KeyPath::parse_dotted(key)).ok());
    let flag = |key: &str| matches!(read(key), Some(Value::Bool(true)));
    let age_days = match read(HOUSEKEEPING_KEYS[2]) {
        Some(Value::Int(days)) => u32::try_from(days).unwrap_or(housekeeping::DEFAULT_AGE_DAYS),
        _ => housekeeping::DEFAULT_AGE_DAYS,
    };
    Policy {
        trash: flag(HOUSEKEEPING_KEYS[0]),
        temp: flag(HOUSEKEEPING_KEYS[1]),
        age_days: age_days.max(1),
    }
}

/// Starts hyper-settings' housekeeping on the app's loop, its policy read from `source` at each run; `None` when it
/// cannot start.
fn start_housekeeping(app: &App, source: Option<&LuaSettings>) -> Option<housekeeping::Running> {
    let config = ServiceConfig::from_env();
    let source = source.cloned();
    housekeeping::start_with(
        &app.event_loop(),
        Schedule::default(),
        Rc::new(move || housekeeping_policy(source.as_ref())),
        config.data_home.as_deref().map(housekeeping::trash_dir),
        config.tmp_dir,
    )
}

/// Applies `appearance.icon_theme` whenever it changes (the shell's start applied it once, `apply_icon_theme`).
fn follow_icon_theme(app: &App, source: &LuaSettings) -> Option<(Setting<String>, Subscription)> {
    let setting = match crate::core::settings::bind_key::<String>(source, ICON_THEME_KEY) {
        Ok(setting) => setting,
        Err(error) => {
            log::info!("settings: the session's icon theme is not followed: {error}");
            return None;
        }
    };
    let app = app.clone();
    let subscription = setting.prop().on_change(move |theme: &String| {
        if !theme.is_empty() {
            app.set_icon_theme(theme);
        }
    });
    Some((setting, subscription))
}

/// Applies the session's icon theme (`appearance.icon_theme` of `source`, when not empty) to `app`.
pub fn apply_icon_theme(app: &App, source: Option<&LuaSettings>) {
    let theme = source.and_then(|source| source.get(&KeyPath::parse_dotted(ICON_THEME_KEY)).ok());
    if let Some(Value::Str(theme)) = theme
        && !theme.is_empty()
    {
        app.set_icon_theme(&theme);
    }
}

/// The shell's IPC target `settings` (docs/SETTINGS.md section 12.1): `open`, `openWithToken`, `toggle` and `close`
/// of the settings application, answered once sent: `open` answers '' (or why the program could not be started); the
/// application shows an unknown target itself. The page queries are the application's own IPC
/// (`hyper-settings ipc settings ...`).
fn register_ipc(launcher: &Rc<SettingsLauncher>, server: &IpcServer) -> IpcHandler {
    let handler = IpcHandler::new(server, hyper_settings::IPC_TARGET);
    let s = IpcType::String;
    let text = |args: &[IpcValue], index: usize| -> Option<String> {
        match args.get(index) {
            Some(IpcValue::String(text)) if !text.is_empty() => Some(text.clone()),
            _ => None,
        }
    };
    let answer = |result: Result<(), String>| IpcValue::String(result.err().unwrap_or_default());
    {
        let weak = Rc::downgrade(launcher);
        handler.function("open", &[("target", s)], s, move |args| {
            weak.upgrade().map_or(IpcValue::Void, |launcher| {
                answer(launcher.open(text(args, 0).as_deref(), None))
            })
        });
    }
    {
        let weak = Rc::downgrade(launcher);
        handler.function(
            "openWithToken",
            &[("target", s), ("token", s)],
            s,
            move |args| {
                weak.upgrade().map_or(IpcValue::Void, |launcher| {
                    answer(launcher.open(text(args, 0).as_deref(), text(args, 1).as_deref()))
                })
            },
        );
    }
    {
        let weak = Rc::downgrade(launcher);
        handler.function("toggle", &[], IpcType::Void, move |_| {
            if let Some(launcher) = weak.upgrade()
                && let Err(error) = launcher.toggle()
            {
                log::warn!("settings toggle: {error}");
            }
            IpcValue::Void
        });
    }
    {
        let weak = Rc::downgrade(launcher);
        handler.function("close", &[], IpcType::Void, move |_| {
            if let Some(launcher) = weak.upgrade() {
                launcher.close();
            }
            IpcValue::Void
        });
    }
    handler
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    use std::time::{Duration, Instant};

    use super::*;

    /// Runs the loop until `done` or 10 s.
    fn wait(event_loop: &EventLoop, done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() && Instant::now() < deadline {
            event_loop
                .dispatch(Some(Duration::from_millis(10)))
                .expect("the loop dispatches");
        }
    }

    /// A stand-in program in `dir` that writes its arguments and its activation token into `out`.
    fn stand_in(dir: &Path, out: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let script = dir.join("stand-in");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" \"${{XDG_ACTIVATION_TOKEN:-none}}\" > '{}.tmp'\nmv '{}.tmp' '{}'\n",
                out.display(),
                out.display(),
                out.display()
            ),
        )
        .expect("the stand-in");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
            .expect("executable");
        script
    }

    #[test]
    fn the_ipc_target_lists_its_four_functions() {
        let _event_loop = EventLoop::new().expect("an event loop");
        let dir = hypertk::core::testing::ShortTempDir::new("hsset").expect("a short directory");
        let server = IpcServer::bind_at(&dir.path().join("ipc.sock")).expect("a private server");
        let launcher = SettingsLauncher::with(None, None, None);
        let _handler = register_ipc(&launcher, &server);
        let targets = server.targets();
        let settings = targets
            .iter()
            .find(|target| target.target == hyper_settings::IPC_TARGET)
            .expect("the settings target");
        let names: Vec<&str> = settings
            .functions
            .iter()
            .map(|function| function.name.as_str())
            .collect();
        assert_eq!(names, ["open", "openWithToken", "toggle", "close"]);
    }

    #[test]
    fn without_an_instance_the_program_is_started_with_the_target_and_the_token() {
        let event_loop = EventLoop::new().expect("an event loop");
        let dir = hypertk::core::testing::ShortTempDir::new("hssst").expect("a short directory");
        let out = dir.path().join("out");
        let program = stand_in(dir.path(), &out);
        let launcher = SettingsLauncher::with(
            Some(event_loop.clone()),
            Some(program),
            Some(dir.path().join("no-instance.sock")),
        );
        assert_eq!(launcher.open(Some("network/wifi"), Some("token-1")), Ok(()));
        wait(&event_loop, || out.exists());
        assert_eq!(
            std::fs::read_to_string(&out).expect("the stand-in ran"),
            "network/wifi\ntoken-1\n"
        );
        // The toggle opens too, at the current page and without a token.
        std::fs::remove_file(&out).expect("removed");
        assert_eq!(launcher.toggle(), Ok(()));
        wait(&event_loop, || out.exists());
        assert_eq!(
            std::fs::read_to_string(&out).expect("the stand-in ran"),
            "\nnone\n"
        );
        assert!(launcher.requests().is_empty());
    }

    #[test]
    fn a_program_that_cannot_start_is_the_answer() {
        let event_loop = EventLoop::new().expect("an event loop");
        let dir = hypertk::core::testing::ShortTempDir::new("hssnp").expect("a short directory");
        let launcher = SettingsLauncher::with(
            Some(event_loop),
            Some(dir.path().join("no-such-program")),
            None,
        );
        let error = launcher.open(None, None).expect_err("not started");
        assert!(
            error.starts_with("the settings application could not be started: "),
            "{error}"
        );
    }

    #[test]
    fn with_an_instance_the_request_is_forwarded_and_nothing_is_started() {
        let event_loop = EventLoop::new().expect("an event loop");
        let dir = hypertk::core::testing::ShortTempDir::new("hssfw").expect("a short directory");
        let socket = dir.path().join("hyper-settings.sock");
        let listener = UnixListener::bind(&socket).expect("the fake instance");
        let out = dir.path().join("out");
        let launcher = SettingsLauncher::with(
            Some(event_loop.clone()),
            Some(stand_in(dir.path(), &out)),
            Some(socket),
        );
        let mut requests = Vec::new();
        for result in [
            launcher.open(Some("display"), Some("token-2")),
            launcher.toggle(),
            {
                launcher.close();
                Ok(())
            },
        ] {
            assert_eq!(result, Ok(()));
            let (stream, _) = listener.accept().expect("the request's connection");
            let mut line = String::new();
            BufReader::new(&stream)
                .read_line(&mut line)
                .expect("the request");
            requests.push(serde_json::from_str::<serde_json::Value>(&line).expect("JSON"));
            let mut stream = stream;
            writeln!(stream, "{{\"ok\":\"\"}}").expect("the answer");
        }
        let call = |function: &str, args: &[&str]| {
            serde_json::json!({
                "call": { "target": "settings", "function": function, "args": args }
            })
        };
        assert_eq!(
            requests,
            [
                call("openWithToken", &["display", "token-2"]),
                call("toggle", &[]),
                call("close", &[]),
            ]
        );
        wait(&event_loop, || !crate::embedded::ipc_async::pending());
        std::thread::sleep(Duration::from_millis(200));
        assert!(!out.exists(), "nothing was started");
    }

    #[test]
    fn a_headless_context_records_the_requests() {
        let shell =
            crate::context::ShellContext::headless(crate::context::HeadlessOptions::default());
        let module = SettingsModule::new(&shell).expect("the module starts");
        let launcher = shell.settings_app();
        assert_eq!(launcher.open(Some("network"), None), Ok(()));
        assert_eq!(launcher.open(None, Some("token")), Ok(()));
        assert_eq!(launcher.toggle(), Ok(()));
        launcher.close();
        assert_eq!(
            launcher.requests(),
            ["open network", "open ", "toggle", "close"]
        );
        module.close();
    }

    #[test]
    fn the_housekeeping_policy_comes_from_the_privacy_keys() {
        use crate::core::settings::testing::LuaFixture;

        // Without settings files, and with files that set nothing: GNOME's defaults, both switches off, 30 days.
        let idle = Policy {
            trash: false,
            temp: false,
            age_days: housekeeping::DEFAULT_AGE_DAYS,
        };
        assert_eq!(housekeeping_policy(None), idle);
        let fixture = LuaFixture::new("settings-app-housekeeping");
        assert_eq!(housekeeping_policy(Some(&fixture.source())), idle);
        // The keys of hyper-shell.lua (a module's too, which wins over the main file), read at each run.
        fixture.write(
            "hyper-shell.lua",
            "hypershell.config{ privacy = { remove_old_trash_files = true, old_files_age = 7 } }\n",
        );
        fixture.write(
            "hyper-shell.lua.d/10-privacy.lua",
            "hypershell.config{ privacy = { remove_old_temp_files = true, old_files_age = 90 } }\n",
        );
        let source = fixture.source();
        assert_eq!(
            housekeeping_policy(Some(&source)),
            Policy {
                trash: true,
                temp: true,
                age_days: 90,
            }
        );
        // An age of 0 days is one day, as the dconf task read it (the module no longer sets the age).
        fixture.write(
            "hyper-shell.lua.d/10-privacy.lua",
            "hypershell.config{ privacy = { remove_old_temp_files = true } }\n",
        );
        fixture.write(
            "hyper-shell.lua",
            "hypershell.config{ privacy = { remove_old_trash_files = true, old_files_age = 0 } }\n",
        );
        source.reload();
        assert_eq!(housekeeping_policy(Some(&source)).age_days, 1);
    }
}
