// Ported from hyper-shell (Apache-2.0):
//   Modules/Keyboard/layouts.js
// See LICENSES/Apache-2.0.txt.
// The layouts are LatinIME's (AOSP android17-qpr2-release, packages/inputmethods/LatinIME, java/res/xml), Apache-2.0.
//
// PORT: a key is the `KeySpec` struct, its style `Style`, its width `Width` and its flags `Flags`; the JS key objects
// with absent fields have the defaults of those types; a keyboard mode is `content_type::Mode`; the `extra` objects
// that `Object.assign` merges into a key are struct-update expressions over the base key; `MORE_KEYS_PL` is looked up
// with `more_keys_pl`; the `parseMoreKeys` regular expressions are matched by hand.
// `Style::StickyLocked` ("stickyLocked") is the desktop keyboard's locked modifier (desktopLayout.js, KeyItem.qml): one
// enum holds every key style either keyboard draws.

use super::content_type::{Mode, NumberKind};

// The on-screen keyboard's layouts: LatinIME's (AOSP packages/inputmethods/LatinIME, java/res/xml) as data, with the
// Polish more keys of its text table (KeyboardTextsTable.java TEXTS_pl). Every key is a spec:
//   { id, label, code, icon, hint, popupHint, moreKeys: { keys: [{ label, code }], columns, fixedOrder, hasLabels },
//     width, x, style, flags: { repeatable, noPreview, longPress, visualInsetLeft, visualInsetRight }, longPressCode,
//     spacer }
// id names the key within its element (the letter for letters, the code for the others), code is what it does: one
// character for letters and symbols, or "shift", "delete", "symbols" (!code/key_switch_alpha_symbol), "moreSymbols"
// (!code/key_shift on the symbols pages), "space", "enter", "hide" (ours: the slot of LatinIME's language switch key,
// as Gboard's hide key), "capslock" (the shift key's long press). width and x are percent of the keyboard's width (a
// key placed by keyXPos has x; "fillRight" takes the rest of the row), style is LatinIME's backgroundType ("normal",
// "functional", "spacebar", "action", "stickyOff", "stickyOn").

// KeyboardId.ELEMENT_* (keyboard_layout_set_qwerty.xml, keyboard_layout_set_phone and _number).
pub const ELEMENTS: [&str; 10] = [
    "alphabet",
    "alphabetManualShifted",
    "alphabetAutomaticShifted",
    "alphabetShiftLocked",
    "alphabetShiftLockShifted",
    "symbols",
    "symbolsShifted",
    "phone",
    "phoneSymbols",
    "number",
];

// Modifier keys (Key.isModifier): a finger pressed on one may slide to another key and type it (PointerTracker
// mIsAllowedDraggingFinger), and a press on one releases the fingers on other keys first.
pub const MODIFIER_CODES: [&str; 3] = ["shift", "symbols", "moreSymbols"];

pub fn is_modifier(code: &str) -> bool {
    MODIFIER_CODES.contains(&code)
}

// Codes that type text: one character, or a text such as ".com".
pub fn is_text(code: &str) -> bool {
    !code.is_empty()
        && ![
            "shift",
            "capslock",
            "delete",
            "symbols",
            "moreSymbols",
            "space",
            "enter",
            "hide",
        ]
        .contains(&code)
}

/// A key of a more keys panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoreKey {
    pub label: String,
    pub code: String,
}

/// A key's more keys, with the panel's columns and flags.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MoreKeys {
    pub keys: Vec<MoreKey>,
    pub columns: i32,
    pub fixed_order: bool,
    pub has_labels: bool,
}

/// The digits of `!marker!N` entries: `N` when the entry is that marker followed by digits only.
fn marker_columns(entry: &str, marker: &str) -> Option<i32> {
    let digits = entry.strip_prefix(marker)?;
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

// A more keys specification as LatinIME writes it (MoreKeySpec, KeySpecParser): a list whose markers
// !fixedColumnOrder!N, !autoColumnOrder!N, !hasLabels! and !noPanelAutoMoreKey! set the panel's columns and flags, and
// whose other entries are the keys, "label" or "label|code".
pub fn parse_more_keys(list: &[&str]) -> MoreKeys {
    let mut result = MoreKeys::default();
    for entry in list {
        if let Some(columns) = marker_columns(entry, "!fixedColumnOrder!") {
            result.columns = columns;
            result.fixed_order = true;
            continue;
        }
        if let Some(columns) = marker_columns(entry, "!autoColumnOrder!") {
            result.columns = columns;
            continue;
        }
        if *entry == "!hasLabels!" {
            result.has_labels = true;
            continue;
        }
        if *entry == "!noPanelAutoMoreKey!" || entry.is_empty() {
            continue;
        }
        match entry.find('|').filter(|bar| *bar > 0) {
            Some(bar) => result.keys.push(MoreKey {
                label: entry[..bar].to_string(),
                code: entry[bar + 1..].to_string(),
            }),
            None => result.keys.push(MoreKey {
                label: entry.to_string(),
                code: entry.to_string(),
            }),
        }
    }
    result
}

// The Polish letters on long press (KeyboardTextsTable.java TEXTS_pl: morekeys_a, _o, _e, _n, _c, _s, _z, _l). LatinIME
// gives x no more keys in Polish: ź and ż are both on z.
pub const MORE_KEYS_PL: [(&str, &[&str]); 8] = [
    ("a", &["ą", "á", "à", "â", "ä", "æ", "ã", "å", "ā"]),
    ("o", &["ó", "ö", "ô", "ò", "õ", "œ", "ø", "ō"]),
    ("e", &["ę", "è", "é", "ê", "ë", "ė", "ē"]),
    ("n", &["ń", "ñ"]),
    ("c", &["ć", "ç", "č"]),
    ("s", &["ś", "ß", "š"]),
    ("z", &["ż", "ź", "ž"]),
    ("l", &["ł"]),
];

/// The Polish more keys of a letter.
pub fn more_keys_pl(letter: &str) -> Option<&'static [&'static str]> {
    MORE_KEYS_PL
        .iter()
        .find(|(name, _)| *name == letter)
        .map(|(_, keys)| *keys)
}

