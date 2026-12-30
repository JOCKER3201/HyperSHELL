// hyper-shell, no QML counterpart: the settings application (docs/SETTINGS.md sections 1 and 12): its own App and
// window, its own theme, fonts and clock, the services of the session's environment, and its IPC server, which makes
// it a single instance: a second start forwards its target and search to the running one and exits.
//
// Owner: settings-core.

//! [`run`]: the `hyper-settings` program's application.

pub mod fonts;
pub mod theme;

use std::cell::RefCell;
use std::process::ExitCode;
use std::rc::Rc;
use std::time::Duration;

use hypertk::app::AppOptions;
use hypertk::{App, IpcServer, IpcValue, Memo, Prop, Timer};

use crate::host::{Host, LocalDateTime};
use crate::service::{self, OpenError, SettingsService};
use crate::services::ServiceConfig;
use crate::session::session_icon_theme;

/// The application's IPC name (its socket `$XDG_RUNTIME_DIR/hypertk-ipc/hyper-settings.sock`): the shell's
/// `settings` target and a second `hyper-settings` reach the running instance through it.
pub const APP_IPC_NAME: &str = "hyper-settings";

/// Opens the settings window on `target` (`None`: the first category) with `search` in the search field, raised with
/// the activation `token` when given; runs until the window closes. When another instance answers on
/// [`APP_IPC_NAME`], forwards to it instead ([`forward`]).
pub fn run(target: Option<String>, search: Option<String>, token: Option<String>) -> ExitCode {
    if hypertk::core::log::init().is_err() {
        // A logger was installed already: nothing to do.
    }
    if let Some(code) = forward(target.as_deref(), search.as_deref(), token.as_deref()) {
        return code;
    }
    let app = match App::new(AppOptions {
        app_id: crate::APP_ID.to_owned(),
        ..AppOptions::default()
    }) {
        Ok(app) => app,
        Err(error) => {
            eprintln!(
                "hyper-settings: the application could not start (Wayland connection): {error}"
            );
            return ExitCode::FAILURE;
        }
    };
    if let Some(theme) = session_icon_theme(&app) {
        app.set_icon_theme(&theme);
    }
    let server = match IpcServer::bind(APP_IPC_NAME) {
        Ok(server) => Some(server),
        Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => {
            // Another instance started meanwhile.
            return forward(target.as_deref(), search.as_deref(), token.as_deref()).unwrap_or_else(
                || {
                    eprintln!(
                        "hyper-settings: another instance holds the IPC socket but does not answer"
                    );
                    ExitCode::FAILURE
                },
            );
        }
        Err(error) => {
            log::warn!(
                "settings: no IPC socket ({error}); the shell and a second start cannot reach this window"
            );
            None
        }
    };
    let store = service::store_for(Some(&app));
    let theme = theme::live(&store, Some(&app.event_loop()));
    let (clock, _clock_timer) = minute_clock();
    let host = Host {
        app: Some(app.clone()),
        theme: theme.source(),
        fonts: fonts::load(&app),
        clock,
        services: ServiceConfig::from_env(),
        dev: std::env::var("HYPER_SHELL_DEV").is_ok_and(|value| value == "1"),
    };
    let service = SettingsService::start_with_store(host, store);
    let _ipc = server.as_ref().map(|server| service.register_ipc(server));
    {
        let app = app.clone();
        service.closed().connect(move |()| app.quit(0)).detach();
    }
    match service.open(target.as_deref(), token.as_deref()) {
        Ok(()) => {}
        Err(OpenError::UnknownTarget(target)) => {
            // The window opened at the start and its snackbar says so.
            log::warn!("settings: no page or key {target}");
        }
        Err(error @ OpenError::Window(_)) => {
            log::error!("settings: {error}");
            eprintln!("hyper-settings: {error}");
            service.shutdown();
            return ExitCode::FAILURE;
        }
    }
    if let Some(text) = search.as_deref() {
        service.search(text);
    }
    let result = app.run();
    service.shutdown();
    drop(theme);
    match result {
        Ok(_) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("hyper-settings: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Forwards to the running instance: `settings openWithToken(TARGET, TOKEN)`, then `settings search(TEXT)` when
/// given; `None` when no instance listens on [`APP_IPC_NAME`]'s socket (none, a stale socket, or no usable socket
/// path). Its refusal (an unknown target) or a later I/O error is printed on stderr with exit 1; the search is not
/// sent after a refusal.
pub fn forward(
    target: Option<&str>,
    search: Option<&str>,
    token: Option<&str>,
) -> Option<ExitCode> {
    let args = [
        target.unwrap_or_default().to_owned(),
        token.unwrap_or_default().to_owned(),
    ];
    match hypertk::ipc::call(APP_IPC_NAME, crate::IPC_TARGET, "openWithToken", &args) {
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound
                    | std::io::ErrorKind::ConnectionRefused
                    | std::io::ErrorKind::InvalidInput
            ) =>
        {
            // No socket (or no usable socket path): nobody to forward to.
            return None;
        }
        result => {
            if let Err(message) = answer_of(result) {
                eprintln!("hyper-settings: {message}");
                return Some(ExitCode::FAILURE);
            }
        }
    }
    if let Some(text) = search {
        let result = hypertk::ipc::call(
            APP_IPC_NAME,
            crate::IPC_TARGET,
            "search",
            &[text.to_owned()],
        );
        if let Err(message) = answer_of(result) {
            eprintln!("hyper-settings: {message}");
            return Some(ExitCode::FAILURE);
        }
    }
    Some(ExitCode::SUCCESS)
}

/// A call's outcome; `Err` with the sentence to print.
fn answer_of(result: std::io::Result<Result<IpcValue, String>>) -> Result<(), String> {
    match result {
        Err(error) => Err(format!(
            "the running settings application does not answer: {error}"
        )),
        Ok(Err(message)) => Err(message),
        Ok(Ok(IpcValue::String(answer))) if !answer.is_empty() => Err(answer),
        Ok(Ok(_)) => Ok(()),
    }
}

/// The local time now, as the Date and time page shows it.
fn local_now() -> LocalDateTime {
    let now = hyper_shell_logic::core::local_time::now();
    LocalDateTime {
        year: now.year,
        month: now.month,
        day: now.day,
        weekday: now.weekday,
        hour: now.hour,
        minute: now.minute,
    }
}

/// The time until the next minute starts (at least a second).
fn until_next_minute() -> Duration {
    let second = hyper_shell_logic::core::local_time::now().second.min(59);
    Duration::from_secs(u64::from(60 - second).max(1))
}

/// The clock: the local time, updated at the start of every minute by the returned timer.
fn minute_clock() -> (Memo<LocalDateTime>, Timer) {
    let time = Prop::new(local_now());
    let timer = Timer::with_interval(until_next_minute());
    let weak_timer: Rc<RefCell<Option<Timer>>> = Rc::default();
    {
        let (time, weak_timer) = (time.clone(), weak_timer.clone());
        timer
            .triggered
            .connect(move |()| {
                time.set(local_now());
                if let Some(timer) = weak_timer.borrow().as_ref() {
                    timer.interval.set(until_next_minute());
                    timer.restart();
                }
            })
            .detach();
    }
    *weak_timer.borrow_mut() = Some(timer.clone());
    timer.start();
    (time.read_only(), timer)
}
