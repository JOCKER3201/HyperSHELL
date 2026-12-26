// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/DarkThemeTile.qml
// See LICENSES/Apache-2.0.txt.
//
// SystemUI's UiModeNightTile (qs/tiles/UiModeNightTile.java), "Dark theme": the shell's colours from the dark scheme.
// It changes only the shell's own setting, so the dry run lets it act (localEffect).
//
// Owner: p2-tiles-display.

use std::rc::Rc;

use crate::context::Shell;
use crate::shade::tiles::qs_tile_def::QsTileDef;

/// The DarkTheme tile: its `QsTileDef`, bound as DarkThemeTile.qml binds it (the registry's constructor).
pub fn new(shell: &Shell, key: &str) -> Rc<QsTileDef> {
    let def = QsTileDef::new(shell, key);
    let settings = shell.settings.clone();
    def.label.set("Dark theme".to_owned());
    {
        let settings = settings.clone();
        def.secondary.bind(move || {
            if settings.dark_mode.get() {
                "On"
            } else {
                "Off"
            }
            .to_owned()
        });
    }
    def.icon.set("contrast".to_owned());
    {
        let settings = settings.clone();
        def.active.bind(move || settings.dark_mode.get());
    }
    def.local_effect.set(true);
    def.set_toggle(move || settings.dark_mode.set(!settings.dark_mode.get_untracked()));
    def
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::night_light::testing::{headless_in, tile_state};

    #[test]
    fn states_and_the_toggle_even_in_a_dry_run() {
        let (shell, _dir) = headless_in("tile-dark", |hooks, _| hooks.dev_dryrun = true);
        let tile = new(&shell, "darkTheme");
        // The schema's default: dark.
        assert_eq!(
            tile_state(&tile),
            (
                "Dark theme".into(),
                "On".into(),
                "contrast".into(),
                true,
                true
            )
        );
        assert!(!tile.dry_run.get());
        tile.activate();
        assert!(!shell.settings.dark_mode.get());
        assert_eq!(
            tile_state(&tile),
            (
                "Dark theme".into(),
                "Off".into(),
                "contrast".into(),
                false,
                true
            )
        );
        tile.activate();
        assert!(shell.settings.dark_mode.get());
    }
}
