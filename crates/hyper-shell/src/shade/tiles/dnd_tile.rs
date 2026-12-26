// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/DndTile.qml
// See LICENSES/Apache-2.0.txt.
//
// SystemUI's Do Not Disturb tile (qs/tiles/ModesDndTile.kt): notifications arrive without popping up. It changes only
// the shell's own setting, so the dry run lets it act (localEffect).
//
// Owner: p2-tiles-display.

use std::rc::Rc;

use crate::context::Shell;
use crate::shade::tiles::qs_tile_def::QsTileDef;

/// The Dnd tile: its `QsTileDef`, bound as DndTile.qml binds it (the registry's constructor).
pub fn new(shell: &Shell, key: &str) -> Rc<QsTileDef> {
    let def = QsTileDef::new(shell, key);
    let settings = shell.settings.clone();
    def.label.set("Do Not Disturb".to_owned());
    {
        let settings = settings.clone();
        def.secondary.bind(move || {
            if settings.do_not_disturb.get() {
                "On"
            } else {
                "Off"
            }
            .to_owned()
        });
    }
    def.icon.set("do_not_disturb_on".to_owned());
    // Its filled glyph in Material Symbols Rounded is drawn wrong: always the outline.
    def.outline.set(true);
    {
        let settings = settings.clone();
        def.active.bind(move || settings.do_not_disturb.get());
    }
    def.local_effect.set(true);
    def.set_toggle(move || {
        settings
            .do_not_disturb
            .set(!settings.do_not_disturb.get_untracked())
    });
    def
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::night_light::testing::{headless_in, tile_state};

    #[test]
    fn states_and_the_toggle_even_in_a_dry_run() {
        let (shell, _dir) = headless_in("tile-dnd", |hooks, _| hooks.dev_dryrun = true);
        let tile = new(&shell, "dnd");
        assert_eq!(
            tile_state(&tile),
            (
                "Do Not Disturb".into(),
                "Off".into(),
                "do_not_disturb_on".into(),
                false,
                true
            )
        );
        assert!(tile.outline.get());
        assert!(!tile.dry_run.get());
        tile.activate();
        assert!(shell.settings.do_not_disturb.get());
        assert_eq!(
            tile_state(&tile),
            (
                "Do Not Disturb".into(),
                "On".into(),
                "do_not_disturb_on".into(),
                true,
                true
            )
        );
        tile.activate();
        assert!(!shell.settings.do_not_disturb.get());
    }
}
