// Ported from hyper-shell (Apache-2.0):
//   Widgets/WallpaperView.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the default wallpaper is a `ShaderEffect` with `shaders::WALLPAPER_FRAG`; the image is decoded at the window's
// device size (`Window::scale`, QML's `Screen.devicePixelRatio`): HyperTK's `source_size` is in logical px and
// multiplied by the window's scale, so it is `ceil(size × scale) / scale`. A path is an `ImageSource::Path` (QML's
// `file://` URL).
//
// Owner: shell-surfaces.

use std::path::PathBuf;
use std::rc::Rc;

use hypertk::anim::Easing;
use hypertk::core::geom::Size;
use hypertk::scene::FillMode;
use hypertk::{Anim, Image, ImageStatus, Item, Memo, ShaderEffect, UniformValue};

use crate::context::Shell;
use crate::shaders;

/// A wallpaper: the settings' image, cropped to fill the view, over the default wallpaper made from the theme's
/// colours (wallpaper.frag: `baseColor` surface, `glowColor1` primaryContainer, `glowColor2` tertiaryContainer,
/// `glowColor3` secondaryContainer), which shows without an image, while one loads and when one fails; the image
/// fades in over 350 ms (OutCubic) once ready, and the shader is not drawn under an image fully shown.
#[allow(dead_code)] // Contract members that later phases read.
pub struct WallpaperView {
    /// The item (fill its parent with it).
    pub item: Item,
    /// `imageOpacity`: 0 without an image, 1 once it has faded in.
    pub image_opacity: Memo<f64>,
    shader: ShaderEffect,
    image: Image,
}

impl WallpaperView {
    pub fn new(shell: &Shell) -> Rc<WallpaperView> {
        let theme = shell.theme.clone();
        let item = Item::new();

        let shader = ShaderEffect::with_shader(&shaders::WALLPAPER_FRAG);
        item.add_child(&shader);
        shader.anchors().fill(Some(&item));
        {
            let width = shader.width.clone();
            shader.bind_uniform("widthPx", move || UniformValue::Float(width.get()));
        }
        {
            let height = shader.height.clone();
            shader.bind_uniform("heightPx", move || UniformValue::Float(height.get()));
        }
        {
            let theme = theme.clone();
            shader.bind_uniform("baseColor", move || {
                UniformValue::Color(theme.surface.get())
            });
        }
        {
            let theme = theme.clone();
            shader.bind_uniform("glowColor1", move || {
                UniformValue::Color(theme.primary_container.get())
            });
        }
        {
            let theme = theme.clone();
            shader.bind_uniform("glowColor2", move || {
                UniformValue::Color(theme.tertiary_container.get())
            });
        }
        {
            let theme = theme.clone();
            shader.bind_uniform("glowColor3", move || {
                UniformValue::Color(theme.secondary_container.get())
            });
        }

        let image = Image::new();
        item.add_child(&image);
        image.anchors().fill(Some(&item));
        {
            let settings = shell.settings.clone();
            image.source.bind(move || {
                let path = settings.wallpaper.get();
                if path.is_empty() {
                    None
                } else {
                    Some(hypertk::image::ImageSource::Path(PathBuf::from(path)))
                }
            });
        }
        image.fill_mode.set(FillMode::PreserveAspectCrop);
        {
            let this = item.downgrade();
            image.source_size.bind(move || {
                let item = this.upgrade()?;
                let scale = item.window().map_or(1.0, |window| window.scale());
                let scale = if scale > 0.0 { scale } else { 1.0 };
                let device = |length: f32| ((f64::from(length) * scale).ceil() / scale) as f32;
                Some(Size::new(
                    device(item.width.get()),
                    device(item.height.get()),
                ))
            });
        }
        {
            let status = image.status.clone();
            image.opacity.bind(move || {
                if status.get() == ImageStatus::Ready {
                    1.0
                } else {
                    0.0
                }
            });
        }
        image
            .opacity
            .behavior(Anim::duration_ms(350).easing(Easing::OutCubic));

        // Not drawn under an image that covers it.
        {
            let opacity = image.opacity.clone();
            shader.visible.bind(move || opacity.get() < 1.0);
        }
        let image_opacity = {
            let opacity = image.opacity.clone();
            Memo::new(move || f64::from(opacity.get()))
        };
        Rc::new(WallpaperView {
            item,
            image_opacity,
            shader,
            image,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use hypertk::core::EventLoop;
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    /// A PNG written by the test (2 × 2 pixels of one colour) under the target directory.
    fn fixture_png(name: &str) -> PathBuf {
        // A relative CARGO_TARGET_DIR is relative to the workspace root, not to the test's working directory.
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let target = option_env!("CARGO_TARGET_DIR")
            .map_or_else(|| root.join("target"), |dir| root.join(dir));
        let dir = target.join("tmp/hyper-shell").join(name);
        std::fs::create_dir_all(&dir).expect("the test's directory");
        let path = dir.join("wallpaper.png");
        let file = std::fs::File::create(&path).expect("the fixture");
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), 2, 2);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("png header");
        writer
            .write_image_data(&[200, 100, 50, 255].repeat(4))
            .expect("png data");
        path
    }

    #[test]
    fn shader_without_image_and_the_fade() {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let window = HeadlessWindow::new(hypertk::core::geom::Size::new(320.0, 200.0));
        let view = WallpaperView::new(&shell);
        window.content_item().add_child(&view.item);
        view.item.anchors().fill(Some(&window.content_item()));
        window.frame(ms(1000));
        assert_eq!(view.image_opacity.get(), 0.0);
        assert!(view.shader.visible.get());
        assert_eq!(view.image.source.get(), None);
        assert_eq!(view.image.source_size.get(), Some(Size::new(320.0, 200.0)));

        let path = fixture_png("wallpaper_view_fade");
        shell
            .settings
            .wallpaper
            .set(path.to_string_lossy().into_owned());
        assert_eq!(
            view.image.source.get(),
            Some(hypertk::image::ImageSource::Path(path.clone()))
        );
        // The load finishes on the loop (a loader without icon directories: no App here), then the image fades in
        // over 350 ms.
        let event_loop = EventLoop::current().expect("the window's loop");
        if hypertk::elements::image_loader().is_none() {
            use hypertk::image::{IconSearchPath, IconTheme, ImageLoader};
            let theme = IconTheme::with_search_path(
                "hicolor",
                IconSearchPath {
                    base_dirs: Vec::new(),
                    fallback_dirs: Vec::new(),
                },
            );
            let loader = ImageLoader::new(&event_loop, theme).expect("an image loader");
            hypertk::elements::set_image_loader(Rc::new(loader));
        }
        // The source changed before the loader existed: set it again.
        shell.settings.wallpaper.set(String::new());
        shell
            .settings
            .wallpaper
            .set(path.to_string_lossy().into_owned());
        let deadline = Instant::now() + Duration::from_secs(5);
        while view.image.status.get() != ImageStatus::Ready && Instant::now() < deadline {
            event_loop.dispatch(Some(ms(10))).expect("dispatch");
        }
        assert_eq!(view.image.status.get(), ImageStatus::Ready);
        window.frame(ms(2000));
        window.frame(ms(2175));
        // OutCubic at half the time: 1 − 0.5³.
        assert!((view.image_opacity.get() - 0.875).abs() < 1e-3);
        assert!(view.shader.visible.get());
        window.frame(ms(2350));
        assert_eq!(view.image_opacity.get(), 1.0);
        assert!(!view.shader.visible.get());
        std::fs::remove_dir_all(path.parent().unwrap()).ok();
    }
}