// The default text table (TEXTS_DEFAULT) where Polish keeps it, with Polish quotes (double_quotes = double_9qm_rqm,
// single_quotes = single_9qm_rqm).
pub const MORE_KEYS_PUNCTUATION: [&str; 17] = [
    "!autoColumnOrder!8",
    ",",
    "?",
    "!",
    "#",
    ")",
    "(",
    "/",
    ";",
    "'",
    "@",
    ":",
    "-",
    "\"",
    "+",
    "%",
    "&",
];
pub const MORE_KEYS_DOUBLE_QUOTE: [&str; 6] = ["!fixedColumnOrder!5", "“", "„", "”", "«", "»"];
pub const MORE_KEYS_SINGLE_QUOTE: [&str; 6] = ["!fixedColumnOrder!5", "‘", "‚", "’", "‹", "›"];
pub const MORE_KEYS_SYMBOLS: [(&str, &[&str]); 7] = [
    ("1", &["¹", "½", "⅓", "¼", "⅛"]),
    ("2", &["²", "⅔"]),
    ("3", &["³", "¾", "⅜"]),
    ("4", &["⁴"]),
    ("5", &["⅝"]),
    ("7", &["⅞"]),
    ("0", &["ⁿ", "∅"]),
];

fn more_keys_symbols(digit: &str) -> &'static [&'static str] {
    MORE_KEYS_SYMBOLS
        .iter()
        .find(|(name, _)| *name == digit)
        .map_or(&[][..], |(_, keys)| *keys)
}

// The first row's digits: rowkeys_qwerty1_left5.xml and _right5.xml give each letter its digit as hint label and as
// an additional more key. LatinIME puts the additional key first (MoreKeySpec.insertAdditionalMoreKeys); here the
// letters' own more keys come first, so that a long press on e picks ę as Polish needs, and the digit follows.
pub const ROW1_DIGITS: [(&str, &str); 10] = [
    ("q", "1"),
    ("w", "2"),
    ("e", "3"),
    ("r", "4"),
    ("t", "5"),
    ("y", "6"),
    ("u", "7"),
    ("i", "8"),
    ("o", "9"),
    ("p", "0"),
];

fn row1_digit(letter: &str) -> Option<&'static str> {
    ROW1_DIGITS
        .iter()
        .find(|(name, _)| *name == letter)
        .map(|(_, digit)| *digit)
}

/// LatinIME's backgroundType.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Normal,
    Functional,
    Spacebar,
    Action,
    StickyOff,
    StickyOn,
    /// The desktop keyboard's locked modifier (desktopLayout.js `stickyStyle`, KeyItem.qml's third sticky look).
    StickyLocked,
}

impl Style {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Functional => "functional",
            Self::Spacebar => "spacebar",
            Self::Action => "action",
            Self::StickyOff => "stickyOff",
            Self::StickyOn => "stickyOn",
            Self::StickyLocked => "stickyLocked",
        }
    }
}

/// A key's width: percent of the keyboard's width, or the rest of the row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Width {
    Percent(f64),
    FillRight,
}

/// A key's flags; the visual insets are percent of the keyboard's width.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Flags {
    pub repeatable: bool,
    pub no_preview: bool,
    pub long_press: bool,
    pub visual_inset_left: f64,
    pub visual_inset_right: f64,
}

const NO_PREVIEW: Flags = Flags {
    repeatable: false,
    no_preview: true,
    long_press: false,
    visual_inset_left: 0.0,
    visual_inset_right: 0.0,
};

