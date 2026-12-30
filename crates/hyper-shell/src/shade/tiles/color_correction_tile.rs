// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/ColorCorrectionTile.qml
// See LICENSES/Apache-2.0.txt.
//
// SystemUI's ColorCorrectionTile: Android's daltonizer (deuteranomaly by default, or protanomaly, tritanomaly,
// grayscale as chosen in the details), drawn by the compositor (Core/ScreenEffects). A tap turns the last chosen mode
// on or off; the secondary label names the mode while on, or says it is not drawn (HyperWM's client has no runtime
// screen shader; embedded, a mode the colour matrix cannot draw). Offered inside HyperWM, where a monitor is in sRGB
// mode (the only ones it acts on; localEffect).
//
// Owner: p2-tiles-display.

use std::rc::Rc;

use hyper_shell_logic::core::screen_shader::Correction;

use crate::context::Shell;
use crate::shade::tiles::color_correction_details;
use crate::shade::tiles::qs_tile_def::QsTileDef;

/// The ColorCorrection tile: its `QsTileDef`, bound as ColorCorrectionTile.qml binds it (the registry's constructor).
pub fn new(shell: &Shell, key: &str) -> Rc<QsTileDef> {
    let def = QsTileDef::new(shell, key);
    let effects = shell.screen_effects();
    def.label.set("Color correction".to_owned());
    {
        let effects = effects.clone();
        // A correction HyperWM does not draw (`ScreenEffects::limit_reason`) says so instead of its mode.
        def.secondary.bind(move || {
            if effects.limits.get().contains(&"correction") {
                super::color_inversion_tile::NOT_DRAWN.to_owned()
            } else {
                mode_name(&effects.correction.get())
            }
        });
    }
    def.icon.set("palette".to_owned());
    {
        let effects = effects.clone();
        def.active.bind(move || effects.correction.get() != "none");
    }
    {
        let effects = effects.clone();
        def.shown.bind(move || effects.available.get());
    }
    def.local_effect.set(true);
    def.set_details(color_correction_details::factory());
    def.set_toggle(move || {
        let current = effects.effects.get_untracked();
        let mode = if current.correction == Correction::None {
            current.last_correction.name()
        } else {
            "none"
        };
        effects.set_correction(mode);
    });
    def
}

/// `modeName(mode)`: "Deuteranomaly", "Protanomaly", "Tritanomaly", "Grayscale", else "".
pub fn mode_name(mode: &str) -> String {
    match mode {
        "deuteranomaly" => "Deuteranomaly",
        "protanomaly" => "Protanomaly",
        "tritanomaly" => "Tritanomaly",
        "grayscale" => "Grayscale",
        _ => "",
    }
    .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::night_light::testing::{
        answer_hyperwm, headless_in, headless_with_effects, tile_state,
    };

    #[test]
    fn the_last_mode_turns_on_and_off() {
        let (shell, _dir) =
            headless_with_effects("tile-correction", |hooks, _| hooks.dev_dryrun = true);
        let tile = new(&shell, "colorCorrection");
        assert_eq!(
            tile_state(&tile),
            (
                "Color correction".into(),
                String::new(),
                "palette".into(),
                false,
                true
            )
        );
        assert!(tile.has_details.get());
        assert!(!tile.dry_run.get());
        // Deuteranomaly is the mode remembered by default (Android's default daltonizer). As HyperWM's client the
        // correction is not drawn (no runtime screen shader): the label says so instead of the mode.
        tile.activate();
        assert_eq!(shell.settings.color_correction.get(), "deuteranomaly");
        assert_eq!(
            tile_state(&tile),
            (
                "Color correction".into(),
                super::super::color_inversion_tile::NOT_DRAWN.into(),
                "palette".into(),
                true,
                true
            )
        );
        assert!(answer_hyperwm(&shell).is_empty());
        tile.activate();
        assert_eq!(shell.settings.color_correction.get(), "none");
        assert!(!tile.active.get());
        assert_eq!(tile.secondary.get(), "");
        // The details chose grayscale: the tile turns that one back on.
        shell.settings.last_color_correction.set("grayscale".into());
        tile.activate();
        assert_eq!(shell.settings.color_correction.get(), "grayscale");
        assert_eq!(shell.settings.last_color_correction.get(), "grayscale");
    }

    #[test]
    fn mode_names() {
        assert_eq!(mode_name("deuteranomaly"), "Deuteranomaly");
        assert_eq!(mode_name("protanomaly"), "Protanomaly");
        assert_eq!(mode_name("tritanomaly"), "Tritanomaly");
        assert_eq!(mode_name("grayscale"), "Grayscale");
        assert_eq!(mode_name("none"), "");
        assert_eq!(mode_name("sepia"), "");
    }

    #[test]
    fn not_offered_outside_hyperwm() {
        let (shell, _dir) = headless_in("tile-correction-hidden", |_, _| {});
        assert!(!new(&shell, "colorCorrection").shown.get());
    }
}
