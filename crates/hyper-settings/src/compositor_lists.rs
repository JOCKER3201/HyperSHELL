// hyper-shell, no QML counterpart: HyperWM's lists (`lists.<name>`, docs/SETTINGS.md section 8.6): the entries of
// `hyperwm.monitor{...}`, `hyperwm.bind{...}` and the other list functions of `hyperwm.lua`. HyperWM reads every list
// itself and reloads when its files change; the settings only edit them. When the entries of two lists take effect
// follows HyperWM's loaders `load_exec` and `load_permission`.
//
// Owner: settings-core (the helper), extended by settings-desktop.

/// What the ids of HyperWM's lists start with.
pub const LISTS_DIR: &str = crate::data::hyperwm::LIST_PREFIX;

/// When the permission rules take effect: HyperWM reads them only when it starts.
pub const PERMISSIONS_SUMMARY: &str = "Which programs may do what, matched by their file. HyperWM reads these rules when it starts, so a change takes effect from the next start.";

/// When the startup commands run: each entry's `when` field decides (`start`, `reload`, `shutdown`).
pub const EXEC_SUMMARY: &str = "Programs HyperWM runs: \"start\" entries at its next start, \"reload\" entries at every reload (every change of a setting reloads), \"shutdown\" entries when it exits.";

/// HyperWM's lists the settings edit as lists (`lists.monitors` is the monitor rules of section 8.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    /// `lists.curves`.
    Curves,
    /// `lists.animations`.
    Animations,
    /// `lists.gestures`.
    Gestures,
    /// `lists.env`.
    Env,
    /// `lists.devices`.
    Devices,
    /// `lists.window_rules`.
    WindowRules,
    /// `lists.layer_rules`.
    LayerRules,
    /// `lists.workspace_rules`.
    WorkspaceRules,
    /// `lists.binds`.
    Binds,
    /// `lists.exec`.
    Exec,
    /// `lists.permissions`.
    Permissions,
}

impl List {
    /// Every list.
    pub const ALL: [List; 11] = [
        List::Curves,
        List::Animations,
        List::Gestures,
        List::Env,
        List::Devices,
        List::WindowRules,
        List::LayerRules,
        List::WorkspaceRules,
        List::Binds,
        List::Exec,
        List::Permissions,
    ];

    /// The list's Lua name (after [`LISTS_DIR`]).
    pub fn name(self) -> &'static str {
        match self {
            List::Curves => "curves",
            List::Animations => "animations",
            List::Gestures => "gestures",
            List::Env => "env",
            List::Devices => "devices",
            List::WindowRules => "window_rules",
            List::LayerRules => "layer_rules",
            List::WorkspaceRules => "workspace_rules",
            List::Binds => "binds",
            List::Exec => "exec",
            List::Permissions => "permissions",
        }
    }

    /// The list's id in the model.
    pub fn path(self) -> String {
        format!("{LISTS_DIR}{}", self.name())
    }

    /// The list of an id.
    pub fn of_path(path: &str) -> Option<List> {
        let name = path.strip_prefix(LISTS_DIR)?;
        List::ALL.into_iter().find(|list| list.name() == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_name_their_lists() {
        assert_eq!(List::of_path("lists.binds"), Some(List::Binds));
        assert_eq!(List::of_path("lists.window_rules"), Some(List::WindowRules));
        assert_eq!(List::of_path("lists.monitors"), None);
        assert_eq!(List::of_path("general.gaps_in"), None);
        for list in List::ALL {
            assert_eq!(List::of_path(&list.path()), Some(list));
        }
    }

    #[test]
    fn every_list_is_one_of_hyperwms() {
        // The model describes each list as `HyperWM list: …` (with `lists.monitors`, twelve).
        let model = crate::testing::model();
        for list in List::ALL {
            let info = model
                .key(&crate::data::KeyRef::owned(list.path()))
                .unwrap_or_else(|| panic!("{} in HyperWM's catalogue", list.path()));
            assert!(
                info.description.starts_with("HyperWM list:"),
                "{}: {:?}",
                list.path(),
                info.description
            );
        }
    }
}