/// A key's spec.
#[derive(Debug, Clone, PartialEq)]
pub struct KeySpec {
    pub id: String,
    pub label: String,
    pub code: String,
    pub icon: Option<String>,
    pub icon_filled: bool,
    pub hint: String,
    pub popup_hint: Option<bool>,
    pub more_keys: MoreKeys,
    pub width: Width,
    /// Where a key placed by keyXPos starts.
    pub x: Option<f64>,
    pub style: Style,
    pub flags: Flags,
    pub long_press_code: Option<String>,
    pub spacer: bool,
    /// Number keys are large (followKeyLargeLetterRatio).
    pub large: bool,
}

// Upper case as KeySpecParser applies it to a shifted element's labels and more keys (StringUtils
// .toTitleCaseOfKeyLabel); a letter whose upper case is longer than one character (ß) keeps its form.
pub fn upper(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let up = text.to_uppercase();
    if text.chars().count() == 1 && up.chars().count() != 1 {
        return text.to_string();
    }
    up
}

fn letter_key(letter: &str, shifted: bool) -> KeySpec {
    let mut more: Vec<String> = more_keys_pl(letter)
        .unwrap_or(&[])
        .iter()
        .map(ToString::to_string)
        .collect();
    let digit = row1_digit(letter);
    if let Some(digit) = digit {
        more.push(digit.to_string());
    }
    let label = if shifted {
        upper(letter)
    } else {
        letter.to_string()
    };
    let more: Vec<String> = if shifted {
        more.iter().map(|entry| upper(entry)).collect()
    } else {
        more
    };
    let more: Vec<&str> = more.iter().map(String::as_str).collect();
    KeySpec {
        id: letter.to_string(),
        code: label.clone(),
        label,
        hint: digit.unwrap_or("").to_string(),
        more_keys: parse_more_keys(&more),
        ..base_key()
    }
}

/// A key with every default: a normal key of 10 %.
fn base_key() -> KeySpec {
    KeySpec {
        id: String::new(),
        label: String::new(),
        code: String::new(),
        icon: None,
        icon_filled: false,
        hint: String::new(),
        popup_hint: None,
        more_keys: MoreKeys::default(),
        width: Width::Percent(10.0),
        x: None,
        style: Style::Normal,
        flags: Flags::default(),
        long_press_code: None,
        spacer: false,
        large: false,
    }
}

// A symbol key (one character), with its more keys.
fn symbol_key(label: &str, more: &[&str]) -> KeySpec {
    KeySpec {
        id: label.to_string(),
        label: label.to_string(),
        code: label.to_string(),
        more_keys: parse_more_keys(more),
        ..base_key()
    }
}

fn functional_key(id: &str, code: &str) -> KeySpec {
    KeySpec {
        id: id.to_string(),
        code: code.to_string(),
        style: Style::Functional,
        ..base_key()
    }
}

// key_styles_common.xml shiftKeyStyle: the shift icon by element, stickyOn while shift locked; its long press locks
// shift (baseForShiftKeyStyle, !noPanelAutoMoreKey! with !code/key_capslock).
fn shift_key(element: &str) -> KeySpec {
    let locked = element == "alphabetShiftLocked" || element == "alphabetShiftLockShifted";
    let shifted = element != "alphabet";
    KeySpec {
        icon: Some(if locked { "keyboard_capslock" } else { "shift" }.to_string()),
        icon_filled: shifted,
        style: if locked {
            Style::StickyOn
        } else {
            Style::StickyOff
        },
        width: Width::Percent(15.0),
        long_press_code: Some("capslock".to_string()),
        flags: Flags {
            no_preview: true,
            visual_inset_right: 1.0,
            ..Flags::default()
        },
        ..functional_key("shift", "shift")
    }
}

fn delete_key() -> KeySpec {
    KeySpec {
        icon: Some("backspace".to_string()),
        width: Width::FillRight,
        flags: Flags {
            repeatable: true,
            no_preview: true,
            visual_inset_left: 1.0,
            ..Flags::default()
        },
        ..functional_key("delete", "delete")
    }
}

// key_styles_enter.xml: LatinIME labels the enter key by the field's imeAction, which text-input-v3 does not carry, so
// it always shows the return icon (enter_key).
fn enter_key() -> KeySpec {
    KeySpec {
        icon: Some("keyboard_return".to_string()),
        style: Style::Action,
        width: Width::FillRight,
        flags: NO_PREVIEW,
        ..functional_key("enter", "enter")
    }
}

// Ours, in the slot of LatinIME's language switch key (key_space_5kw.xml with languageSwitchKeyEnabled): Gboard's key
// that hides the keyboard.
fn hide_key() -> KeySpec {
    KeySpec {
        icon: Some("keyboard_hide".to_string()),
        flags: NO_PREVIEW,
        ..functional_key("hide", "hide")
    }
}

// spaceKeyStyle: no preview, a long press that does nothing here (LatinIME opens the input method picker).
fn space_key(width: f64) -> KeySpec {
    KeySpec {
        style: Style::Spacebar,
        width: Width::Percent(width),
        flags: Flags {
            no_preview: true,
            long_press: true,
            ..Flags::default()
        },
        ..functional_key("space", "space")
    }
}

