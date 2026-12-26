// hyper-shell, no QML counterpart: the `wallpaper` row of the page "Wallpaper and style": a preview of the image (or
// "Default wallpaper"), a button that opens a dialog to choose an image (a text field for an absolute path and the
// images of the Pictures folder as a list), and a button that goes back to the default wallpaper (docs/SETTINGS.md
// section 4.6). The Pictures folder is `$XDG_PICTURES_DIR`, else the one `user-dirs.dirs` names (the xdg-user-dirs
// file format), else `~/Pictures`.
//
// Owner: settings-pages-shell.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

use hypertk::a11y::Role;
use hypertk::core::geom::{Color, Size};
use hypertk::dconf::Variant;
use hypertk::image::ImageSource;
use hypertk::scene::FillMode;
use hypertk::text::Elide;
use hypertk::{
    BoundsBehavior, ClippingRectangle, Column, Flickable, HAlign, Image, Item, Memo, Rectangle,
    TextInput, VAlign,
};

use super::Inert;
use crate::controls::kit::{ButtonKind, Kit, clickable};
use crate::controls::{Control, Placement};
use crate::overlay::{DialogButton, DialogSpec, Overlay};
use crate::page::{PageContext, RowSpec};
use crate::store::KeyValue;
use crate::style;
use crate::theme::roles;

/// The extensions of the images the shell can show (hypertk-image decodes PNG, JPEG, WebP and SVG).
pub(in crate::pages::shell) const IMAGE_EXTENSIONS: [&str; 5] =
    ["png", "jpg", "jpeg", "webp", "svg"];
/// At most this many images are listed.
const MAX_LISTED: usize = 500;
/// The list shows this many images before it scrolls.
const VISIBLE_ROWS: usize = 5;
/// A row of the list (dp).
const LIST_ROW: f32 = 48.0;
/// The preview's size (dp).
const PREVIEW: (f32, f32) = (160.0, 90.0);

/// The Pictures folder, from an environment lookup: `XDG_PICTURES_DIR` when it is an absolute path, else the entry of
/// `<config home>/user-dirs.dirs`, else `$HOME/Pictures`; `None` without a usable `HOME`.
pub(in crate::pages::shell) fn pictures_dir(
    env: &dyn Fn(&str) -> Option<String>,
) -> Option<PathBuf> {
    let absolute = |text: Option<String>| {
        text.filter(|text| !text.is_empty())
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    if let Some(dir) = absolute(env("XDG_PICTURES_DIR")) {
        return Some(dir);
    }
    let home = absolute(env("HOME"))?;
    let config = absolute(env("XDG_CONFIG_HOME")).unwrap_or_else(|| home.join(".config"));
    if let Ok(text) = std::fs::read_to_string(config.join("user-dirs.dirs"))
        && let Some(dir) = user_dir(&text, "XDG_PICTURES_DIR", &home)
    {
        return Some(dir);
    }
    Some(home.join("Pictures"))
}

/// The folder a `user-dirs.dirs` file names for `name` (`XDG_PICTURES_DIR="$HOME/Pictures"`): the value in double
/// quotes, a leading `$HOME` replaced; `None` when there is no such line or the result is not an absolute path.
fn user_dir(text: &str, name: &str, home: &Path) -> Option<PathBuf> {
    text.lines().find_map(|line| {
        let value = line.trim().strip_prefix(name)?.strip_prefix('=')?;
        let value = value.trim().strip_prefix('"')?.strip_suffix('"')?;
        let path = match value.strip_prefix("$HOME") {
            Some(rest) => PathBuf::from(format!("{}{rest}", home.display())),
            None => PathBuf::from(value),
        };
        path.is_absolute().then_some(path)
    })
}

/// The images directly in `dir` (by extension, case-insensitive), sorted by file name, at most [`MAX_LISTED`].
pub(in crate::pages::shell) fn images_in(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut images: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| {
                    IMAGE_EXTENSIONS
                        .iter()
                        .any(|known| known.eq_ignore_ascii_case(extension))
                })
                && path.is_file()
        })
        .collect();
    images.sort_by_key(|path| {
        path.file_name()
            .map(|name| name.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    });
    images.truncate(MAX_LISTED);
    images
}

/// What the chooser dialog holds, for the tests.
#[derive(Clone)]
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "only the tests reach into the dialog")
)]
pub(in crate::pages::shell) struct Chooser {
    /// The path field.
    pub input: TextInput,
    /// The list's rows: the image's path and its item.
    pub rows: Vec<(PathBuf, Item)>,
}

