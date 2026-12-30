// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/Widgets/SettingsSwatchGrid.qml, SettingsFontDropdownRow.qml,
//   SettingsWallpaperThumb.qml, SettingsDisplayPicker.qml (and DCommon/Widgets/DColorSwatch.qml, DTextField.qml with
//   echo off)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: the controls the build of 26 December did not have: a password field (the typed text leaves the field as a
// `hypertk_dbus::Secret`), the `HH:MM` parser of the time control (controls/time.rs), a swatch grid with a custom
// colour, a font over a Pango text (family menu from fontconfig's list and a size stepper), a path with a chooser
// dialog and an image preview, and a checklist of the compositor's outputs. DMS's widgets draw from DMS's own services; these draw from
// the bound value.
//
// Owner: settings-core.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use hypertk::a11y::Role;
use hypertk::core::geom::Color;
use hypertk::dconf::Variant;
use hypertk::image::ImageSource;
use hypertk::scene::FillMode;
use hypertk::text::Elide;
use hypertk::text_input::EchoMode;
use hypertk::{ClippingRectangle, Image, Item, Memo, Prop, Rectangle, VAlign};

use super::color::{color_of_value, open_color_dialog, swatch, value_of_color};
use super::parts::{Parts, checked_states, clickable};
use super::spin_box::number_box;
use super::{
    Control, ControlContext, FileKind, NumberParams, Placement, Swatch, Unit, format_number,
};
use crate::data::{BoundValue, ColorEncoding};
use crate::style;
use crate::theme::roles;

/// The text a secret shows everywhere (the layout report, accessible values, logs).
pub const SECRET_TEXT: &str = "••••";

/// Lays out items in a row with `gap` dp between them; the row's implicit size follows them.
pub(crate) fn row_of(kit: &Parts, items: &[Item], gap: f32) -> Item {
    let row = Item::new();
    let gap = kit.px(gap);
    let mut previous: Option<Item> = None;
    for item in items {
        row.add_child(item);
        match &previous {
            Some(left) => {
                let (x, width, gap) = (left.x.clone(), left.width.clone(), gap.clone());
                item.x.bind(move || x.get() + width.get() + gap.get());
            }
            None => item.x.set(0.0),
        }
        {
            let (height, own) = (row.height.clone(), item.height.clone());
            item.y
                .bind(move || ((height.get() - own.get()) / 2.0).max(0.0).round());
        }
        previous = Some(item.clone());
    }
    if let Some(last) = &previous {
        let (x, width) = (last.x.clone(), last.width.clone());
        row.implicit_width.bind(move || x.get() + width.get());
    }
    let heights: Vec<Memo<f32>> = items
        .iter()
        .map(|item| {
            let height = item.height.clone();
            Memo::new(move || height.get())
        })
        .collect();
    row.implicit_height
        .bind(move || heights.iter().map(Memo::get).fold(0.0, f32::max));
    row
}

/// A password field (DMS `DTextField` with echo off): the stored value never shows; typing a new one and pressing
/// Return or leaving the field writes it, then the field is emptied (the text overwritten).
pub struct PasswordControl {
    root: Item,
    text: Memo<String>,
}

impl PasswordControl {
    /// Builds the control on the context's value.
    pub fn new(context: &ControlContext, placeholder: &str) -> Rc<PasswordControl> {
        let kit = context.parts();
        let field = kit.field(false, None);
        let root = field.item.clone();
        {
            let enabled = context.enabled.clone();
            root.enabled.bind(move || enabled.get());
        }
        let input = field.input.clone();
        input.echo_mode.set(EchoMode::Password);
        input
            .input_method_hints
            .set(hypertk::text_input::InputMethodHints::SENSITIVE_DATA);
        let has_value = {
            let value = context.value.value();
            Memo::new(move || value.get().as_str().is_some_and(|text| !text.is_empty()))
        };
        {
            let (has_value, placeholder) = (has_value.clone(), placeholder.to_owned());
            input.placeholder_text.bind(move || {
                if has_value.get() {
                    SECRET_TEXT.to_owned()
                } else {
                    placeholder.clone()
                }
            });
        }
        {
            // The handler holds the field (the field's signal lives as long as the field).
            let (value, field_input) = (context.value.clone(), input.clone());
            input
                .editing_finished
                .connect(move |()| {
                    let taken = field_input.take_text();
                    if taken.is_empty() {
                        return;
                    }
                    if let Err(error) = value.set(Variant::String(taken.into_string())) {
                        log::debug!("settings: {}: {error}", value.info().key.path());
                    }
                })
                .detach();
        }
        let accessible = root.accessible();
        accessible.role.set(Role::PasswordInput);
        accessible.name.set(context.label.clone());
        Rc::new(PasswordControl {
            root,
            text: {
                let has_value = has_value.clone();
                Memo::new(move || {
                    if has_value.get() {
                        SECRET_TEXT.to_owned()
                    } else {
                        String::new()
                    }
                })
            },
        })
    }
}