// key_comma.xml: "/" in url fields, "@" in email fields, else the comma (with a popup hint, no more keys).
fn comma_key(mode: Mode) -> KeySpec {
    match mode {
        Mode::Url => symbol_key("/", &[]),
        Mode::Email => symbol_key("@", &[]),
        _ => KeySpec {
            popup_hint: Some(false),
            ..symbol_key(",", &[])
        },
    }
}

// key_period.xml: the period with LatinIME's punctuation as more keys (morekeys_period), functional.
fn period_key() -> KeySpec {
    KeySpec {
        style: Style::Functional,
        popup_hint: Some(true),
        ..symbol_key(".", &MORE_KEYS_PUNCTUATION)
    }
}

fn functional(label: &str, id: &str, width: f64, flags: Flags) -> KeySpec {
    KeySpec {
        label: label.to_string(),
        width: Width::Percent(width),
        flags,
        ..functional_key(id, id)
    }
}

fn functional_symbol(label: &str, more: &[&str]) -> KeySpec {
    KeySpec {
        style: Style::Functional,
        ..symbol_key(label, more)
    }
}

// rows_qwerty.xml with rowkeys_qwerty1–3 and row_qwerty4.xml (key_space_5kw.xml's language switch variant, our hide
// key in that slot).
fn alphabet(element: &str, mode: Mode) -> Vec<Vec<KeySpec>> {
    let shifted = element != "alphabet";
    let row = |letters: &str| -> Vec<KeySpec> {
        letters
            .chars()
            .map(|letter| letter_key(&letter.to_string(), shifted))
            .collect()
    };
    let mut row2 = row("asdfghjkl");
    row2[0].x = Some(5.0);
    let mut third = vec![shift_key(element)];
    third.extend(row("zxcvbnm"));
    third.push(delete_key());
    vec![
        row("qwertyuiop"),
        row2,
        third,
        vec![
            functional("?123", "symbols", 15.0, NO_PREVIEW),
            comma_key(mode),
            hide_key(),
            space_key(40.0),
            period_key(),
            enter_key(),
        ],
    ]
}

// rows_symbols.xml: rowkeys_symbols1–3 and row_symbols4.xml with a dollar locale's currency (key_styles_currency
// _dollar.xml, which Polish gets). LatinIME's row 4 has the space 30 % wide and no hide key; the hide key takes 10 %
// of the space here, so that it is in every page's row 4.
fn symbols() -> Vec<Vec<KeySpec>> {
    let row1: Vec<KeySpec> = "1234567890"
        .chars()
        .map(|digit| symbol_key(&digit.to_string(), more_keys_symbols(&digit.to_string())))
        .collect();
    let mut row2 = vec![
        symbol_key("@", &[]),
        symbol_key("#", &[]),
        symbol_key("$", &["¢", "£", "€", "¥", "₱"]),
        symbol_key("%", &["‰"]),
        symbol_key("&", &[]),
        symbol_key("-", &["_", "–", "—", "·"]),
        symbol_key("+", &["±"]),
        symbol_key("(", &["!fixedColumnOrder!3", "<", "{", "["]),
        symbol_key(")", &["!fixedColumnOrder!3", ">", "}", "]"]),
    ];
    row2[0].x = Some(5.0);
    vec![
        row1,
        row2,
        vec![
            functional(
                "= \\ <",
                "moreSymbols",
                15.0,
                Flags {
                    no_preview: true,
                    visual_inset_right: 1.0,
                    ..Flags::default()
                },
            ),
            symbol_key("*", &["†", "‡", "★"]),
            symbol_key("\"", &MORE_KEYS_DOUBLE_QUOTE),
            symbol_key("'", &MORE_KEYS_SINGLE_QUOTE),
            symbol_key(":", &[]),
            symbol_key(";", &[]),
            symbol_key("!", &["¡"]),
            symbol_key("?", &["¿"]),
            delete_key(),
        ],
        vec![
            functional("ABC", "symbols", 15.0, NO_PREVIEW),
            functional_symbol(",", &[]),
            functional_symbol("_", &[]),
            hide_key(),
            space_key(20.0),
            functional_symbol("/", &[]),
            functional_symbol(".", &["…"]),
            enter_key(),
        ],
    ]
}