/// The control of the row.
pub struct WallpaperControl {
    root: Item,
    this: Weak<WallpaperControl>,
    value: KeyValue,
    kit: Kit,
    overlay: Rc<Overlay>,
    /// Where the list of images comes from.
    pictures: Option<PathBuf>,
    text: Memo<String>,
    choose: Item,
    reset: Item,
    chooser: RefCell<Option<Chooser>>,
}

/// The builder of the row (`RowSpec::custom`).
pub fn build(context: &Rc<PageContext>, row: &RowSpec) -> Rc<dyn Control> {
    let Some(value) = row.key.as_ref().and_then(|key| context.store.value(key)) else {
        return Inert::control();
    };
    let pictures = pictures_dir(&|name| std::env::var(name).ok());
    WallpaperControl::new(context, row.title, value, pictures)
}

impl WallpaperControl {
    /// Builds the control on the `wallpaper` key; `pictures` is the folder whose images the dialog lists.
    pub(in crate::pages::shell) fn new(
        context: &Rc<PageContext>,
        title: &str,
        value: KeyValue,
        pictures: Option<PathBuf>,
    ) -> Rc<WallpaperControl> {
        let kit = Kit::new(context.theme.clone(), context.style.clone());
        let current = {
            let value = value.value();
            Memo::new(move || value.get().as_str().unwrap_or_default().to_owned())
        };
        let root = Item::new();
        {
            let writable = value.writable();
            root.enabled.bind(move || writable);
        }
        // The preview: the image cropped to fill, or the words "Default wallpaper".
        let preview = ClippingRectangle::new();
        root.add_child(&preview);
        kit.bind_px(&preview.width, PREVIEW.0);
        kit.bind_px(&preview.height, PREVIEW.1);
        kit.bind_px(&preview.radius, 12.0);
        kit.bind_color(&preview.color, roles::SURFACE_CONTAINER_HIGHEST, None);
        let image = Image::new();
        preview.add_child(&image);
        image.anchors().fill(Some(&preview));
        image.fill_mode.set(FillMode::PreserveAspectCrop);
        {
            let current = current.clone();
            image.source.bind(move || {
                let path = current.get();
                (!path.is_empty()).then(|| ImageSource::Path(PathBuf::from(path)))
            });
        }
        {
            let (width, height) = (kit.px(PREVIEW.0), kit.px(PREVIEW.1));
            image
                .source_size
                .bind(move || Some(Size::new(width.get(), height.get())));
        }
        {
            let current = current.clone();
            image.visible.bind(move || !current.get().is_empty());
        }
        let fallback = kit.text(
            style::LABEL_MEDIUM,
            roles::ON_SURFACE_VARIANT,
            "Default wallpaper",
        );
        preview.add_child(&fallback);
        fallback.anchors().fill(Some(&preview));
        fallback.horizontal_alignment.set(HAlign::Center);
        fallback.vertical_alignment.set(VAlign::Center);
        {
            let current = current.clone();
            fallback.visible.bind(move || current.get().is_empty());
        }
        // The column beside it: the path, "Choose image", "Use default".
        let column = Column::new();
        root.add_child(&column);
        kit.bind_px(&column.spacing, 8.0);
        {
            let (width, gap) = (preview.width.clone(), kit.px(16.0));
            column.x.bind(move || width.get() + gap.get());
        }
        {
            let (width, x) = (root.width.clone(), column.x.clone());
            column.width.bind(move || (width.get() - x.get()).max(0.0));
        }
        let path_text = kit.text(style::BODY_MEDIUM, roles::ON_SURFACE_VARIANT, "");
        column.add_child(&path_text);
        path_text.elide.set(Elide::Middle);
        {
            let shown = current.clone();
            path_text.text.bind(move || shown.get());
            let current = current.clone();
            path_text.visible.bind(move || !current.get().is_empty());
        }
        {
            let width = column.width.clone();
            path_text.width.bind(move || width.get());
        }
        let choose = kit.button("Choose image", ButtonKind::Tonal, None);
        column.add_child(&choose.item);
        let using_default = {
            let current = current.clone();
            Memo::new(move || current.get().is_empty())
        };
        let reset_enabled = {
            let using_default = using_default.clone();
            Memo::new(move || !using_default.get())
        };
        let reset = kit.button("Use default", ButtonKind::Outlined, Some(reset_enabled));
        column.add_child(&reset.item);
        {
            let (preview_height, column_height) =
                (preview.height.clone(), column.implicit_height.clone());
            root.implicit_height
                .bind(move || preview_height.get().max(column_height.get()));
        }
        {
            let (height, own) = (root.height.clone(), column.height.clone());
            column
                .y
                .bind(move || ((height.get() - own.get()) / 2.0).round().max(0.0));
        }
        {
            let height = column.implicit_height.clone();
            column.height.bind(move || height.get());
        }
        let accessible = root.accessible();
        accessible.role.set(Role::Group);
        accessible.name.set(title.to_owned());
        let text = {
            let current = current.clone();
            Memo::new(move || {
                let path = current.get();
                if path.is_empty() {
                    "Default wallpaper".to_owned()
                } else {
                    path
                }
            })
        };
        let control = Rc::new_cyclic(|this| WallpaperControl {
            root,
            this: this.clone(),
            value,
            kit,
            overlay: context.overlay.clone(),
            pictures,
            text,
            choose: choose.item.clone(),
            reset: reset.item.clone(),
            chooser: RefCell::new(None),
        });
        {
            let weak = Rc::downgrade(&control);
            choose
                .interaction
                .clicked
                .connect(move |()| {
                    if let Some(control) = weak.upgrade() {
                        let initial = control.value.get().as_str().unwrap_or_default().to_owned();
                        control.open_chooser(&initial);
                    }
                })
                .detach();
        }
        {
            let weak = Rc::downgrade(&control);
            reset
                .interaction
                .clicked
                .connect(move |()| {
                    if let Some(control) = weak.upgrade() {
                        control.write("");
                    }
                })
                .detach();
        }
        control
    }

