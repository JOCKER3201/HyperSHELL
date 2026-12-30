// hyper-shell, no QML counterpart: what the GTK/GNOME bridge writes into a dconf key (settings specification, section
// 7.3): the value of a bridge target made from the shell key or keys it comes from. These are pure functions of a
// value; the bridge decides which of the keys it writes at all (`super`).
//
// Derived values:
// - `color-scheme` from `dark_mode`: dark is `prefer-dark`, light is `default` (GNOME's "no preference");
// - `accent-color` from `seed_color`: the nick of GNOME's accent colour that is nearest to the colour;
// - `picture-uri` and `picture-uri-dark` from `wallpaper`: the image as a `file://` URI, empty for none;
// - `picture-options` from `wallpaper`: `zoom` (the shell draws the image to fill the screen), `none` without an image.
// Every other target is the value of its key as it is, in the GVariant type the dconf key has (the catalogue's
// `DconfLocation::gvariant_type`): the Lua value of a `uint32` key is an integer, the key's own type is `u`.

use hyper_settings::pages::system::appearance::{file_uri, nearest_accent};
use hyper_shell_logic::catalogue::{BridgeTarget, Derivation};
use hypertk::gvariant::Variant;
use hypertk_luaconf::catalogue::KeyDesc;
use hypertk_luaconf::value::Value;

/// `color-scheme` of `dark_mode`.
pub fn color_scheme(dark: bool) -> &'static str {
    if dark { "prefer-dark" } else { "default" }
}

/// `accent-color` of `seed_color`: the nick of the nearest GNOME accent.
pub fn accent_color(seed: &str) -> &'static str {
    nearest_accent(seed)
}

/// `picture-uri` and `picture-uri-dark` of `wallpaper`: the image as a `file://` URI, empty for none.
pub fn picture_uri(wallpaper: &str) -> String {
    file_uri(wallpaper)
}

/// `picture-options` of `wallpaper`: the shell draws the image to fill the screen, which GNOME calls `zoom`; without
/// an image GNOME draws no picture (`none`) and shows its colour.
pub fn picture_options(wallpaper: &str) -> &'static str {
    if wallpaper.is_empty() { "none" } else { "zoom" }
}

/// Why a target has no value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MappingError(pub String);

impl std::fmt::Display for MappingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn error(message: impl Into<String>) -> MappingError {
    MappingError(message.into())
}

/// The value of `target` made from `values`, the values of its sources in the order of `BridgeTarget::sources`, with
/// the catalogue entry of the first source (`desc`) for a direct target.
pub fn target_value(
    target: &BridgeTarget,
    desc: &KeyDesc,
    values: &[Value],
) -> Result<Variant, MappingError> {
    let first = values
        .first()
        .ok_or_else(|| error("the target has no source value"))?;
    let text = |value: &Value| match value {
        Value::Str(text) => Ok(text.clone()),
        other => Err(error(format!("expected a string, got {other:?}"))),
    };
    let string = |text: String| Ok(Variant::String(text));
    match target.derivation {
        Derivation::Direct => direct(first, desc, target.dconf.gvariant_type),
        Derivation::ColorScheme => match first {
            Value::Bool(dark) => string(color_scheme(*dark).to_owned()),
            other => Err(error(format!("expected a boolean, got {other:?}"))),
        },
        Derivation::AccentColor => string(accent_color(&text(first)?).to_owned()),
        Derivation::PictureUri | Derivation::PictureUriDark => string(picture_uri(&text(first)?)),
        Derivation::PictureOptions => string(picture_options(&text(first)?).to_owned()),
    }
}

/// `value` as the GVariant a dconf key of type `gvariant_type` holds. The catalogue types integers by their range
/// (an `Int { 0..u32::MAX }` is a GVariant `x`), so the integer types are converted to the key's own.
pub fn direct(value: &Value, desc: &KeyDesc, gvariant_type: &str) -> Result<Variant, MappingError> {
    let variant = value
        .to_variant(&desc.ty)
        .map_err(|e| error(format!("{}: {e}", desc.path)))?;
    let wrong = || {
        error(format!(
            "{}: a {} is not a dconf {gvariant_type}",
            desc.path,
            variant.variant_type()
        ))
    };
    let integer = match &variant {
        Variant::Int32(n) => Some(i64::from(*n)),
        Variant::Int64(n) => Some(*n),
        _ => None,
    };
    let converted = match (gvariant_type, integer) {
        ("i", Some(n)) => i32::try_from(n).ok().map(Variant::Int32),
        ("u", Some(n)) => u32::try_from(n).ok().map(Variant::Uint32),
        ("x", Some(n)) => Some(Variant::Int64(n)),
        ("t", Some(n)) => u64::try_from(n).ok().map(Variant::Uint64),
        ("n", Some(n)) => i16::try_from(n).ok().map(Variant::Int16),
        ("q", Some(n)) => u16::try_from(n).ok().map(Variant::Uint16),
        ("y", Some(n)) => u8::try_from(n).ok().map(Variant::Byte),
        _ => None,
    };
    match converted {
        Some(variant) => Ok(variant),
        None if integer.is_some() => Err(wrong()),
        None if variant.variant_type().to_string() == gvariant_type => Ok(variant),
        None => Err(wrong()),
    }
}
