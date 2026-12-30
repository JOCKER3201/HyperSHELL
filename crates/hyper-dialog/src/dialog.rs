// hyper-shell, no QML counterpart: the dialog window. Its look is the QML shell's Material 3 basic dialog
// (Modules/Home/UninstallDialog.qml: the card, the heading, the message, the text buttons); its behaviour is
// hyper-dialog's own contract for HyperWM's `hyperwm-dialog` (docs/DIALOG.md sections 5 and 6).
//
// Owner: app-dialog.

use std::cell::{Cell, RefCell};
use std::io::Write;
use std::process::ExitCode;
use std::rc::Rc;

use hypertk::a11y::Role;
use hypertk::core::geom::Size;
use hypertk::focus::is_press;
use hypertk::input::DeviceSet;
use hypertk::shape::Shape;
use hypertk::text::{Elide, Family, LineHeight, Weight, Wrap};
use hypertk::{
    App, AppOptions, Column, HAlign, HoverHandler, Item, Memo, Prop, Rectangle, Signal, TapHandler,
    Text, TextFormat, ToplevelOptions, ToplevelWindow, VAlign,
};
use hypertk_svc_hyperwm::{Ipc, Monitor, SocketPaths};

use crate::cli::Args;
use crate::settings::ShellSettings;
use crate::theme::{self, DialogColors};
use crate::{fonts, metrics};

/// The card's width bounds and preferred width (dp), the screen margin (dp).
pub const CARD_MIN_WIDTH_DP: f32 = 280.0;
pub const CARD_MAX_WIDTH_DP: f32 = 560.0;
pub const CARD_PREFERRED_WIDTH_DP: f32 = 400.0;
pub const SCREEN_MARGIN_DP: f32 = 24.0;
/// The card's padding, corner radius and column spacing (dp).
pub const PADDING_DP: f32 = 24.0;
pub const RADIUS_DP: f32 = 28.0;
pub const SPACING_DP: f32 = 16.0;
/// The heading's size; the message's size and fixed line height (dp).
pub const TITLE_SIZE_DP: f32 = 24.0;
pub const TEXT_SIZE_DP: f32 = 14.0;
pub const TEXT_LINE_HEIGHT_DP: f32 = 20.0;
/// The button row's spacing and top padding (dp).
pub const BUTTON_SPACING_DP: f32 = 8.0;
pub const BUTTON_ROW_TOP_PADDING_DP: f32 = 8.0;
/// A text button's height, side padding and label size (dp), label weight.
pub const BUTTON_HEIGHT_DP: f32 = 40.0;
pub const BUTTON_SIDE_PADDING_DP: f32 = 12.0;
pub const BUTTON_LABEL_SIZE_DP: f32 = 14.0;
#[allow(
    dead_code,
    reason = "the contract's constant, the weight the QML asks for; BUTTON_LABEL_DRAWN_WEIGHT is what is drawn"
)]
pub const BUTTON_LABEL_WEIGHT: u16 = 500;
/// The weight the label is drawn at: 400. The QML runtime draws Google Sans Flex, a variable font, at its default
/// instance where a text asks for `Font.Medium` (UninstallDialog.qml's buttons), and the owner chose that look for
/// every `Font.Medium` text of the shell (docs/SHELL.md, hyper-shell's `widgets::icon::MEDIUM`).
pub const BUTTON_LABEL_DRAWN_WEIGHT: u16 = 400;
/// The app id and window class of the dialog: the program name HyperWM runs (helpers/async_dialog_box.rs), which
/// rules and tests know it by.
pub const APP_ID: &str = "hyperwm-dialog";
/// The state layer's opacity: pressed, hovered, focused by the keyboard.
pub const STATE_PRESSED: f32 = 0.12;
pub const STATE_HOVERED: f32 = 0.08;
pub const STATE_FOCUSED: f32 = 0.08;
/// The dev hook's variable.
pub const REPORT_LAYOUT_VARIABLE: &str = "HYPER_DIALOG_REPORT_LAYOUT";

/// The card's width: `min(560, max(280, min(screen width − 48, 400)))` dp, in logical pixels.
pub fn card_width(screen_width: f32, dp: f32) -> f32 {
    let preferred = (screen_width - 2.0 * SCREEN_MARGIN_DP * dp).min(CARD_PREFERRED_WIDTH_DP * dp);
    preferred
        .max(CARD_MIN_WIDTH_DP * dp)
        .min(CARD_MAX_WIDTH_DP * dp)
}

/// How the dialog ended.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Outcome {
    /// A button: its label.
    Answer(String),
    /// Escape, the compositor's close, or a window without buttons closed.
    Closed,
}

/// What a key does (`ButtonFocus::handle_key`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeyAction {
    /// Nothing (also a focus move: the view redraws from `focused`).
    None,
    /// Answer with the button of that index.
    Answer(usize),
    /// Close without an answer.
    Close,
}

/// The keyboard focus among the buttons; none at the start.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ButtonFocus {
    pub count: usize,
    pub focused: Option<usize>,
}

impl ButtonFocus {
    pub fn new(count: usize) -> ButtonFocus {
        ButtonFocus {
            count,
            focused: None,
        }
    }

    /// Tab, Right: the next button (from none the first; after the last the first).
    pub fn next(&mut self) {
        if self.count == 0 {
            return;
        }
        self.focused = Some(match self.focused {
            Some(index) if index + 1 < self.count => index + 1,
            _ => 0,
        });
    }

    /// Shift+Tab, Left: the previous button (from none the last; before the first the last).
    pub fn previous(&mut self) {
        if self.count == 0 {
            return;
        }
        self.focused = Some(match self.focused {
            Some(index) if index > 0 && index <= self.count => index - 1,
            _ => self.count - 1,
        });
    }

    /// A key press by xkb keysym name (`Tab`, `ISO_Left_Tab`, `Left`, `Right`, `Return`, `KP_Enter`, `space`,
    /// `Escape`) with Shift's state.
    pub fn handle_key(&mut self, name: &str, shift: bool) -> KeyAction {
        match name {
            "Tab" if shift => self.previous(),
            "Tab" | "Right" => self.next(),
            "ISO_Left_Tab" | "Left" => self.previous(),
            "Return" | "KP_Enter" | "space" => {
                return match self.focused {
                    Some(index) if index < self.count => KeyAction::Answer(index),
                    _ => KeyAction::None,
                };
            }
            "Escape" => return KeyAction::Close,
            _ => {}
        }
        KeyAction::None
    }
}