// rows_symbols_shift.xml: rowkeys_symbols_shift1–3 and row_symbols_shift4.xml (key_styles_less_greater.xml).
fn symbols_shifted() -> Vec<Vec<KeySpec>> {
    let mut row2 = vec![
        symbol_key("£", &[]),
        symbol_key("¢", &[]),
        symbol_key("€", &[]),
        symbol_key("¥", &[]),
        symbol_key("^", &["↑", "↓", "←", "→"]),
        symbol_key("°", &["′", "″"]),
        symbol_key("=", &["≠", "≈", "∞"]),
        symbol_key("{", &[]),
        symbol_key("}", &[]),
    ];
    row2[0].x = Some(5.0);
    vec![
        vec![
            symbol_key("~", &[]),
            symbol_key("`", &[]),
            symbol_key("|", &[]),
            symbol_key("•", &["♪", "♥", "♠", "♦", "♣"]),
            symbol_key("√", &[]),
            symbol_key("π", &["Π"]),
            symbol_key("÷", &[]),
            symbol_key("×", &[]),
            symbol_key("¶", &["§"]),
            symbol_key("∆", &[]),
        ],
        row2,
        vec![
            functional(
                "?123",
                "moreSymbols",
                15.0,
                Flags {
                    no_preview: true,
                    visual_inset_right: 1.0,
                    ..Flags::default()
                },
            ),
            symbol_key("\\", &[]),
            symbol_key("©", &[]),
            symbol_key("®", &[]),
            symbol_key("™", &[]),
            symbol_key("℅", &[]),
            symbol_key("[", &[]),
            symbol_key("]", &[]),
            delete_key(),
        ],
        vec![
            functional("ABC", "symbols", 15.0, NO_PREVIEW),
            functional_symbol(",", &[]),
            functional_symbol("<", &["!fixedColumnOrder!3", "‹", "≤", "«"]),
            hide_key(),
            space_key(20.0),
            functional_symbol(">", &["!fixedColumnOrder!3", "›", "≥", "»"]),
            functional_symbol(".", &["…"]),
            enter_key(),
        ],
    ]
}

// key_styles_number.xml: number keys are large (followKeyLargeLetterRatio), without previews, with letter hints.
pub const PHONE_KEY_WIDTH: f64 = 26.67;

fn number_key(digit: &str, hint: &str) -> KeySpec {
    KeySpec {
        hint: hint.to_string(),
        width: Width::Percent(PHONE_KEY_WIDTH),
        large: true,
        flags: NO_PREVIEW,
        ..symbol_key(digit, &[])
    }
}

fn number_space() -> KeySpec {
    KeySpec {
        icon: Some("space_bar".to_string()),
        style: Style::Normal,
        width: Width::Percent(PHONE_KEY_WIDTH),
        flags: Flags {
            no_preview: true,
            long_press: true,
            ..Flags::default()
        },
        ..functional_key("space", "space")
    }
}

const DIGIT_HINTS: [(&str, &str); 8] = [
    ("2", "ABC"),
    ("3", "DEF"),
    ("4", "GHI"),
    ("5", "JKL"),
    ("6", "MNO"),
    ("7", "PQRS"),
    ("8", "TUV"),
    ("9", "WXYZ"),
];

fn digit_hint(digit: &str) -> &'static str {
    DIGIT_HINTS
        .iter()
        .find(|(name, _)| *name == digit)
        .map_or("", |(_, hint)| *hint)
}

fn phone_digit(digit: &str) -> KeySpec {
    number_key(digit, digit_hint(digit))
}

/// The minus key of the number pages, with the plus as its more key.
fn minus_key() -> KeySpec {
    KeySpec {
        more_keys: parse_more_keys(&["+"]),
        popup_hint: Some(true),
        style: Style::Functional,
        width: Width::FillRight,
        ..number_key("-", "")
    }
}

fn fill_right_functional(label: &str) -> KeySpec {
    KeySpec {
        style: Style::Functional,
        width: Width::FillRight,
        ..number_key(label, "")
    }
}

fn repeatable_delete() -> KeySpec {
    KeySpec {
        flags: Flags {
            repeatable: true,
            no_preview: true,
            ..Flags::default()
        },
        ..delete_key()
    }
}

// kbd_phone.xml / rows_phone.xml.
fn phone() -> Vec<Vec<KeySpec>> {
    vec![
        vec![
            phone_digit("1"),
            phone_digit("2"),
            phone_digit("3"),
            minus_key(),
        ],
        vec![
            phone_digit("4"),
            phone_digit("5"),
            phone_digit("6"),
            fill_right_functional("."),
        ],
        vec![
            phone_digit("7"),
            phone_digit("8"),
            phone_digit("9"),
            repeatable_delete(),
        ],
        vec![
            functional("＊＃", "symbols", PHONE_KEY_WIDTH, NO_PREVIEW),
            KeySpec {
                more_keys: parse_more_keys(&["+"]),
                ..number_key("0", "+")
            },
            number_space(),
            enter_key(),
        ],
    ]
}

