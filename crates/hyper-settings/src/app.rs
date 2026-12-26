// hyper-shell, no QML counterpart: the application (docs/SETTINGS.md section 10): one instance per session, the
// services, the window, the IPC target.
//
// Owner: settings-core.

use std::io::{self, Write};
use std::process::ExitCode;
use std::rc::Rc;

use hypertk::ipc::{self, IpcValue};
use hypertk::{App, AppOptions, IpcHandler, IpcServer, IpcType, Prop, Subscription};

use crate::cli::OpenRequest;
use crate::fonts::{self, Fonts};
use crate::overlay::Overlay;
use crate::page::PageContext;
use crate::registry;
use crate::schema::SchemaModel;
use crate::search::SearchIndex;
use crate::store::Store;
use crate::style::Style;
use crate::theme::Theme;
use crate::window::SettingsWindow;

/// The window's app id (the desktop entry `hyper-settings.desktop`).
pub const APP_ID: &str = "hyper-settings";
/// The IPC name (`$XDG_RUNTIME_DIR/hypertk-ipc/hyper-settings.sock`) and target.
pub const IPC_NAME: &str = "hyper-settings";
pub const IPC_TARGET: &str = "settings";
/// With `1`, the IPC target also has `layout()` (section 10.2).
pub const DEV_VARIABLE: &str = "HYPER_SETTINGS_DEV";

/// Runs the application: forwards the request to a running instance (exit 0), else creates the App (accessibility
/// on), the model, store, theme, fonts, pages, index, window and IPC, opens the request and runs the loop.
/// A start failure (no Wayland, no Vulkan): `hyper-settings: <error>` on stderr, exit 1.
pub fn run(request: &OpenRequest) -> ExitCode {
    match forward_to_running(request) {
        Ok(true) => return ExitCode::SUCCESS,
        Ok(false) => {}
        Err(error) => log::warn!("settings: the running instance did not answer: {error}"),
    }
    match start(request) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("hyper-settings: {error}");
            ExitCode::FAILURE
        }
    }
}

/// The application's life after the single-instance check.
fn start(request: &OpenRequest) -> Result<ExitCode, String> {
    let app = App::new(AppOptions {
        app_id: APP_ID.to_owned(),
        ..AppOptions::default()
    })
    .map_err(|error| error.to_string())?;
    // The IPC server first: a race with another start forwards to the winner.
    let server = match IpcServer::bind(IPC_NAME) {
        Ok(server) => Some(server),
        Err(error) if error.kind() == io::ErrorKind::AddrInUse => {
            if forward_to_running(request).unwrap_or(false) {
                return Ok(ExitCode::SUCCESS);
            }
            log::warn!("settings: another instance holds the IPC socket and does not answer");
            None
        }
        Err(error) => {
            log::warn!("settings: no IPC: {error}");
            None
        }
    };
    let model = Rc::new(SchemaModel::from_env());
    let store = match Store::for_app(model.clone(), &app) {
        Ok(store) => store,
        Err(error) => {
            log::warn!("settings: dconf is not available: {error}");
            Store::in_memory(model.clone())
        }
    };
    let store = Rc::new(store);
    let theme = Theme::new(&store, Some(&app.event_loop()));
    let fonts = {
        let fonts = app.fonts();
        let mut fonts = fonts.borrow_mut();
        Fonts::load(&mut fonts, fonts::data_dir().as_deref())
    };
    let style = Style::new(Prop::new(1.0), fonts);
    let overlay = Overlay::new(theme.clone(), style.clone());
    let context = Rc::new(PageContext {
        store,
        theme,
        style,
        overlay,
        app: Some(app.clone()),
    });
    let pages = Rc::new(registry::shown_pages(&model));
    let index = Rc::new(SearchIndex::build(&pages, &model));
    let window =
        SettingsWindow::new(&app, context.clone(), pages, index).map_err(|e| e.to_string())?;
    let dev = std::env::var(DEV_VARIABLE).is_ok_and(|value| value == "1");
    let _ipc = server
        .as_ref()
        .map(|server| register_ipc(server, &window, dev));
    // The request opens once the window shows at its configured size (a row revealed earlier would move when the
    // compositor's size and the screen's density arrive).
    {
        let (weak, request, done) = (
            Rc::downgrade(&window),
            request.clone(),
            std::cell::Cell::new(false),
        );
        window
            .toplevel()
            .window()
            .on_frame(move |surface, _| {
                if !done.get()
                    && surface.mapped()
                    && let Some(window) = weak.upgrade()
                {
                    done.set(true);
                    open_request(&window, &request);
                }
            })
            .detach();
    }
    if let Some(token) = app
        .startup_activation_token()
        .filter(|token| !token.is_empty())
    {
        // The window is mapped on the first frames; activate it once it is.
        let (app, weak) = (app.clone(), Rc::downgrade(&window));
        let done = std::cell::Cell::new(false);
        window
            .toplevel()
            .window()
            .on_frame(move |surface, _| {
                if !done.get()
                    && surface.mapped()
                    && let Some(window) = weak.upgrade()
                {
                    done.set(true);
                    app.activate_window(&token, window.toplevel().window());
                }
            })
            .detach();
    }
    let code = app.run().map_err(|error| error.to_string())?;
    window.toplevel().close();
    Ok(if code == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(u8::try_from(code).unwrap_or(1))
    })
}

