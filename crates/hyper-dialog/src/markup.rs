// hyper-shell, no QML counterpart: HyperWM's dialog texts (crates/compositor/src/i18n/engine.rs: `<b>`, `<i>`, `<br/>`
// and `\n`) as HyperTK's styled text (`b`, `i`, `u`, `a`, entities; line breaks as `\n`).
//
// Owner: app-dialog.

/// `<br>`, `<br/>`, `<br />` in any case become `\n`; everything else is left for `TextFormat::StyledText`.
pub fn to_styled(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        match break_tag_len(tail) {
            Some(length) => {
                out.push('\n');
                rest = &tail[length..];
            }
            None => {
                out.push('<');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The length of the line-break tag at the start of `text` (which starts with `<`): `br`, in any case, then optional
/// spaces, an optional `/`, optional spaces and `>`. `None` for anything else (`<b>`, `<bread>`, `<br`).
fn break_tag_len(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let name = bytes.get(1..3)?;
    if !name.eq_ignore_ascii_case(b"br") {
        return None;
    }
    let mut index = 3;
    let skip_spaces = |index: &mut usize| {
        while bytes.get(*index).is_some_and(u8::is_ascii_whitespace) {
            *index += 1;
        }
    };
    skip_spaces(&mut index);
    if bytes.get(index) == Some(&b'/') {
        index += 1;
        skip_spaces(&mut index);
    }
    (bytes.get(index) == Some(&b'>')).then_some(index + 1)
}

#[cfg(test)]
mod tests {
    use hypertk::text::parse_markup;

    use super::*;

    #[test]
    fn every_spelling_of_the_break_becomes_a_newline() {
        // HyperWM writes `<br/>` (managers/permissions/dynamic_permission_manager.rs); HTML's other spellings are
        // accepted too.
        for tag in [
            "<br/>",
            "<br>",
            "<br />",
            "<BR>",
            "<Br/>",
            "<BR />",
            "<br  /  >",
        ] {
            assert_eq!(to_styled(&format!("a{tag}b")), "a\nb", "{tag}");
        }
    }

    #[test]
    fn tags_that_only_start_like_a_break_stay() {
        assert_eq!(to_styled("<bread>x</bread>"), "<bread>x</bread>");
        assert_eq!(to_styled("<b>x</b>"), "<b>x</b>");
        assert_eq!(to_styled("<br"), "<br");
        assert_eq!(to_styled("a < b <"), "a < b <");
        assert_eq!(to_styled("<br x>"), "<br x>");
        assert_eq!(to_styled(""), "");
    }

    #[test]
    fn the_permission_text_of_hyperwm_gets_its_breaks() {
        // The text of `PermissionRequestScreencopy` in en_US (i18n/engine.rs) and the hint `ask_for_permission`
        // appends (`<br/><br/><i>{hint}</i>`, managers/permissions/dynamic_permission_manager.rs).
        let description = "An application <b>x</b> is trying to capture your screen.\n\nDo you want to allow it to?";
        let hint = "Hint: you can set persistent rules for these in the HyperWM config file.";
        let text = format!("{description}<br/><br/><i>{hint}</i>");
        assert_eq!(to_styled(&text), format!("{description}\n\n<i>{hint}</i>"));
    }

    #[test]
    fn plain_texts_pass_through_and_styled_text_reads_the_rest() {
        assert_eq!(
            to_styled("An application x - y is not responding.\nWhat do you want to do with it?"),
            "An application x - y is not responding.\nWhat do you want to do with it?"
        );
        // A text with no tag is still read as styled text: an `&` that is no entity stays literal.
        assert_eq!(
            parse_markup(&to_styled("Fish & chips")).text,
            "Fish & chips"
        );
        let rich = parse_markup(&to_styled(
            "An application <b>x</b> is here.<br/><br/><i>Hint</i>",
        ));
        assert_eq!(rich.text, "An application x is here.\n\nHint");
        assert_eq!(rich.spans.len(), 2);
    }
}