/// Whether the dialog uses a key (the view accepts those and leaves the others to the toolkit).
fn is_dialog_key(name: &str) -> bool {
    matches!(
        name,
        "Tab" | "ISO_Left_Tab" | "Left" | "Right" | "Return" | "KP_Enter" | "space" | "Escape"
    )
}

/// A button's rectangle in window-local logical pixels (the dev hook).
#[derive(Clone, PartialEq, Debug)]
pub struct ButtonRect {
    pub label: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// The dev hook's report.
#[derive(Clone, PartialEq, Debug)]
pub struct LayoutReport {
    pub width: f32,
    pub height: f32,
    pub buttons: Vec<ButtonRect>,
}

impl LayoutReport {
    /// `hyper-dialog layout {"width":W,"height":H,"buttons":[{"label":…,"x":…,"y":…,"width":…,"height":…},…]}`.
    pub fn to_line(&self) -> String {
        let buttons: Vec<String> = self
            .buttons
            .iter()
            .map(|button| {
                format!(
                    "{{\"label\":{},\"x\":{},\"y\":{},\"width\":{},\"height\":{}}}",
                    json_string(&button.label),
                    json_number(button.x),
                    json_number(button.y),
                    json_number(button.width),
                    json_number(button.height),
                )
            })
            .collect();
        format!(
            "hyper-dialog layout {{\"width\":{},\"height\":{},\"buttons\":[{}]}}",
            json_number(self.width),
            json_number(self.height),
            buttons.join(",")
        )
    }
}

/// A number as JSON text, rounded to a thousandth.
fn json_number(value: f32) -> String {
    let rounded = (f64::from(value) * 1000.0).round() / 1000.0;
    if rounded == 0.0 {
        "0".to_owned()
    } else {
        rounded.to_string()
    }
}

/// A string as a JSON string literal.
fn json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// What the buttons' layout gives: each button's position inside the button area and the area's height.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct ButtonLayout {
    /// `(x, y)` of each button, in the area.
    pub positions: Vec<(f32, f32)>,
    /// The area's height: the top padding and the buttons.
    pub height: f32,
    /// Whether the buttons stack in a column.
    pub stacked: bool,
}

/// The buttons' layout: a row aligned right when it fits `available`, else a column aligned right
/// (Android's `ButtonBarLayout` stacking, which Material 3 dialogs keep).
pub(crate) fn layout_buttons(
    widths: &[f32],
    available: f32,
    spacing: f32,
    button_height: f32,
    top: f32,
) -> ButtonLayout {
    let count = widths.len();
    if count == 0 {
        return ButtonLayout {
            positions: Vec::new(),
            height: 0.0,
            stacked: false,
        };
    }
    let gaps = spacing * (count - 1) as f32;
    let total = widths.iter().sum::<f32>() + gaps;
    // Layout arithmetic in f32: a row that is wider by rounding noise still fits.
    if total <= available + 0.01 {
        let mut x = available - total;
        let positions = widths
            .iter()
            .map(|width| {
                let position = (x, top);
                x += width + spacing;
                position
            })
            .collect();
        ButtonLayout {
            positions,
            height: top + button_height,
            stacked: false,
        }
    } else {
        let positions = widths
            .iter()
            .enumerate()
            .map(|(index, width)| {
                (
                    available - width,
                    top + index as f32 * (button_height + spacing),
                )
            })
            .collect();
        ButtonLayout {
            positions,
            height: top + count as f32 * button_height + gaps,
            stacked: true,
        }
    }
}

/// The text of `Fonts.text` as `Text::font_families` takes it.
fn families(name: &str) -> Vec<Family> {
    match name.to_ascii_lowercase().as_str() {
        "sans-serif" | "sans" => vec![Family::SansSerif],
        "serif" => vec![Family::Serif],
        "monospace" | "mono" => vec![Family::Monospace],
        "system-ui" => vec![Family::SystemUi],
        "emoji" => vec![Family::Emoji],
        _ => vec![Family::Name(name.to_owned())],
    }
}

/// QML's `font.pixelSize` of a size: the property is an `int`, so Qt rounds the size it is given to whole pixels
/// (`qRound`: halves up), as hyper-shell's `widgets::icon::pixel_size` does.
fn pixel_size(size: f32) -> f32 {
    (size + 0.5).floor()
}

/// What the view's handlers share: the answer is given once.
struct Shared {
    done: Cell<bool>,
    labels: Vec<String>,
    finished: Signal<Outcome>,
}

impl Shared {
    /// Emits the outcome the first time only (a repeated key must not answer twice).
    fn finish(&self, outcome: Outcome) {
        if !self.done.replace(true) {
            self.finished.emit(outcome);
        }
    }

    fn answer(&self, index: usize) {
        if let Some(label) = self.labels.get(index) {
            self.finish(Outcome::Answer(label.clone()));
        }
    }
}

/// The dialog's item tree under a window's content item.
pub struct DialogView {
    /// The card (a `Rectangle` filling the window).
    pub card: Item,
    /// The card's rectangle (its corners follow the shape).
    #[cfg_attr(not(test), allow(dead_code, reason = "read by the tests"))]
    card_rectangle: Rectangle,
    /// The column inside the padding.
    pub column: Item,
    /// The buttons, in order.
    pub buttons: Vec<Item>,
    /// The keyboard focus.
    #[allow(
        dead_code,
        reason = "the contract's public field: the tests read the focus"
    )]
    pub focus: Rc<RefCell<ButtonFocus>>,
    /// Emitted once with the outcome (a button's tap or key, Escape).
    pub finished: Signal<Outcome>,
    /// The item the view was built under (the window's content item).
    root: Item,
    /// The buttons' labels.
    labels: Vec<String>,
    /// The state layers of the buttons (`Rectangle`s whose `opacity` is the state).
    #[cfg_attr(not(test), allow(dead_code, reason = "read by the tests"))]
    layers: Vec<Rectangle>,
    /// The button area and its layout.
    #[cfg_attr(not(test), allow(dead_code, reason = "read by the tests"))]
    area: Item,
    #[cfg_attr(not(test), allow(dead_code, reason = "read by the tests"))]
    layout: Memo<ButtonLayout>,
    /// The tree's own pieces: kept so that nothing is dropped while the view lives.
    _pieces: Vec<Box<dyn std::any::Any>>,
}

