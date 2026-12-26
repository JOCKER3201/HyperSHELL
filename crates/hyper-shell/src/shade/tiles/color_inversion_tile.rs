// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/ColorInversionTile.qml
// See LICENSES/Apache-2.0.txt.
//
// SystemUI's ColorInversionTile: the screen's colours inverted, as Android's MATRIX_INVERT_COLOR does (light becomes
// dark, the hues stay), drawn by Hyprland's screen shader (Core/ScreenEffects). Offered inside Hyprland, where a
// monitor is in sRGB mode (the only ones it acts on: inverted on an HDR monitor, black would ask for peak brightness);
// the shader acts on the compositor the shell runs in (localEffect).
//
// Owner: p2-tiles-display.

use std::rc::Rc;

use crate::context::Shell;
use crate::shade::tiles::qs_tile_def::QsTileDef;

/// The ColorInversion tile: its `QsTileDef`, bound as ColorInversionTile.qml binds it (the registry's constructor).
pub fn new(shell: &Shell, key: &str) -> Rc<QsTileDef> {
    let def = QsTileDef::new(shell, key);
    let effects = shell.screen_effects();
    def.label.set("Color inversion".to_owned());
    {
        let effects = effects.clone();
        def.icon.bind(move || {
            if effects.invert.get() {
                "invert_colors"
            } else {
                "invert_colors_off"
            }
            .to_owned()
        });
    }
    {
        let effects = effects.clone();
        def.active.bind(move || effects.invert.get());
    }
    {
        let effects = effects.clone();
        def.shown.bind(move || effects.available.get());
    }
    def.local_effect.set(true);
    def.set_toggle(move || effects.set_invert(!effects.invert.get_untracked()));
    def
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::night_light::testing::{
        answer_hyprland, headless_in, headless_with_effects, tile_state,
    };

    #[test]
    fn states_and_the_toggle() {
        let (shell, _dir) =
            headless_with_effects("tile-inversion", |hooks, _| hooks.dev_dryrun = true);
        let tile = new(&shell, "colorInversion");
        assert_eq!(
            tile_state(&tile),
            (
                "Color inversion".into(),
                String::new(),
                "invert_colors_off".into(),
                false,
                true
            )
        );
        assert!(!tile.has_details.get());
        assert!(!tile.dry_run.get());
        tile.activate();
        assert!(shell.settings.invert_colors.get());
        assert_eq!(
            tile_state(&tile),
            (
                "Color inversion".into(),
                String::new(),
                "invert_colors".into(),
                true,
                true
            )
        );
        // The shader goes to Hyprland.
        assert!(
            answer_hyprland(&shell)
                .iter()
                .any(|command| command.starts_with("eval "))
        );
        tile.activate();
        assert!(!shell.settings.invert_colors.get());
        assert!(!tile.active.get());
    }

    #[test]
    fn not_offered_outside_hyprland() {
        let (shell, _dir) = headless_in("tile-inversion-hidden", |_, _| {});
        assert!(!new(&shell, "colorInversion").shown.get());
    }
}
