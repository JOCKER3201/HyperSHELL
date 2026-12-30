// hyper-shell, no QML counterpart: the settings window in DankMaterialShell's look (docs/SETTINGS.md section 6.1):
// the window, the sidebar, the content pane with its page header and transitions, hub pages, pages and rows, keyboard
// regions, and the overlay (dialogs, menus, the snackbar).
//
// Owner: settings-core.

pub mod metrics;
pub mod overlay;
pub mod page_view;
pub mod scrollbar;
pub mod view;
pub mod window;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_interaction;
#[cfg(test)]
mod tests_theme;