impl DialogView {
    /// Builds the tree under `root` for a card of `width` logical pixels at `dp` logical pixels per dp with the text
    /// font `font_family`; key handling on `root` (focus), taps and hovers on the buttons.
    pub fn new(
        root: &Item,
        args: &Args,
        colors: &DialogColors,
        font_family: &str,
        dp: f32,
        width: f32,
        shape: &Shape,
    ) -> DialogView {
        let padding = PADDING_DP * dp;
        let inner_width = (width - 2.0 * padding).max(0.0);
        let mut pieces: Vec<Box<dyn std::any::Any>> = Vec::new();
        let finished: Signal<Outcome> = Signal::new();
        let shared = Rc::new(Shared {
            done: Cell::new(false),
            labels: args.buttons.clone(),
            finished: finished.clone(),
        });
        let focus = Rc::new(RefCell::new(ButtonFocus::new(args.buttons.len())));
        let focused: Prop<Option<usize>> = Prop::new(None);

        let card = Rectangle::new();
        root.add_child(&card);
        card.width.set(width);
        // The card's corners follow HyperWM's window rounding (RADIUS_DP while it is unknown).
        shape.bind_rectangle(&card, move || RADIUS_DP * dp);
        card.color.set(colors.surface_container_high);
        {
            let accessible = card.accessible();
            accessible.role.set(Role::Dialog);
            accessible.name.set(args.title.clone());
        }

        let column = Column::new();
        card.add_child(&column);
        column.x.set(padding);
        column.y.set(padding);
        column.width.set(inner_width);
        column.spacing.set(SPACING_DP * dp);
        {
            let (height, card_height) = (column.implicit_height.clone(), card.height.clone());
            card_height.bind(move || height.get() + 2.0 * padding);
        }

        let text = |size_dp: f32, color| {
            let element = Text::new();
            element.width.set(inner_width);
            element.wrap_mode.set(Wrap::Word);
            element.font_families.set(families(font_family));
            element.font_size.set(pixel_size(size_dp * dp));
            element.color.set(color);
            element
        };
        if !args.title.is_empty() {
            let heading = text(TITLE_SIZE_DP, colors.surface_text);
            heading.text.set(args.title.clone());
            column.add_child(&heading);
            pieces.push(Box::new(heading));
        }
        if !args.text.is_empty() {
            let message = text(TEXT_SIZE_DP, colors.surface_variant_text);
            message.text_format.set(TextFormat::StyledText);
            message.text.set(crate::markup::to_styled(&args.text));
            message
                .line_height
                .set(LineHeight::Fixed(TEXT_LINE_HEIGHT_DP * dp));
            column.add_child(&message);
            pieces.push(Box::new(message));
        }

        // The button area: the row (or the column, when the row is too wide) aligned right.
        let area = Item::new();
        area.width.set(inner_width);
        let mut buttons = Vec::new();
        let mut layers = Vec::new();
        let mut implicit_widths: Vec<Prop<f32>> = Vec::new();
        let mut parts = Vec::new();
        for (index, label) in args.buttons.iter().enumerate() {
            let button = Item::new();
            let name = Text::new();
            name.text.set(label.clone());
            name.font_families.set(families(font_family));
            name.font_size.set(pixel_size(BUTTON_LABEL_SIZE_DP * dp));
            name.font_weight.set(Weight(BUTTON_LABEL_DRAWN_WEIGHT));
            name.color.set(colors.primary);
            name.elide.set(Elide::End);
            name.horizontal_alignment.set(HAlign::Center);
            name.vertical_alignment.set(VAlign::Center);
            {
                let natural = name.implicit_width.clone();
                button
                    .implicit_width
                    .bind(move || natural.get() + 2.0 * BUTTON_SIDE_PADDING_DP * dp);
            }
            button.implicit_height.set(BUTTON_HEIGHT_DP * dp);

            let layer = Rectangle::new();
            button.add_child(&layer);
            layer.anchors().fill(Some(&button));
            layer.color.set(colors.primary);
            shape.bind_pill_rectangle(&layer);
            button.add_child(&name);
            name.anchors().fill(Some(&button));

            let accessible = button.accessible();
            accessible.role.set(Role::Button);
            accessible.name.set(label.clone());
            {
                let shared = shared.clone();
                accessible
                    .activated
                    .connect(move |()| shared.answer(index))
                    .detach();
            }

            let hover = HoverHandler::new(&button);
            hover.accepted_devices.set(DeviceSet::POINTER);
            let tap = TapHandler::new(&button);
            {
                let shared = shared.clone();
                tap.tapped.connect(move |_| shared.answer(index)).detach();
            }
            {
                let (pressed, hovered, focused) =
                    (tap.pressed.clone(), hover.hovered.clone(), focused.clone());
                layer.opacity.bind(move || {
                    if pressed.get() {
                        STATE_PRESSED
                    } else if hovered.get() {
                        STATE_HOVERED
                    } else if focused.get() == Some(index) {
                        STATE_FOCUSED
                    } else {
                        0.0
                    }
                });
            }
            area.add_child(&button);
            implicit_widths.push(button.implicit_width.clone());
            buttons.push(button.clone());
            layers.push(layer.clone());
            parts.push((button, name, tap, hover));
        }
        let layout = {
            let (widths, spacing, height, top) = (
                implicit_widths,
                BUTTON_SPACING_DP * dp,
                BUTTON_HEIGHT_DP * dp,
                BUTTON_ROW_TOP_PADDING_DP * dp,
            );
            Memo::new(move || {
                // A button never gets wider than the column: its label is elided to fit.
                let widths: Vec<f32> = widths
                    .iter()
                    .map(|width| width.get().min(inner_width))
                    .collect();
                layout_buttons(&widths, inner_width, spacing, height, top)
            })
        };
        for (index, (button, name, _, _)) in parts.iter().enumerate() {
            let layout = layout.clone();
            let natural = button.implicit_width.clone();
            button.width.bind(move || natural.get().min(inner_width));
            {
                let layout = layout.clone();
                button
                    .x
                    .bind(move || layout.with(|layout| layout.positions[index].0));
            }
            button
                .y
                .bind(move || layout.with(|layout| layout.positions[index].1));
            let width = button.width.clone();
            name.width.bind(move || width.get());
        }
        if !buttons.is_empty() {
            let layout = layout.clone();
            area.implicit_height
                .bind(move || layout.with(|layout| layout.height));
            column.add_child(&area);
        }

        // Keys: the buttons' focus, Return and space answer, Escape closes.
        root.focus().set(true);
        {
            let (focus, focused, shared) = (focus.clone(), focused.clone(), shared.clone());
            root.on_key(move |event| {
                let Some(name) = event.keysym.name().filter(|name| is_dialog_key(name)) else {
                    return false;
                };
                if !is_press(event) {
                    return true;
                }
                let action = focus
                    .borrow_mut()
                    .handle_key(&name, event.modifiers.shift());
                focused.set(focus.borrow().focused);
                match action {
                    KeyAction::None => {}
                    KeyAction::Answer(index) => shared.answer(index),
                    KeyAction::Close => shared.finish(Outcome::Closed),
                }
                true
            })
            .detach();
        }

        let area_item = area.clone();
        pieces.push(Box::new(parts));
        pieces.push(Box::new(focused));
        pieces.push(Box::new(shared));
        let card_item = card.item.clone();
        let column_item = column.item.clone();
        let card_rectangle = card.clone();
        pieces.push(Box::new(card));
        pieces.push(Box::new(column));
        DialogView {
            card: card_item,
            card_rectangle,
            column: column_item,
            buttons,
            focus,
            finished,
            root: root.clone(),
            labels: args.buttons.clone(),
            layers,
            area: area_item,
            layout,
            _pieces: pieces,
        }
    }

