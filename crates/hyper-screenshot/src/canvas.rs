// hyper-shell, no QML counterpart: a CPU canvas shown over a whole output (DMS's selector and colour picker paint shm
// buffers of layer surfaces; here a LayerWindow shows a renderer texture through a CaptureView and the painted
// rectangles are uploaded).
//
// Owner: app-screenshot.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use hypertk::core::geom::{IRect, Rect};
use hypertk::image::Pixmap;
use hypertk::input::{CursorShape, InputEvent};
use hypertk::render::{Renderer, Texture, TextureFormat};
use hypertk::scene::{BufferTransform, LiveFrame, LiveTexture};
use hypertk::{
    Anchors, App, CaptureView, Item, KeyboardInteractivity, Layer, LayerWindow, LayerWindowOptions,
    Screen, Subscription,
};

use crate::selector::render::DirtyRect;

/// A full-output overlay window showing an RGBA8 premultiplied canvas of the output's buffer size.
pub struct CanvasWindow {
    window: LayerWindow,
    screen: Screen,
    renderer: Rc<RefCell<Renderer>>,
    texture: Texture,
    live: LiveTexture,
    size: (u32, u32),
    serial: Cell<u64>,
    _view: CaptureView,
}

impl CanvasWindow {
    /// A `Layer::Overlay` window on `screen`, anchored to all edges, exclusive zone -1, exclusive keyboard,
    /// `namespace`, showing `canvas` (uploaded with `Renderer::create_texture`, `TextureFormat::Rgba8Premultiplied`).
    pub fn new(
        app: &App,
        screen: &Screen,
        namespace: &str,
        canvas: &Pixmap,
    ) -> Result<CanvasWindow, hypertk::Error> {
        let renderer = app.renderer();
        let texture = renderer.borrow_mut().create_texture(
            canvas.width,
            canvas.height,
            TextureFormat::Rgba8Premultiplied,
            &canvas.data,
            false,
        )?;
        let live = LiveTexture::new();
        live.set_frame(Some(LiveFrame {
            texture: texture.id(),
            size: (canvas.width, canvas.height),
            transform: BufferTransform::Normal,
            serial: 1,
        }));
        let window = LayerWindow::new(
            app,
            LayerWindowOptions {
                layer: Layer::Overlay,
                anchors: Anchors::ALL,
                exclusive_zone: -1,
                keyboard: KeyboardInteractivity::Exclusive,
                namespace: namespace.to_owned(),
                output: Some(screen.name()),
                ..LayerWindowOptions::default()
            },
        )?;
        let view = build_content(&window.window().content_item(), &live);
        Ok(CanvasWindow {
            window,
            screen: screen.clone(),
            renderer,
            texture,
            live,
            size: (canvas.width, canvas.height),
            serial: Cell::new(1),
            _view: view,
        })
    }

    /// Uploads the damaged rectangles of `canvas` (`Renderer::update_texture`) and republishes the frame (a new serial)
    /// so the window redraws.
    pub fn update(&self, canvas: &Pixmap, damage: &[DirtyRect]) -> Result<(), hypertk::Error> {
        if (canvas.width, canvas.height) != self.size {
            return Err(hypertk::Error::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "the canvas changed its size",
            )));
        }
        let mut uploaded = false;
        let mut pixels = Vec::new();
        for rect in damage {
            let rect = rect.clamp_to(canvas.width as i32, canvas.height as i32);
            if rect.is_empty() {
                continue;
            }
            pixels.clear();
            let row = (rect.x2 - rect.x1) as usize * 4;
            for y in rect.y1..rect.y2 {
                let start = (y as usize * canvas.width as usize + rect.x1 as usize) * 4;
                pixels.extend_from_slice(&canvas.data[start..start + row]);
            }
            self.renderer.borrow_mut().update_texture(
                &self.texture,
                IRect::new(rect.x1, rect.y1, rect.x2 - rect.x1, rect.y2 - rect.y1),
                &pixels,
            )?;
            uploaded = true;
        }
        if uploaded {
            let serial = self.serial.get() + 1;
            self.serial.set(serial);
            self.live.set_frame(Some(LiveFrame {
                texture: self.texture.id(),
                size: self.size,
                transform: BufferTransform::Normal,
                serial,
            }));
        }
        Ok(())
    }

    /// Raw input of the window (`LayerWindow::on_input`).
    pub fn on_input(&self, handler: impl Fn(&InputEvent) + 'static) -> Subscription {
        self.window.on_input(move |_, event| handler(event))
    }

    /// The pointer's shape over the window.
    pub fn set_cursor(&self, shape: CursorShape) {
        self.window.set_cursor(shape);
    }

    /// The scroll phase takes the keyboard on demand (`OnDemand`) on HyperWM.
    pub fn set_keyboard(&self, keyboard: KeyboardInteractivity) {
        self.window.set_keyboard_interactivity(keyboard);
    }

    /// The input region in window-local logical pixels (`None`: the whole window; empty: none).
    pub fn set_input_region(&self, region: Option<&[Rect]>) {
        self.window.set_input_region(region);
    }

    pub fn window(&self) -> &LayerWindow {
        &self.window
    }

    #[allow(
        dead_code,
        reason = "part of the contract's CanvasWindow; the selector and picker keep their screens"
    )]
    pub fn screen(&self) -> &Screen {
        &self.screen
    }

    /// Closes the window.
    pub fn close(&self) {
        self.live.set_frame(None);
        self.window.close();
    }
}

/// The window's content under `root` (its content item): a `CaptureView` filling it, `smooth` false, showing the
/// texture's `LiveTexture`. Crate-private so the headless item tests build it on a `HeadlessWindow`.
pub(crate) fn build_content(
    root: &Item,
    live: &hypertk::scene::LiveTexture,
) -> hypertk::CaptureView {
    let view = CaptureView::new();
    view.smooth.set(false);
    view.source.set(Some(live.clone()));
    root.add_child(&view);
    view.anchors().fill(Some(root));
    view
}

#[cfg(test)]
mod tests {
    use hypertk::core::geom::Size;
    use hypertk::scene::FillMode;
    use hypertk::testing::HeadlessWindow;

    use super::*;

    #[test]
    fn the_content_is_a_capture_view_filling_the_window() {
        let window = HeadlessWindow::new(Size::new(640.0, 360.0));
        let live = LiveTexture::new();
        let root = window.content_item();
        let view = build_content(&root, &live);
        window.frame(std::time::Duration::from_millis(16));
        assert_eq!(view.source.get(), Some(live.clone()));
        assert!(!view.smooth.get());
        assert_eq!(view.fill_mode.get(), FillMode::Stretch);
        assert_eq!((view.width.get(), view.height.get()), (640.0, 360.0));
        assert_eq!((view.x.get(), view.y.get()), (0.0, 0.0));
        assert!(root.children().iter().any(|child| child == view.as_ref()));
        // While shown in a window it holds a demand on the source (CaptureView's contract).
        assert_eq!(live.demand_count(), 1);
        // A frame of the texture shows as the view's content.
        assert!(!view.has_content.get());
        live.set_frame(Some(LiveFrame {
            texture: hypertk::scene::TextureId(7),
            size: (1280, 720),
            transform: BufferTransform::Normal,
            serial: 1,
        }));
        window.frame(std::time::Duration::from_millis(32));
        assert!(view.has_content.get());
        assert_eq!(view.source_size.get(), Size::new(1280.0, 720.0));
    }
}
