// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/KeepAwakeTile.qml
// See LICENSES/Apache-2.0.txt.
//
// DankMaterialShell's Keep Awake tile (IdleInhibitTile, a CcTimedModeTile): the compositor does not go idle while it is
// on, until turned off or for a time chosen in the details (Core/KeepAwake). A tap turns it on until turned off. The
// idle inhibitor acts on the compositor the shell runs in (localEffect); it is no logind sleep inhibitor, so the
// machine still suspends by its own rules.
//
// PORT: `new Date(untilMs).toLocaleTimeString(Qt.locale(), Locale.ShortFormat)` is the local time of `untilMs`
// (`SystemClock::local_time`) in the locale's short time (`night_light_tile::short_time`).
//
// Owner: p2-tiles-display.

use std::rc::Rc;

use crate::context::Shell;
use crate::services::clock::SystemClock;
use crate::shade::tiles::keep_awake_details;
use crate::shade::tiles::night_light_tile::{locale_from_env, short_time};
use crate::shade::tiles::qs_tile_def::QsTileDef;

/// The KeepAwake tile: its `QsTileDef`, bound as KeepAwakeTile.qml binds it (the registry's constructor).
pub fn new(shell: &Shell, key: &str) -> Rc<QsTileDef> {
    let def = QsTileDef::new(shell, key);
    let keep = shell.keep_awake();
    {
        let keep = keep.clone();
        def.label.bind(move || {
            if keep.on.get() {
                "Keeping awake"
            } else {
                "Keep awake"
            }
            .to_owned()
        });
    }
    {
        let keep = keep.clone();
        let locale = locale_from_env();
        def.secondary.bind(move || {
            if !keep.on.get() {
                "Off".to_owned()
            } else if keep.timed.get() {
                let until = SystemClock::local_time(keep.until_ms.get());
                format!("Until {}", short_time(&locale, until.hour, until.minute))
            } else {
                "On".to_owned()
            }
        });
    }
    def.icon.set("local_cafe".to_owned());
    {
        let keep = keep.clone();
        def.active.bind(move || keep.on.get());
    }
    def.local_effect.set(true);
    def.details_title.set("Keep awake".to_owned());
    def.set_details(keep_awake_details::factory());
    def.set_toggle(move || keep.toggle(0.0));
    def
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::night_light::testing::{headless_in, tile_state};

    #[test]
    fn states_and_the_toggle() {
        let (shell, _dir) = headless_in("tile-keep-awake", |hooks, _| hooks.dev_dryrun = true);
        let tile = new(&shell, "keep_awake");
        assert_eq!(
            tile_state(&tile),
            (
                "Keep awake".into(),
                "Off".into(),
                "local_cafe".into(),
                false,
                true
            )
        );
        assert_eq!(tile.details_title.get(), "Keep awake");
        assert!(tile.has_details.get());
        assert!(!tile.dry_run.get());
        // A tap: on until turned off.
        tile.activate();
        assert_eq!(
            tile_state(&tile),
            (
                "Keeping awake".into(),
                "On".into(),
                "local_cafe".into(),
                true,
                true
            )
        );
        // The title stays "Keep awake" while the label changes.
        assert_eq!(tile.details_title.get(), "Keep awake");
        assert_eq!(shell.settings.keep_awake_until.get(), 0);
        tile.activate();
        assert!(!tile.active.get());

        // For an hour: "Until <the local time of the end>".
        let keep = shell.keep_awake();
        keep.enable(60.0);
        let until = SystemClock::local_time(shell.settings.keep_awake_until.get() as f64);
        assert_eq!(
            tile.secondary.get(),
            format!(
                "Until {}",
                short_time(&locale_from_env(), until.hour, until.minute)
            )
        );
    }
}
