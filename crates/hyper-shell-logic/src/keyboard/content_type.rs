// Ported from hyper-shell (Apache-2.0):
//   Modules/Keyboard/contentType.js
// See LICENSES/Apache-2.0.txt.
//
// PORT: the result is the `ContentType` struct with `Mode`, `NumberKind` and `&'static str` names for the element and
// the purpose; `fromPurposeName`'s options are `PurposeOptions`; `hint | 0` and `purpose | 0` are `i32`s.

// What the focused field wants: its content type, from text-input-v3 (wayland-protocols unstable/text-input
// text-input-unstable-v3.xml: content_hint and content_purpose, as zwp_input_method_v2 relays them) or from the AT-SPI
// role of a field in another application, mapped to LatinIME's keyboard modes as KeyboardLayoutSet.Builder
// .getKeyboardMode and InputAttributes decide them.
//
// Result: { mode: "text" | "url" | "email" | "phone" | "number" | "password", element: the base element ("alphabet",
// "phone", "number"), purpose: the text-input-v3 purpose name, password, pin, numberKind ("number", "date", "time",
// "datetime"), multiline, autoCaps, previews }.

// text-input-v3 content_hint flags.
pub const HINT_COMPLETION: i32 = 1;
pub const HINT_SPELLCHECK: i32 = 2;
pub const HINT_AUTO_CAPITALIZATION: i32 = 4;
pub const HINT_LOWERCASE: i32 = 8;
pub const HINT_UPPERCASE: i32 = 16;
pub const HINT_TITLECASE: i32 = 32;
pub const HINT_HIDDEN_TEXT: i32 = 64;
pub const HINT_SENSITIVE_DATA: i32 = 128;
pub const HINT_LATIN: i32 = 256;
pub const HINT_MULTILINE: i32 = 512;

// text-input-v3 content_purpose values, by name.
pub const PURPOSES: [&str; 14] = [
    "normal", "alpha", "digits", "number", "phone", "url", "email", "name", "password", "pin",
    "date", "time", "datetime", "terminal",
];

/// The keyboard's mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Text,
    Url,
    Email,
    Phone,
    Number,
    Password,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Url => "url",
            Self::Email => "email",
            Self::Phone => "phone",
            Self::Number => "number",
            Self::Password => "password",
        }
    }
}

/// What a number field takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumberKind {
    Number,
    Date,
    Time,
    Datetime,
}

impl NumberKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Number => "number",
            Self::Date => "date",
            Self::Time => "time",
            Self::Datetime => "datetime",
        }
    }
}

/// What the focused field wants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentType {
    pub mode: Mode,
    /// The base element: "alphabet", "phone" or "number".
    pub element: &'static str,
    /// The text-input-v3 purpose name.
    pub purpose: &'static str,
    pub password: bool,
    pub pin: bool,
    pub number_kind: NumberKind,
    pub multiline: bool,
    pub auto_caps: bool,
    pub previews: bool,
}

pub fn purpose_name(purpose: i32) -> &'static str {
    usize::try_from(purpose)
        .ok()
        .and_then(|index| PURPOSES.get(index))
        .copied()
        .unwrap_or("normal")
}

/// The flags `from_purpose_name` takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PurposeOptions {
    pub multiline: bool,
    pub hidden: bool,
    pub auto_capitalization: bool,
}

// From a purpose name and flags: the one mapping every source goes through.
pub fn from_purpose_name(name: &str, options: PurposeOptions) -> ContentType {
    let purpose = PURPOSES
        .iter()
        .find(|known| **known == name)
        .copied()
        .unwrap_or("normal");
    let mut result = ContentType {
        mode: Mode::Text,
        element: "alphabet",
        purpose,
        password: false,
        pin: false,
        number_kind: NumberKind::Number,
        multiline: options.multiline,
        auto_caps: false,
        previews: true,
    };
    match purpose {
        "digits" | "number" => {
            result.mode = Mode::Number;
            result.element = "number";
        }
        "date" | "time" | "datetime" => {
            result.mode = Mode::Number;
            result.element = "number";
            result.number_kind = match purpose {
                "date" => NumberKind::Date,
                "time" => NumberKind::Time,
                _ => NumberKind::Datetime,
            };
        }
        "pin" => {
            // InputTypeUtils.isNumberPasswordInputType: the number page with rows_number_password.xml.
            result.mode = Mode::Number;
            result.element = "number";
            result.password = true;
            result.pin = true;
        }
        "phone" => {
            result.mode = Mode::Phone;
            result.element = "phone";
        }
        "url" => result.mode = Mode::Url,
        "email" => result.mode = Mode::Email,
        "password" => {
            result.mode = Mode::Password;
            result.password = true;
        }
        _ => {}
    }
    if options.hidden && result.element == "alphabet" {
        result.mode = Mode::Password;
        result.password = true;
    }
    // Number and phone pages have no previews (key_styles_number.xml noKeyPreview); a password keeps them, as LatinIME
    // does.
    result.previews = result.element == "alphabet";
    result.auto_caps = options.auto_capitalization
        && !result.password
        && result.element == "alphabet"
        && result.purpose != "terminal";
    result
}

