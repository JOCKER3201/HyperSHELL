// Ported from hyper-shell (Apache-2.0):
//   tools/build-shaders.sh
// See LICENSES/Apache-2.0.txt.
//
// PORT: the shaders compile to SPIR-V with hypertk-shaders (naga) into static tables (`src/shaders.rs` includes them)
// instead of Qt's .qsb files; the settings schema is embedded by `core::settings` (include_str!), so a change of it
// rebuilds the crate.

use std::path::PathBuf;

use hypertk_shaders::Stage;
use hypertk_shaders::compiler::Builder;

fn main() {
    let manifest_dir =
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let shaders = manifest_dir.join("shaders");
    let frame = shaders.join("frame.frag");
    let wallpaper = shaders.join("wallpaper.frag");
    let silhouette = shaders.join("silhouette.frag");
    println!("cargo::rerun-if-changed={}", frame.display());
    println!("cargo::rerun-if-changed={}", wallpaper.display());
    println!("cargo::rerun-if-changed={}", silhouette.display());
    println!(
        "cargo::rerun-if-changed={}",
        manifest_dir
            .join("../../data/org.hyperde.shell.gschema.xml")
            .display()
    );
    let builder = Builder::new()
        .shader_with(frame, Stage::Fragment, "FRAME_FRAG")
        .shader_with(wallpaper, Stage::Fragment, "WALLPAPER_FRAG")
        .shader_with(silhouette, Stage::Fragment, "SILHOUETTE_FRAG");
    if let Err(e) = builder.write(&out_dir, "shaders.rs") {
        panic!("compiling hyper-shell's shaders: {e}");
    }
}
