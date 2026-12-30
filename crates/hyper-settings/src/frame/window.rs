// Ported from DankMaterialShell (MIT):
//   quickshell/Modals/Settings/SettingsModal.qml (and DCommon/Widgets/DWindowHeader.qml)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: a HyperTK `ToplevelWindow` on the shell's App (app id `hyper-settings`, title "Settings", no client-side
// borders: the compositor's) instead of DMS's floating window; the page history, the compact mode and the read-only
// banner as DMS has them (frame/view.rs); the compositor's close request destroys the window (the library stays in
// the shell). Raising without an activation token focuses the window's client through the compositor.
//
// Owner: settings-core.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use hypertk::core::geom::Size;
use hypertk::{Signal, ToplevelOptions, ToplevelWindow};

use crate::frame::view::SettingsView;
use crate::page::PageContext;
use crate::page::PageSpec;
use crate::search::SearchIndex;
use crate::style;
use crate::theme::Surface;

/// The open settings window (docs/SETTINGS.md section 1).
pub struct SettingsWindow {
    context: Rc<PageContext>,
    toplevel: RefCell<Option<ToplevelWindow>>,
    view: RefCell<Option<SettingsView>>,
    closed: Signal<()>,
    is_closed: Cell<bool>,
    _subscriptions: RefCell<Vec<hypertk::Subscription>>,
}

impl SettingsWindow {
    /// Creates the window on the context's App with the shown pages and the search index, at `target` (a category,
    /// page or row id, a key path; `None`: the first category). An unknown target opens at the start and the snackbar
    /// says `No page or key TARGET`.
    pub fn open(
        context: Rc<PageContext>,
        pages: Vec<PageSpec>,
        index: SearchIndex,
        target: Option<&str>,
    ) -> Result<Rc<SettingsWindow>, hypertk::Error> {
        let Some(app) = context.app.clone() else {
            return Err(hypertk::Error::Io(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "no application to open the window on",
            )));
        };
        let dp = context.style.dp.get_untracked() as f32;
        let mut size = Size::new(
            (style::WINDOW_WIDTH * dp).round(),
            (style::WINDOW_HEIGHT * dp).round(),
        );
        let screen = context
            .compositor
            .monitors()
            .get_untracked()
            .into_iter()
            .find(|monitor| monitor.focused)
            .map(|monitor| {
                let scale = if monitor.scale > 0.0 {
                    monitor.scale
                } else {
                    1.0
                };
                let (w, h) = (
                    f64::from(monitor.width) / scale,
                    f64::from(monitor.height) / scale,
                );
                if monitor.transform & 1 == 1 {
                    (h, w)
                } else {
                    (w, h)
                }
            });
        if let Some((width, height)) = screen
            && width > 0.0
            && height > 0.0
        {
            size = Size::new(
                size.width.min((width * 0.9).floor() as f32),
                size.height.min((height * 0.9).floor() as f32),
            );
        }
        let min_size = Size::new(
            (style::WINDOW_MIN_WIDTH * dp).round().min(size.width),
            (style::WINDOW_MIN_HEIGHT * dp).round().min(size.height),
        );
        let toplevel = ToplevelWindow::new(
            &app,
            ToplevelOptions {
                title: "Settings".to_owned(),
                app_id: crate::APP_ID.to_owned(),
                size,
                min_size,
                max_size: Size::ZERO,
            },
        )?;
        {
            let dp = context.style.dp.clone();
            toplevel.dp().bind(move || dp.get() as f32);
        }
        {
            let surface = context.theme.surface(Surface::Window);
            toplevel.color().bind(move || surface.get());
        }
        let view = SettingsView::new(&toplevel.content_item(), context.clone(), pages, index);
        let window = Rc::new(SettingsWindow {
            context: context.clone(),
            toplevel: RefCell::new(Some(toplevel.clone())),
            view: RefCell::new(Some(view)),
            closed: Signal::new(),
            is_closed: Cell::new(false),
            _subscriptions: RefCell::new(Vec::new()),
        });
        {
            let weak = Rc::downgrade(&window);
            toplevel
                .close_requested()
                .connect(move |()| {
                    if let Some(window) = weak.upgrade() {
                        window.close();
                    }
                })
                .detach();
        }
        if let Some(target) = target {
            // An unknown target: the view's snackbar says so (frame/view.rs).
            let _ = window.show(target);
        }
        Ok(window)
    }

    /// Shows a target in the open window (pushes the current page on the history); `Err` with `no page or key
    /// TARGET` for an unknown one.
    pub fn show(&self, target: &str) -> Result<(), String> {
        match self.view.borrow().as_ref() {
            Some(view) => view.open_target(target),
            None => Err(format!("no page or key {target}")),
        }
    }

    /// Raises the window: with the activation token when given, else the compositor's focus dispatch of its client
    /// (docs/SETTINGS.md section 12.1).
    pub fn raise(&self, token: Option<&str>) {
        let Some(toplevel) = self.toplevel.borrow().clone() else {
            return;
        };
        if let (Some(token), Some(app)) = (
            token.filter(|token| !token.is_empty()),
            self.context.app.as_ref(),
        ) {
            app.activate_window(token, toplevel.window());
            return;
        }
        let Some(hyperwm) = self.context.services.hyperwm() else {
            return;
        };
        let pid = std::process::id() as i32;
        let client = hyperwm
            .clients()
            .into_iter()
            .find(|client| client.pid == pid && client.class == crate::APP_ID);
        match client {
            Some(client) => {
                // HyperWM's classic dispatcher: `dispatch focuswindow address:0x…`.
                hyperwm.dispatch_detached(&format!("focuswindow address:{}", client.address));
            }
            None => log::debug!("settings: the window's client is not known to the compositor yet"),
        }
    }

    /// Destroys the window.
    pub fn close(&self) {
        if self.is_closed.replace(true) {
            return;
        }
        let view = self.view.borrow_mut().take();
        drop(view);
        if let Some(toplevel) = self.toplevel.borrow_mut().take() {
            toplevel.close();
        }
        self.closed.emit(());
    }

    /// Emitted once the window is gone (closed by the compositor or by [`SettingsWindow::close`]).
    pub fn closed(&self) -> Signal<()> {
        self.closed.clone()
    }

    /// Puts text into the search field (`""` ends the search).
    pub fn search(&self, text: &str) {
        if let Some(view) = self.view.borrow().as_ref() {
            view.search(text);
        }
    }

    /// The current page id.
    pub fn current_page(&self) -> String {
        self.view
            .borrow()
            .as_ref()
            .map(SettingsView::current_page)
            .unwrap_or_default()
    }

    /// DMS's back (docs/SETTINGS.md section 12.1); false when nothing went back.
    pub fn back(&self) -> bool {
        self.view.borrow().as_ref().is_some_and(SettingsView::back)
    }

    /// The layout report (docs/SETTINGS.md section 12.3).
    pub fn layout_report(&self) -> String {
        self.view
            .borrow()
            .as_ref()
            .map(SettingsView::layout_report)
            .unwrap_or_default()
    }
}