    /// The card's height: the column's implicit height + 2 × padding (settled).
    pub fn implicit_height(&self) -> f32 {
        hypertk::settle();
        let padding = self.card_padding();
        self.column.implicit_height.get_untracked() + 2.0 * padding
    }

    /// The buttons' rectangles for the dev hook.
    pub fn layout_report(&self) -> LayoutReport {
        hypertk::settle();
        LayoutReport {
            width: self.card.width.get_untracked(),
            height: self.card.height.get_untracked(),
            buttons: self
                .buttons
                .iter()
                .zip(&self.labels)
                .map(|(button, label)| {
                    let (x, y) = self.position_in_root(button);
                    ButtonRect {
                        label: label.clone(),
                        x,
                        y,
                        width: button.width.get_untracked(),
                        height: button.height.get_untracked(),
                    }
                })
                .collect(),
        }
    }

    /// The opacity of a button's state layer (0, hover or focus 0.08, pressed 0.12).
    #[cfg(test)]
    pub fn state_opacity(&self, index: usize) -> f32 {
        hypertk::settle();
        self.layers
            .get(index)
            .map_or(0.0, |layer| layer.opacity.get_untracked())
    }

    /// Whether the buttons are stacked in a column.
    #[cfg(test)]
    pub fn stacked(&self) -> bool {
        hypertk::settle();
        self.layout.get_untracked().stacked
    }

    /// The button area (the row or column of buttons).
    #[cfg(test)]
    pub fn button_area(&self) -> &Item {
        &self.area
    }

    /// The card's padding in logical pixels: the column's offset.
    fn card_padding(&self) -> f32 {
        self.column.x.get_untracked()
    }

    /// An item's position in the root's coordinates: the sum of the offsets of the item and its ancestors below the
    /// root.
    fn position_in_root(&self, item: &Item) -> (f32, f32) {
        let (mut x, mut y) = (0.0, 0.0);
        let mut current = Some(item.clone());
        while let Some(node) = current {
            if node == self.root {
                break;
            }
            x += node.x.get_untracked();
            y += node.y.get_untracked();
            current = node.parent();
        }
        (x, y)
    }
}

/// The window: an App (app id `hyperwm-dialog`), the settings, colours, density and font, a fixed-size
/// `ToplevelWindow` with the `DialogView`; prints the answer and returns the exit code.
pub fn run(args: Args) -> ExitCode {
    match show(&args) {
        Ok(outcome) => {
            let text = stdout_text(&outcome);
            let mut stdout = std::io::stdout().lock();
            // The reader may be gone (the compositor killed us): nothing to do about it.
            let _ = stdout
                .write_all(text.as_bytes())
                .and_then(|()| stdout.flush());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("hyper-dialog: {error}");
            ExitCode::FAILURE
        }
    }
}

/// What the window prints for an outcome: `LABEL\n` for an answer, nothing for a close.
pub fn stdout_text(outcome: &Outcome) -> String {
    match outcome {
        Outcome::Answer(label) => format!("{label}\n"),
        Outcome::Closed => String::new(),
    }
}

/// The dialog's life: the window, the loop, the outcome.
fn show(args: &Args) -> Result<Outcome, String> {
    let app = App::new(AppOptions {
        app_id: APP_ID.to_owned(),
        ..AppOptions::default()
    })
    .map_err(|error| error.to_string())?;

    // The look, fixed before the window shows: the shell's settings, its colours, the font, the density.
    let settings = ShellSettings::read();
    let colors = theme::colors_for(&settings);
    let font = {
        let fonts = app.fonts();
        let mut fonts = fonts.borrow_mut();
        fonts::load_text_font(&mut fonts, fonts::data_dir().as_deref())
    };
    let (dp, screen_width) = target_screen(&app, &settings);
    let dp = dp as f32;
    // The corner radius: HyperWM's `decoration:rounding`, read before the window shows and followed while it is open.
    let shape = Shape::new();
    let _rounding = follow_rounding(&app, &shape);
    // A window's size is whole logical pixels.
    let width = card_width(screen_width, dp).round();
    let height = {
        // The content's height needs the text laid out at this width: a throwaway tree measures it.
        let scratch = Item::new();
        let view = DialogView::new(&scratch, args, &colors, &font, dp, width, &shape);
        let height = view.implicit_height().ceil();
        drop(view);
        scratch.destroy();
        height
    };
    let size = Size::new(width, height);

    let window = ToplevelWindow::new(
        &app,
        ToplevelOptions {
            title: args.window_title(),
            app_id: APP_ID.to_owned(),
            size,
            // A fixed size: HyperWM floats and centres such a window (min size = max size).
            min_size: size,
            max_size: size,
        },
    )
    .map_err(|error| error.to_string())?;
    // Transparent outside the card's rounded corners.
    window.color().set(hypertk::core::geom::Color::TRANSPARENT);
    let view = DialogView::new(
        &window.content_item(),
        args,
        &colors,
        &font,
        dp,
        width,
        &shape,
    );
    view.card.height.set(height);

    let outcome: Rc<RefCell<Option<Outcome>>> = Rc::default();
    {
        let (outcome, app) = (outcome.clone(), app.clone());
        view.finished
            .connect(move |result| {
                outcome.borrow_mut().get_or_insert(result.clone());
                app.quit(0);
            })
            .detach();
    }
    {
        let app = app.clone();
        window
            .close_requested()
            .connect(move |()| app.quit(0))
            .detach();
    }
    {
        let app = app.clone();
        window.closed().connect(move |()| app.quit(0)).detach();
    }

    // The dev hook for the rig: the buttons' rectangles, once the window shows.
    let _report = std::env::var(REPORT_LAYOUT_VARIABLE)
        .is_ok_and(|value| value == "1")
        .then(|| {
            let (reported, report) = (Cell::new(false), view.layout_report());
            window.window().on_frame(move |window, _| {
                if !reported.get() && window.mapped() {
                    reported.set(true);
                    eprintln!("{}", report.to_line());
                }
            })
        });

    app.run().map_err(|error| error.to_string())?;
    window.close();
    let result = outcome.borrow_mut().take();
    Ok(result.unwrap_or(Outcome::Closed))
}