impl Control for PasswordControl {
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
        vec![("field", self.root.clone())]
    }
}

/// `HH:MM` as (hours, minutes); `None` when it is not a time of day.
pub fn parse_time(text: &str) -> Option<(u32, u32)> {
    let (hours, minutes) = text.trim().split_once(':')?;
    let (hours, minutes): (u32, u32) = (hours.trim().parse().ok()?, minutes.trim().parse().ok()?);
    (hours < 24 && minutes < 60).then_some((hours, minutes))
}

/// A swatch grid (DMS `SettingsSwatchGrid`): one round swatch per value, the selected one ringed; a last swatch
/// opens the colour dialog and writes `#rrggbb`.
pub struct SwatchesControl {
    root: Item,
    text: Memo<String>,
    parts: Vec<(&'static str, Item)>,
}

impl SwatchesControl {
    /// Builds the control on the context's value.
    pub fn new(
        context: &ControlContext,
        swatches: Vec<Swatch>,
        custom: bool,
    ) -> Rc<SwatchesControl> {
        let kit = context.parts();
        let mut items = Vec::new();
        let mut parts: Vec<(&'static str, Item)> = Vec::new();
        const NAMES: [&str; 12] = [
            "swatch0", "swatch1", "swatch2", "swatch3", "swatch4", "swatch5", "swatch6", "swatch7",
            "swatch8", "swatch9", "swatch10", "swatch11",
        ];
        for (index, entry) in swatches.iter().enumerate() {
            let selected = {
                let (value, wanted) = (context.value.value(), entry.value.clone());
                Memo::new(move || same_choice(&value.get(), &wanted))
            };
            let item = ring(
                &kit,
                swatch(&kit, Prop::new(Some(entry.color)).read_only(), 32.0),
                selected.clone(),
            );
            let interaction = clickable(&item, Some(context.enabled.clone()));
            {
                let (value, wanted) = (context.value.clone(), entry.value.clone());
                interaction
                    .clicked
                    .connect(move |()| {
                        if let Err(error) = value.set(wanted.clone()) {
                            log::debug!("settings: {}: {error}", value.info().key.path());
                        }
                    })
                    .detach();
            }
            let accessible = item.accessible();
            accessible.role.set(Role::RadioButton);
            accessible.name.set(entry.label.clone());
            accessible
                .states
                .bind(move || checked_states(selected.get()));
            if let Some(name) = NAMES.get(index) {
                parts.push((name, item.clone()));
            }
            items.push(item);
        }
        if custom {
            let known: Vec<Variant> = swatches.iter().map(|entry| entry.value.clone()).collect();
            let current = {
                let value = context.value.value();
                Memo::new(move || color_of_value(&value.get(), ColorEncoding::Hex))
            };
            let selected = {
                let (value, known) = (context.value.value(), known.clone());
                Memo::new(move || {
                    let value = value.get();
                    !known.iter().any(|entry| same_choice(&value, entry))
                })
            };
            let inner = swatch(&kit, current.clone(), 32.0);
            let plus = kit.style.icon("colorize", style::ICON_SIZE_MEDIUM);
            inner.add_child(&plus);
            plus.anchors().center_in(Some(&inner));
            kit.bind_color(&plus.color, roles::ON_SURFACE, None);
            let item = ring(&kit, inner, selected.clone());
            let interaction = clickable(&item, Some(context.enabled.clone()));
            {
                let (kit, overlay, value, label) = (
                    kit.clone(),
                    context.page.overlay.clone(),
                    context.value.clone(),
                    context.label.clone(),
                );
                interaction
                    .clicked
                    .connect(move |()| {
                        let initial = current
                            .get_untracked()
                            .unwrap_or_else(|| Color::new(0.21, 0.52, 0.89, 1.0));
                        let value = value.clone();
                        let _ = open_color_dialog(
                            &kit,
                            &overlay,
                            &label,
                            initial,
                            ColorEncoding::Hex,
                            false,
                            Rc::new(move |color| {
                                if let Some(color) = color {
                                    let written = value_of_color(color, ColorEncoding::Hex, "s");
                                    if let Err(error) = value.set(written) {
                                        log::debug!(
                                            "settings: {}: {error}",
                                            value.info().key.path()
                                        );
                                    }
                                }
                            }),
                        );
                    })
                    .detach();
            }
            let accessible = item.accessible();
            accessible.role.set(Role::Button);
            accessible.name.set("Custom colour".to_owned());
            accessible
                .states
                .bind(move || checked_states(selected.get()));
            parts.push(("custom", item.clone()));
            items.push(item);
        }
        let root = row_of(&kit, &items, style::SPACING_S);
        let accessible = root.accessible();
        accessible.role.set(Role::Group);
        accessible.name.set(context.label.clone());
        let text = {
            let (value, swatches) = (context.value.value(), swatches.clone());
            Memo::new(move || {
                let value = value.get();
                swatches
                    .iter()
                    .find(|entry| same_choice(&value, &entry.value))
                    .map_or_else(
                        || value.as_str().unwrap_or_default().to_owned(),
                        |entry| entry.label.clone(),
                    )
            })
        };
        Rc::new(SwatchesControl { root, text, parts })
    }
}

/// Whether a value is a swatch's (colours compared case-insensitively).
fn same_choice(value: &Variant, wanted: &Variant) -> bool {
    match (value.as_str(), wanted.as_str()) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        _ => value == wanted,
    }
}

/// A swatch with DMS's selection ring (`primary`, 2 dp, 2 dp apart).
fn ring(kit: &Parts, inner: Item, selected: Memo<bool>) -> Item {
    let outer = Rectangle::new();
    kit.bind_px(&outer.implicit_width, 40.0);
    kit.bind_px(&outer.implicit_height, 40.0);
    outer.color.set(Color::TRANSPARENT);
    {
        kit.bind_pill(&outer);
    }
    {
        let (selected, px) = (selected.clone(), kit.px(2.0));
        outer
            .border_width
            .bind(move || if selected.get() { px.get() } else { 0.0 });
    }
    kit.bind_color(&outer.border_color, roles::PRIMARY, None);
    outer.add_child(&inner);
    inner.anchors().center_in(Some(&outer));
    outer.item.clone()
}

/// A Pango font text (`Family Size`) as (family, size); a text without a trailing number is a family at 11.
pub fn parse_font(text: &str) -> (String, f64) {
    let text = text.trim();
    match text.rsplit_once(' ') {
        Some((family, size)) => match size.parse::<f64>() {
            Ok(size) if size > 0.0 => (family.trim().to_owned(), size),
            _ => (text.to_owned(), 11.0),
        },
        None => (text.to_owned(), 11.0),
    }
}

/// The families of `fc-list : family` output: the first name of each line, sorted, without repeats.
pub fn font_families_of(output: &str) -> Vec<String> {
    let mut families: Vec<String> = output
        .lines()
        .filter_map(|line| line.split(',').next())
        .map(|name| name.trim().replace("\\-", "-"))
        .filter(|name| !name.is_empty())
        .collect();
    families.sort_by_key(|name| name.to_lowercase());
    families.dedup();
    families
}

/// A font (DMS `SettingsFontDropdownRow`): a family dropdown (fontconfig's families, read once per control with
/// `fc-list : family`) and a size stepper over a Pango font text.
pub struct FontControl {
    root: Item,
    text: Memo<String>,
    parts: Vec<(&'static str, Item)>,
}

impl FontControl {
    /// Builds the control on the context's value.
    pub fn new(context: &ControlContext) -> Rc<FontControl> {
        let kit = Kit::new(&context.page);
        let font = {
            let value = context.value.value();
            Memo::new(move || parse_font(value.get().as_str().unwrap_or_default()))
        };
        let families: Prop<Vec<String>> = Prop::new(Vec::new());
        {
            let families = families.clone();
            let program = context.page.services.config().programs.fc_list.clone();
            context
                .page
                .services
                .run_program(
                    &program,
                    &[":", "family"],
                    &[],
                    move |output| match output {
                        Ok(output) if output.status.success() => {
                            families
                                .set(font_families_of(&String::from_utf8_lossy(&output.stdout)));
                        }
                        Ok(output) => log::debug!("settings: fc-list: {}", output.status),
                        Err(error) => log::debug!("settings: fc-list: {error}"),
                    },
                );
        }
        let labels = {
            let (families, font) = (families.clone(), font.clone());
            Memo::new(move || {
                let mut list = families.get();
                let current = font.get().0;
                if !current.is_empty() && !list.contains(&current) {
                    list.insert(0, current);
                }
                list
            })
        };
        let current = {
            let (labels, font) = (labels.clone(), font.clone());
            Memo::new(move || {
                let family = font.get().0;
                labels.get().iter().position(|label| *label == family)
            })
        };
        let write = {
            let value = context.value.clone();
            Rc::new(move |family: String, size: f64| {
                let text = format!("{family} {}", format_number(size, &size_params()));
                if let Err(error) = value.set(Variant::String(text)) {
                    log::debug!("settings: {}: {error}", value.info().key.path());
                }
            })
        };
        let dropdown = {
            let (labels, font, write) = (labels.clone(), font.clone(), write.clone());
            kit.dropdown(
                labels.clone(),
                current,
                context.enabled.clone(),
                Rc::new(move |index| {
                    if let Some(family) = labels.get_untracked().get(index).cloned() {
                        write(family, font.get_untracked().1);
                    }
                }),
            )
        };
        {
            let px = kit.parts().px(220.0);
            dropdown.implicit_width.bind(move || px.get());
        }
        let size = number_box(
            &kit.parts(),
            size_params(),
            {
                let font = font.clone();
                Memo::new(move || font.get().1)
            },
            {
                let (font, write) = (font.clone(), write.clone());
                Rc::new(move |size| write(font.get_untracked().0, size))
            },
            context.enabled.clone(),
            "size",
        );
        let root = row_of(
            &kit.parts(),
            &[dropdown.clone(), size.item.clone()],
            style::SPACING_S,
        );
        let accessible = root.accessible();
        accessible.role.set(Role::Group);
        accessible.name.set(context.label.clone());
        Rc::new(FontControl {
            root,
            text: {
                let value = context.value.value();
                Memo::new(move || value.get().as_str().unwrap_or_default().to_owned())
            },
            parts: vec![("family", dropdown), ("size", size.field.clone())],
        })
    }
}

/// The font size stepper's parameters (Pango sizes in points).
fn size_params() -> NumberParams {
    NumberParams {
        min: 4.0,
        max: 72.0,
        step: 1.0,
        decimals: 0,
        integer: false,
        unit: Unit::None,
    }
}

/// A path with a chooser dialog (images with DMS `SettingsWallpaperThumb`'s 16:10 preview); `''` means none.
pub struct FileControl {
    root: Item,
    text: Memo<String>,
    parts: Vec<(&'static str, Item)>,
}

impl FileControl {
    /// Builds the control on the context's value.
    pub fn new(context: &ControlContext, kind: FileKind) -> Rc<FileControl> {
        let kit = Kit::new(&context.page);
        let parts_kit = kit.parts();
        let path = {
            let value = context.value.value();
            Memo::new(move || value.get().as_str().unwrap_or_default().to_owned())
        };
        let mut items: Vec<Item> = Vec::new();
        if kind == FileKind::Image {
            let frame = ClippingRectangle::new();
            parts_kit.bind_px(&frame.implicit_width, 160.0);
            parts_kit.bind_px(&frame.implicit_height, 100.0);
            parts_kit.bind_shape_props(&frame.radius, &frame.width, &frame.height, style::RADIUS_M);
            let back = Rectangle::new();
            frame.add_child(&back);
            back.anchors().fill(Some(&frame));
            parts_kit.bind_color(&back.color, crate::theme::Surface::Control.role(), None);
            let image = Image::new();
            frame.add_child(&image);
            image.anchors().fill(Some(&frame));
            image.fill_mode.set(FillMode::PreserveAspectCrop);
            {
                let path = path.clone();
                image.source.bind(move || {
                    let path = path.get();
                    if path.is_empty() {
                        None
                    } else {
                        Some(ImageSource::Path(PathBuf::from(path)))
                    }
                });
            }
            let empty = parts_kit.style.icon("image", style::ICON_SIZE_LARGE);
            frame.add_child(&empty);
            empty.anchors().center_in(Some(&frame));
            parts_kit.bind_color(&empty.color, roles::ON_SURFACE_VARIANT, None);
            {
                let path = path.clone();
                empty.visible.bind(move || path.get().is_empty());
            }
            items.push(frame.item.clone());
        }
        let name = parts_kit.text(style::BODY_MEDIUM, roles::ON_SURFACE_VARIANT, "");
        name.elide.set(Elide::Middle);
        name.vertical_alignment.set(VAlign::Center);
        {
            let path = path.clone();
            name.text.bind(move || {
                let path = path.get();
                if path.is_empty() {
                    "None".to_owned()
                } else {
                    PathBuf::from(&path)
                        .file_name()
                        .map_or(path.clone(), |name| name.to_string_lossy().into_owned())
                }
            });
        }
        {
            let px = parts_kit.px(200.0);
            let natural = name.implicit_width.clone();
            name.width.bind(move || natural.get().min(px.get()));
        }
        items.push(name.item.clone());
        let choose_label = match kind {
            FileKind::Image => "Choose image",
            FileKind::Video => "Choose video",
            FileKind::Directory => "Choose folder",
            FileKind::Any => "Choose file",
        };
        let choose = {
            let (overlay, value, label, path) = (
                context.page.overlay.clone(),
                context.value.clone(),
                context.label.clone(),
                path.clone(),
            );
            let start_dir = match kind {
                FileKind::Image => context.page.services.config().pictures_dir.clone(),
                FileKind::Video => context
                    .page
                    .services
                    .config()
                    .home
                    .as_ref()
                    .map(|home| home.join("Videos")),
                _ => context.page.services.config().home.clone(),
            };
            kit.button(
                Prop::new(choose_label.to_owned()).read_only(),
                Some("folder_open"),
                ButtonStyle::Tonal,
                context.enabled.clone(),
                Rc::new(move || {
                    let current = path.get_untracked();
                    let start = if current.is_empty() {
                        start_dir.clone().filter(|dir| dir.is_dir())
                    } else {
                        Some(PathBuf::from(current))
                    };
                    let value = value.clone();
                    overlay.choose_file(
                        &label,
                        kind,
                        start,
                        Box::new(move |chosen| {
                            if let Some(chosen) = chosen
                                && let Err(error) =
                                    value.set(Variant::String(chosen.display().to_string()))
                            {
                                log::debug!("settings: {}: {error}", value.info().key.path());
                            }
                        }),
                    );
                }),
            )
        };
        let clear = {
            let (value, path) = (context.value.clone(), path.clone());
            let enabled = {
                let (enabled, path) = (context.enabled.clone(), path.clone());
                Memo::new(move || enabled.get() && !path.get().is_empty())
            };
            kit.button(
                Prop::new(
                    if kind == FileKind::Image {
                        "Use default"
                    } else {
                        "Clear"
                    }
                    .to_owned(),
                )
                .read_only(),
                None,
                ButtonStyle::Text,
                enabled,
                Rc::new(move || {
                    if let Err(error) = value.set(Variant::String(String::new())) {
                        log::debug!("settings: {}: {error}", value.info().key.path());
                    }
                }),
            )
        };
        items.push(choose.clone());
        items.push(clear.clone());
        let root = row_of(&parts_kit, &items, style::SPACING_M);
        let accessible = root.accessible();
        accessible.role.set(Role::Group);
        accessible.name.set(context.label.clone());
        Rc::new(FileControl {
            root,
            text: path,
            parts: vec![("choose", choose), ("clear", clear)],
        })
    }
}

impl Control for FileControl {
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
        self.parts.clone()
    }
}

/// A checklist of the compositor's outputs (DMS `SettingsDisplayPicker`) over an `as` value: the outputs HyperWM
/// reports and those the value names (an empty list means every output: "All screens").
pub struct OutputPickerControl {
    root: Item,
    text: Memo<String>,
    _rows: RefCell<Vec<Item>>,
}

impl OutputPickerControl {
    /// Builds the control on the context's value.
    pub fn new(context: &ControlContext) -> Rc<OutputPickerControl> {
        let kit = context.parts();
        let selected = {
            let value = context.value.value();
            Memo::new(move || {
                value
                    .get()
                    .as_strv()
                    .map(|names| {
                        names
                            .iter()
                            .map(|name| (*name).to_owned())
                            .collect::<Vec<String>>()
                    })
                    .unwrap_or_default()
            })
        };
        let names = {
            let (monitors, selected) = (context.page.compositor.monitors(), selected.clone());
            Memo::new(move || {
                let mut names: Vec<String> = monitors
                    .get()
                    .iter()
                    .map(|monitor| monitor.name.clone())
                    .collect();
                for name in selected.get() {
                    if !names.contains(&name) {
                        names.push(name);
                    }
                }
                names
            })
        };
        let root = Item::new();
        let control = Rc::new(OutputPickerControl {
            root: root.clone(),
            text: {
                let selected = selected.clone();
                Memo::new(move || {
                    let selected = selected.get();
                    if selected.is_empty() {
                        "All screens".to_owned()
                    } else {
                        selected.join(", ")
                    }
                })
            },
            _rows: RefCell::new(Vec::new()),
        });
        {
            let (weak, kit, value, enabled) = (
                Rc::downgrade(&control),
                kit.clone(),
                context.value.clone(),
                context.enabled.clone(),
            );
            root.scope().effect(move || {
                let names = names.get();
                let Some(control) = weak.upgrade() else {
                    return;
                };
                hypertk::untracked(|| control.rebuild(&kit, &names, &value, &enabled, &selected));
            });
        }
        let accessible = root.accessible();
        accessible.role.set(Role::List);
        accessible.name.set(context.label.clone());
        control
    }

