// Ported from hyper-shell (Apache-2.0):
//   Core/Version.qml
// See LICENSES/Apache-2.0.txt.
//
// Owner: shell-core.

/// The shell's version (`Version.version`; `hyper-shell --version`, `hyper-shell ipc shell version`).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    #[test]
    fn the_version_is_the_qml_shells() {
        // Core/Version.qml: readonly property string version: "0.0.1"
        assert_eq!(super::VERSION, "0.0.1");
    }
}