/// Opens a request in the window: the target (an unknown one in the snackbar) and the search.
fn open_request(window: &Rc<SettingsWindow>, request: &OpenRequest) {
    let view = window.view();
    if let Some(target) = &request.target
        && view.open_target(target).is_err()
    {
        let overlay = view_overlay(window);
        overlay.snackbar(&format!("No page or key {target}"));
    }
    if let Some(text) = &request.search {
        view.search(text);
    }
}

/// The window's overlay.
fn view_overlay(window: &Rc<SettingsWindow>) -> Rc<Overlay> {
    window.context().overlay.clone()
}

/// Sends the request to a running instance (`activate` with `$XDG_ACTIVATION_TOKEN` when set, then `open` and/or
/// `search`); `Ok(true)` when one answered, `Ok(false)` when none runs.
pub fn forward_to_running(request: &OpenRequest) -> io::Result<bool> {
    let token = std::env::var("XDG_ACTIVATION_TOKEN").unwrap_or_default();
    match ipc::call(IPC_NAME, IPC_TARGET, "activate", &[token]) {
        Ok(Ok(_)) => {}
        Ok(Err(message)) => return Err(io::Error::other(message)),
        Err(error) => {
            return match error.kind() {
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => Ok(false),
                _ => Err(error),
            };
        }
    }
    if let Some(target) = &request.target {
        match ipc::call(IPC_NAME, IPC_TARGET, "open", std::slice::from_ref(target))? {
            Ok(IpcValue::String(answer)) if !answer.is_empty() => {
                eprintln!("hyper-settings: {answer}")
            }
            Ok(_) => {}
            Err(message) => return Err(io::Error::other(message)),
        }
    }
    if let Some(text) = &request.search
        && let Err(message) = ipc::call(IPC_NAME, IPC_TARGET, "search", std::slice::from_ref(text))?
    {
        return Err(io::Error::other(message));
    }
    Ok(true)
}

/// Registers the `settings` target (section 10.1; `layout` only when `dev`); dropped with the subscription.
pub fn register_ipc(server: &IpcServer, window: &Rc<SettingsWindow>, dev: bool) -> Subscription {
    let handler = IpcHandler::new(server, IPC_TARGET);
    let weak = Rc::downgrade(window);
    let text = |args: &[IpcValue]| match args.first() {
        Some(IpcValue::String(text)) => text.clone(),
        _ => String::new(),
    };
    {
        let weak = weak.clone();
        handler.function(
            "open",
            &[("target", IpcType::String)],
            IpcType::String,
            move |args| {
                let Some(window) = weak.upgrade() else {
                    return IpcValue::String(String::new());
                };
                match window.view().open_target(&text(args)) {
                    Ok(()) => IpcValue::String(String::new()),
                    Err(message) => IpcValue::String(message),
                }
            },
        );
    }
    {
        let weak = weak.clone();
        handler.function(
            "search",
            &[("text", IpcType::String)],
            IpcType::Void,
            move |args| {
                if let Some(window) = weak.upgrade() {
                    window.view().search(&text(args));
                }
                IpcValue::Void
            },
        );
    }
    {
        let weak = weak.clone();
        handler.function(
            "activate",
            &[("token", IpcType::String)],
            IpcType::Void,
            move |args| {
                let token = text(args);
                if !token.is_empty()
                    && let Some(window) = weak.upgrade()
                    && let Some(app) = window.context().app.clone()
                {
                    app.activate_window(&token, window.toplevel().window());
                }
                IpcValue::Void
            },
        );
    }
    {
        let weak = weak.clone();
        handler.function("current", &[], IpcType::String, move |_| {
            IpcValue::String(
                weak.upgrade()
                    .map(|w| w.view().current_page())
                    .unwrap_or_default(),
            )
        });
    }
    {
        let weak = weak.clone();
        handler.function("back", &[], IpcType::Bool, move |_| {
            IpcValue::Bool(weak.upgrade().is_some_and(|w| w.view().back()))
        });
    }
    if dev {
        handler.function("layout", &[], IpcType::String, move |_| {
            IpcValue::String(
                weak.upgrade()
                    .map(|w| w.view().layout_report())
                    .unwrap_or_default(),
            )
        });
    }
    handler.into_subscription()
}

/// `--pages`: the id and title of every page shown with the installed schemas (`id<TAB>title` lines), no window.
pub fn list_pages() -> ExitCode {
    let model = SchemaModel::from_env();
    let mut out = String::new();
    for page in registry::shown_pages(&model) {
        out.push_str(page.id);
        out.push('\t');
        out.push_str(page.title);
        out.push('\n');
    }
    let mut stdout = std::io::stdout().lock();
    match stdout
        .write_all(out.as_bytes())
        .and_then(|()| stdout.flush())
    {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("hyper-settings: {error}");
            ExitCode::FAILURE
        }
    }
}