// kbd_phone_symbols.xml / rows_phone_symbols.xml (Pause and Wait type "," and ";").
fn phone_symbols() -> Vec<Vec<KeySpec>> {
    let symbol = |label: &str, code: &str| KeySpec {
        code: code.to_string(),
        width: Width::Percent(PHONE_KEY_WIDTH),
        flags: NO_PREVIEW,
        ..symbol_key(label, &[])
    };
    vec![
        vec![
            symbol("(", "("),
            symbol("/", "/"),
            symbol(")", ")"),
            minus_key(),
        ],
        vec![
            symbol("N", "N"),
            KeySpec {
                id: "pause".to_string(),
                ..symbol("Pause", ",")
            },
            symbol(",", ","),
            fill_right_functional("."),
        ],
        vec![
            KeySpec {
                id: "*".to_string(),
                ..symbol("＊", "*")
            },
            KeySpec {
                id: "wait".to_string(),
                ..symbol("Wait", ";")
            },
            symbol("#", "#"),
            repeatable_delete(),
        ],
        vec![
            functional("123", "symbols", PHONE_KEY_WIDTH, NO_PREVIEW),
            symbol("+", "+"),
            number_space(),
            enter_key(),
        ],
    ]
}

fn spacer(width: Width) -> KeySpec {
    KeySpec {
        spacer: true,
        width,
        ..base_key()
    }
}

/// The options of the number page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ElementOptions {
    pub pin: bool,
    pub number_kind: NumberKind,
}

impl Default for ElementOptions {
    fn default() -> Self {
        Self {
            pin: false,
            number_kind: NumberKind::Number,
        }
    }
}

// kbd_number.xml: rows_number_normal.xml (its date, time and datetime cases by options.numberKind) or, for a pin,
// rows_number_password.xml.
fn number(options: &ElementOptions) -> Vec<Vec<KeySpec>> {
    let kind = options.number_kind;
    if options.pin {
        let row = |digits: &str| -> Vec<KeySpec> {
            let mut keys = vec![spacer(Width::Percent(10.0))];
            keys.extend(
                digits
                    .chars()
                    .map(|digit| number_key(&digit.to_string(), digit_hint(&digit.to_string()))),
            );
            keys.push(spacer(Width::FillRight));
            keys
        };
        return vec![
            row("123"),
            row("456"),
            row("789"),
            vec![
                spacer(Width::Percent(10.0)),
                KeySpec {
                    width: Width::Percent(PHONE_KEY_WIDTH),
                    ..repeatable_delete()
                },
                number_key("0", "+"),
                KeySpec {
                    width: Width::Percent(PHONE_KEY_WIDTH),
                    ..enter_key()
                },
                spacer(Width::FillRight),
            ],
        ];
    }
    let row2_end = match kind {
        NumberKind::Date => fill_right_functional("."),
        NumberKind::Time | NumberKind::Datetime => KeySpec {
            popup_hint: Some(true),
            more_keys: parse_more_keys(&["!fixedColumnOrder!2", "!hasLabels!", "AM", "PM"]),
            ..fill_right_functional(".")
        },
        NumberKind::Number => fill_right_functional(","),
    };
    let row4_start = match kind {
        NumberKind::Date => number_key("/", ""),
        NumberKind::Time => number_key(":", ""),
        NumberKind::Datetime => KeySpec {
            label: "/ :".to_string(),
            more_keys: parse_more_keys(&[":"]),
            ..number_key("/", "")
        },
        NumberKind::Number => number_key(".", ""),
    };
    vec![
        vec![
            number_key("1", ""),
            number_key("2", ""),
            number_key("3", ""),
            minus_key(),
        ],
        vec![
            number_key("4", ""),
            number_key("5", ""),
            number_key("6", ""),
            row2_end,
        ],
        vec![
            number_key("7", ""),
            number_key("8", ""),
            number_key("9", ""),
            repeatable_delete(),
        ],
        vec![row4_start, number_key("0", ""), number_space(), enter_key()],
    ]
}

/// An element's rows with its keys' default width.
#[derive(Debug, Clone, PartialEq)]
pub struct ElementData {
    pub name: String,
    pub rows: Vec<Vec<KeySpec>>,
    pub key_width_percent: f64,
}

// An element's rows for a mode ("text", "url", "email", "password", "phone", "number") and options ({ pin,
// numberKind }): { rows, keyWidthPercent } with the letters' case applied for the shifted elements.
pub fn element(name: &str, mode: Mode, options: &ElementOptions) -> ElementData {
    let mut key_width = 10.0;
    let rows = match name {
        "symbols" => symbols(),
        "symbolsShifted" => symbols_shifted(),
        "phone" => {
            key_width = PHONE_KEY_WIDTH;
            phone()
        }
        "phoneSymbols" => {
            key_width = PHONE_KEY_WIDTH;
            phone_symbols()
        }
        "number" => {
            key_width = PHONE_KEY_WIDTH;
            number(options)
        }
        _ => alphabet(
            if ELEMENTS.contains(&name) {
                name
            } else {
                "alphabet"
            },
            mode,
        ),
    };
    ElementData {
        name: name.to_string(),
        rows,
        key_width_percent: key_width,
    }
}

// Every key of an element, row by row.
pub fn all_keys(element_data: &ElementData) -> Vec<&KeySpec> {
    element_data
        .rows
        .iter()
        .flatten()
        .filter(|key| !key.spacer)
        .collect()
}

