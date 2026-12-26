// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/ExtraDimTile.qml
// See LICENSES/Apache-2.0.txt.
//
// SystemUI's ReduceBrightColorsTile ("Extra dim", reduce_bright_colors_feature_name): the screen dimmer than the
// lowest backlight, by scaling every colour (ReduceBrightColorsTintController; half by default here), drawn by
// Hyprland's screen shader (Core/ScreenEffects). No details, as AOSP's tile has none. Offered inside Hyprland, where a
// monitor is in sRGB mode (the only ones it acts on; localEffect).
//
// Owner: p2-tiles-display.

use std::rc::Rc;

use crate::context::Shell;
use crate::shade::tiles::qs_tile_def::QsTileDef;

/// The ExtraDim tile: its `QsTileDef`, bound as ExtraDimTile.qml binds it (the registry's constructor).
pub fn new(shell: &Shell, key: &str) -> Rc<QsTileDef> {
    let def = QsTileDef::new(shell, key);
    let effects = shell.screen_effects();
    def.label.set("Extra dim".to_owned());
    def.icon.set("brightness_low".to_owned());
    {
        let effects = effects.clone();
        def.active.bind(move || effects.extra_dim.get());
    }
    {
        let effects = effects.clone();
        def.shown.bind(move || effects.available.get());
    }
    def.local_effect.set(true);
    def.set_toggle(move || effects.set_extra_dim(!effects.extra_dim.get_untracked()));
    def
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::night_light::testing::{headless_in, headless_with_effects, tile_state};

    #[test]
    fn states_and_the_toggle() {
        let (shell, _dir) = headless_with_effects("tile-dim", |_, _| {});
        let tile = new(&shell, "extraDim");
        assert_eq!(
            tile_state(&tile),
            (
                "Extra dim".into(),
                String::new(),
                "brightness_low".into(),
                false,
                true
            )
        );
        assert!(!tile.has_details.get());
        tile.activate();
        assert!(shell.settings.extra_dim.get());
        assert!(tile.active.get());
        tile.activate();
        assert!(!shell.settings.extra_dim.get());
        assert!(!tile.active.get());
    }

    #[test]
    fn not_offered_outside_hyprland() {
        let (shell, _dir) = headless_in("tile-dim-hidden", |_, _| {});
        assert!(!new(&shell, "extraDim").shown.get());
    }
}
