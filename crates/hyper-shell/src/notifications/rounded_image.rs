// Ported from hyper-shell (Apache-2.0):
//   Modules/Notifications/RoundedImage.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the `MultiEffect` mask with a rounded `Rectangle` is a `ClippingRectangle` around the `Image` (HyperTK's
// mapping, docs/api/hypertk.md section 10), shown once the image is ready. `sourceSize.width` alone becomes a decode
// size of `decodeWidth` × 8 `decodeWidth`: HyperTK's loader scales an image to fit the size it is given keeping its
// proportions, so the width decides for every picture up to eight times as tall as wide.
//
// Owner: p2-notifications.

use std::rc::Rc;

use hypertk::core::geom::{Color, Size};
use hypertk::image::ImageSource;
use hypertk::scene::FillMode;
use hypertk::{ClippingRectangle, Image, ImageStatus, Item, Memo, Prop};

/// How much taller than wide the decode size lets a picture be.
const DECODE_HEIGHT_FACTOR: f32 = 8.0;

/// A picture with rounded corners (a `ClippingRectangle` around an `Image`).
pub struct RoundedImage {
    pub item: Item,
    /// `source`.
    pub source: Prop<Option<ImageSource>>,
    /// `status`.
    pub status: Memo<ImageStatus>,
    /// `radius`.
    pub radius: Prop<f64>,
    /// `decodeWidth`: how wide the picture is decoded, pixels.
    pub decode_width: Prop<u32>,
    /// `aspect`: width over height once loaded, else 1.
    pub aspect: Memo<f64>,
    /// The image (`image`).
    _image: Image,
    /// The rounded clip (`mask` and the `MultiEffect`).
    _clip: ClippingRectangle,
}

impl RoundedImage {
    pub fn new() -> Rc<RoundedImage> {
        let item = Item::new();
        item.set_debug_name("RoundedImage");
        let radius = Prop::new(0.0);
        let decode_width = Prop::new(256u32);

        let clip = ClippingRectangle::new();
        clip.color.set(Color::TRANSPARENT);
        {
            let width = item.width.clone();
            clip.width.bind(move || width.get());
        }
        {
            let height = item.height.clone();
            clip.height.bind(move || height.get());
        }
        {
            let radius = radius.clone();
            clip.radius.bind(move || radius.get() as f32);
        }

        let image = Image::new();
        {
            let width = clip.width.clone();
            image.width.bind(move || width.get());
        }
        {
            let height = clip.height.clone();
            image.height.bind(move || height.get());
        }
        image.fill_mode.set(FillMode::PreserveAspectCrop);
        image.smooth.set(true);
        image.mipmap.set(true);
        {
            let decode_width = decode_width.clone();
            image.source_size.bind(move || {
                let width = decode_width.get() as f32;
                Some(Size::new(width, width * DECODE_HEIGHT_FACTOR))
            });
        }
        let source = image.source.clone();
        let status = image.status.clone();
        {
            let status = status.clone();
            clip.visible
                .bind(move || status.get() == ImageStatus::Ready);
        }
        let aspect = {
            let (implicit_width, implicit_height) =
                (image.implicit_width.clone(), image.implicit_height.clone());
            Memo::new(move || {
                let height = f64::from(implicit_height.get());
                if height > 0.0 {
                    f64::from(implicit_width.get()) / height
                } else {
                    1.0
                }
            })
        };
        clip.add_child(&image);
        item.add_child(&clip);
        Rc::new(RoundedImage {
            item,
            source,
            status,
            radius,
            decode_width,
            aspect,
            _image: image,
            _clip: clip,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use hypertk::core::EventLoop;
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::notifications::notification_store::testing::fixture;

    #[test]
    fn the_aspect_of_a_loaded_picture() {
        let window = HeadlessWindow::new(Size::new(400.0, 400.0));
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
        let image = RoundedImage::new();
        image.item.width.set(160.0);
        image.item.height.set(100.0);
        image.radius.set(16.0);
        window.content_item().add_child(&image.item);
        assert_eq!(image.status.get(), ImageStatus::Null);
        assert_eq!(image.aspect.get(), 1.0);
        assert!(!image._clip.visible.get());
        image
            .source
            .set(Some(ImageSource::Path(fixture("wide.png"))));
        let deadline = Instant::now() + Duration::from_secs(5);
        while image.status.get() != ImageStatus::Ready && Instant::now() < deadline {
            event_loop
                .dispatch(Some(Duration::from_millis(10)))
                .expect("dispatch");
        }
        assert_eq!(image.status.get(), ImageStatus::Ready);
        // 64 x 32: twice as wide as tall.
        assert_eq!(image.aspect.get(), 2.0);
        assert!(image._clip.visible.get());
        assert_eq!(image._clip.radius.get(), 16.0);
        assert_eq!(image._image.fill_mode.get(), FillMode::PreserveAspectCrop);
        assert_eq!(
            image._image.source_size.get(),
            Some(Size::new(256.0, 2048.0))
        );
        image
            .source
            .set(Some(ImageSource::Path(fixture("square.png"))));
        let deadline = Instant::now() + Duration::from_secs(5);
        while (image.status.get() != ImageStatus::Ready || image.aspect.get() != 1.0)
            && Instant::now() < deadline
        {
            event_loop
                .dispatch(Some(Duration::from_millis(10)))
                .expect("dispatch");
        }
        assert_eq!(image.aspect.get(), 1.0);
    }
}