// The key with that id in an element, or null.
pub fn key_by_id<'a>(element_data: &'a ElementData, id: &str) -> Option<&'a KeySpec> {
    all_keys(element_data).into_iter().find(|key| key.id == id)
}

#[cfg(test)]
mod tests {
    use super as layouts;
    use super::{ElementData, ElementOptions, Mode, NumberKind, Width};

    fn element(name: &str, mode: Mode) -> ElementData {
        layouts::element(name, mode, &ElementOptions::default())
    }

    fn pin() -> ElementData {
        layouts::element(
            "number",
            Mode::Number,
            &ElementOptions {
                pin: true,
                ..ElementOptions::default()
            },
        )
    }

    fn row_end(row: &[layouts::KeySpec]) -> f64 {
        let mut x = 0.0;
        for key in row {
            if let Some(at) = key.x {
                x = at;
            }
            x += match key.width {
                Width::FillRight => (100.0 - x).max(0.0),
                Width::Percent(width) => width,
            };
        }
        x
    }

    fn more(element: &ElementData, id: &str) -> Vec<String> {
        layouts::key_by_id(element, id)
            .unwrap()
            .more_keys
            .keys
            .iter()
            .map(|key| key.label.clone())
            .collect()
    }

    fn labels(row: &[layouts::KeySpec]) -> Vec<&str> {
        row.iter().map(|key| key.label.as_str()).collect()
    }

    #[test]
    fn four_rows_everywhere() {
        for name in layouts::ELEMENTS {
            assert_eq!(element(name, Mode::Text).rows.len(), 4, "{name}");
        }
        assert_eq!(pin().rows.len(), 4);
    }

    #[test]
    fn rows_fill_the_keyboard() {
        for name in layouts::ELEMENTS {
            let element = element(name, Mode::Text);
            for r in 0..4 {
                // The second letter row stands at 5 % and leaves 5 % at the end (keyXPos="5%p").
                let end = row_end(&element.rows[r]);
                let expected = if r == 1 && !name.starts_with("phone") && name != "number" {
                    95.0
                } else {
                    100.0
                };
                assert!((end - expected).abs() < 0.05, "{name} row {r}: {end}");
            }
        }
        for row in &pin().rows {
            assert!((row_end(row) - 100.0).abs() < 0.05);
        }
    }

    #[test]
    fn alphabet_keys_are_single_characters() {
        let element = element("alphabet", Mode::Text);
        for r in 0..3 {
            for key in &element.rows[r] {
                if layouts::is_text(&key.code) {
                    assert_eq!(key.label.chars().count(), 1, "{}", key.id);
                }
            }
        }
        assert_eq!(labels(&element.rows[0]).concat(), "qwertyuiop");
        assert_eq!(labels(&element.rows[1]).concat(), "asdfghjkl");
        assert_eq!(labels(&element.rows[2][1..8]).concat(), "zxcvbnm");
    }

    #[test]
    fn polish_more_keys_first() {
        let element = element("alphabet", Mode::Text);
        assert_eq!(more(&element, "a")[0], "ą");
        assert_eq!(more(&element, "a").len(), 9);
        assert_eq!(more(&element, "c")[0], "ć");
        assert_eq!(more(&element, "e")[0], "ę");
        assert_eq!(more(&element, "l")[0], "ł");
        assert_eq!(more(&element, "n")[0], "ń");
        assert_eq!(more(&element, "o")[0], "ó");
        assert_eq!(more(&element, "s")[0], "ś");
        assert_eq!(more(&element, "z")[..2], ["ż", "ź"]);
        // LatinIME's Polish table gives x nothing.
        assert_eq!(more(&element, "x").len(), 0);
        // The first row's digits come after the letters' own more keys.
        assert_eq!(more(&element, "e")[more(&element, "e").len() - 1], "3");
        assert_eq!(more(&element, "q"), ["1"]);
        assert_eq!(layouts::key_by_id(&element, "p").unwrap().hint, "0");
    }

    #[test]
    fn shifted_upper_case() {
        for name in [
            "alphabetManualShifted",
            "alphabetAutomaticShifted",
            "alphabetShiftLocked",
            "alphabetShiftLockShifted",
        ] {
            let element = element(name, Mode::Text);
            assert_eq!(
                layouts::key_by_id(&element, "a").unwrap().label,
                "A",
                "{name}"
            );
            assert_eq!(
                layouts::key_by_id(&element, "a").unwrap().code,
                "A",
                "{name}"
            );
            assert_eq!(more(&element, "a")[0], "Ą", "{name}");
            assert_eq!(more(&element, "z")[..2], ["Ż", "Ź"], "{name}");
            // ß has no single upper-case letter: it keeps its form.
            assert_eq!(more(&element, "s")[1], "ß", "{name}");
        }
        assert_eq!(
            layouts::key_by_id(&self::element("alphabetShiftLocked", Mode::Text), "shift")
                .unwrap()
                .style
                .as_str(),
            "stickyOn"
        );
        assert_eq!(
            layouts::key_by_id(&self::element("alphabet", Mode::Text), "shift")
                .unwrap()
                .style
                .as_str(),
            "stickyOff"
        );
    }