/// Makes `shape` follow HyperWM's `decoration:rounding`: the value now (asked before the window shows), then every
/// change (`configreloaded`). Without HyperWM the shape stays unknown and the card keeps its designed corners.
fn follow_rounding(
    app: &App,
    shape: &Shape,
) -> Option<(
    hypertk_svc_hyperwm::Hyperwm,
    hypertk_svc_hyperwm::Subscription,
)> {
    let paths = SocketPaths::from_env()?;
    let event_loop = app.event_loop();
    match event_loop
        .block_on(Ipc::new(paths.clone()).get_option(hypertk_svc_hyperwm::ROUNDING_OPTION))
    {
        Ok(Ok(value)) => shape.set(value.as_f64()),
        Ok(Err(error)) => log::warn!("HyperWM's rounding: {error}"),
        Err(error) => log::warn!("HyperWM's rounding: {error}"),
    }
    let hyperwm = match hypertk_svc_hyperwm::Hyperwm::connect_to(&event_loop, paths) {
        Ok(hyperwm) => hyperwm,
        Err(error) => {
            log::warn!("HyperWM: {error}");
            return None;
        }
    };
    let shape = shape.clone();
    // Not answered yet is not a change: the value asked above stays until HyperWM says otherwise.
    let subscription = hyperwm.follow_rounding(move |value| {
        if let Some(value) = value {
            shape.set_rounding(value);
        }
    });
    // The service lives as long as the dialog does.
    Some((hyperwm, subscription))
}

/// The density and the width of the screen the dialog will open on: HyperWM's focused monitor, else the first
/// screen the compositor announced.
fn target_screen(app: &App, settings: &ShellSettings) -> (f64, f32) {
    if let Some(monitors) = hyperwm_monitors(app)
        && let Some(monitor) = metrics::focused(&monitors)
    {
        let input = metrics::input_for_monitor(monitor, settings);
        return (metrics::px_per_dp(&input), input.logical_width as f32);
    }
    match app.screens().list().first() {
        Some(screen) => {
            let input = metrics::input_for_screen(
                &screen.name(),
                f64::from(screen.width()),
                f64::from(screen.height()),
                screen.scale(),
                settings,
            );
            (metrics::px_per_dp(&input), screen.width())
        }
        None => {
            log::warn!("no screen is known: the density is 1");
            (1.0, CARD_PREFERRED_WIDTH_DP)
        }
    }
}