    /// Writes the wallpaper's path ('' is the default wallpaper); a refused write is shown by the window (the store's
    /// errors).
    fn write(&self, path: &str) {
        let _ = self.value.set(Variant::String(path.to_owned()));
    }

    /// Takes the text of the dialog's field: an absolute path of an existing file is written; anything else is
    /// explained in the snackbar and the dialog comes back with the text.
    pub(in crate::pages::shell) fn apply(&self, typed: &str) {
        let path = typed.trim();
        let problem = if path.is_empty() {
            Some("Enter the path of an image, or choose Use default")
        } else if !Path::new(path).is_absolute() {
            Some("The path must be absolute")
        } else if !Path::new(path).is_file() {
            Some("There is no image at that path")
        } else {
            None
        };
        match problem {
            None => self.write(path),
            Some(sentence) => {
                self.overlay.snackbar(sentence);
                self.open_chooser(typed);
            }
        }
    }

    /// Opens the dialog with `initial` in its field.
    pub(in crate::pages::shell) fn open_chooser(&self, initial: &str) {
        let kit = self.kit.clone();
        let content = Item::new();
        let field = kit.field(false, None);
        content.add_child(&field.item);
        {
            let width = content.width.clone();
            field.item.width.bind(move || width.get());
        }
        field
            .input
            .placeholder_text
            .set("Absolute path of an image".to_owned());
        field.input.text.set(initial.to_owned());
        field.input.accessible().name.set("Image path".to_owned());
        let images = self.pictures.as_deref().map(images_in).unwrap_or_default();
        let mut rows = Vec::new();
        let mut bottom: Memo<f32> = {
            let height = field.item.height.clone();
            Memo::new(move || height.get())
        };
        if images.is_empty() {
            let none = kit.wrapped(
                style::BODY_MEDIUM,
                roles::ON_SURFACE_VARIANT,
                "There are no images in the Pictures folder.",
            );
            content.add_child(&none);
            {
                let (width, above, gap) = (content.width.clone(), bottom.clone(), kit.px(16.0));
                none.width.bind(move || width.get());
                none.y.bind(move || above.get() + gap.get());
            }
            let (y, height) = (none.y.clone(), none.implicit_height.clone());
            bottom = Memo::new(move || y.get() + height.get());
        } else {
            let label = kit.text(style::LABEL_MEDIUM, roles::ON_SURFACE_VARIANT, "Pictures");
            content.add_child(&label);
            {
                let (above, gap) = (bottom.clone(), kit.px(16.0));
                label.y.bind(move || above.get() + gap.get());
                let width = content.width.clone();
                label.width.bind(move || width.get());
            }
            let list = Flickable::new();
            content.add_child(&list.item);
            list.bounds_behavior.set(BoundsBehavior::StopAtBounds);
            list.item.clip.set(true);
            {
                let (width, above, gap) = (content.width.clone(), label.clone(), kit.px(4.0));
                let (y, height) = (above.y.clone(), above.implicit_height.clone());
                list.item.width.bind(move || width.get());
                list.item.y.bind(move || y.get() + height.get() + gap.get());
            }
            let column = Column::new();
            list.add_content(&column);
            {
                let width = list.item.width.clone();
                column.width.bind(move || width.get());
            }
            {
                let height = column.implicit_height.clone();
                list.content_height.bind(move || height.get());
            }
            {
                let (content_height, shown) = (
                    list.content_height.clone(),
                    kit.px(LIST_ROW * VISIBLE_ROWS as f32),
                );
                list.item
                    .height
                    .bind(move || content_height.get().min(shown.get()));
            }
            for path in &images {
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let row = Rectangle::new();
                column.add_child(&row);
                kit.bind_px(&row.implicit_height, LIST_ROW);
                kit.bind_px(&row.radius, 8.0);
                {
                    let width = column.width.clone();
                    row.width.bind(move || width.get());
                }
                {
                    let (text, path, color) = (
                        field.input.text.clone(),
                        path.to_string_lossy().into_owned(),
                        kit.theme.color(roles::SECONDARY_CONTAINER),
                    );
                    row.color.bind(move || {
                        if text.get() == path {
                            color.get()
                        } else {
                            Color::TRANSPARENT
                        }
                    });
                }
                let label = kit.text(style::BODY_LARGE, roles::ON_SURFACE, &name);
                row.add_child(&label);
                label.elide.set(Elide::End);
                label.vertical_alignment.set(VAlign::Center);
                {
                    let (width, height, margin) =
                        (row.width.clone(), row.height.clone(), kit.px(16.0));
                    label.x.bind({
                        let margin = margin.clone();
                        move || margin.get()
                    });
                    label
                        .width
                        .bind(move || (width.get() - 2.0 * margin.get()).max(0.0));
                    label.height.bind(move || height.get());
                }
                let interaction = clickable(&row, None);
                kit.state_layer(&row, roles::ON_SURFACE, &interaction);
                {
                    let (text, path) = (
                        field.input.text.clone(),
                        path.to_string_lossy().into_owned(),
                    );
                    interaction
                        .clicked
                        .connect(move |()| text.set(path.clone()))
                        .detach();
                }
                let accessible = row.accessible();
                accessible.role.set(Role::Button);
                accessible.name.set(name);
                rows.push((path.clone(), row.item.clone()));
            }
            let (y, height) = (list.item.y.clone(), list.item.height.clone());
            bottom = Memo::new(move || y.get() + height.get());
        }
        content.implicit_height.bind(move || bottom.get());
        let this = self.this.clone();
        // The dialog's items are destroyed when a button closes it, before the button's action runs: the text the
        // action takes is kept here.
        let typed: Rc<RefCell<String>> = Rc::new(RefCell::new(initial.to_owned()));
        {
            let (text, typed) = (field.input.text.clone(), typed.clone());
            content.scope().effect(move || {
                *typed.borrow_mut() = text.get();
            });
        }
        self.overlay.dialog(DialogSpec {
            title: "Choose wallpaper".to_owned(),
            text: String::new(),
            content: Some(content),
            buttons: vec![
                DialogButton {
                    label: "Cancel".to_owned(),
                    action: Rc::new(|| {}),
                },
                DialogButton {
                    label: "Choose".to_owned(),
                    action: Rc::new(move || {
                        if let Some(control) = this.upgrade() {
                            control.apply(&typed.borrow());
                        }
                    }),
                },
            ],
        });
        *self.chooser.borrow_mut() = Some(Chooser {
            input: field.input.clone(),
            rows,
        });
    }

    /// The open (or last opened) dialog's field and list (tests).
    #[cfg(test)]
    pub(in crate::pages::shell) fn chooser(&self) -> Option<Chooser> {
        self.chooser.borrow().clone()
    }
}

impl Control for WallpaperControl {
    fn item(&self) -> &Item {
        &self.root
    }

    fn placement(&self) -> Placement {
        Placement::Below
    }

    fn value_text(&self) -> Memo<String> {
        self.text.clone()
    }

    fn parts(&self) -> Vec<(&'static str, Item)> {
        vec![
            ("choose", self.choose.clone()),
            ("reset", self.reset.clone()),
        ]
    }
}