    #[test]
    fn comma_by_mode() {
        assert_eq!(element("alphabet", Mode::Text).rows[3][1].code, ",");
        assert_eq!(element("alphabet", Mode::Url).rows[3][1].code, "/");
        assert_eq!(element("alphabet", Mode::Email).rows[3][1].code, "@");
    }

    #[test]
    fn hide_key_on_text_pages_only() {
        for name in layouts::ELEMENTS {
            let element = element(name, Mode::Text);
            let hides: Vec<&layouts::KeySpec> = layouts::all_keys(&element)
                .into_iter()
                .filter(|key| key.code == "hide")
                .collect();
            if name.starts_with("alphabet") || name.starts_with("symbols") {
                assert_eq!(hides.len(), 1, "{name}");
                assert!(element.rows[3].iter().any(|key| key == hides[0]), "{name}");
            } else {
                assert_eq!(hides.len(), 0, "{name}");
            }
        }
    }

    #[test]
    fn symbols_pages() {
        let symbols = element("symbols", Mode::Text);
        assert_eq!(labels(&symbols.rows[0]).concat(), "1234567890");
        assert_eq!(more(&symbols, "1"), ["¹", "½", "⅓", "¼", "⅛"]);
        assert_eq!(more(&symbols, "$"), ["¢", "£", "€", "¥", "₱"]);
        assert_eq!(
            layouts::key_by_id(&symbols, "moreSymbols").unwrap().label,
            "= \\ <"
        );
        assert_eq!(
            layouts::key_by_id(&symbols, "symbols").unwrap().label,
            "ABC"
        );
        let quotes = &layouts::key_by_id(&symbols, "\"").unwrap().more_keys;
        assert_eq!(quotes.columns, 5);
        assert!(quotes.fixed_order);
        let quote_labels: Vec<&str> = quotes.keys.iter().map(|key| key.label.as_str()).collect();
        assert_eq!(quote_labels, ["“", "„", "”", "«", "»"]);
        let shifted = element("symbolsShifted", Mode::Text);
        assert_eq!(shifted.rows[0][0].label, "~");
        assert_eq!(
            layouts::key_by_id(&shifted, "moreSymbols").unwrap().label,
            "?123"
        );
        assert_eq!(more(&shifted, "<"), ["‹", "≤", "«"]);
    }

    #[test]
    fn punctuation_on_period() {
        let alphabet = element("alphabet", Mode::Text);
        let period = &layouts::key_by_id(&alphabet, ".").unwrap().more_keys;
        assert_eq!(period.columns, 8);
        assert!(!period.fixed_order);
        assert_eq!(period.keys.len(), 16);
        assert_eq!(period.keys[0].label, ",");
    }

    #[test]
    fn phone_and_number() {
        let phone = element("phone", Mode::Phone);
        assert_eq!(labels(&phone.rows[0]), ["1", "2", "3", "-"]);
        assert_eq!(layouts::key_by_id(&phone, "2").unwrap().hint, "ABC");
        assert!(layouts::key_by_id(&phone, "2").unwrap().flags.no_preview);
        assert_eq!(layouts::key_by_id(&phone, "symbols").unwrap().label, "＊＃");
        let phone_symbols = element("phoneSymbols", Mode::Phone);
        assert_eq!(
            layouts::key_by_id(&phone_symbols, "pause").unwrap().code,
            ","
        );
        assert_eq!(
            layouts::key_by_id(&phone_symbols, "wait").unwrap().code,
            ";"
        );
        let number = element("number", Mode::Number);
        assert_eq!(number.rows[1][3].code, ",");
        assert_eq!(number.rows[3][0].code, ".");
        let time = layouts::element(
            "number",
            Mode::Number,
            &ElementOptions {
                number_kind: NumberKind::Time,
                ..ElementOptions::default()
            },
        );
        assert_eq!(time.rows[3][0].code, ":");
        let pin = pin();
        let codes: Vec<&str> = layouts::all_keys(&pin)
            .into_iter()
            .map(|key| key.code.as_str())
            .collect();
        assert_eq!(
            codes,
            [
                "1", "2", "3", "4", "5", "6", "7", "8", "9", "delete", "0", "enter"
            ]
        );
    }

    #[test]
    fn parse_more_keys() {
        let spec = layouts::parse_more_keys(&["!fixedColumnOrder!2", "!hasLabels!", "AM", "PM|pm"]);
        assert_eq!(spec.columns, 2);
        assert!(spec.fixed_order);
        assert!(spec.has_labels);
        assert_eq!(spec.keys[1].code, "pm");
    }
}
