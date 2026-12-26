// hyper-shell, no QML counterpart: what the unit tests share (docs/SETTINGS.md section 12.1): both schemas compiled
// in memory from the XMLs of the two repositories, an in-memory store, a page context on a headless window.
//
// Owner: settings-core.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use hypertk::Prop;
use hypertk::core::geom::Size;
use hypertk::testing::HeadlessWindow;
use hypertk::text::FontDb;

use crate::fonts::Fonts;
use crate::overlay::Overlay;
use crate::page::PageContext;
use crate::schema::{ROOTS, SchemaModel};
use crate::store::Store;
use crate::style::Style;
use crate::theme::Theme;

/// The shell's schema XML in this repository.
pub fn shell_schema_xml() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/org.hyperde.shell.gschema.xml")
}

/// The compositor's schema XML in the sibling HyperWM repository.
pub fn compositor_schema_xml() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../hyperwm/crates/config/data/org.hyperde.hyperwm.gschema.xml")
}

/// The shell's data directory (the fonts).
pub fn data_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data")
}

/// Both schemas compiled in memory (`SchemaModel::from_xml` with both files and `schema::ROOTS`); panics when a file
/// is missing or does not compile.
pub fn model() -> Rc<SchemaModel> {
    thread_local! {
        static MODEL: RefCell<Option<Rc<SchemaModel>>> = const { RefCell::new(None) };
    }
    MODEL.with(|cell| {
        if let Some(model) = cell.borrow().as_ref() {
            return model.clone();
        }
        let read = |path: PathBuf| {
            std::fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
        };
        let shell = read(shell_schema_xml());
        let compositor = read(compositor_schema_xml());
        let model = SchemaModel::from_xml(
            &[
                ("org.hyperde.shell.gschema.xml", &shell),
                ("org.hyperde.hyperwm.gschema.xml", &compositor),
            ],
            &ROOTS,
        )
        .unwrap_or_else(|error| panic!("the schemas compile: {error}"));
        let model = Rc::new(model);
        *cell.borrow_mut() = Some(model.clone());
        model
    })
}

/// An in-memory store on [`model`].
pub fn store() -> Rc<Store> {
    Rc::new(Store::in_memory(model()))
}

/// A fresh directory of a unit test under the target directory's `tmp` (`CARGO_TARGET_TMPDIR` is given to
/// integration tests only: the test binary lives in `<target>/<profile>/deps`).
pub fn tmp_dir(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let exe = std::env::current_exe().expect("the test binary's path");
    let target = exe
        .ancestors()
        .nth(3)
        .expect("the target directory above <profile>/deps")
        .to_path_buf();
    let dir = target.join("tmp").join(format!(
        "{name}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the test's directory");
    dir
}

/// The shell's fonts in this thread's toolkit (texts need a font to have a size).
pub fn fonts() -> Rc<Fonts> {
    thread_local! {
        static FONTS: RefCell<Option<Rc<Fonts>>> = const { RefCell::new(None) };
    }
    FONTS.with(|cell| {
        if let Some(fonts) = cell.borrow().as_ref() {
            return fonts.clone();
        }
        let mut db = FontDb::new();
        let fonts = Fonts::load(&mut db, Some(&data_dir()));
        hypertk::elements::set_font_db(Rc::new(RefCell::new(db)));
        hypertk::elements::fonts_changed();
        *cell.borrow_mut() = Some(fonts.clone());
        fonts
    })
}

/// A page context on a store (headless: no App), the baseline dark theme, dp 1.
pub fn context_with(store: Rc<Store>) -> Rc<PageContext> {
    let theme = Theme::baseline(true);
    let style = Style::new(Prop::new(1.0), fonts());
    let overlay = Overlay::new(theme.clone(), style.clone());
    Rc::new(PageContext {
        store,
        theme,
        style,
        overlay,
        app: None,
    })
}

/// A headless window (`width` × `height` logical pixels, dp 1) with a page context on an in-memory store, the
/// baseline dark theme, the shell's fonts loaded into the thread's font database, and the overlay over the content.
pub fn context(width: f32, height: f32) -> (HeadlessWindow, Rc<PageContext>) {
    let context = context_with(store());
    let window = HeadlessWindow::new(Size::new(width, height));
    let overlay = context.overlay.item().clone();
    window.content_item().add_child(&overlay);
    overlay.anchors().fill(Some(&window.content_item()));
    (window, context)
}
