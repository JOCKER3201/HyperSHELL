// hyper-shell, no QML counterpart: the names of the outputs the compositor reports (Hyprland's monitors through
// hypertk-svc-hyprland), for the pages whose rows are per output (docs/SETTINGS.md section 4.6).
//
// Owner: settings-pages-shell.

use std::cell::RefCell;

use hypertk::{Memo, Prop};
use hypertk_svc_hyprland::{Change, Hyprland, Subscription};

use crate::page::PageContext;

/// What the thread shares: the names now, and the connection that keeps them current.
struct Source {
    names: Prop<Vec<String>>,
    /// Keeps the connection and its subscription alive for the life of the thread.
    _connection: Option<(Hyprland, Subscription)>,
}

thread_local! {
    static SOURCE: RefCell<Option<Source>> = const { RefCell::new(None) };
}

/// The names of the outputs now, sorted.
fn names_of(hyprland: &Hyprland) -> Vec<String> {
    let mut names: Vec<String> = hyprland
        .monitors()
        .into_iter()
        .map(|monitor| monitor.name)
        .collect();
    names.sort();
    names.dedup();
    names
}

/// The outputs the compositor reports, sorted; empty without an application or a compositor (the rows then list
/// only the outputs their key already mentions). One connection per thread, made on first use.
pub(super) fn monitor_names(context: &PageContext) -> Memo<Vec<String>> {
    SOURCE.with(|cell| {
        let mut source = cell.borrow_mut();
        let source =
            source.get_or_insert_with(|| {
                let names: Prop<Vec<String>> = Prop::new(Vec::new());
                let connection = context.app.as_ref().and_then(|app| {
                    match Hyprland::connect(&app.event_loop()) {
                        Ok(hyprland) => {
                            names.set(names_of(&hyprland));
                            let subscription = {
                                let (names, hyprland) = (names.clone(), hyprland.clone());
                                hyprland.clone().subscribe(move |change| {
                                    if matches!(change, Change::Monitors) {
                                        let current = names_of(&hyprland);
                                        if current != names.get_untracked() {
                                            names.set(current);
                                        }
                                    }
                                })
                            };
                            Some((hyprland, subscription))
                        }
                        Err(error) => {
                            log::debug!("settings: no compositor to list the outputs: {error}");
                            None
                        }
                    }
                });
                Source {
                    names,
                    _connection: connection,
                }
            });
        source.names.read_only()
    })
}

/// Replaces the outputs the compositor reports (unit tests: there is no compositor).
#[cfg(test)]
pub(in crate::pages::shell) fn set_test_outputs(names: &[&str]) {
    SOURCE.with(|cell| {
        let mut source = cell.borrow_mut();
        let source = source.get_or_insert_with(|| Source {
            names: Prop::new(Vec::new()),
            _connection: None,
        });
        source
            .names
            .set(names.iter().map(|name| (*name).to_owned()).collect());
    });
}