/// HyperWM's desktop monitors (`j/monitors` without kiosk outputs, which are not part of the desktop), asked once
/// before the window exists; `None` without HyperWM.
fn hyperwm_monitors(app: &App) -> Option<Vec<Monitor>> {
    let paths = SocketPaths::from_env()?;
    let ipc = Ipc::new(paths);
    match app.event_loop().block_on(ipc.monitors(false)) {
        Ok(Ok(monitors)) => Some(metrics::desktop_monitors(monitors)),
        Ok(Err(error)) => {
            log::warn!("HyperWM's monitors: {error}");
            None
        }
        Err(error) => {
            log::warn!("HyperWM's monitors: {error}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::path::Path;
    use std::rc::Rc;
    use std::time::Duration;

    use hypertk::core::geom::{Color, Point, Size};
    use hypertk::input::{DeviceClass, Keysym, MotionAction};
    use hypertk::testing::HeadlessWindow;
    use hypertk::text::FontDb;

    use super::*;

    const SHIFT: u32 = 1 << 0;

    fn colors() -> DialogColors {
        DialogColors {
            surface_container_high: Color::new(0.1, 0.1, 0.1, 1.0),
            surface_text: Color::new(0.9, 0.9, 0.9, 1.0),
            surface_variant_text: Color::new(0.7, 0.7, 0.7, 1.0),
            primary: Color::new(0.5, 0.4, 0.9, 1.0),
        }
    }

    /// The shell's own font in this thread's toolkit: texts need a font to have a size.
    fn load_font() -> String {
        let mut db = FontDb::new();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let family = crate::fonts::load_text_font(&mut db, Some(&dir));
        assert_eq!(family, "Google Sans Flex");
        hypertk::elements::set_font_db(Rc::new(RefCell::new(db)));
        family
    }

    #[test]
    fn the_card_and_the_buttons_follow_hyperwms_rounding_live() {
        let shape = Shape::new();
        let font = load_font();
        let window = HeadlessWindow::new(Size::new(400.0, 600.0));
        let view = DialogView::new(
            &window.content_item(),
            &args("Title", "Text", &["OK", "Cancel"]),
            &colors(),
            &font,
            1.0,
            400.0,
            &shape,
        );
        view.card.height.set(200.0);
        window.frame(Duration::from_millis(16));
        let (card, button) = (
            || view.card_rectangle.radius.get_untracked(),
            || view.layers[0].radius.get_untracked(),
        );
        // Unknown: the designed 28 dp card and fully round buttons.
        assert_eq!(card(), 28.0);
        assert_eq!(button(), 20.0);
        shape.set_rounding(16.0);
        window.frame(Duration::from_millis(16));
        assert_eq!((card(), button()), (16.0, 16.0));
        shape.set_rounding(0.0);
        window.frame(Duration::from_millis(16));
        assert_eq!((card(), button()), (0.0, 0.0));
        shape.set_rounding(500.0);
        window.frame(Duration::from_millis(16));
        assert_eq!((card(), button()), (100.0, 20.0));
    }

    fn args(title: &str, text: &str, buttons: &[&str]) -> Args {
        Args {
            title: title.to_owned(),
            text: text.to_owned(),
            buttons: buttons.iter().map(|label| (*label).to_owned()).collect(),
            app_title: None,
        }
    }

    /// A dialog in a headless window at dp 1 (the window is as large as the card) and what it answered.
    struct Fixture {
        window: HeadlessWindow,
        view: DialogView,
        outcomes: Rc<RefCell<Vec<Outcome>>>,
        time: Cell<u64>,
    }

    impl Fixture {
        fn new(args: &Args, width: f32) -> Fixture {
            let font = load_font();
            let window = HeadlessWindow::new(Size::new(width, 600.0));
            let view = DialogView::new(
                &window.content_item(),
                args,
                &colors(),
                &font,
                1.0,
                width,
                &Shape::new(),
            );
            let outcomes: Rc<RefCell<Vec<Outcome>>> = Rc::default();
            {
                let outcomes = outcomes.clone();
                view.finished
                    .connect(move |outcome| outcomes.borrow_mut().push(outcome.clone()))
                    .detach();
            }
            let fixture = Fixture {
                window,
                view,
                outcomes,
                time: Cell::new(1000),
            };
            fixture.frame();
            fixture
        }

        fn frame(&self) {
            self.window.frame(Duration::from_millis(self.time.get()));
        }

        fn tick(&self, ms: u64) -> Duration {
            self.time.set(self.time.get() + ms);
            Duration::from_millis(self.time.get())
        }

        fn key(&self, keysym: Keysym, mods: u32) {
            let time = self.tick(20);
            self.window.press_key(keysym, mods, None, time);
            self.frame();
        }

        fn center(&self, index: usize) -> Point {
            let rect = &self.view.layout_report().buttons[index];
            Point::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0)
        }

        fn tap(&self, index: usize, device: DeviceClass) {
            let at = self.center(index);
            let time = self.tick(100);
            self.window.motion(MotionAction::Down, device, at, time);
            let time = self.tick(50);
            self.window.motion(MotionAction::Up, device, at, time);
            self.frame();
        }

        fn hover(&self, index: usize) {
            let at = self.center(index);
            let time = self.tick(20);
            self.window
                .motion(MotionAction::HoverEnter, DeviceClass::Mouse, at, time);
            let time = self.tick(20);
            self.window
                .motion(MotionAction::HoverMove, DeviceClass::Mouse, at, time);
            self.frame();
        }

        fn outcomes(&self) -> Vec<Outcome> {
            self.outcomes.borrow().clone()
        }
    }

    fn answer(label: &str) -> Outcome {
        Outcome::Answer(label.to_owned())
    }

    #[test]
    fn the_card_is_400_dp_wide_unless_the_screen_is_narrow() {
        // UninstallDialog.qml: min(dp(560), max(dp(280), min(area.width - 2 * dp(24), dp(400)))).
        assert_eq!(card_width(1920.0, 1.0), 400.0);
        assert_eq!(card_width(400.0, 1.0), 352.0);
        assert_eq!(card_width(300.0, 1.0), 280.0);
        assert_eq!(card_width(50.0, 1.0), 280.0);
        // Everything scales with dp: at 2 px per dp the card is 800 px on a wide screen and at least 560 px.
        assert_eq!(card_width(3840.0, 2.0), 800.0);
        assert_eq!(card_width(500.0, 2.0), 560.0);
        assert_eq!(card_width(1000.0, 2.0), 800.0);
        assert_eq!(card_width(700.0, 2.0), 604.0);
    }

    #[test]
    fn the_focus_starts_nowhere_and_tab_walks_the_buttons() {
        let mut focus = ButtonFocus::new(3);
        assert_eq!(focus.focused, None);
        for expected in [0, 1, 2, 0] {
            assert_eq!(focus.handle_key("Tab", false), KeyAction::None);
            assert_eq!(focus.focused, Some(expected));
        }
        assert_eq!(focus.handle_key("Right", false), KeyAction::None);
        assert_eq!(focus.focused, Some(1));
        assert_eq!(focus.handle_key("Left", false), KeyAction::None);
        assert_eq!(focus.focused, Some(0));
        // Before the first: the last.
        assert_eq!(focus.handle_key("ISO_Left_Tab", true), KeyAction::None);
        assert_eq!(focus.focused, Some(2));
        assert_eq!(focus.handle_key("Tab", true), KeyAction::None);
        assert_eq!(focus.focused, Some(1));
    }

    #[test]
    fn going_back_from_nowhere_lands_on_the_last_button() {
        for name in ["ISO_Left_Tab", "Left"] {
            let mut focus = ButtonFocus::new(3);
            focus.handle_key(name, false);
            assert_eq!(focus.focused, Some(2), "{name}");
        }
        let mut focus = ButtonFocus::new(2);
        focus.handle_key("Tab", true);
        assert_eq!(focus.focused, Some(1));
    }

    #[test]
    fn return_enter_and_space_answer_with_the_focused_button_only() {
        for name in ["Return", "KP_Enter", "space"] {
            let mut focus = ButtonFocus::new(3);
            // A stray key answers nothing.
            assert_eq!(focus.handle_key(name, false), KeyAction::None, "{name}");
            focus.next();
            focus.next();
            assert_eq!(
                focus.handle_key(name, false),
                KeyAction::Answer(1),
                "{name}"
            );
            // The focus stays where it was.
            assert_eq!(focus.focused, Some(1));
        }
        assert_eq!(
            ButtonFocus::new(3).handle_key("Escape", false),
            KeyAction::Close
        );
        assert_eq!(
            ButtonFocus::new(0).handle_key("Escape", false),
            KeyAction::Close
        );
        assert_eq!(ButtonFocus::new(3).handle_key("a", false), KeyAction::None);
    }

    #[test]
    fn without_buttons_nothing_takes_focus() {
        let mut focus = ButtonFocus::new(0);
        focus.next();
        focus.previous();
        assert_eq!(focus.focused, None);
        assert_eq!(focus.handle_key("Return", false), KeyAction::None);
        assert_eq!(ButtonFocus::default().count, 0);
    }

    #[test]
    fn the_row_is_aligned_right_and_the_column_when_it_is_too_wide() {
        // UninstallDialog.qml: the Row at `anchors.right` with spacing dp(8) and topPadding dp(8); Android's
        // ButtonBarLayout stacks buttons that do not fit.
        let row = layout_buttons(&[80.0, 100.0], 352.0, 8.0, 40.0, 8.0);
        assert!(!row.stacked);
        assert_eq!(
            row.positions,
            vec![(352.0 - 188.0, 8.0), (352.0 - 100.0, 8.0)]
        );
        assert_eq!(row.height, 48.0);
        let column = layout_buttons(&[200.0, 150.0, 160.0], 352.0, 8.0, 40.0, 8.0);
        assert!(column.stacked);
        assert_eq!(
            column.positions,
            vec![(152.0, 8.0), (202.0, 56.0), (192.0, 104.0)]
        );
        assert_eq!(column.height, 8.0 + 3.0 * 40.0 + 2.0 * 8.0);
        // Exactly the width: still a row.
        assert!(!layout_buttons(&[172.0, 172.0], 352.0, 8.0, 40.0, 8.0).stacked);
        assert!(layout_buttons(&[173.0, 172.0], 352.0, 8.0, 40.0, 8.0).stacked);
        let none = layout_buttons(&[], 352.0, 8.0, 40.0, 8.0);
        assert_eq!((none.positions.len(), none.height), (0, 0.0));
    }

    #[test]
    fn the_layout_report_is_one_json_line() {
        let report = LayoutReport {
            width: 400.0,
            height: 187.5,
            buttons: vec![
                ButtonRect {
                    label: "One".to_owned(),
                    x: 12.25,
                    y: 100.0,
                    width: 60.0,
                    height: 40.0,
                },
                ButtonRect {
                    label: "Say \"hi\"\\\n".to_owned(),
                    x: -0.0,
                    y: 0.1 + 0.2,
                    width: 1.0 / 3.0,
                    height: 40.0,
                },
            ],
        };
        assert_eq!(
            report.to_line(),
            "hyper-dialog layout {\"width\":400,\"height\":187.5,\"buttons\":[\
             {\"label\":\"One\",\"x\":12.25,\"y\":100,\"width\":60,\"height\":40},\
             {\"label\":\"Say \\\"hi\\\"\\\\\\n\",\"x\":0,\"y\":0.3,\"width\":0.333,\"height\":40}]}"
        );
        let empty = LayoutReport {
            width: 280.0,
            height: 48.0,
            buttons: Vec::new(),
        };
        assert_eq!(
            empty.to_line(),
            "hyper-dialog layout {\"width\":280,\"height\":48,\"buttons\":[]}"
        );
    }

    #[test]
    fn stdout_carries_the_label_and_a_newline_or_nothing() {
        assert_eq!(
            stdout_text(&answer("Allow and remember")),
            "Allow and remember\n"
        );
        assert_eq!(stdout_text(&Outcome::Closed), "");
    }

    #[test]
    fn the_card_is_laid_out_from_the_constants() {
        // Padding 24, spacing 16, the message's fixed 20 dp lines, the buttons 40 dp high with 8 dp on top.
        let fixture = Fixture::new(
            &args("Heading", "First line\nSecond line", &["One", "Two"]),
            400.0,
        );
        let view = &fixture.view;
        assert_eq!(view.card.width.get_untracked(), 400.0);
        let (column_x, column_y) = (view.column.x.get_untracked(), view.column.y.get_untracked());
        assert_eq!((column_x, column_y), (24.0, 24.0));
        assert_eq!(view.column.width.get_untracked(), 352.0);
        let children = view.column.children();
        assert_eq!(
            children.len(),
            3,
            "the heading, the message and the buttons"
        );
        let (heading, message, area) = (&children[0], &children[1], &children[2]);
        assert_eq!(heading.y.get_untracked(), 0.0);
        assert!(
            heading.height.get_untracked() >= 24.0,
            "a 24 px heading is at least 24 px high"
        );
        assert_eq!(
            message.y.get_untracked(),
            heading.height.get_untracked() + 16.0
        );
        assert_eq!(message.height.get_untracked(), 40.0, "two 20 dp lines");
        assert_eq!(
            area.y.get_untracked(),
            message.y.get_untracked() + 40.0 + 16.0
        );
        assert_eq!(area.height.get_untracked(), 8.0 + 40.0);
        // The card is the column and the padding.
        let height = view.implicit_height();
        assert_eq!(height, area.y.get_untracked() + 48.0 + 2.0 * 24.0);
        assert_eq!(view.card.height.get_untracked(), height);
        // The buttons: 40 dp high, in a row aligned right with 8 dp between them, on the card's coordinates.
        let report = view.layout_report();
        assert_eq!((report.width, report.height), (400.0, height));
        let (one, two) = (&report.buttons[0], &report.buttons[1]);
        assert_eq!((one.label.as_str(), two.label.as_str()), ("One", "Two"));
        assert_eq!((one.height, two.height), (40.0, 40.0));
        assert_eq!(
            two.x + two.width,
            24.0 + 352.0,
            "aligned to the column's right edge"
        );
        assert_eq!(one.x + one.width + 8.0, two.x, "8 dp between the buttons");
        assert_eq!(one.y, 24.0 + area.y.get_untracked() + 8.0);
        assert_eq!(one.y, two.y);
        // A label's width is its text and 2 × 12 dp.
        assert!(one.width > 24.0 && two.width > 24.0);
        assert!(!view.stacked());
    }

    #[test]
    fn an_empty_heading_or_message_is_left_out() {
        let font_only = Fixture::new(&args("", "", &["Ok"]), 400.0);
        assert_eq!(font_only.view.column.children().len(), 1);
        assert_eq!(font_only.view.implicit_height(), 24.0 + 48.0 + 24.0);
        let heading_only = Fixture::new(&args("Heading", "", &[]), 400.0);
        assert_eq!(heading_only.view.column.children().len(), 1);
        assert!(heading_only.view.buttons.is_empty());
        let nothing = Fixture::new(&args("", "", &[]), 400.0);
        assert_eq!(nothing.view.implicit_height(), 48.0);
        assert!(nothing.view.layout_report().buttons.is_empty());
    }

    #[test]
    fn three_long_labels_stack_right_aligned() {
        let long = [
            "A rather long first label",
            "A rather long second label",
            "And a third long label",
        ];
        let fixture = Fixture::new(&args("T", "X", &long), 400.0);
        assert!(fixture.view.stacked());
        let buttons = fixture.view.layout_report().buttons;
        let area_y = fixture.view.button_area().y.get_untracked();
        for (index, button) in buttons.iter().enumerate() {
            assert_eq!(button.x + button.width, 24.0 + 352.0, "{}", button.label);
            assert_eq!(
                button.y,
                24.0 + area_y + 8.0 + index as f32 * 48.0,
                "{}",
                button.label
            );
            assert_eq!(button.height, 40.0);
        }
        assert_eq!(
            fixture.view.button_area().height.get_untracked(),
            8.0 + 3.0 * 40.0 + 2.0 * 8.0
        );
    }

    #[test]
    fn a_label_wider_than_the_column_is_cut_to_it() {
        let label = "A label so long that it cannot possibly fit the 352 pixels of a dialog column at any size";
        let fixture = Fixture::new(&args("T", "X", &[label]), 400.0);
        let button = &fixture.view.layout_report().buttons[0];
        assert_eq!(button.width, 352.0);
        assert_eq!(button.x, 24.0);
        // It fills the row exactly, so it stays a row.
        assert!(!fixture.view.stacked());
    }

    #[test]
    fn a_tap_on_the_second_button_answers_its_label() {
        for device in [
            DeviceClass::TouchScreen,
            DeviceClass::Mouse,
            DeviceClass::Stylus,
        ] {
            let fixture = Fixture::new(&args("T", "X", &["A", "B", "C"]), 400.0);
            fixture.tap(1, device);
            assert_eq!(fixture.outcomes(), vec![answer("B")], "{device:?}");
        }
    }

    #[test]
    fn a_tap_beside_the_buttons_answers_nothing() {
        let fixture = Fixture::new(&args("T", "X", &["A", "B"]), 400.0);
        let at = Point::new(30.0, 8.0);
        let time = fixture.tick(100);
        fixture
            .window
            .motion(MotionAction::Down, DeviceClass::TouchScreen, at, time);
        let time = fixture.tick(50);
        fixture
            .window
            .motion(MotionAction::Up, DeviceClass::TouchScreen, at, time);
        assert_eq!(fixture.outcomes(), vec![]);
    }

    #[test]
    fn tab_tab_return_answers_the_second_button() {
        let fixture = Fixture::new(&args("T", "X", &["A", "B", "C"]), 400.0);
        fixture.key(Keysym::TAB, 0);
        assert_eq!(fixture.view.focus.borrow().focused, Some(0));
        fixture.key(Keysym::TAB, 0);
        assert_eq!(fixture.view.focus.borrow().focused, Some(1));
        assert_eq!(fixture.outcomes(), vec![]);
        fixture.key(Keysym::RETURN, 0);
        assert_eq!(fixture.outcomes(), vec![answer("B")]);
    }

    #[test]
    fn shift_tab_from_none_focuses_the_last_and_space_and_enter_answer() {
        let fixture = Fixture::new(&args("T", "X", &["A", "B", "C"]), 400.0);
        fixture.key(Keysym::TAB, SHIFT);
        assert_eq!(fixture.view.focus.borrow().focused, Some(2));
        fixture.key(Keysym::ISO_LEFT_TAB, SHIFT);
        assert_eq!(fixture.view.focus.borrow().focused, Some(1));
        fixture.key(Keysym::RIGHT, 0);
        assert_eq!(fixture.view.focus.borrow().focused, Some(2));
        fixture.key(Keysym::KP_ENTER, 0);
        assert_eq!(fixture.outcomes(), vec![answer("C")]);
        let fixture = Fixture::new(&args("T", "X", &["A", "B"]), 400.0);
        fixture.key(Keysym::LEFT, 0);
        fixture.key(Keysym::SPACE, 0);
        assert_eq!(fixture.outcomes(), vec![answer("B")]);
    }

    #[test]
    fn return_without_focus_answers_nothing_and_escape_closes() {
        let fixture = Fixture::new(&args("T", "X", &["A", "B"]), 400.0);
        fixture.key(Keysym::RETURN, 0);
        fixture.key(Keysym::SPACE, 0);
        assert_eq!(fixture.outcomes(), vec![]);
        fixture.key(Keysym::ESCAPE, 0);
        assert_eq!(fixture.outcomes(), vec![Outcome::Closed]);
        // Escape closes a dialog without buttons too.
        let fixture = Fixture::new(&args("T", "X", &[]), 400.0);
        fixture.key(Keysym::ESCAPE, 0);
        assert_eq!(fixture.outcomes(), vec![Outcome::Closed]);
    }

    #[test]
    fn the_first_outcome_is_the_only_one() {
        let fixture = Fixture::new(&args("T", "X", &["A", "B"]), 400.0);
        fixture.key(Keysym::TAB, 0);
        fixture.key(Keysym::RETURN, 0);
        fixture.key(Keysym::RETURN, 0);
        fixture.tap(1, DeviceClass::Mouse);
        fixture.key(Keysym::ESCAPE, 0);
        assert_eq!(fixture.outcomes(), vec![answer("A")]);
    }

    #[test]
    fn the_state_layer_follows_hover_press_and_focus() {
        // UninstallDialog.qml's DialogButton: primary at 12 % pressed, 8 % hovered or current, else none.
        let fixture = Fixture::new(&args("T", "X", &["A", "B"]), 400.0);
        assert_eq!(
            (fixture.view.state_opacity(0), fixture.view.state_opacity(1)),
            (0.0, 0.0)
        );
        fixture.hover(1);
        assert_eq!(fixture.view.state_opacity(1), STATE_HOVERED);
        assert_eq!(fixture.view.state_opacity(0), 0.0);
        // Pressed beats hovered.
        let at = fixture.center(1);
        let time = fixture.tick(50);
        fixture
            .window
            .motion(MotionAction::Down, DeviceClass::Mouse, at, time);
        assert_eq!(fixture.view.state_opacity(1), STATE_PRESSED);
        // Keyboard focus shows as 8 % on the focused button.
        let fixture = Fixture::new(&args("T", "X", &["A", "B"]), 400.0);
        fixture.key(Keysym::TAB, 0);
        assert_eq!(fixture.view.state_opacity(0), STATE_FOCUSED);
        assert_eq!(fixture.view.state_opacity(1), 0.0);
        fixture.key(Keysym::TAB, 0);
        assert_eq!(fixture.view.state_opacity(0), 0.0);
        assert_eq!(fixture.view.state_opacity(1), STATE_FOCUSED);
        assert_eq!(
            (STATE_PRESSED, STATE_HOVERED, STATE_FOCUSED),
            (0.12, 0.08, 0.08)
        );
    }

    #[test]
    fn the_message_reads_hyperwms_markup() {
        // Three lines: the break tags are line breaks, the bold and italic runs are no extra text.
        let text = "Capture <b>x</b>?<br/>Allow it?<br/><i>Hint</i>";
        let fixture = Fixture::new(&args("", text, &["Deny"]), 400.0);
        let message = &fixture.view.column.children()[0];
        assert_eq!(message.height.get_untracked(), 3.0 * 20.0);
    }
}
