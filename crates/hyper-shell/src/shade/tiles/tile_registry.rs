// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/TileRegistry.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: a tile is made by `tiles::constructor(entry.file)` instead of `Qt.createComponent(file)`; a file without a
// constructor logs `quick settings: the tile {key} failed to load: no tile in this build` and is skipped.
//
// Owner: p2-quick-settings.

use std::collections::BTreeMap;
use std::rc::Rc;

use hyper_shell_logic::shade::tiles::tile_catalog::{TILES, TileEntry};
use hypertk::{Memo, Prop};

use crate::context::Shell;
use crate::shade::tiles::qs_tile_def::QsTileDef;

/// One QsTileDef for every catalogue entry, made once; one registry lives in QuickSettingsModel, shared by every
/// screen.
pub struct TileRegistry {
    /// `defs`: key → tile.
    pub defs: Prop<BTreeMap<String, Rc<QsTileDef>>>,
    /// `keys`: the keys with a definition, in the catalogue's order.
    pub keys: Memo<Vec<String>>,
}

impl TileRegistry {
    pub fn new(shell: &Shell) -> Rc<TileRegistry> {
        Self::with_loader(shell, |entry| {
            super::constructor(entry.file).ok_or_else(|| "no tile in this build".to_owned())
        })
    }

    /// The registry with a loader of its own (`load(entry)`: the constructor of an entry, or why it failed): `new`
    /// uses `tiles::constructor`; the tests make tiles that fail.
    pub(crate) fn with_loader(
        shell: &Shell,
        loader: impl Fn(&TileEntry) -> Result<super::TileConstructor, String>,
    ) -> Rc<TileRegistry> {
        let defs: Prop<BTreeMap<String, Rc<QsTileDef>>> = Prop::new(BTreeMap::new());
        let keys = {
            let defs = defs.clone();
            Memo::new(move || {
                defs.with(|defs| {
                    TILES
                        .iter()
                        .map(|tile| tile.key.to_owned())
                        .filter(|key| defs.contains_key(key))
                        .collect()
                })
            })
        };
        // Component.onCompleted: every catalogue entry, in order; one that fails is reported and skipped.
        let mut made = BTreeMap::new();
        for entry in TILES.iter() {
            match loader(entry) {
                Ok(constructor) => {
                    made.insert(entry.key.to_owned(), constructor(shell, entry.key));
                }
                Err(error) => {
                    log::warn!(
                        "quick settings: the tile {} failed to load: {error}",
                        entry.key
                    );
                }
            }
        }
        defs.set(made);
        Rc::new(TileRegistry { defs, keys })
    }

    /// `def(key)`.
    pub fn def(&self, key: &str) -> Option<Rc<QsTileDef>> {
        self.defs.with(|defs| defs.get(key).cloned())
    }

    /// `setWatched(keys)`: the definitions of `keys` hear that a shade shows them (watchers 1), the others 0.
    pub fn set_watched(&self, keys: &[String]) {
        let defs = self.defs.get_untracked();
        for (key, def) in defs {
            def.watchers.set(if keys.contains(&key) { 1 } else { 0 });
        }
    }
}

#[cfg(test)]
mod tests {
    use hyper_shell_logic::shade::tiles::tile_catalog::TILES;

    use super::TileRegistry;
    use crate::core::nm_connections::test_support::{capture_log, log_lines};
    use crate::shade::quick_settings_model::test_support::{shell, stand_in};

    #[test]
    fn every_catalogue_tile_is_made_once() {
        let shell = shell();
        let registry = TileRegistry::new(&shell);
        assert_eq!(
            registry.keys.get(),
            TILES
                .iter()
                .map(|tile| tile.key.to_owned())
                .collect::<Vec<_>>()
        );
        for tile in TILES.iter() {
            let def = registry.def(tile.key).unwrap();
            assert_eq!(def.key, tile.key);
            assert!(std::rc::Rc::ptr_eq(&def, &registry.def(tile.key).unwrap()));
        }
        assert!(registry.def("nothing").is_none());
    }

    #[test]
    fn a_tile_that_fails_is_reported_and_skipped() {
        let capturing = capture_log();
        let shell = shell();
        let registry = TileRegistry::with_loader(&shell, |entry| {
            if entry.key == "vpn" {
                Err("no tile in this build".to_owned())
            } else {
                Ok(stand_in)
            }
        });
        assert_eq!(registry.keys.get().len(), TILES.len() - 1);
        assert!(!registry.keys.get().contains(&"vpn".to_owned()));
        assert!(registry.def("vpn").is_none());
        if capturing {
            assert!(
                log_lines().contains(
                    &"WARN quick settings: the tile vpn failed to load: no tile in this build"
                        .to_owned()
                )
            );
        }
    }

    #[test]
    fn set_watched_raises_and_lowers_watchers() {
        let shell = shell();
        let registry = TileRegistry::with_loader(&shell, |_| Ok(stand_in));
        registry.set_watched(&["dnd".to_owned(), "bt".to_owned()]);
        assert_eq!(registry.def("dnd").unwrap().watchers.get(), 1);
        assert_eq!(registry.def("bt").unwrap().watchers.get(), 1);
        assert_eq!(registry.def("vpn").unwrap().watchers.get(), 0);
        registry.set_watched(&[]);
        assert!(!registry.def("dnd").unwrap().watched.get());
    }
}