pub fn from_text_input(hint: i32, purpose: i32) -> ContentType {
    from_purpose_name(
        purpose_name(purpose),
        PurposeOptions {
            multiline: hint & HINT_MULTILINE != 0,
            hidden: hint & (HINT_HIDDEN_TEXT | HINT_SENSITIVE_DATA) != 0,
            auto_capitalization: hint & HINT_AUTO_CAPITALIZATION != 0,
        },
    )
}

// From the AT-SPI role of a field in another application (Quickshell.Services.AtSpi AccessibleFocus.role): a password
// field, a spin button (number), a terminal; multi-line texts capitalize sentences, single-line entries do not (AT-SPI
// says nothing of an entry's capitalization). GTK 3 reports its single-line entries with the role text, so the role
// alone does not make a text multi-line: multiline (the runtime's reading of the field) does.
pub fn from_accessible(role: &str, password: bool, multiline: bool) -> ContentType {
    if password || role == "passwordText" {
        return from_purpose_name("password", PurposeOptions::default());
    }
    if role == "spinButton" {
        return from_purpose_name("number", PurposeOptions::default());
    }
    if role == "terminal" {
        return from_purpose_name(
            "terminal",
            PurposeOptions {
                multiline: true,
                ..PurposeOptions::default()
            },
        );
    }
    let many = multiline || role == "documentText" || role == "paragraph";
    from_purpose_name(
        "normal",
        PurposeOptions {
            multiline: many,
            auto_capitalization: many,
            ..PurposeOptions::default()
        },
    )
}

fn utf8_size(character: char) -> usize {
    character.len_utf8()
}

// The text before a cursor given as a byte offset into UTF-8 text (zwp_input_method_v2.surrounding_text).
pub fn text_before_byte_offset(text: &str, cursor_bytes: i64) -> String {
    if text.is_empty() || cursor_bytes <= 0 {
        return String::new();
    }
    let mut bytes = 0;
    let mut index = 0;
    for character in text.chars() {
        let size = utf8_size(character);
        if bytes as i64 + size as i64 > cursor_bytes {
            break;
        }
        bytes += size;
        index += size;
    }
    text[..index].to_string()
}

// The UTF-8 length of the last character of a text: what one backspace deletes through delete_surrounding_text.
pub fn last_character_bytes(text: &str) -> usize {
    text.chars().next_back().map_or(0, utf8_size)
}

#[cfg(test)]
mod tests {
    use super as content_type;

    #[test]
    fn purposes() {
        let of = |purpose| content_type::from_text_input(0, purpose);
        assert_eq!(of(0).mode.as_str(), "text");
        assert_eq!(of(3).element, "number");
        assert_eq!(of(2).element, "number");
        assert_eq!(of(4).element, "phone");
        assert_eq!(of(5).mode.as_str(), "url");
        assert_eq!(of(6).mode.as_str(), "email");
        assert_eq!(of(13).mode.as_str(), "text");
        assert_eq!(of(11).number_kind.as_str(), "time");
        assert_eq!(of(6).purpose, "email");
    }

    #[test]
    fn passwords() {
        let password = content_type::from_text_input(content_type::HINT_AUTO_CAPITALIZATION, 8);
        assert_eq!(password.mode.as_str(), "password");
        assert!(password.password);
        assert!(!password.auto_caps);
        assert!(password.previews);
        assert_eq!(password.element, "alphabet");
        assert!(content_type::from_text_input(content_type::HINT_HIDDEN_TEXT, 0).password);
        assert!(content_type::from_text_input(content_type::HINT_SENSITIVE_DATA, 0).password);
        let pin = content_type::from_text_input(0, 9);
        assert!(pin.pin);
        assert_eq!(pin.element, "number");
    }

    #[test]
    fn flags() {
        assert!(content_type::from_text_input(content_type::HINT_AUTO_CAPITALIZATION, 0).auto_caps);
        assert!(!content_type::from_text_input(0, 0).auto_caps);
        assert!(content_type::from_text_input(content_type::HINT_MULTILINE, 0).multiline);
        assert!(!content_type::from_text_input(0, 3).previews);
        assert!(!content_type::from_text_input(0, 4).previews);
    }

    #[test]
    fn accessible() {
        assert_eq!(
            content_type::from_accessible("entry", false, false)
                .mode
                .as_str(),
            "text"
        );
        assert!(!content_type::from_accessible("entry", false, false).auto_caps);
        assert!(content_type::from_accessible("passwordText", true, false).password);
        assert_eq!(
            content_type::from_accessible("spinButton", false, false).element,
            "number"
        );
        assert_eq!(
            content_type::from_accessible("terminal", false, true).purpose,
            "terminal"
        );
        assert!(!content_type::from_accessible("terminal", false, true).auto_caps);
        assert!(content_type::from_accessible("text", false, true).multiline);
        assert!(content_type::from_accessible("paragraph", false, false).auto_caps);
    }

    #[test]
    fn utf8() {
        assert_eq!(content_type::text_before_byte_offset("ząb", 1), "z");
        assert_eq!(content_type::text_before_byte_offset("ząb", 3), "zą");
        assert_eq!(content_type::text_before_byte_offset("ząb", 2), "z");
        assert_eq!(content_type::text_before_byte_offset("ab", 10), "ab");
        assert_eq!(content_type::last_character_bytes("zą"), 2);
        assert_eq!(content_type::last_character_bytes("a€"), 3);
        assert_eq!(content_type::last_character_bytes(""), 0);
    }
}