    /// One checkbox row per output name.
    fn rebuild(
        &self,
        kit: &Parts,
        names: &[String],
        value: &BoundValue,
        enabled: &Memo<bool>,
        selected: &Memo<Vec<String>>,
    ) {
        for row in self._rows.borrow_mut().drain(..) {
            row.destroy();
        }
        let height = kit.px(style::LIST_ITEM_HEIGHT - style::SPACING_S * 2.0);
        let mut rows = Vec::new();
        let shown: Vec<String> = if names.is_empty() {
            Vec::new()
        } else {
            names.to_vec()
        };
        for (index, name) in shown.iter().enumerate() {
            let row = Item::new();
            self.root.add_child(&row);
            {
                let width = self.root.width.clone();
                row.width.bind(move || width.get());
            }
            {
                let height = height.clone();
                row.height.bind(move || height.get());
            }
            {
                let height = height.clone();
                row.y.bind(move || height.get() * index as f32);
            }
            let checked = {
                let (selected, name) = (selected.clone(), name.clone());
                Memo::new(move || selected.get().contains(&name))
            };
            let check = kit.checkbox(checked.clone(), enabled.clone());
            row.add_child(&check);
            check.anchors().vertical_center(Some(row.vertical_center()));
            let label = kit.text(style::BODY_MEDIUM, roles::ON_SURFACE, name);
            row.add_child(&label);
            label.anchors().vertical_center(Some(row.vertical_center()));
            {
                let (x, width, gap) = (
                    check.x.clone(),
                    check.width.clone(),
                    kit.px(style::SPACING_S),
                );
                label.x.bind(move || x.get() + width.get() + gap.get());
            }
            let interaction = clickable(&row, Some(enabled.clone()));
            {
                let (value, name, selected) = (value.clone(), name.clone(), selected.clone());
                interaction
                    .clicked
                    .connect(move |()| {
                        let mut list = selected.get_untracked();
                        if let Some(at) = list.iter().position(|known| *known == name) {
                            list.remove(at);
                        } else {
                            list.push(name.clone());
                        }
                        if let Err(error) = value.set(Variant::string_array(&list)) {
                            log::debug!("settings: {}: {error}", value.info().key.path());
                        }
                    })
                    .detach();
            }
            let accessible = row.accessible();
            accessible.role.set(Role::CheckBox);
            accessible.name.set(name.clone());
            accessible
                .states
                .bind(move || checked_states(checked.get()));
            rows.push(row);
        }
        if shown.is_empty() {
            let note = kit.text(
                style::BODY_SMALL,
                roles::ON_SURFACE_VARIANT,
                "No screens reported by the compositor",
            );
            self.root.add_child(&note);
            rows.push(note.item.clone());
        }
        let count = shown.len().max(1);
        self.root
            .implicit_height
            .bind(move || height.get() * count as f32);
        *self._rows.borrow_mut() = rows;
    }
}

impl Control for OutputPickerControl {
    fn item(&self) -> &Item {
        &self.root
    }

    fn placement(&self) -> Placement {
        Placement::Below
    }

    fn value_text(&self) -> Memo<String> {
        self.text.clone()
    }
}

impl Control for SwatchesControl {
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
        self.parts.clone()
    }
}

impl Control for FontControl {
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
        self.parts.clone()
    }
}

use super::{ButtonStyle, Kit};
