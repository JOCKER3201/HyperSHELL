// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/OptionalLoader.qml
// See LICENSES/Apache-2.0.txt.
//
// Loads an item of another module when that module is there, and stays empty without a word when it is not: the shade
// works without the Notifications module.
//
// PORT: the QML probes a file of another module on disk; in the Rust shell every module is compiled in, so the loader
// always loads: it holds what its maker made, `present` is always true.
//
// Owner: p2-shade.

/// Loads an item of another module when that module is there; in this build it always is.
pub struct OptionalLoader<T> {
    /// `item`.
    pub item: Option<T>,
}

impl<T> OptionalLoader<T> {
    /// `file` with `properties`: `make` is the other module's constructor.
    pub fn new(make: impl FnOnce() -> T) -> OptionalLoader<T> {
        OptionalLoader { item: Some(make()) }
    }

    /// `present`.
    #[allow(
        dead_code,
        reason = "OptionalLoader.qml's member; this build's loaders are always present"
    )]
    pub fn present(&self) -> bool {
        self.item.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loader_always_loads_what_its_maker_makes() {
        let loader = OptionalLoader::new(|| 7);
        assert!(loader.present());
        assert_eq!(loader.item, Some(7));
    }
}
